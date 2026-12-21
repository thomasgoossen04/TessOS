//! Background telemetry worker so `/proc`, `/sys`, `systemctl`, theme reloads and chart
//! rasterization never block UI rendering.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use g1::ui::{Color, Image, Waker};
use tess_ui::Appearance;

use crate::chart::{ChartStyle, render_chart};
use crate::sample::{Sampler, Snapshot, simulated_services};
use crate::sys::{self, RawService, ServiceAction, ServiceScope, Signal};

/// Refresh cadence selectable from the UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Speed {
    Fast,
    Normal,
    Slow,
    Paused,
}

impl Speed {
    pub(crate) const ALL: [Speed; 4] = [Speed::Fast, Speed::Normal, Speed::Slow, Speed::Paused];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Speed::Fast => "Fast (0.5s)",
            Speed::Normal => "Normal (1s)",
            Speed::Slow => "Slow (2s)",
            Speed::Paused => "Paused",
        }
    }

    pub(crate) fn interval(self) -> Option<Duration> {
        match self {
            Speed::Fast => Some(Duration::from_millis(500)),
            Speed::Normal => Some(Duration::from_secs(1)),
            Speed::Slow => Some(Duration::from_secs(2)),
            Speed::Paused => None,
        }
    }
}

/// Which Performance resource the user is viewing, so the worker pre-renders its charts.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ResourceKind {
    Cpu,
    Memory,
    Disk(String),
    Network(String),
    Gpu(String),
}

/// Theme colors needed to rasterize Performance charts on the worker thread.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ChartPalette {
    pub field: Color,
    pub line: Color,
    pub cpu: Color,
    pub mem: Color,
    pub disk: Color,
    pub net: Color,
    pub gpu: Color,
}

/// What the Performance page needs pre-rendered on the worker thread.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ChartSpec {
    pub active: bool,
    pub selected: ResourceKind,
    pub cpu_per_core: bool,
    pub palette: ChartPalette,
}

/// Commands sent from the UI thread to the background worker.
pub(crate) enum Command {
    SetWaker(Waker),
    SetSpeed(Speed),
    SetChartSpec(ChartSpec),
    RefreshNow,
    RefreshServices,
    SendSignal {
        pid: u32,
        name: String,
        signal: Signal,
    },
    ControlService {
        unit: String,
        scope: ServiceScope,
        action: ServiceAction,
    },
    Stop,
}

/// Messages sent from the background worker back to the UI thread.
pub(crate) enum Event {
    Snapshot {
        snapshot: Arc<Snapshot>,
        charts: HashMap<String, Image>,
    },
    Charts {
        generation: u64,
        charts: HashMap<String, Image>,
    },
    Theme(Appearance),
    Services(Vec<RawService>),
    ActionResult {
        ok: bool,
        title: String,
        message: String,
    },
}

/// Handle owned by the UI view.
pub(crate) struct Worker {
    tx: Sender<Command>,
    rx: Receiver<Event>,
}

impl Worker {
    pub(crate) fn spawn(simulate: bool, speed: Speed, look: Appearance) -> Worker {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        thread::spawn(move || run_worker(simulate, speed, look, cmd_rx, evt_tx));
        Worker {
            tx: cmd_tx,
            rx: evt_rx,
        }
    }

    pub(crate) fn set_waker(&self, waker: Waker) {
        let _ = self.tx.send(Command::SetWaker(waker));
    }

    pub(crate) fn set_speed(&self, speed: Speed) {
        let _ = self.tx.send(Command::SetSpeed(speed));
    }

    pub(crate) fn set_chart_spec(&self, spec: ChartSpec) {
        let _ = self.tx.send(Command::SetChartSpec(spec));
    }

    pub(crate) fn refresh_now(&self) {
        let _ = self.tx.send(Command::RefreshNow);
    }

    pub(crate) fn refresh_services(&self) {
        let _ = self.tx.send(Command::RefreshServices);
    }

    pub(crate) fn send_signal(&self, pid: u32, name: String, signal: Signal) {
        let _ = self.tx.send(Command::SendSignal { pid, name, signal });
    }

    pub(crate) fn control_service(&self, unit: String, scope: ServiceScope, action: ServiceAction) {
        let _ = self.tx.send(Command::ControlService {
            unit,
            scope,
            action,
        });
    }

    pub(crate) fn drain(&self) -> Vec<Event> {
        let mut events = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            events.push(ev);
        }
        events
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Stop);
    }
}

fn run_worker(
    simulate: bool,
    mut speed: Speed,
    mut look: Appearance,
    rx: Receiver<Command>,
    tx: Sender<Event>,
) {
    let mut sampler = Sampler::new(simulate);
    let mut waker = Waker::default();
    let mut sim_services = simulated_services();
    let mut chart_spec: Option<ChartSpec> = None;
    let mut last_theme_check = Instant::now();

    let mut latest = Arc::new(sampler.sample());
    let initial_charts = chart_spec
        .as_ref()
        .map(|s| render_all_charts(&latest, s))
        .unwrap_or_default();
    if tx
        .send(Event::Snapshot {
            snapshot: Arc::clone(&latest),
            charts: initial_charts,
        })
        .is_err()
    {
        return;
    }
    waker.wake();

    loop {
        let cmd = match speed.interval() {
            Some(dur) => match rx.recv_timeout(dur) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => return,
            },
        };

        match cmd {
            None => {
                if !simulate && last_theme_check.elapsed() >= Duration::from_secs(2) {
                    last_theme_check = Instant::now();
                    let fresh = Appearance::load();
                    if fresh != look {
                        look = fresh;
                        let _ = tx.send(Event::Theme(fresh));
                    }
                }
                latest = Arc::new(sampler.sample());
                let charts = chart_spec
                    .as_ref()
                    .map(|s| render_all_charts(&latest, s))
                    .unwrap_or_default();
                if tx
                    .send(Event::Snapshot {
                        snapshot: Arc::clone(&latest),
                        charts,
                    })
                    .is_err()
                {
                    return;
                }
                waker.wake();
            }
            Some(Command::Stop) => return,
            Some(Command::SetWaker(w)) => {
                waker = w;
            }
            Some(Command::SetSpeed(s)) => {
                speed = s;
            }
            Some(Command::SetChartSpec(spec)) => {
                let active = spec.active;
                chart_spec = Some(spec);
                if active && let Some(s) = &chart_spec {
                    let charts = render_all_charts(&latest, s);
                    if tx
                        .send(Event::Charts {
                            generation: latest.generation,
                            charts,
                        })
                        .is_err()
                    {
                        return;
                    }
                    waker.wake();
                }
            }
            Some(Command::RefreshNow) => {
                latest = Arc::new(sampler.sample());
                let charts = chart_spec
                    .as_ref()
                    .map(|s| render_all_charts(&latest, s))
                    .unwrap_or_default();
                if tx
                    .send(Event::Snapshot {
                        snapshot: Arc::clone(&latest),
                        charts,
                    })
                    .is_err()
                {
                    return;
                }
                waker.wake();
            }
            Some(Command::RefreshServices) => {
                let list = if simulate {
                    sim_services.clone()
                } else {
                    sys::read_services()
                };
                if tx.send(Event::Services(list)).is_err() {
                    return;
                }
                waker.wake();
            }
            Some(Command::SendSignal { pid, name, signal }) => {
                let result = if simulate {
                    Ok(())
                } else {
                    sys::send_signal(pid, signal)
                };
                let ev = match result {
                    Ok(()) => Event::ActionResult {
                        ok: true,
                        title: format!("Sent {}", signal.name()),
                        message: format!("{name} (PID {pid})"),
                    },
                    Err(e) => Event::ActionResult {
                        ok: false,
                        title: format!("Could not send {}", signal.name()),
                        message: e,
                    },
                };
                if tx.send(ev).is_err() {
                    return;
                }
                latest = Arc::new(sampler.sample());
                let charts = chart_spec
                    .as_ref()
                    .map(|s| render_all_charts(&latest, s))
                    .unwrap_or_default();
                let _ = tx.send(Event::Snapshot {
                    snapshot: Arc::clone(&latest),
                    charts,
                });
                waker.wake();
            }
            Some(Command::ControlService {
                unit,
                scope,
                action,
            }) => {
                let result = if simulate {
                    if let Some(svc) = sim_services.iter_mut().find(|s| s.unit == unit) {
                        match action {
                            ServiceAction::Start | ServiceAction::Restart => {
                                svc.active = "active".into();
                                svc.sub = "running".into();
                            }
                            ServiceAction::Stop => {
                                svc.active = "inactive".into();
                                svc.sub = "dead".into();
                            }
                        }
                    }
                    Ok(())
                } else {
                    sys::control_service(&unit, scope, action)
                };
                let ev = match result {
                    Ok(()) => Event::ActionResult {
                        ok: true,
                        title: format!("Service {}ed", action.verb()),
                        message: unit,
                    },
                    Err(e) => Event::ActionResult {
                        ok: false,
                        title: format!("Failed to {} service", action.verb()),
                        message: e,
                    },
                };
                if tx.send(ev).is_err() {
                    return;
                }
                let list = if simulate {
                    sim_services.clone()
                } else {
                    sys::read_services()
                };
                let _ = tx.send(Event::Services(list));
                waker.wake();
            }
        }
    }
}

/// Pre-renders all visible Performance charts off the UI thread.
pub(crate) fn render_all_charts(snap: &Snapshot, spec: &ChartSpec) -> HashMap<String, Image> {
    if !spec.active {
        return HashMap::new();
    }
    let pal = spec.palette;
    let mut map = HashMap::new();

    let thumb_style = |primary: Color, secondary: Option<Color>| ChartStyle {
        width: 120,
        height: 72,
        background: pal.field.with_alpha(0.55),
        grid: pal.line,
        primary,
        secondary,
        grid_rows: 2,
        grid_cols: 3,
        stroke: 2.0,
    };
    let main_style = |primary: Color, secondary: Option<Color>| ChartStyle {
        width: 640,
        height: 210,
        background: pal.field.with_alpha(0.45),
        grid: pal.line,
        primary,
        secondary,
        grid_rows: 4,
        grid_cols: 10,
        stroke: 2.2,
    };

    map.insert(
        "thumb-cpu".into(),
        render_chart(&snap.cpu.history, None, 100.0, thumb_style(pal.cpu, None)),
    );
    map.insert(
        "thumb-mem".into(),
        render_chart(&snap.mem.history, None, 100.0, thumb_style(pal.mem, None)),
    );
    for d in &snap.disks {
        map.insert(
            format!("thumb-disk-{}", d.name),
            render_chart(&d.active_history, None, 100.0, thumb_style(pal.disk, None)),
        );
    }
    for n in &snap.nets {
        let peak = n
            .rx_history
            .iter()
            .chain(&n.tx_history)
            .copied()
            .fold(10.0_f32, f32::max);
        map.insert(
            format!("thumb-net-{}", n.name),
            render_chart(
                &n.rx_history,
                Some(&n.tx_history),
                peak,
                thumb_style(pal.net, Some(pal.mem)),
            ),
        );
    }
    for g in &snap.gpus {
        map.insert(
            format!("thumb-gpu-{}", g.id),
            render_chart(&g.history, None, 100.0, thumb_style(pal.gpu, None)),
        );
    }

    match &spec.selected {
        ResourceKind::Cpu => {
            if spec.cpu_per_core {
                let style = ChartStyle {
                    width: 180,
                    height: 76,
                    background: pal.field.with_alpha(0.45),
                    grid: pal.line,
                    primary: pal.cpu,
                    secondary: None,
                    grid_rows: 2,
                    grid_cols: 4,
                    stroke: 1.8,
                };
                for (i, hist) in snap.cpu.per_core_history.iter().enumerate() {
                    map.insert(format!("core-{i}"), render_chart(hist, None, 100.0, style));
                }
            } else {
                map.insert(
                    "main-cpu".into(),
                    render_chart(&snap.cpu.history, None, 100.0, main_style(pal.cpu, None)),
                );
            }
        }
        ResourceKind::Memory => {
            map.insert(
                "main-mem".into(),
                render_chart(&snap.mem.history, None, 100.0, main_style(pal.mem, None)),
            );
        }
        ResourceKind::Disk(name) => {
            if let Some(d) = snap.disks.iter().find(|d| d.name == *name) {
                let peak = d
                    .read_history
                    .iter()
                    .chain(&d.write_history)
                    .copied()
                    .fold(10.0_f32, f32::max);
                map.insert(
                    format!("main-disk-{}", d.name),
                    render_chart(
                        &d.read_history,
                        Some(&d.write_history),
                        peak,
                        main_style(pal.disk, Some(pal.mem)),
                    ),
                );
            }
        }
        ResourceKind::Network(name) => {
            if let Some(n) = snap.nets.iter().find(|n| n.name == *name) {
                let peak = n
                    .rx_history
                    .iter()
                    .chain(&n.tx_history)
                    .copied()
                    .fold(16.0_f32, f32::max);
                map.insert(
                    format!("main-net-{}", n.name),
                    render_chart(
                        &n.rx_history,
                        Some(&n.tx_history),
                        peak,
                        main_style(pal.net, Some(pal.mem)),
                    ),
                );
            }
        }
        ResourceKind::Gpu(id) => {
            if let Some(g) = snap.gpus.iter().find(|g| g.id == *id) {
                map.insert(
                    format!("main-gpu-{}", g.id),
                    render_chart(&g.history, None, 100.0, main_style(pal.gpu, None)),
                );
            }
        }
    }

    map
}
