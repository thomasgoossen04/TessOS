//! Background telemetry worker so `/proc`, `/sys`, `systemctl` and theme reloads never block UI
//! rendering.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use g1::ui::Waker;
use g1::uic::tr;
use tess_ui::Appearance;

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

/// A resource the Performance page can show.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ResourceKind {
    Cpu,
    Memory,
    Disk(String),
    Network(String),
    Gpu(String),
}

/// Commands sent from the UI thread to the background worker.
pub(crate) enum Command {
    SetWaker(Waker),
    SetSpeed(Speed),
    RefreshNow,
    ResetSensorBounds,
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
    Snapshot(Arc<Snapshot>),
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
    /// With `follow_theme` the worker reports when the owner chooses another theme than `look`.
    pub(crate) fn spawn(
        simulate: bool,
        speed: Speed,
        look: Appearance,
        follow_theme: bool,
    ) -> Worker {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (evt_tx, evt_rx) = mpsc::channel();
        thread::spawn(move || run_worker(simulate, speed, look, follow_theme, cmd_rx, evt_tx));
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

    pub(crate) fn refresh_now(&self) {
        let _ = self.tx.send(Command::RefreshNow);
    }

    pub(crate) fn reset_sensor_bounds(&self) {
        let _ = self.tx.send(Command::ResetSensorBounds);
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
    follow_theme: bool,
    rx: Receiver<Command>,
    tx: Sender<Event>,
) {
    let mut sampler = Sampler::new(simulate);
    let mut waker = Waker::default();
    let mut sim_services = simulated_services();
    let mut last_theme_check = Instant::now();

    let mut latest = Arc::new(sampler.sample());
    if tx.send(Event::Snapshot(Arc::clone(&latest))).is_err() {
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
                if follow_theme && last_theme_check.elapsed() >= Duration::from_secs(2) {
                    last_theme_check = Instant::now();
                    let fresh = Appearance::load();
                    if fresh != look {
                        look = fresh;
                        let _ = tx.send(Event::Theme(fresh));
                    }
                }
                latest = Arc::new(sampler.sample());
                if tx.send(Event::Snapshot(Arc::clone(&latest))).is_err() {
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
            Some(Command::RefreshNow) => {
                latest = Arc::new(sampler.sample());
                if tx.send(Event::Snapshot(Arc::clone(&latest))).is_err() {
                    return;
                }
                waker.wake();
            }
            Some(Command::ResetSensorBounds) => {
                sampler.reset_sensor_bounds();
                latest = Arc::new(sampler.sample());
                if tx.send(Event::Snapshot(Arc::clone(&latest))).is_err() {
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
                        title: tr!("Sent {signal}", signal = signal.name()),
                        message: tr!("{name} (PID {pid})", name = name, pid = pid),
                    },
                    Err(e) => Event::ActionResult {
                        ok: false,
                        title: tr!("Could not send {signal}", signal = signal.name()),
                        message: e,
                    },
                };
                if tx.send(ev).is_err() {
                    return;
                }
                latest = Arc::new(sampler.sample());
                let _ = tx.send(Event::Snapshot(Arc::clone(&latest)));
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
                        title: match action {
                            ServiceAction::Start => tr!("Service started"),
                            ServiceAction::Stop => tr!("Service stopped"),
                            ServiceAction::Restart => tr!("Service restarted"),
                        },
                        message: unit,
                    },
                    Err(e) => Event::ActionResult {
                        ok: false,
                        title: match action {
                            ServiceAction::Start => tr!("Failed to start service"),
                            ServiceAction::Stop => tr!("Failed to stop service"),
                            ServiceAction::Restart => tr!("Failed to restart service"),
                        },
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
