//! The Task Manager window: sidebar navigation, Processes, Performance, Services and Details.
//!
//! All telemetry polling and theme reloads run on the background worker
//! thread; the UI thread keeps `Arc<Snapshot>`, caches sorted/filtered index lists and virtualizes
//! process and service tables so rendering stays fast at any process count.

use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use g1::ui::{
    Align, Color, Cx, Element, ElementId, Justify, Motion, TextField, View, Visual, column, div,
    label, row, scroll_y, spacer, with_cx,
};
use g1::uic::{
    Chart, Size, ToastPosition, Toasts, Tone, UiIcon, UicTheme, Variant, alert_dialog, app_shell,
    badge, btn, chart, current_theme, empty_state, heading, kv_text, muted, ornate, overline,
    panel_frame, progress_bar, search_input, segmented, sidebar_item_ui_icon, sidebar_toggle,
    status_bar, toast_layer, tone_color, tone_surface, tone_text, tr, trn, ui_icon, ui_icon_muted,
};
use tess_ui::Appearance;

use crate::format::{self, TempUnit};
use crate::sample::{HISTORY_LEN, ProcessRow, SensorReading, Snapshot};
use crate::sensors::{SensorGroup, SensorKind};
use crate::sys::{RawService, ServiceAction, ServiceScope, Signal};
use crate::work::{Event, ResourceKind, Speed, Worker};

/// How many samples a chart shows. The history holds one more that has slid out on the left and one
/// that slides in on the right.
const SHOWN: usize = HISTORY_LEN - 2;
/// The least and the most time between frames while charts slide.
const SLIDE_FRAME: Duration = Duration::from_millis(16);
const LONGEST_SLIDE_FRAME: Duration = Duration::from_millis(100);

/// How many equal spans of time the marks under a chart divide it into.
const TICKS: usize = 6;
const CORE_TICKS: usize = 2;
/// Network histories are in KiB/s, and shown in bits per second.
const KB_TO_BITS: f64 = 1024.0 * 8.0;
/// The smallest top of a network chart, in bits per second.
const NET_LEAST: f64 = 100_000.0;

/// Minimum width of the main content area.
pub(crate) const CONTENT_MIN: f32 = 640.0;
/// Width of the expanded navigation sidebar.
pub(crate) const SIDEBAR_WIDTH: f32 = 216.0;
/// Width of the collapsed icon-only sidebar.
const SIDEBAR_COLLAPSED: f32 = 58.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Processes,
    Performance,
    Sensors,
    Services,
    Details,
}

impl Page {
    pub(crate) const ALL: [Page; 5] = [
        Page::Processes,
        Page::Performance,
        Page::Sensors,
        Page::Services,
        Page::Details,
    ];

    pub(crate) fn title(self) -> String {
        match self {
            Page::Processes => tr!("Processes"),
            Page::Performance => tr!("Performance"),
            Page::Sensors => tr!("Sensors"),
            Page::Services => tr!("Services"),
            Page::Details => tr!("Details"),
        }
    }

    pub(crate) fn slug(self) -> &'static str {
        match self {
            Page::Processes => "processes",
            Page::Performance => "performance",
            Page::Sensors => "sensors",
            Page::Services => "services",
            Page::Details => "details",
        }
    }

    fn icon(self) -> UiIcon {
        match self {
            Page::Processes => UiIcon::Layers,
            Page::Performance => UiIcon::Activity,
            Page::Sensors => UiIcon::Thermometer,
            Page::Services => UiIcon::Server,
            Page::Details => UiIcon::ListOrdered,
        }
    }
}

impl FromStr for Page {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Page::ALL
            .into_iter()
            .find(|p| p.slug() == s)
            .ok_or_else(|| {
                let valid: Vec<&str> = Page::ALL.iter().map(|p| p.slug()).collect();
                format!("unknown page '{s}'; expected one of {}", valid.join(", "))
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SortCol {
    Name,
    Pid,
    User,
    Status,
    Nice,
    Threads,
    Cpu,
    Memory,
    Disk,
    Virtual,
}

struct PendingConfirm {
    pid: u32,
    name: String,
    signal: Signal,
}

#[derive(Default, PartialEq, Eq)]
struct ProcCacheKey {
    generation: u64,
    details_mode: bool,
    filter: usize,
    query: String,
    sort_col: Option<SortCol>,
    sort_desc: bool,
}

#[derive(Default, PartialEq, Eq)]
struct SvcCacheKey {
    generation: u64,
    scope: usize,
    state: usize,
    query: String,
}

pub(crate) struct TaskManager {
    simulate: bool,
    look: Appearance,
    worker: Worker,
    waker_sent: bool,

    page: Page,
    sidebar_collapsed: bool,
    speed: Speed,
    /// Seconds between samples, kept while paused.
    sample_secs: f64,
    /// When the latest sample arrived, and the seconds the charts take to slide it in.
    arrived: Instant,
    slide_secs: f64,
    /// How much of the latest sample has slid into the charts, `0..=1`.
    slide: f64,
    /// How old each sample of a history is, for tooltips, with the `sample_secs` they are for.
    ages: (f64, Vec<String>),

    snapshot: Option<Arc<Snapshot>>,
    services: Vec<RawService>,
    services_gen: u64,
    services_loaded: bool,

    // Processes & Details state + cached sorted indices
    proc_search: TextField,
    proc_filter: usize, // 0 = Apps & user, 1 = All, 2 = Active CPU
    sort_col: SortCol,
    sort_desc: bool,
    selected_pid: Option<u32>,
    proc_cache_key: ProcCacheKey,
    proc_indices: Vec<usize>,

    // Performance state
    selected_resource: ResourceKind,
    cpu_per_core: bool,

    // Sensors state
    temp_unit: TempUnit,
    sensor_search: TextField,
    sensor_filter: usize, // 0 = All, 1 = Temps, 2 = Fans, 3 = Power, 4 = Voltages

    // Services state + cached filtered indices
    svc_search: TextField,
    svc_scope_filter: usize, // 0 = All, 1 = User, 2 = System
    svc_state_filter: usize, // 0 = All, 1 = Active, 2 = Failed
    selected_service: Option<(String, ServiceScope)>,
    svc_cache_key: SvcCacheKey,
    svc_indices: Vec<usize>,

    // Overlays
    confirm: Option<PendingConfirm>,
    confirm_open: bool,
    toasts: Toasts,
}

impl TaskManager {
    pub(crate) fn new(
        simulate: bool,
        look: Appearance,
        follow_theme: bool,
        page: Page,
    ) -> TaskManager {
        let speed = Speed::Fast;
        let worker = Worker::spawn(simulate, speed, look, follow_theme);
        let mut toasts = Toasts::default();
        toasts.position = ToastPosition::BottomRight;
        TaskManager {
            simulate,
            look,
            worker,
            waker_sent: false,
            page,
            sidebar_collapsed: false,
            speed,
            sample_secs: 0.5,
            arrived: Instant::now(),
            slide_secs: 0.5,
            slide: 1.0,
            ages: (0.0, Vec::new()),
            snapshot: None,
            services: Vec::new(),
            services_gen: 0,
            services_loaded: false,
            proc_search: TextField::default()
                .with_placeholder(tr!("Search name, PID, user or command")),
            proc_filter: 0,
            sort_col: SortCol::Cpu,
            sort_desc: true,
            selected_pid: None,
            proc_cache_key: ProcCacheKey::default(),
            proc_indices: Vec::new(),
            selected_resource: ResourceKind::Cpu,
            cpu_per_core: false,
            temp_unit: TempUnit::Celsius,
            sensor_search: TextField::default()
                .with_placeholder(tr!("Filter sensors by name, device or category")),
            sensor_filter: 0,
            svc_search: TextField::default()
                .with_placeholder(tr!("Filter services by unit or description")),
            svc_scope_filter: 0,
            svc_state_filter: 0,
            selected_service: None,
            svc_cache_key: SvcCacheKey::default(),
            svc_indices: Vec::new(),
            confirm: None,
            confirm_open: false,
            toasts,
        }
    }

    fn poll_worker(&mut self, cx: &mut Cx) {
        if !self.waker_sent {
            self.worker.set_waker(cx.waker());
            self.waker_sent = true;
        }
        let mut changed = false;
        for ev in self.worker.drain() {
            match ev {
                Event::Snapshot(snapshot) => {
                    // Samples come later than the update speed says by the time reading them takes.
                    let gap = self.arrived.elapsed().as_secs_f64();
                    self.slide_secs = gap.clamp(self.sample_secs, self.sample_secs * 1.5);
                    self.arrived = Instant::now();
                    self.snapshot = Some(snapshot);
                    changed = true;
                }
                Event::Theme(fresh) => {
                    if fresh != self.look {
                        self.look = fresh;
                        changed = true;
                    }
                }
                Event::Services(list) => {
                    self.services = list;
                    self.services_gen += 1;
                    self.services_loaded = true;
                    changed = true;
                }
                Event::ActionResult { ok, title, message } => {
                    self.toasts.push(
                        title,
                        message,
                        if ok { Tone::Success } else { Tone::Danger },
                    );
                    changed = true;
                }
            }
        }
        if self.page == Page::Services && !self.services_loaded {
            self.services_loaded = true;
            self.worker.refresh_services();
        }
        if changed {
            cx.request_redraw();
        }
    }

    fn update_proc_cache(&mut self, snap: &Snapshot, details_mode: bool) {
        let query = self.proc_search.text.trim().to_lowercase();
        let key = ProcCacheKey {
            generation: snap.generation,
            details_mode,
            filter: self.proc_filter,
            query,
            sort_col: Some(self.sort_col),
            sort_desc: self.sort_desc,
        };
        if self.proc_cache_key == key {
            return;
        }
        let q = &key.query;
        self.proc_indices.clear();
        for (i, pr) in snap.processes.iter().enumerate() {
            if !details_mode {
                let keep = match key.filter {
                    0 => !pr.is_kernel && (pr.user == snap.current_user || pr.rss_bytes > 0),
                    2 => !pr.is_kernel && (pr.cpu_pct >= 0.1 || pr.state == 'R'),
                    _ => true,
                };
                if !keep {
                    continue;
                }
            }
            if !q.is_empty() && !pr.search_blob.contains(q.as_str()) {
                continue;
            }
            self.proc_indices.push(i);
        }
        let col = self.sort_col;
        let desc = self.sort_desc;
        self.proc_indices.sort_by(|&ia, &ib| {
            let a = &snap.processes[ia];
            let b = &snap.processes[ib];
            let ord = match col {
                SortCol::Name => a.name_lower.cmp(&b.name_lower),
                SortCol::Pid => a.pid.cmp(&b.pid),
                SortCol::User => a.user.cmp(&b.user),
                SortCol::Status => a.state_label().cmp(b.state_label()),
                SortCol::Nice => a.nice.cmp(&b.nice),
                SortCol::Threads => a.threads.cmp(&b.threads),
                SortCol::Cpu => a.cpu_pct.total_cmp(&b.cpu_pct),
                SortCol::Memory => a.rss_bytes.cmp(&b.rss_bytes),
                SortCol::Disk => a.disk_bps.total_cmp(&b.disk_bps),
                SortCol::Virtual => a.vsize_bytes.cmp(&b.vsize_bytes),
            };
            let ord = if desc { ord.reverse() } else { ord };
            ord.then_with(|| a.pid.cmp(&b.pid))
        });
        self.proc_cache_key = key;
    }

    fn update_svc_cache(&mut self) {
        let query = self.svc_search.text.trim().to_lowercase();
        let key = SvcCacheKey {
            generation: self.services_gen,
            scope: self.svc_scope_filter,
            state: self.svc_state_filter,
            query,
        };
        if self.svc_cache_key == key {
            return;
        }
        let q = &key.query;
        self.svc_indices.clear();
        for (i, s) in self.services.iter().enumerate() {
            let scope_ok = match key.scope {
                1 => s.scope == ServiceScope::User,
                2 => s.scope == ServiceScope::System,
                _ => true,
            };
            if !scope_ok {
                continue;
            }
            let state_ok = match key.state {
                1 => s.active == "active",
                2 => s.active == "failed",
                _ => true,
            };
            if !state_ok {
                continue;
            }
            if !q.is_empty()
                && !s.unit.to_lowercase().contains(q.as_str())
                && !s.description.to_lowercase().contains(q.as_str())
            {
                continue;
            }
            self.svc_indices.push(i);
        }
        self.svc_cache_key = key;
    }

    fn sidebar(&mut self) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let width = if self.sidebar_collapsed {
            SIDEBAR_COLLAPSED
        } else {
            SIDEBAR_WIDTH
        };

        let toggle = sidebar_toggle("tasks-sidebar-toggle", &mut self.sidebar_collapsed);

        let header = if self.sidebar_collapsed {
            row().justify(Justify::Center).child(toggle)
        } else {
            row()
                .gap(8.0)
                .align_center()
                .padding_xy(6.0, 4.0)
                .child(ui_icon(UiIcon::Activity, 20.0))
                .child(heading(&tr!("Task Manager"), 3).grow(1.0))
                .child(toggle)
        };

        let mut nav = column().gap(4.0);
        for page in Page::ALL {
            let active = self.page == page;
            if self.sidebar_collapsed {
                let sel_bg = p.selection.unwrap_or_else(|| p.accent.with_alpha(0.16));
                let item = row()
                    .id(ElementId::new(&format!("nav-mini-{}", page.slug())))
                    .height(t.dense(36.0))
                    .justify(Justify::Center)
                    .align_center()
                    .rounded((t.style.radius - 1.0).max(0.0))
                    .background(if active { sel_bg } else { Color::TRANSPARENT })
                    .hover(Visual::background(if active { sel_bg } else { p.field }))
                    .focusable()
                    .child(if active {
                        ui_icon(page.icon(), 18.0)
                    } else {
                        ui_icon_muted(page.icon(), 18.0)
                    });
                if item.clicked() {
                    self.page = page;
                }
                nav = nav.child(item);
            } else {
                let count_badge = match (page, &self.snapshot) {
                    (Page::Processes, Some(s)) => {
                        let n = s.processes.iter().filter(|pr| !pr.is_kernel).count();
                        n.to_string()
                    }
                    (Page::Sensors, Some(s)) => s
                        .cpu
                        .temp_c
                        .map(|c| format::temp_short(c, self.temp_unit))
                        .unwrap_or_default(),
                    (Page::Services, _) if !self.services.is_empty() => {
                        self.services.len().to_string()
                    }
                    _ => String::new(),
                };
                let item = sidebar_item_ui_icon(
                    page.slug(),
                    page.icon(),
                    &page.title(),
                    active,
                    &count_badge,
                );
                if item.clicked() {
                    self.page = page;
                }
                nav = nav.child(item);
            }
        }

        let footer = if self.sidebar_collapsed {
            let paused = self.speed == Speed::Paused;
            let b = row()
                .id(ElementId::new("sidebar-pause-mini"))
                .height(32.0)
                .justify(Justify::Center)
                .align_center()
                .rounded((t.style.radius - 1.0).max(0.0))
                .hover(Visual::background(p.field))
                .focusable()
                .child(ui_icon_muted(
                    if paused { UiIcon::Play } else { UiIcon::Pause },
                    16.0,
                ));
            if b.clicked() {
                let next = if paused { Speed::Fast } else { Speed::Paused };
                self.speed = next;
                self.worker.set_speed(next);
            }
            b
        } else {
            let mut speed_col = column().gap(6.0).child(overline(&tr!("UPDATE SPEED")));
            let mut speed_btns = column().gap(3.0);
            for sp in Speed::ALL {
                let active = self.speed == sp;
                let sel_bg = p.selection.unwrap_or_else(|| p.accent.with_alpha(0.14));
                let item = row()
                    .id(ElementId::new(&format!("speed-{}", sp.label())))
                    .height(t.dense(26.0))
                    .padding_xy(8.0, 0.0)
                    .gap(6.0)
                    .align_center()
                    .rounded((t.style.radius - 2.0).max(0.0))
                    .background(if active { sel_bg } else { Color::TRANSPARENT })
                    .hover(Visual::background(if active { sel_bg } else { p.field }))
                    .focusable()
                    .child(
                        label(speed_label(sp))
                            .text_size(12.0)
                            .text_color(if active { p.text } else { p.muted }),
                    );
                if item.clicked() && self.speed != sp {
                    self.speed = sp;
                    self.worker.set_speed(sp);
                }
                speed_btns = speed_btns.child(item);
            }
            let refresh = btn(&tr!("Refresh now"), Variant::Outline, Size::Sm);
            if refresh.clicked() {
                self.worker.refresh_now();
                if self.page == Page::Services {
                    self.worker.refresh_services();
                }
            }
            speed_col = speed_col.child(speed_btns).child(refresh);
            speed_col
        };

        column()
            .width(width)
            .full_height()
            .padding(10.0)
            .gap(10.0)
            .background(t.surface_fill())
            .backdrop_blur(t.surface_blur())
            .child(header)
            .child(nav)
            .child(spacer())
            .child(footer)
    }

    fn content(&mut self, cx: &Cx) -> Element {
        let Some(snap) = self.snapshot.as_ref().map(Arc::clone) else {
            return column().padding(32.0).child(empty_state(
                &tr!("Reading system telemetry"),
                &tr!("Collecting CPU, memory, disk, network and process counters."),
                None,
            ));
        };

        match self.page {
            Page::Processes => self.render_processes(cx, &snap, false),
            Page::Performance => self.render_performance(&snap),
            Page::Sensors => self.render_sensors(cx, &snap),
            Page::Services => self.render_services(cx),
            Page::Details => self.render_processes(cx, &snap, true),
        }
    }

    fn render_processes(&mut self, cx: &Cx, snap: &Snapshot, details_mode: bool) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let bw = t.style.border_width.max(1.0);

        let search = search_input("tasks-proc-search", &mut self.proc_search, "");

        let filter_el = if !details_mode {
            let apps = tr!("Apps & user");
            let all = tr!("All");
            let active = tr!("Active");
            let seg = segmented(
                "proc-filter-seg",
                &[apps.as_str(), all.as_str(), active.as_str()],
                self.proc_filter,
            );
            if let Some(idx) = seg.selected() {
                self.proc_filter = idx;
            }
            Some(seg)
        } else {
            None
        };

        self.update_proc_cache(snap, details_mode);
        let total_matches = self.proc_indices.len();

        let selected_proc = self
            .selected_pid
            .and_then(|pid| snap.processes.iter().find(|pr| pr.pid == pid));

        let mut actions = row().gap(6.0).align_center();
        if let Some(sel) = selected_proc {
            let end_btn = btn(&tr!("End task"), Variant::Outline, Size::Sm);
            if end_btn.clicked() {
                if sel.user == "root" || sel.pid <= 2 {
                    self.request_confirm(sel.pid, sel.name.clone(), Signal::Term);
                } else {
                    self.worker
                        .send_signal(sel.pid, sel.name.clone(), Signal::Term);
                }
            }
            let kill_btn = btn(&tr!("Force kill"), Variant::Danger, Size::Sm);
            if kill_btn.clicked() {
                self.request_confirm(sel.pid, sel.name.clone(), Signal::Kill);
            }
            let is_stopped = sel.state == 'T' || sel.state == 't';
            let pause_label = if is_stopped {
                tr!("Resume")
            } else {
                tr!("Suspend")
            };
            let pause_btn = btn(&pause_label, Variant::Ghost, Size::Sm);
            if pause_btn.clicked() {
                let sig = if is_stopped {
                    Signal::Cont
                } else {
                    Signal::Stop
                };
                self.worker.send_signal(sel.pid, sel.name.clone(), sig);
            }
            actions = actions.child(end_btn).child(kill_btn).child(pause_btn);
        } else {
            actions = actions.child(muted(&tr!("Select a process to manage it")));
        }

        let title = if details_mode {
            tr!("Details")
        } else {
            tr!("Processes")
        };
        let subtitle = if details_mode {
            tr!("All system and kernel processes with scheduling and memory counters.")
        } else {
            tr!("Live CPU, memory and disk usage per process. Click a column header to sort.")
        };

        let mut toolbar = row().gap(10.0).align_center().child(search.grow(1.0));
        if let Some(f) = filter_el {
            toolbar = toolbar.child(f.shrink(0.0));
        }
        toolbar = toolbar.child(actions.shrink(0.0));

        let header = if details_mode {
            self.details_header()
        } else {
            self.processes_header(snap)
        };

        // Virtualized scrollable table body: only builds the ~22 rows visible in the viewport.
        let scroll_id = if details_mode {
            "tasks-details-scroll"
        } else {
            "tasks-proc-scroll"
        };
        let row_h = if details_mode {
            t.dense(30.0) + bw
        } else {
            t.dense(32.0) + bw
        };
        let chrome_h = if selected_proc.is_some() {
            270.0
        } else {
            205.0
        };
        let list_h = (cx.viewport().height - chrome_h).max(240.0);
        let scroll_top = cx.scroll_offset(scroll_id);

        let body = if total_matches == 0 {
            column().padding(24.0).child(empty_state(
                &tr!("No matching processes"),
                &tr!("Try clearing the search query or switching the process filter."),
                None,
            ))
        } else {
            let first = ((scroll_top / row_h).floor().max(0.0) as usize).min(total_matches);
            let visible = ((list_h / row_h).ceil() as usize) + 3;
            let end = (first + visible).min(total_matches);

            let mut list = column();
            if first > 0 {
                list = list.child(div().height(first as f32 * row_h).shrink(0.0));
            }
            for vis_idx in first..end {
                let pr = &snap.processes[self.proc_indices[vis_idx]];
                let selected = self.selected_pid == Some(pr.pid);
                let row_el = if details_mode {
                    self.details_row(pr, vis_idx % 2 == 1, selected)
                } else {
                    self.process_row(pr, vis_idx % 2 == 1, selected)
                };
                if row_el.clicked() {
                    self.selected_pid = Some(pr.pid);
                }
                list = list.child(divided(row_el));
            }
            if end < total_matches {
                list = list.child(
                    div()
                        .height((total_matches - end) as f32 * row_h)
                        .shrink(0.0),
                );
            }
            scroll_y(scroll_id).height(list_h).child(list)
        };

        let table = panel_frame(
            column()
                .full_width()
                .background(t.surface_fill())
                .backdrop_blur(t.surface_blur())
                .border(bw, t.panel_border())
                .rounded(t.style.panel_radius)
                .clip()
                .child(header)
                .child(div().full_width().height(bw).background(p.line))
                .child(body),
        );

        let mut page = column()
            .padding(20.0)
            .gap(12.0)
            .min_width(CONTENT_MIN)
            .child(
                row()
                    .gap(10.0)
                    .align_center()
                    .child(ui_icon(
                        if details_mode {
                            UiIcon::ListOrdered
                        } else {
                            UiIcon::Layers
                        },
                        22.0,
                    ))
                    .child(heading(&title, 1))
                    .child(spacer())
                    .child(badge(
                        &trn!(total_matches as u64, "{n} shown", "{n} shown"),
                        Tone::Neutral,
                    )),
            )
            .child(muted(&subtitle))
            .child(toolbar);

        if let Some(sel) = selected_proc {
            let inspector = panel_frame(
                row()
                    .full_width()
                    .padding_xy(14.0, 8.0)
                    .gap(14.0)
                    .align_center()
                    .background(t.surface_fill())
                    .backdrop_blur(t.surface_blur())
                    .border(bw, t.panel_border())
                    .rounded(t.style.panel_radius)
                    .child(
                        column()
                            .gap(2.0)
                            .grow(1.0)
                            .child(
                                row()
                                    .gap(8.0)
                                    .align_center()
                                    .child(
                                        label(&sel.name)
                                            .text_size(13.0)
                                            .text_color(p.text)
                                            .medium(),
                                    )
                                    .child(badge(&tr!("PID {pid}", pid = sel.pid), Tone::Accent))
                                    .child(badge(
                                        &process_state_label(sel.state),
                                        state_tone(sel.state),
                                    ))
                                    .child(muted(&tr!(
                                        "User: {user}  •  PPID: {ppid}  •  Threads: {threads}  •  Nice: {nice}",
                                        user = sel.user,
                                        ppid = sel.ppid,
                                        threads = sel.threads,
                                        nice = sel.nice,
                                    ))),
                            )
                            .child(
                                label(&sel.cmdline)
                                    .text_size(11.5)
                                    .text_color(p.muted)
                                    .truncate(),
                            ),
                    ),
            );
            page = page.child(inspector);
        }

        page.child(table)
    }

    fn sort_header_cell(
        &mut self,
        id: &str,
        text: &str,
        sub: Option<&str>,
        col: SortCol,
        width: f32,
    ) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let active = self.sort_col == col;
        let mut inner = column().gap(1.0);
        if let Some(s) = sub {
            inner = inner.child(
                label(s)
                    .text_size(13.5)
                    .text_color(if active {
                        tone_text(&t, Tone::Accent)
                    } else {
                        p.text
                    })
                    .medium()
                    .nowrap(),
            );
        }
        let mut title_row = row().gap(4.0).align_center().child(
            label(text)
                .text_size(11.5)
                .text_color(if active { p.text } else { p.muted })
                .medium()
                .truncate(),
        );
        if active {
            title_row = title_row.child(ui_icon(
                if self.sort_desc {
                    UiIcon::ChevronDown
                } else {
                    UiIcon::ChevronUp
                },
                12.0,
            ));
        }
        inner = inner.child(title_row);

        let mut cell = row()
            .id(ElementId::new(id))
            .padding_xy(6.0, 6.0)
            .align_center()
            .rounded((t.style.radius - 2.0).max(0.0))
            .hover(Visual::background(p.field))
            .focusable()
            .child(inner);
        cell = if width > 0.0 {
            cell.width(width).shrink(0.0)
        } else {
            cell.grow(1.0)
        };
        if cell.clicked() {
            if self.sort_col == col {
                self.sort_desc = !self.sort_desc;
            } else {
                self.sort_col = col;
                self.sort_desc = !matches!(col, SortCol::Name | SortCol::User | SortCol::Status);
            }
        }
        cell
    }

    fn processes_header(&mut self, snap: &Snapshot) -> Element {
        let t = current_theme();
        let cpu_tot = format::percent(snap.cpu.total_pct);
        let mem_tot = format::percent(snap.mem.pct);
        let disk_tot_bps: f64 = snap.disks.iter().map(|d| d.read_bps + d.write_bps).sum();
        let disk_tot = format::bytes_per_sec(disk_tot_bps);

        let c_name = self.sort_header_cell("hdr-name", &tr!("Name"), None, SortCol::Name, 0.0);
        let c_status =
            self.sort_header_cell("hdr-status", &tr!("Status"), None, SortCol::Status, 86.0);
        let c_cpu =
            self.sort_header_cell("hdr-cpu", &tr!("CPU"), Some(&cpu_tot), SortCol::Cpu, 82.0);
        let c_mem = self.sort_header_cell(
            "hdr-mem",
            &tr!("Memory"),
            Some(&mem_tot),
            SortCol::Memory,
            102.0,
        );
        let c_disk = self.sort_header_cell(
            "hdr-disk",
            &tr!("Disk"),
            Some(&disk_tot),
            SortCol::Disk,
            96.0,
        );
        let c_pid = self.sort_header_cell("hdr-pid", &tr!("PID"), None, SortCol::Pid, 68.0);

        row()
            .padding_xy(8.0, 4.0)
            .gap(6.0)
            .align_center()
            .background(t.palette.field.with_alpha(0.65))
            .child(c_name)
            .child(c_status)
            .child(c_cpu)
            .child(c_mem)
            .child(c_disk)
            .child(c_pid)
    }

    fn process_row(&self, pr: &ProcessRow, striped: bool, selected: bool) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let sel_bg = p.selection.unwrap_or_else(|| p.accent.with_alpha(0.18));
        let base_bg = if selected {
            sel_bg
        } else if striped {
            p.field.with_alpha(0.32)
        } else {
            Color::TRANSPARENT
        };

        let cpu_bg = heat_color(&t, pr.cpu_pct, 8.0, 30.0);
        let mem_bg = heat_color(&t, pr.mem_pct, 6.0, 20.0);

        row()
            .id(ElementId::new("proc-row").child(pr.pid as u64))
            .height(t.dense(32.0))
            .padding_xy(8.0, 0.0)
            .gap(6.0)
            .align_center()
            .shrink(0.0)
            .background(base_bg)
            .hover(Visual::background(if selected { sel_bg } else { p.field }))
            .focusable()
            .child(
                label(&pr.name)
                    .grow(1.0)
                    .padding_xy(6.0, 0.0)
                    .text_size(12.5)
                    .text_color(p.text)
                    .medium()
                    .truncate(),
            )
            .child(
                label(process_state_label(pr.state))
                    .width(86.0)
                    .shrink(0.0)
                    .padding_xy(6.0, 0.0)
                    .text_size(11.5)
                    .text_color(tone_text(&t, state_tone(pr.state)))
                    .truncate(),
            )
            .child(
                row()
                    .width(82.0)
                    .full_height()
                    .shrink(0.0)
                    .padding_xy(8.0, 0.0)
                    .align_center()
                    .background(cpu_bg)
                    .child(
                        label(&pr.cpu_text)
                            .text_size(12.5)
                            .text_color(p.text)
                            .nowrap(),
                    ),
            )
            .child(
                row()
                    .width(102.0)
                    .full_height()
                    .shrink(0.0)
                    .padding_xy(8.0, 0.0)
                    .align_center()
                    .background(mem_bg)
                    .child(
                        label(&pr.mem_text)
                            .text_size(12.5)
                            .text_color(p.text)
                            .nowrap(),
                    ),
            )
            .child(
                label(&pr.disk_text)
                    .width(96.0)
                    .shrink(0.0)
                    .padding_xy(8.0, 0.0)
                    .text_size(12.0)
                    .text_color(if pr.disk_bps > 1024.0 {
                        p.text
                    } else {
                        p.muted
                    })
                    .nowrap(),
            )
            .child(
                label(&pr.pid_text)
                    .width(68.0)
                    .shrink(0.0)
                    .padding_xy(6.0, 0.0)
                    .text_size(12.0)
                    .text_color(p.muted)
                    .nowrap(),
            )
    }

    fn details_header(&mut self) -> Element {
        let t = current_theme();
        let c_name = self.sort_header_cell("dh-name", &tr!("Name"), None, SortCol::Name, 0.0);
        let c_pid = self.sort_header_cell("dh-pid", &tr!("PID"), None, SortCol::Pid, 64.0);
        let c_user = self.sort_header_cell("dh-user", &tr!("User"), None, SortCol::User, 82.0);
        let c_state =
            self.sort_header_cell("dh-state", &tr!("Status"), None, SortCol::Status, 76.0);
        let c_nice = self.sort_header_cell("dh-nice", &tr!("Nice"), None, SortCol::Nice, 48.0);
        let c_thr = self.sort_header_cell("dh-thr", &tr!("Threads"), None, SortCol::Threads, 64.0);
        let c_cpu = self.sort_header_cell("dh-cpu", &tr!("CPU"), None, SortCol::Cpu, 64.0);
        let c_mem = self.sort_header_cell("dh-mem", &tr!("RSS"), None, SortCol::Memory, 88.0);
        let c_virt =
            self.sort_header_cell("dh-virt", &tr!("Virtual"), None, SortCol::Virtual, 88.0);

        row()
            .padding_xy(8.0, 4.0)
            .gap(4.0)
            .align_center()
            .background(t.palette.field.with_alpha(0.65))
            .child(c_name)
            .child(c_pid)
            .child(c_user)
            .child(c_state)
            .child(c_nice)
            .child(c_thr)
            .child(c_cpu)
            .child(c_mem)
            .child(c_virt)
    }

    fn details_row(&self, pr: &ProcessRow, striped: bool, selected: bool) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let sel_bg = p.selection.unwrap_or_else(|| p.accent.with_alpha(0.18));
        let base_bg = if selected {
            sel_bg
        } else if striped {
            p.field.with_alpha(0.32)
        } else {
            Color::TRANSPARENT
        };

        let cell = |txt: &str, w: f32, col: Color| {
            label(txt)
                .width(w)
                .shrink(0.0)
                .padding_xy(6.0, 0.0)
                .text_size(12.0)
                .text_color(col)
                .truncate()
        };

        row()
            .id(ElementId::new("det-row").child(pr.pid as u64))
            .height(t.dense(30.0))
            .padding_xy(8.0, 0.0)
            .gap(4.0)
            .align_center()
            .shrink(0.0)
            .background(base_bg)
            .hover(Visual::background(if selected { sel_bg } else { p.field }))
            .focusable()
            .child(
                label(&pr.name)
                    .grow(1.0)
                    .padding_xy(6.0, 0.0)
                    .text_size(12.5)
                    .text_color(p.text)
                    .truncate(),
            )
            .child(cell(&pr.pid_text, 64.0, p.muted))
            .child(cell(&pr.user, 82.0, p.muted))
            .child(cell(
                &process_state_label(pr.state),
                76.0,
                tone_text(&t, state_tone(pr.state)),
            ))
            .child(cell(&pr.nice_text, 48.0, p.muted))
            .child(cell(&pr.threads_text, 64.0, p.muted))
            .child(cell(&pr.cpu_text, 64.0, p.text))
            .child(cell(&pr.mem_text, 88.0, p.text))
            .child(cell(&pr.vsize_text, 88.0, p.muted))
    }

    fn render_performance(&mut self, snap: &Snapshot) -> Element {
        let t = current_theme();
        let bw = t.style.border_width.max(1.0);
        let pal = chart_palette(&t);

        let mut res_list = column().gap(6.0).width(224.0).shrink(0.0);

        let cpu_thumb = self.thumb_chart("thumb-cpu", 100.0, &[(&snap.cpu.history, pal.cpu)]);
        let cpu_sub = if let Some(temp) = snap.cpu.temp_c {
            format!(
                "{}  {} · {}",
                format::percent(snap.cpu.total_pct),
                format::freq_mhz(snap.cpu.freq_mhz),
                format::temp_short(temp, self.temp_unit)
            )
        } else {
            format!(
                "{}  {}",
                format::percent(snap.cpu.total_pct),
                format::freq_mhz(snap.cpu.freq_mhz)
            )
        };
        res_list = res_list.child(self.resource_tile(
            "res-cpu",
            &tr!("CPU"),
            &cpu_sub,
            pal.cpu,
            cpu_thumb,
            ResourceKind::Cpu,
        ));

        let mem_thumb = self.thumb_chart("thumb-mem", 100.0, &[(&snap.mem.history, pal.mem)]);
        res_list = res_list.child(self.resource_tile(
            "res-mem",
            &tr!("Memory"),
            &format!(
                "{}/{} ({})",
                format::bytes(snap.mem.used),
                format::bytes(snap.mem.total),
                format::percent(snap.mem.pct)
            ),
            pal.mem,
            mem_thumb,
            ResourceKind::Memory,
        ));

        for d in &snap.disks {
            let thumb = self.thumb_chart(
                &format!("thumb-disk-{}", d.name),
                100.0,
                &[(&d.active_history, pal.disk)],
            );
            let sub = if let Some(temp) = d.temp_c {
                tr!(
                    "{pct} active · {temp}",
                    pct = format::percent(d.active_pct),
                    temp = format::temp_short(temp, self.temp_unit),
                )
            } else {
                tr!("{pct} active", pct = format::percent(d.active_pct))
            };
            res_list = res_list.child(self.resource_tile(
                &format!("res-disk-{}", d.name),
                &tr!("Disk ({name})", name = d.name),
                &sub,
                pal.disk,
                thumb,
                ResourceKind::Disk(d.name.clone()),
            ));
        }

        for n in &snap.nets {
            let id = format!("thumb-net-{}", n.name);
            let top = axis_top(&id, NET_LEAST, KB_TO_BITS, &[&n.rx_history, &n.tx_history]);
            let thumb = self.thumb_chart(
                &id,
                top / KB_TO_BITS,
                &[(&n.rx_history, pal.net), (&n.tx_history, pal.mem)],
            );
            let title = if n.is_wireless {
                tr!("Wi-Fi ({name})", name = n.name)
            } else {
                tr!("Ethernet ({name})", name = n.name)
            };
            res_list = res_list.child(self.resource_tile(
                &format!("res-net-{}", n.name),
                &title,
                &tr!(
                    "R: {rx}  S: {tx}",
                    rx = format::bits_per_sec(n.rx_bps),
                    tx = format::bits_per_sec(n.tx_bps),
                ),
                pal.net,
                thumb,
                ResourceKind::Network(n.name.clone()),
            ));
        }

        for (i, g) in snap.gpus.iter().enumerate() {
            let thumb = self.thumb_chart(
                &format!("thumb-gpu-{}", g.id),
                100.0,
                &[(&g.history, pal.gpu)],
            );
            let sub = if let Some(temp) = g.temp_c {
                format!(
                    "{}  {}",
                    format::percent(g.util_pct),
                    format::temp_short(temp, self.temp_unit)
                )
            } else {
                format::percent(g.util_pct)
            };
            res_list = res_list.child(self.resource_tile(
                &format!("res-gpu-{}", g.id),
                &tr!("GPU {index}", index = i),
                &sub,
                pal.gpu,
                thumb,
                ResourceKind::Gpu(g.id.clone()),
            ));
        }

        let detail = match self.selected_resource.clone() {
            ResourceKind::Cpu => self.render_cpu_detail(snap, pal.cpu),
            ResourceKind::Memory => self.render_mem_detail(snap, pal.mem),
            ResourceKind::Disk(name) => {
                if let Some(d) = snap.disks.iter().find(|d| d.name == name) {
                    self.render_disk_detail(d, pal.disk, pal.mem)
                } else {
                    self.render_cpu_detail(snap, pal.cpu)
                }
            }
            ResourceKind::Network(name) => {
                if let Some(n) = snap.nets.iter().find(|n| n.name == name) {
                    self.render_net_detail(n, pal.net, pal.mem)
                } else {
                    self.render_cpu_detail(snap, pal.cpu)
                }
            }
            ResourceKind::Gpu(id) => {
                if let Some(g) = snap.gpus.iter().find(|g| g.id == id) {
                    self.render_gpu_detail(g, pal.gpu)
                } else {
                    self.render_cpu_detail(snap, pal.cpu)
                }
            }
        };

        column()
            .padding(20.0)
            .gap(16.0)
            .min_width(CONTENT_MIN)
            .child(
                row()
                    .gap(10.0)
                    .align_center()
                    .child(ui_icon(UiIcon::Activity, 22.0))
                    .child(heading(&tr!("Performance"), 1)),
            )
            .child(
                row().gap(16.0).align(Align::Start).child(res_list).child(
                    panel_frame(
                        column()
                            .grow(1.0)
                            .padding(18.0)
                            .gap(14.0)
                            .background(t.surface_fill())
                            .backdrop_blur(t.surface_blur())
                            .border(bw, t.panel_border())
                            .rounded(t.style.panel_radius)
                            .child(detail),
                    )
                    .grow(1.0),
                ),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn resource_tile(
        &mut self,
        id: &str,
        title: &str,
        subtitle: &str,
        accent: Color,
        thumb: Element,
        kind: ResourceKind,
    ) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let bw = t.style.border_width.max(1.0);
        let active = self.selected_resource == kind;
        let sel_bg = p.selection.unwrap_or_else(|| p.accent.with_alpha(0.16));

        let tile = row()
            .id(ElementId::new(id))
            .full_width()
            .padding_xy(10.0, 8.0)
            .gap(10.0)
            .align_center()
            .rounded(t.style.panel_radius)
            .background(if active { sel_bg } else { t.surface_fill() })
            .backdrop_blur(t.surface_blur())
            .border(bw, if active { accent } else { t.panel_border() })
            .hover(Visual::background(if active { sel_bg } else { p.field }))
            .focusable()
            .child(
                div()
                    .width(3.0)
                    .height(34.0)
                    .rounded(999.0)
                    .background(if active { accent } else { Color::TRANSPARENT })
                    .shrink(0.0),
            )
            .child(
                div()
                    .border(1.0, p.line)
                    .rounded(4.0)
                    .clip()
                    .shrink(0.0)
                    .width(60.0)
                    .background(p.field.with_alpha(0.55))
                    .child(thumb),
            )
            .child(
                column()
                    .gap(2.0)
                    .grow(1.0)
                    .child(
                        label(title)
                            .text_size(13.0)
                            .text_color(p.text)
                            .medium()
                            .truncate(),
                    )
                    .child(
                        label(subtitle)
                            .text_size(11.0)
                            .text_color(p.muted)
                            .truncate(),
                    ),
            );
        if tile.clicked() {
            self.selected_resource = kind;
        }
        tile
    }

    fn thumb_chart(&self, id: &str, top: f64, series: &[(&[f32], Color)]) -> Element {
        let mut thumb = chart(id).window(self.slide, SHOWN as f64).range(0.0, top);
        for &(history, color) in series {
            thumb = thumb.area("", &scaled(history, 1.0)).color(color);
        }
        thumb.bare().height(34.0).build()
    }

    /// A chart of histories that slides each sample in from the right, with `ticks` evenly spaced
    /// spans of time under it. Its right edge is the previous sample when a new one arrives, and
    /// reaches the new one by the time the next is due.
    fn history_chart(&self, id: &str, ticks: usize) -> Chart {
        let ticks: Vec<(f64, String)> = (0..=ticks)
            .map(|i| {
                let text = self.age(SHOWN - i * SHOWN / ticks, "");
                (i as f64 / ticks as f64, text)
            })
            .collect();
        chart(id)
            .labels(&self.ages.1)
            .window(self.slide, SHOWN as f64)
            .ticks(&ticks)
            .height(230.0)
    }

    /// The id of a chart as wide as any on the Performance page but the thumbnails.
    fn widest_chart(&self) -> String {
        match &self.selected_resource {
            ResourceKind::Cpu if self.cpu_per_core => "chart-core-0".into(),
            ResourceKind::Cpu => "chart-cpu".into(),
            ResourceKind::Memory => "chart-mem".into(),
            ResourceKind::Disk(name) => format!("chart-disk-{name}"),
            ResourceKind::Network(name) => format!("chart-net-{name}"),
            ResourceKind::Gpu(id) => format!("chart-gpu-{id}"),
        }
    }

    /// How long ago `samples` samples were, such as `25s`.
    fn age(&self, samples: usize, suffix: &str) -> String {
        if samples == 0 {
            tr!("now")
        } else {
            let secs = samples as f64 * self.sample_secs;
            if suffix.is_empty() {
                tr!("{n}s", n = secs)
            } else if suffix == " ago" {
                tr!("{n}s ago", n = secs)
            } else {
                format!("{secs}s{suffix}")
            }
        }
    }

    fn percent_chart(&self, id: &str, name: &str, history: &[f32], color: Color) -> Chart {
        self.history_chart(id, TICKS)
            .area(name, &scaled(history, 1.0))
            .color(color)
            .range(0.0, 100.0)
            .format(|v| format::percent(v as f32))
    }

    fn render_cpu_detail(&mut self, snap: &Snapshot, accent: Color) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let overall = tr!("Overall");
        let logical = tr!("Logical processors");
        let mode_seg = segmented(
            "cpu-graph-mode",
            &[overall.as_str(), logical.as_str()],
            usize::from(self.cpu_per_core),
        );
        if let Some(idx) = mode_seg.selected() {
            self.cpu_per_core = idx == 1;
        }

        let graph_area = if self.cpu_per_core && !snap.cpu.per_core_history.is_empty() {
            let cols = if snap.cpu.per_core_history.len() <= 4 {
                2
            } else {
                4
            };
            let mut grid = column().gap(8.0);
            for (row_idx, cores) in snap.cpu.per_core_history.chunks(cols).enumerate() {
                let mut r = row().gap(8.0).full_width();
                for (c_idx, hist) in cores.iter().enumerate() {
                    let core_no = row_idx * cols + c_idx;
                    let pct = snap.cpu.per_core_pct.get(core_no).copied().unwrap_or(0.0);
                    let name = tr!("CPU {index}", index = core_no);
                    let id = format!("chart-core-{core_no}");
                    let chart = self
                        .history_chart(&id, CORE_TICKS)
                        .area(&name, &scaled(hist, 1.0))
                        .color(accent)
                        .range(0.0, 100.0)
                        .format(|v| format::percent(v as f32))
                        .height(96.0)
                        .build();
                    r = r.child(
                        column()
                            .grow(1.0)
                            .gap(3.0)
                            .child(
                                row()
                                    .justify(Justify::SpaceBetween)
                                    .child(label(name).text_size(11.0).text_color(p.muted))
                                    .child(
                                        label(format::percent(pct))
                                            .text_size(11.0)
                                            .text_color(p.text)
                                            .medium(),
                                    ),
                            )
                            .child(chart),
                    );
                }
                grid = grid.child(r);
            }
            grid
        } else {
            let chart = self.percent_chart("chart-cpu", &tr!("CPU"), &snap.cpu.history, accent);
            column()
                .gap(4.0)
                .child(muted(&tr!("% Utilization")))
                .child(chart.build())
        };

        let mut big_stats = row()
            .gap(20.0)
            .child(metric_big(
                &tr!("Utilization"),
                &format::percent(snap.cpu.total_pct),
            ))
            .child(metric_big(
                &tr!("Speed"),
                &format::freq_mhz(snap.cpu.freq_mhz),
            ));
        if let Some(temp) = snap.cpu.temp_c {
            big_stats = big_stats.child(metric_big(
                &tr!("Temperature"),
                &format::temp(temp, self.temp_unit),
            ));
        }
        if let Some(power) = snap.cpu.power_w {
            big_stats = big_stats.child(metric_big(&tr!("Power"), &format::power_w(power)));
        }
        big_stats = big_stats
            .child(metric_big(
                &tr!("Processes"),
                &snap.total_processes.to_string(),
            ))
            .child(metric_big(&tr!("Threads"), &snap.total_threads.to_string()))
            .child(metric_big(
                &tr!("Up time"),
                &format::uptime(snap.cpu.uptime_secs),
            ));

        let details = row()
            .gap(24.0)
            .child(
                column()
                    .gap(6.0)
                    .grow(1.0)
                    .child(kv_text(&tr!("Cores"), &snap.cpu.physical_cores.to_string()))
                    .child(kv_text(
                        &tr!("Logical processors"),
                        &snap.cpu.logical_cores.to_string(),
                    ))
                    .child(kv_text(
                        &tr!("Running"),
                        &snap.cpu.procs_running.to_string(),
                    )),
            )
            .child(
                column()
                    .gap(6.0)
                    .grow(1.0)
                    .child(kv_text(
                        &tr!("Load average"),
                        &format!(
                            "{:.2}, {:.2}, {:.2}",
                            snap.cpu.load_avg[0], snap.cpu.load_avg[1], snap.cpu.load_avg[2]
                        ),
                    ))
                    .child(kv_text(
                        &tr!("Context switches"),
                        &tr!("{n}/s", n = snap.cpu.context_switches_per_sec),
                    )),
            );

        column()
            .gap(14.0)
            .child(
                row()
                    .align_center()
                    .gap(12.0)
                    .child(heading(&tr!("CPU"), 2))
                    .child(muted(&snap.cpu.model).grow(1.0))
                    .child(mode_seg.shrink(0.0)),
            )
            .child(graph_area)
            .child(big_stats)
            .child(details)
    }

    fn render_mem_detail(&mut self, snap: &Snapshot, accent: Color) -> Element {
        let chart = self.percent_chart("chart-mem", &tr!("Memory"), &snap.mem.history, accent);
        let frac = if snap.mem.total > 0 {
            snap.mem.used as f32 / snap.mem.total as f32
        } else {
            0.0
        };
        let swap_str = if snap.mem.swap_total > 0 {
            format!(
                "{} / {}",
                format::bytes(snap.mem.swap_used),
                format::bytes(snap.mem.swap_total)
            )
        } else {
            tr!("None")
        };

        column()
            .gap(14.0)
            .child(
                row()
                    .align_center()
                    .justify(Justify::SpaceBetween)
                    .child(heading(&tr!("Memory"), 2))
                    .child(muted(&format::bytes(snap.mem.total))),
            )
            .child(
                column()
                    .gap(4.0)
                    .child(muted(&tr!("Memory usage")))
                    .child(chart.build()),
            )
            .child(
                column()
                    .gap(4.0)
                    .child(muted(&tr!("Memory composition")))
                    .child(progress_bar(frac, Tone::Accent)),
            )
            .child(
                row()
                    .gap(20.0)
                    .child(metric_big(&tr!("In use"), &format::bytes(snap.mem.used)))
                    .child(metric_big(
                        &tr!("Available"),
                        &format::bytes(snap.mem.available),
                    ))
                    .child(metric_big(&tr!("Cached"), &format::bytes(snap.mem.cached)))
                    .child(metric_big(
                        &tr!("Buffers"),
                        &format::bytes(snap.mem.buffers),
                    )),
            )
            .child(
                column()
                    .gap(6.0)
                    .child(kv_text(&tr!("Total RAM"), &format::bytes(snap.mem.total)))
                    .child(kv_text(&tr!("Swap used"), &swap_str)),
            )
    }

    fn render_disk_detail(
        &mut self,
        d: &crate::sample::DiskStats,
        read_col: Color,
        write_col: Color,
    ) -> Element {
        const MB: f64 = 1024.0 * 1024.0;
        let read = scaled(&d.read_history, 1.0);
        let write = scaled(&d.write_history, 1.0);
        let id = format!("chart-disk-{}", d.name);
        let top = axis_top(&id, 10.0, 1.0, &[&d.read_history, &d.write_history]);
        let chart = self
            .history_chart(&id, TICKS)
            .range(0.0, top)
            .area(&tr!("Read"), &read)
            .color(read_col)
            .area(&tr!("Write"), &write)
            .color(write_col)
            .format(|v| format::bytes_per_sec(v * MB));
        let subtitle = if d.model.is_empty() {
            format::bytes(d.capacity_bytes)
        } else {
            format!("{}  •  {}", d.model, format::bytes(d.capacity_bytes))
        };

        let mut disk_stats = row()
            .gap(20.0)
            .child(metric_big(
                &tr!("Active time"),
                &format::percent(d.active_pct),
            ))
            .child(metric_big(
                &tr!("Read speed"),
                &format::bytes_per_sec(d.read_bps),
            ))
            .child(metric_big(
                &tr!("Write speed"),
                &format::bytes_per_sec(d.write_bps),
            ));
        if let Some(temp) = d.temp_c {
            disk_stats = disk_stats.child(metric_big(
                &tr!("Temperature"),
                &format::temp(temp, self.temp_unit),
            ));
        }

        column()
            .gap(14.0)
            .child(
                row()
                    .align_center()
                    .justify(Justify::SpaceBetween)
                    .child(heading(&tr!("Disk ({name})", name = d.name), 2))
                    .child(muted(&subtitle)),
            )
            .child(chart.build())
            .child(disk_stats)
            .child(
                column()
                    .gap(6.0)
                    .child(kv_text(&tr!("Device"), &format!("/dev/{}", d.name)))
                    .child(kv_text(&tr!("Capacity"), &format::bytes(d.capacity_bytes))),
            )
    }

    fn render_net_detail(
        &mut self,
        n: &crate::sample::NetStats,
        rx_col: Color,
        tx_col: Color,
    ) -> Element {
        let receive = scaled(&n.rx_history, KB_TO_BITS);
        let send = scaled(&n.tx_history, KB_TO_BITS);
        let id = format!("chart-net-{}", n.name);
        let top = axis_top(&id, NET_LEAST, KB_TO_BITS, &[&n.rx_history, &n.tx_history]);
        let chart = self
            .history_chart(&id, TICKS)
            .range(0.0, top)
            .area(&tr!("Receive"), &receive)
            .color(rx_col)
            .area(&tr!("Send"), &send)
            .color(tx_col)
            .format(|v| format::bits_per_sec(v / 8.0));
        let kind = if n.is_wireless {
            tr!("Wi-Fi")
        } else {
            tr!("Ethernet")
        };
        let title = if n.is_wireless {
            tr!("Wi-Fi ({name})", name = n.name)
        } else {
            tr!("Ethernet ({name})", name = n.name)
        };
        let status_label = if n.up {
            tr!("Connected")
        } else {
            tr!("Disconnected")
        };
        let link = n
            .link_mbps
            .map(|m| tr!("{n} Mbps", n = m))
            .unwrap_or_else(|| "—".into());

        column()
            .gap(14.0)
            .child(
                row()
                    .align_center()
                    .justify(Justify::SpaceBetween)
                    .child(heading(&title, 2))
                    .child(badge(
                        &status_label,
                        if n.up { Tone::Success } else { Tone::Neutral },
                    )),
            )
            .child(chart.build())
            .child(
                row()
                    .gap(20.0)
                    .child(metric_big(&tr!("Receive"), &format::bits_per_sec(n.rx_bps)))
                    .child(metric_big(&tr!("Send"), &format::bits_per_sec(n.tx_bps)))
                    .child(metric_big(&tr!("Link speed"), &link)),
            )
            .child(
                column()
                    .gap(6.0)
                    .child(kv_text(&tr!("Adapter"), &n.name))
                    .child(kv_text(&tr!("Connection type"), &kind)),
            )
    }

    fn render_gpu_detail(&mut self, g: &crate::sample::GpuStats, accent: Color) -> Element {
        let chart = self.percent_chart(
            &format!("chart-gpu-{}", g.id),
            &tr!("Utilization"),
            &g.history,
            accent,
        );
        let vram_frac = if g.vram_total > 0 {
            g.vram_used as f32 / g.vram_total as f32
        } else {
            0.0
        };
        let vram_str = if g.vram_total > 0 {
            format!(
                "{} / {}",
                format::bytes(g.vram_used),
                format::bytes(g.vram_total)
            )
        } else {
            "—".into()
        };
        let temp_str = g
            .temp_c
            .map(|c| format::temp(c, self.temp_unit))
            .unwrap_or_else(|| "—".into());
        let power_str = g.power_w.map(format::power_w).unwrap_or_else(|| "—".into());

        column()
            .gap(14.0)
            .child(
                row()
                    .align_center()
                    .justify(Justify::SpaceBetween)
                    .child(heading(&tr!("GPU"), 2))
                    .child(muted(&g.name)),
            )
            .child(
                column()
                    .gap(4.0)
                    .child(muted(&tr!("3D / Compute utilization")))
                    .child(chart.build()),
            )
            .child(
                column()
                    .gap(4.0)
                    .child(muted(&tr!(
                        "Dedicated GPU memory ({vram})",
                        vram = vram_str,
                    )))
                    .child(progress_bar(vram_frac, Tone::Danger)),
            )
            .child(
                row()
                    .gap(20.0)
                    .child(metric_big(
                        &tr!("Utilization"),
                        &format::percent(g.util_pct),
                    ))
                    .child(metric_big(&tr!("Temperature"), &temp_str))
                    .child(metric_big(&tr!("Power draw"), &power_str)),
            )
    }

    fn render_sensors(&mut self, cx: &Cx, snap: &Snapshot) -> Element {
        let unit_seg = segmented(
            "sensors-unit",
            &["°C", "°F"],
            usize::from(self.temp_unit == TempUnit::Fahrenheit),
        );
        if let Some(idx) = unit_seg.selected() {
            self.temp_unit = if idx == 1 {
                TempUnit::Fahrenheit
            } else {
                TempUnit::Celsius
            };
        }

        let reset_btn = btn(&tr!("Reset min/max"), Variant::Outline, Size::Sm);
        if reset_btn.clicked() {
            self.worker.reset_sensor_bounds();
        }

        let search = search_input("tasks-sensors-search", &mut self.sensor_search, "");
        let all = tr!("All");
        let temps = tr!("Temps");
        let fans = tr!("Fans");
        let power = tr!("Power");
        let voltages = tr!("Voltages");
        let filter_seg = segmented(
            "sensors-filter",
            &[
                all.as_str(),
                temps.as_str(),
                fans.as_str(),
                power.as_str(),
                voltages.as_str(),
            ],
            self.sensor_filter,
        );
        if let Some(idx) = filter_seg.selected() {
            self.sensor_filter = idx;
        }

        let highlights = self.render_sensor_highlights(snap);

        let query = self.sensor_search.text.trim().to_lowercase();
        let matching: Vec<&SensorReading> = snap
            .sensors
            .iter()
            .filter(|s| sensor_matches_filter(s, self.sensor_filter))
            .filter(|s| query.is_empty() || s.search_blob.contains(query.as_str()))
            .collect();

        let list_h = (cx.viewport().height - 320.0).max(240.0);
        let body = if matching.is_empty() {
            let (empty_title, empty_desc) = if snap.sensors.is_empty() {
                (
                    tr!("No hardware sensors detected"),
                    tr!("This system does not expose hwmon, thermal or GPU sensors."),
                )
            } else {
                (
                    tr!("No matching sensors"),
                    tr!("Try clearing the search query or switching the sensor filter."),
                )
            };
            column()
                .padding(24.0)
                .child(empty_state(&empty_title, &empty_desc, None))
        } else {
            let mut groups = column().gap(14.0).padding_xy(0.0, 2.0);
            for group in SensorGroup::ALL {
                let items: Vec<&SensorReading> = matching
                    .iter()
                    .copied()
                    .filter(|s| s.group == group)
                    .collect();
                if items.is_empty() {
                    continue;
                }
                groups = groups.child(self.render_sensor_group_card(group, &items));
            }
            scroll_y("tasks-sensors-scroll")
                .height(list_h)
                .child(groups)
        };

        let mut page = column()
            .padding(20.0)
            .gap(12.0)
            .min_width(CONTENT_MIN)
            .child(
                row()
                    .gap(10.0)
                    .align_center()
                    .child(ui_icon(UiIcon::Thermometer, 22.0))
                    .child(heading(&tr!("Sensors"), 1))
                    .child(spacer())
                    .child(badge(
                        &trn!(snap.sensors.len() as u64, "{n} sensor", "{n} sensors"),
                        Tone::Neutral,
                    ))
                    .child(unit_seg.shrink(0.0))
                    .child(reset_btn),
            )
            .child(muted(&tr!(
                "Live hardware temperatures, fan speeds, power draw and voltages ordered by priority."
            )));
        if let Some(strip) = highlights {
            page = page.child(strip);
        }
        page.child(
            row()
                .gap(10.0)
                .align_center()
                .child(search.grow(1.0))
                .child(filter_seg.shrink(0.0)),
        )
        .child(body)
    }

    fn render_sensor_highlights(&self, snap: &Snapshot) -> Option<Element> {
        let mut cards = Vec::new();

        if let Some(cpu_temp) = snap
            .sensors
            .iter()
            .find(|s| s.group == SensorGroup::Cpu && s.kind == SensorKind::TempC)
        {
            let sub = if let Some(w) = snap.cpu.power_w {
                format!("{} · {}", cpu_temp.label, format::power_w(w))
            } else {
                cpu_temp.label.clone()
            };
            cards.push(self.highlight_card(&tr!("CPU"), UiIcon::Cpu, cpu_temp, &sub));
        }

        if let Some(gpu_temp) = snap
            .sensors
            .iter()
            .find(|s| s.group == SensorGroup::Gpu && s.kind == SensorKind::TempC)
        {
            let gpu_power = snap
                .sensors
                .iter()
                .find(|s| s.group == SensorGroup::Gpu && s.kind == SensorKind::PowerW)
                .map(|s| s.value);
            let sub = if let Some(w) = gpu_power {
                format!("{} · {}", gpu_temp.label, format::power_w(w))
            } else {
                gpu_temp.source.clone()
            };
            cards.push(self.highlight_card(&tr!("GPU"), UiIcon::Monitor, gpu_temp, &sub));
        }

        if let Some(drive_temp) = snap
            .sensors
            .iter()
            .filter(|s| s.group == SensorGroup::Storage && s.kind == SensorKind::TempC)
            .max_by(|a, b| a.value.total_cmp(&b.value))
        {
            cards.push(self.highlight_card(
                &tr!("STORAGE"),
                UiIcon::HardDrive,
                drive_temp,
                &drive_temp.label,
            ));
        }

        if let Some(fan) = snap
            .sensors
            .iter()
            .find(|s| s.group == SensorGroup::Fans && s.value > 0.0)
            .or_else(|| snap.sensors.iter().find(|s| s.group == SensorGroup::Fans))
        {
            cards.push(self.highlight_card(&tr!("COOLING"), UiIcon::Wind, fan, &fan.label));
        } else if let Some(bat) = snap
            .sensors
            .iter()
            .find(|s| s.group == SensorGroup::Power && s.kind == SensorKind::BatteryPct)
        {
            cards.push(self.highlight_card(&tr!("BATTERY"), UiIcon::Battery, bat, &bat.source));
        }

        if cards.is_empty() {
            return None;
        }
        Some(row().gap(10.0).full_width().children(cards))
    }

    fn highlight_card(
        &self,
        title: &str,
        icon: UiIcon,
        sensor: &SensorReading,
        subtitle: &str,
    ) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let bw = t.style.border_width.max(1.0);
        let value_str = format_sensor_value(sensor.kind, sensor.value, self.temp_unit);
        let bounds_str = tr!(
            "Min {min}  ·  Max {max}",
            min = format_sensor_value(sensor.kind, sensor.min, self.temp_unit),
            max = format_sensor_value(sensor.kind, sensor.max, self.temp_unit),
        );

        let (val_color, status_badge) = if sensor.kind == SensorKind::TempC {
            let (tone, tag) = temp_status(sensor.value, sensor.high, sensor.crit, sensor.group);
            (tone_text(&t, tone), Some(badge(&tag, tone)))
        } else {
            (p.text, None)
        };

        let mut header = row()
            .gap(6.0)
            .align_center()
            .child(ui_icon_muted(icon, 15.0))
            .child(overline(title))
            .child(spacer());
        if let Some(b) = status_badge {
            header = header.child(b);
        }

        panel_frame(
            column()
                .grow(1.0)
                .padding_xy(14.0, 12.0)
                .gap(4.0)
                .background(t.surface_fill())
                .backdrop_blur(t.surface_blur())
                .border(bw, t.panel_border())
                .rounded(t.style.panel_radius)
                .child(header)
                .child(
                    label(&value_str)
                        .text_size(22.0)
                        .text_color(val_color)
                        .medium()
                        .nowrap(),
                )
                .child(
                    label(subtitle)
                        .text_size(12.0)
                        .text_color(p.text)
                        .truncate(),
                )
                .child(
                    label(bounds_str)
                        .text_size(11.0)
                        .text_color(p.muted)
                        .truncate(),
                ),
        )
        .grow(1.0)
    }

    fn render_sensor_group_card(&self, group: SensorGroup, items: &[&SensorReading]) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let bw = t.style.border_width.max(1.0);

        let header = row()
            .height(t.dense(36.0))
            .padding_xy(14.0, 0.0)
            .gap(8.0)
            .align_center()
            .background(p.field.with_alpha(0.65))
            .child(ui_icon(sensor_group_icon(group), 16.0))
            .child(
                label(sensor_group_title(group))
                    .text_size(13.0)
                    .text_color(p.text)
                    .medium(),
            )
            .child(badge(&items.len().to_string(), Tone::Neutral))
            .child(spacer())
            .child(
                label(tr!("Current"))
                    .width(104.0)
                    .shrink(0.0)
                    .text_size(11.5)
                    .text_color(p.muted)
                    .medium(),
            )
            .child(
                label(tr!("Min"))
                    .width(92.0)
                    .shrink(0.0)
                    .text_size(11.5)
                    .text_color(p.muted)
                    .medium(),
            )
            .child(
                label(tr!("Max"))
                    .width(92.0)
                    .shrink(0.0)
                    .text_size(11.5)
                    .text_color(p.muted)
                    .medium(),
            );

        let mut rows = column();
        for (idx, s) in items.iter().enumerate() {
            let striped = idx % 2 == 1;
            let row_bg = if striped {
                p.field.with_alpha(0.32)
            } else {
                Color::TRANSPARENT
            };
            let cur_str = format_sensor_value(s.kind, s.value, self.temp_unit);
            let min_str = format_sensor_value(s.kind, s.min, self.temp_unit);
            let max_str = format_sensor_value(s.kind, s.max, self.temp_unit);

            let (cur_color, cur_bg) = if s.kind == SensorKind::TempC {
                let (tone, _) = temp_status(s.value, s.high, s.crit, s.group);
                let bg = match tone {
                    Tone::Danger | Tone::Warning => tone_surface(&t, tone),
                    _ => Color::TRANSPARENT,
                };
                (tone_text(&t, tone), bg)
            } else if matches!(s.kind, SensorKind::FanRpm | SensorKind::FanPct) && s.value <= 0.0 {
                (p.muted, Color::TRANSPARENT)
            } else {
                (p.text, Color::TRANSPARENT)
            };

            let max_color = if s.kind == SensorKind::TempC {
                let (tone, _) = temp_status(s.max, s.high, s.crit, s.group);
                if matches!(tone, Tone::Warning | Tone::Danger) {
                    tone_text(&t, tone)
                } else {
                    p.muted
                }
            } else {
                p.muted
            };

            let r = row()
                .height(t.dense(32.0))
                .padding_xy(14.0, 0.0)
                .gap(8.0)
                .align_center()
                .shrink(0.0)
                .background(row_bg)
                .child(
                    row()
                        .grow(1.0)
                        .gap(8.0)
                        .align_center()
                        .child(
                            label(&s.label)
                                .text_size(12.5)
                                .text_color(p.text)
                                .medium()
                                .truncate(),
                        )
                        .child(
                            label(&s.source)
                                .text_size(11.5)
                                .text_color(p.muted)
                                .truncate(),
                        ),
                )
                .child(
                    row()
                        .width(104.0)
                        .full_height()
                        .shrink(0.0)
                        .padding_xy(6.0, 0.0)
                        .align_center()
                        .background(cur_bg)
                        .child(
                            label(&cur_str)
                                .text_size(12.5)
                                .text_color(cur_color)
                                .medium()
                                .nowrap(),
                        ),
                )
                .child(
                    label(&min_str)
                        .width(92.0)
                        .shrink(0.0)
                        .text_size(12.0)
                        .text_color(p.muted)
                        .nowrap(),
                )
                .child(
                    label(&max_str)
                        .width(92.0)
                        .shrink(0.0)
                        .text_size(12.0)
                        .text_color(max_color)
                        .nowrap(),
                );

            rows = rows.child(
                column()
                    .shrink(0.0)
                    .child(
                        div()
                            .full_width()
                            .height(bw)
                            .background(p.line.with_alpha(0.5)),
                    )
                    .child(r),
            );
        }

        panel_frame(
            column()
                .full_width()
                .background(t.surface_fill())
                .backdrop_blur(t.surface_blur())
                .border(bw, t.panel_border())
                .rounded(t.style.panel_radius)
                .clip()
                .child(header)
                .child(div().full_width().height(bw).background(p.line))
                .child(rows),
        )
    }

    fn render_services(&mut self, cx: &Cx) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let bw = t.style.border_width.max(1.0);

        let search = search_input("tasks-svc-search", &mut self.svc_search, "");
        let all = tr!("All");
        let user_scope = tr!("User");
        let system_scope = tr!("System");
        let scope_seg = segmented(
            "svc-scope",
            &[all.as_str(), user_scope.as_str(), system_scope.as_str()],
            self.svc_scope_filter,
        );
        if let Some(i) = scope_seg.selected() {
            self.svc_scope_filter = i;
        }
        let active_state = tr!("Active");
        let failed_state = tr!("Failed");
        let state_seg = segmented(
            "svc-state",
            &[all.as_str(), active_state.as_str(), failed_state.as_str()],
            self.svc_state_filter,
        );
        if let Some(i) = state_seg.selected() {
            self.svc_state_filter = i;
        }

        self.update_svc_cache();
        let total = self.svc_indices.len();

        let mut actions = row().gap(6.0).align_center();
        if let Some((unit, scope)) = self.selected_service.clone() {
            let start = btn(&tr!("Start"), Variant::Outline, Size::Sm);
            if start.clicked() {
                self.worker
                    .control_service(unit.clone(), scope, ServiceAction::Start);
            }
            let stop = btn(&tr!("Stop"), Variant::Danger, Size::Sm);
            if stop.clicked() {
                self.worker
                    .control_service(unit.clone(), scope, ServiceAction::Stop);
            }
            let restart = btn(&tr!("Restart"), Variant::Ghost, Size::Sm);
            if restart.clicked() {
                self.worker
                    .control_service(unit, scope, ServiceAction::Restart);
            }
            actions = actions.child(start).child(stop).child(restart);
        } else {
            actions = actions.child(muted(&tr!("Select a service to control it")));
        }

        let refresh_btn = btn(&tr!("Reload"), Variant::Outline, Size::Sm);
        if refresh_btn.clicked() {
            self.worker.refresh_services();
        }

        let header = row()
            .height(t.dense(32.0))
            .padding_xy(12.0, 0.0)
            .gap(10.0)
            .align_center()
            .background(p.field.with_alpha(0.65))
            .child(
                label(tr!("Unit"))
                    .width(220.0)
                    .shrink(0.0)
                    .text_size(11.5)
                    .text_color(p.muted)
                    .medium(),
            )
            .child(
                label(tr!("Scope"))
                    .width(68.0)
                    .shrink(0.0)
                    .text_size(11.5)
                    .text_color(p.muted)
                    .medium(),
            )
            .child(
                label(tr!("Status"))
                    .width(96.0)
                    .shrink(0.0)
                    .text_size(11.5)
                    .text_color(p.muted)
                    .medium(),
            )
            .child(
                label(tr!("Description"))
                    .grow(1.0)
                    .text_size(11.5)
                    .text_color(p.muted)
                    .medium(),
            );

        let scroll_id = "tasks-svc-scroll";
        let row_h = t.dense(34.0) + bw;
        let list_h = (cx.viewport().height - 250.0).max(240.0);
        let scroll_top = cx.scroll_offset(scroll_id);

        let body = if total == 0 {
            column().padding(24.0).child(empty_state(
                &tr!("No matching services"),
                &tr!("Try clearing the filter or clicking Reload."),
                None,
            ))
        } else {
            let first = ((scroll_top / row_h).floor().max(0.0) as usize).min(total);
            let visible = ((list_h / row_h).ceil() as usize) + 3;
            let end = (first + visible).min(total);
            let sel_bg = p.selection.unwrap_or_else(|| p.accent.with_alpha(0.18));

            let mut list = column();
            if first > 0 {
                list = list.child(div().height(first as f32 * row_h).shrink(0.0));
            }
            for vis_idx in first..end {
                let s = &self.services[self.svc_indices[vis_idx]];
                let selected = self
                    .selected_service
                    .as_ref()
                    .is_some_and(|(u, sc)| u == &s.unit && *sc == s.scope);
                let bg = if selected {
                    sel_bg
                } else if vis_idx % 2 == 1 {
                    p.field.with_alpha(0.32)
                } else {
                    Color::TRANSPARENT
                };
                let tone = match s.active.as_str() {
                    "active" => Tone::Success,
                    "failed" => Tone::Danger,
                    "activating" | "reloading" => Tone::Warning,
                    _ => Tone::Neutral,
                };
                let scope_label = match s.scope {
                    ServiceScope::User => tr!("User"),
                    ServiceScope::System => tr!("System"),
                };
                let row_el = row()
                    .id(ElementId::new("svc-row").child(self.svc_indices[vis_idx] as u64))
                    .height(t.dense(34.0))
                    .padding_xy(12.0, 0.0)
                    .gap(10.0)
                    .align_center()
                    .shrink(0.0)
                    .background(bg)
                    .hover(Visual::background(if selected { sel_bg } else { p.field }))
                    .focusable()
                    .child(
                        label(&s.unit)
                            .width(220.0)
                            .shrink(0.0)
                            .text_size(12.5)
                            .text_color(p.text)
                            .medium()
                            .truncate(),
                    )
                    .child(
                        label(scope_label)
                            .width(68.0)
                            .shrink(0.0)
                            .text_size(12.0)
                            .text_color(p.muted),
                    )
                    .child(row().width(96.0).shrink(0.0).child(badge(&s.sub, tone)))
                    .child(
                        label(&s.description)
                            .grow(1.0)
                            .text_size(12.0)
                            .text_color(p.muted)
                            .truncate(),
                    );
                if row_el.clicked() {
                    self.selected_service = Some((s.unit.clone(), s.scope));
                }
                list = list.child(divided(row_el));
            }
            if end < total {
                list = list.child(div().height((total - end) as f32 * row_h).shrink(0.0));
            }
            scroll_y(scroll_id).height(list_h).child(list)
        };

        let table = panel_frame(
            column()
                .full_width()
                .background(t.surface_fill())
                .backdrop_blur(t.surface_blur())
                .border(bw, t.panel_border())
                .rounded(t.style.panel_radius)
                .clip()
                .child(header)
                .child(div().full_width().height(bw).background(p.line))
                .child(body),
        );

        column()
            .padding(20.0)
            .gap(12.0)
            .min_width(CONTENT_MIN)
            .child(
                row()
                    .gap(10.0)
                    .align_center()
                    .child(ui_icon(UiIcon::Server, 22.0))
                    .child(heading(&tr!("Services"), 1))
                    .child(spacer())
                    .child(badge(
                        &trn!(total as u64, "{n} unit", "{n} units"),
                        Tone::Neutral,
                    ))
                    .child(refresh_btn),
            )
            .child(muted(&tr!("Systemd user and system services.")))
            .child(
                row()
                    .gap(10.0)
                    .align_center()
                    .child(search.grow(1.0))
                    .child(scope_seg.shrink(0.0))
                    .child(state_seg.shrink(0.0)),
            )
            .child(actions)
            .child(table)
    }

    fn bottom_bar(&self) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let Some(snap) = &self.snapshot else {
            return status_bar(vec![muted(&tr!("Starting..."))], vec![]);
        };
        let mut left = vec![
            label(tr!("Processes: {n}", n = snap.total_processes))
                .text_size(11.5)
                .text_color(p.muted),
            label(tr!("Threads: {n}", n = snap.total_threads))
                .text_size(11.5)
                .text_color(p.muted),
            label(tr!(
                "Up time: {time}",
                time = format::uptime(snap.cpu.uptime_secs),
            ))
            .text_size(11.5)
            .text_color(p.muted),
        ];
        if self.simulate {
            left.push(badge(&tr!("Simulated"), Tone::Warning));
        }
        if self.speed == Speed::Paused {
            left.push(badge(&tr!("Paused"), Tone::Neutral));
        }
        let cpu_status = if let Some(temp) = snap.cpu.temp_c {
            tr!(
                "CPU {pct} · {temp}",
                pct = format::percent(snap.cpu.total_pct),
                temp = format::temp_short(temp, self.temp_unit),
            )
        } else {
            tr!("CPU {pct}", pct = format::percent(snap.cpu.total_pct))
        };
        let right = vec![
            label(cpu_status)
                .text_size(11.5)
                .text_color(p.text)
                .medium(),
            label(tr!("Memory {pct}", pct = format::percent(snap.mem.pct)))
                .text_size(11.5)
                .text_color(p.text)
                .medium(),
        ];
        status_bar(left, right)
    }

    fn request_confirm(&mut self, pid: u32, name: String, signal: Signal) {
        self.confirm = Some(PendingConfirm { pid, name, signal });
        self.confirm_open = true;
    }

    fn overlay(&mut self) -> Option<Element> {
        let mut layers = Vec::new();
        if self.confirm_open
            && let Some(pending) = &self.confirm
        {
            let pid = pending.pid;
            let name = pending.name.clone();
            let signal = pending.signal;
            let title = tr!("{signal} {name}?", signal = signal.name(), name = name);
            let desc = tr!(
                "Send {signal} to {name} (PID {pid}). Unsaved data in this process may be lost.",
                signal = signal.name(),
                name = name,
                pid = pid,
            );
            let confirm_label = if signal == Signal::Kill {
                tr!("Force kill")
            } else {
                tr!("End task")
            };
            let dlg = alert_dialog(
                "tasks-confirm-signal",
                &title,
                &desc,
                &confirm_label,
                true,
                &mut self.confirm_open,
            );
            if dlg.changed() {
                self.worker.send_signal(pid, name, signal);
            }
            if !self.confirm_open {
                self.confirm = None;
            }
            layers.push(dlg);
        }
        if !self.toasts.is_empty() {
            layers.push(toast_layer(&mut self.toasts));
        }
        if layers.is_empty() {
            None
        } else {
            Some(div().absolute(0.0, 0.0).full_size().children(layers))
        }
    }
}

impl View for TaskManager {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.poll_worker(cx);
        if let Some(interval) = self.speed.interval() {
            self.sample_secs = interval.as_secs_f64();
        }
        if self.ages.0 != self.sample_secs {
            let ages = (0..HISTORY_LEN).rev().map(|i| self.age(i, " ago"));
            self.ages = (self.sample_secs, ages.collect());
        }
        let theme = self.look.theme();
        self.slide = if theme.motion == Motion::Off {
            1.0
        } else {
            (self.arrived.elapsed().as_secs_f64() / self.slide_secs).min(1.0)
        };
        if self.page == Page::Performance && self.slide < 1.0 {
            let chart = cx.rect_of(self.widest_chart().as_str());
            let width = chart.map_or(0.0, |r| r.width * cx.scale());
            cx.request_redraw_after(slide_frame(self.slide_secs, width));
        }
        tess_ui::use_theme(cx, theme);
        cx.set_blur_behind(self.look.see_through());

        let page_before = self.page;
        let resource_before = self.selected_resource.clone();
        let per_core_before = self.cpu_per_core;
        let pid_before = self.selected_pid;
        let svc_before = self.selected_service.clone();
        let sort_before = (self.sort_col, self.sort_desc);
        let filters_before = (
            self.proc_filter,
            self.sensor_filter,
            self.temp_unit,
            self.svc_scope_filter,
            self.svc_state_filter,
        );
        let collapsed_before = self.sidebar_collapsed;
        let confirm_before = self.confirm_open;

        let sidebar = ornate(|| self.sidebar());
        let content = ornate(|| self.content(cx));
        let bottom = ornate(|| self.bottom_bar());
        let overlay = ornate(|| self.overlay());

        let root = app_shell(Some(sidebar), None, content, Some(bottom), overlay)
            .background(self.look.window_fill());

        let ui_changed = self.page != page_before
            || self.selected_resource != resource_before
            || self.cpu_per_core != per_core_before
            || self.selected_pid != pid_before
            || self.selected_service != svc_before
            || (self.sort_col, self.sort_desc) != sort_before
            || (
                self.proc_filter,
                self.sensor_filter,
                self.temp_unit,
                self.svc_scope_filter,
                self.svc_state_filter,
            ) != filters_before
            || self.sidebar_collapsed != collapsed_before
            || self.confirm_open != confirm_before;

        if ui_changed {
            cx.request_redraw();
        }
        root
    }
}

/// The colors of the resources.
struct ChartPalette {
    cpu: Color,
    mem: Color,
    disk: Color,
    net: Color,
    gpu: Color,
}

fn chart_palette(t: &UicTheme) -> ChartPalette {
    ChartPalette {
        cpu: t.palette.accent,
        mem: t.palette.secondary,
        disk: tone_color(t, Tone::Success),
        net: tone_color(t, Tone::Warning),
        gpu: tone_color(t, Tone::Danger),
    }
}

fn metric_big(title: &str, value: &str) -> Element {
    let t = current_theme();
    let p = &t.palette;
    column()
        .gap(2.0)
        .child(label(title).text_size(11.5).text_color(p.muted))
        .child(label(value).text_size(19.0).text_color(p.text).medium())
}

/// The time in which a chart `width` target pixels wide slides by half a pixel, when a sample takes
/// `secs` to slide in. Frames in between would look the same.
fn slide_frame(secs: f64, width: f32) -> Duration {
    let sample = f64::from(width.max(1.0)) / SHOWN as f64;
    let half = Duration::from_secs_f64((secs * 0.5 / sample).min(1.0));
    half.clamp(SLIDE_FRAME, LONGEST_SLIDE_FRAME)
}

/// The values of a history in another unit.
fn scaled(history: &[f32], factor: f64) -> Vec<f64> {
    history.iter().map(|&v| f64::from(v) * factor).collect()
}

/// The top of a value axis that holds every history times `factor`: the first of 1, 2 or 5 times a
/// power of ten, and at least `least`, so an idle device draws a flat line instead of magnified
/// noise. It glides to a new top.
fn axis_top(id: &str, least: f64, factor: f64, histories: &[&[f32]]) -> f64 {
    let values = histories.iter().copied().flatten();
    let peak = values.fold(0.0, |peak: f64, &v| peak.max(f64::from(v) * factor));
    let top = round_up(peak.max(least));
    let key = ElementId::new(id).child(u64::MAX);
    with_cx(|cx| f64::from(cx.animate(key, top.log10() as f32))).map_or(top, |now| {
        if (now - top.log10()).abs() < 1e-3 {
            top
        } else {
            10f64.powf(now)
        }
    })
}

fn round_up(v: f64) -> f64 {
    let power = 10f64.powf(v.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|m| m * power)
        .find(|&top| top >= v * (1.0 - 1e-9))
        .unwrap_or(v)
}

/// A table row under a dividing line. The result has no id, so ask `row` itself for clicks.
fn divided(row: Element) -> Element {
    let t = current_theme();
    column()
        .shrink(0.0)
        .child(
            div()
                .full_width()
                .height(t.style.border_width.max(1.0))
                .background(t.palette.line.with_alpha(0.5)),
        )
        .child(row)
}

fn heat_color(t: &UicTheme, value: f32, warn: f32, high: f32) -> Color {
    if value >= high {
        tone_surface(t, Tone::Danger)
    } else if value >= warn {
        tone_surface(t, Tone::Warning)
    } else if value >= 1.5 {
        t.palette.accent.with_alpha(0.08)
    } else {
        Color::TRANSPARENT
    }
}

fn sensor_group_icon(group: SensorGroup) -> UiIcon {
    match group {
        SensorGroup::Cpu => UiIcon::Cpu,
        SensorGroup::Gpu => UiIcon::Monitor,
        SensorGroup::Storage => UiIcon::HardDrive,
        SensorGroup::Fans => UiIcon::Wind,
        SensorGroup::Memory => UiIcon::Layers,
        SensorGroup::Power => UiIcon::Zap,
        SensorGroup::Motherboard => UiIcon::Server,
    }
}

fn sensor_matches_filter(s: &SensorReading, filter: usize) -> bool {
    match filter {
        1 => s.kind == SensorKind::TempC,
        2 => matches!(s.kind, SensorKind::FanRpm | SensorKind::FanPct),
        3 => matches!(s.kind, SensorKind::PowerW | SensorKind::BatteryPct),
        4 => matches!(s.kind, SensorKind::VoltageV | SensorKind::CurrentA),
        _ => true,
    }
}

fn format_sensor_value(kind: SensorKind, value: f32, unit: TempUnit) -> String {
    match kind {
        SensorKind::TempC => format::temp(value, unit),
        SensorKind::PowerW => format::power_w(value),
        SensorKind::FanRpm => format::fan_rpm(value),
        SensorKind::FanPct | SensorKind::BatteryPct => format::percent(value),
        SensorKind::ClockMhz => format::freq_mhz(value),
        SensorKind::VoltageV => format::voltage(value),
        SensorKind::CurrentA => format::current_a(value),
    }
}

fn speed_label(speed: Speed) -> String {
    match speed {
        Speed::Fast => tr!("Fast (0.5s)"),
        Speed::Normal => tr!("Normal (1s)"),
        Speed::Slow => tr!("Slow (2s)"),
        Speed::Paused => tr!("Paused"),
    }
}

fn process_state_label(state: char) -> String {
    match state {
        'R' => tr!("Running"),
        'S' => tr!("Sleeping"),
        'D' => tr!("Disk wait"),
        'Z' => tr!("Zombie"),
        'T' | 't' => tr!("Suspended"),
        'I' => tr!("Idle"),
        _ => tr!("Other"),
    }
}

fn sensor_group_title(group: SensorGroup) -> String {
    match group {
        SensorGroup::Cpu => tr!("CPU"),
        SensorGroup::Gpu => tr!("GPU"),
        SensorGroup::Storage => tr!("Storage"),
        SensorGroup::Fans => tr!("Cooling & Fans"),
        SensorGroup::Memory => tr!("Memory"),
        SensorGroup::Power => tr!("Power & Battery"),
        SensorGroup::Motherboard => tr!("Motherboard & Other"),
    }
}

fn temp_status(
    temp_c: f32,
    high: Option<f32>,
    crit: Option<f32>,
    group: SensorGroup,
) -> (Tone, String) {
    let (default_warn, default_hot) = match group {
        SensorGroup::Storage => (55.0, 70.0),
        SensorGroup::Memory => (50.0, 65.0),
        SensorGroup::Power => (45.0, 60.0),
        _ => (70.0, 85.0),
    };
    let hot = crit
        .map(|c| (c - 10.0).max(default_warn + 5.0))
        .or(high)
        .unwrap_or(default_hot)
        .min(default_hot + 10.0);
    let warn = high
        .map(|h| (h - 10.0).min(default_warn))
        .unwrap_or(default_warn)
        .min(hot - 5.0);
    if temp_c >= hot {
        (Tone::Danger, tr!("Hot"))
    } else if temp_c >= warn {
        (Tone::Warning, tr!("Warm"))
    } else {
        (Tone::Success, tr!("Normal"))
    }
}

fn state_tone(state: char) -> Tone {
    match state {
        'R' => Tone::Success,
        'D' => Tone::Warning,
        'Z' => Tone::Danger,
        'T' | 't' => Tone::Accent,
        _ => Tone::Neutral,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{InputEvent, MouseButton, Point, Size as UiSize, Theme, Ui};
    use g1::uic::ThemePreset;

    const WIN: UiSize = UiSize::new(1120.0, 720.0);

    fn wait_snapshot(ui: &mut Ui, app: &mut TaskManager) {
        for _ in 0..30 {
            ui.frame(app, WIN, 1.0, 1.0 / 60.0);
            if app.snapshot.is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("worker did not deliver initial snapshot");
    }

    fn click(ui: &mut Ui, app: &mut TaskManager, id: impl Into<ElementId>) {
        struct Probe<'a>(&'a mut TaskManager, f32);
        impl View for Probe<'_> {
            fn render(&mut self, cx: &mut Cx) -> Element {
                let root = self.0.render(cx);
                self.1 = cx.zoom();
                root
            }
        }
        let mut probe = Probe(app, 1.0);
        ui.frame(&mut probe, WIN, 1.0, 1.0 / 60.0);
        let zoom = probe.1;
        let rect = ui.rect_of(id).expect("element present");
        let pt = Point::new(
            (rect.x + rect.width * 0.5) * zoom,
            (rect.y + rect.height * 0.5) * zoom,
        );
        ui.push_event(InputEvent::MouseMoved(pt));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        ui.frame(app, WIN, 1.0, 1.0 / 60.0);
        ui.frame(app, WIN, 1.0, 1.0 / 60.0);
    }

    #[test]
    fn renders_all_pages_in_every_theme() {
        for preset in ThemePreset::ALL {
            let look = Appearance {
                preset,
                ..Default::default()
            };
            let mut ui = Ui::new(Theme::dark());
            let mut app = TaskManager::new(true, look, false, Page::Processes);
            wait_snapshot(&mut ui, &mut app);
            for page in Page::ALL {
                app.page = page;
                ui.frame(&mut app, WIN, 1.0, 1.0 / 60.0);
                ui.frame(&mut app, WIN, 1.0, 1.0 / 60.0);
            }
            assert_eq!(ui.blur_behind(), Some(preset == ThemePreset::Glass));
        }
    }

    /// The `nth` button named `text` in a frame, counted from 1; a dialog comes after the page.
    fn button(text: &str, nth: u64) -> ElementId {
        ElementId::new(text).child(nth)
    }

    fn wait_toast(ui: &mut Ui, app: &mut TaskManager) {
        for _ in 0..100 {
            ui.frame(app, WIN, 1.0, 1.0 / 60.0);
            if !app.toasts.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the worker did not report the signal");
    }

    /// Opens `page` on simulated processes in a fixed order and clicks one of the user's.
    fn select_process(page: Page, row_id: &str) -> (Ui, TaskManager) {
        let mut ui = Ui::new(Theme::dark());
        let mut app = TaskManager::new(true, Appearance::default(), false, page);
        app.sort_col = SortCol::Pid;
        wait_snapshot(&mut ui, &mut app);
        ui.frame(&mut app, WIN, 1.0, 1.0 / 60.0);
        let snap = app.snapshot.clone().expect("snapshot");
        let pid = app
            .proc_indices
            .iter()
            .map(|&i| &snap.processes[i])
            .find(|pr| pr.user != "root")
            .expect("a process of the user")
            .pid;
        click(&mut ui, &mut app, ElementId::new(row_id).child(pid as u64));
        assert_eq!(app.selected_pid, Some(pid));
        (ui, app)
    }

    #[test]
    fn clicking_a_process_selects_it_and_ends_it() {
        for (page, row_id) in [(Page::Processes, "proc-row"), (Page::Details, "det-row")] {
            let (mut ui, mut app) = select_process(page, row_id);
            assert!(app.toasts.is_empty());
            click(&mut ui, &mut app, button("End task", 1));
            assert!(!app.confirm_open);
            wait_toast(&mut ui, &mut app);
        }
    }

    #[test]
    fn force_kill_asks_first() {
        let (mut ui, mut app) = select_process(Page::Processes, "proc-row");
        click(&mut ui, &mut app, button("Force kill", 1));
        assert!(app.confirm_open);
        for _ in 0..60 {
            ui.frame(&mut app, WIN, 1.0, 1.0 / 60.0);
        }
        assert!(app.toasts.is_empty());
        click(&mut ui, &mut app, button("Force kill", 2));
        assert!(!app.confirm_open);
        wait_toast(&mut ui, &mut app);
    }

    #[test]
    fn switches_to_performance_and_selects_memory() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = TaskManager::new(true, Appearance::default(), false, Page::Performance);
        wait_snapshot(&mut ui, &mut app);
        ui.frame(&mut app, WIN, 1.0, 1.0 / 60.0);

        click(&mut ui, &mut app, "res-mem");
        assert_eq!(app.selected_resource, ResourceKind::Memory);
    }

    #[test]
    fn every_resource_draws_its_chart() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = TaskManager::new(true, Appearance::default(), false, Page::Performance);
        wait_snapshot(&mut ui, &mut app);
        let snap = app.snapshot.clone().expect("snapshot");
        let mut shown = vec![
            (ResourceKind::Cpu, "chart-cpu".to_string()),
            (ResourceKind::Memory, "chart-mem".to_string()),
        ];
        for d in &snap.disks {
            let id = format!("chart-disk-{}", d.name);
            shown.push((ResourceKind::Disk(d.name.clone()), id));
        }
        for n in &snap.nets {
            let id = format!("chart-net-{}", n.name);
            shown.push((ResourceKind::Network(n.name.clone()), id));
        }
        for g in &snap.gpus {
            let id = format!("chart-gpu-{}", g.id);
            shown.push((ResourceKind::Gpu(g.id.clone()), id));
        }
        let mut check = |app: &mut TaskManager, id: &str, height: f32| {
            for _ in 0..3 {
                ui.frame(app, WIN, 1.0, 1.0 / 60.0);
            }
            let rect = ui.rect_of(ElementId::new(id)).expect(id);
            assert!(
                rect.width > 100.0 && rect.height >= height,
                "{id}: {rect:?}"
            );
        };
        for (kind, id) in shown {
            app.selected_resource = kind;
            check(&mut app, &id, 230.0);
        }
        app.selected_resource = ResourceKind::Cpu;
        app.cpu_per_core = true;
        for core in 0..snap.cpu.per_core_history.len() {
            check(&mut app, &format!("chart-core-{core}"), 96.0);
        }
    }

    #[test]
    fn time_marks_are_round_and_even() {
        let mut app = TaskManager::new(true, Appearance::default(), false, Page::Performance);
        for (secs, expected) in [
            (0.5, ["30s", "25s", "20s", "15s", "10s", "5s", "now"]),
            (1.0, ["60s", "50s", "40s", "30s", "20s", "10s", "now"]),
            (2.0, ["120s", "100s", "80s", "60s", "40s", "20s", "now"]),
        ] {
            app.sample_secs = secs;
            let marks: Vec<String> = (0..=TICKS)
                .map(|i| app.age(SHOWN - i * SHOWN / TICKS, ""))
                .collect();
            assert_eq!(marks, expected);
        }
    }

    #[test]
    fn slow_and_narrow_charts_slide_in_fewer_frames() {
        assert_eq!(slide_frame(0.5, 1200.0), SLIDE_FRAME);
        assert_eq!(slide_frame(2.0, 1200.0), Duration::from_millis(50));
        assert_eq!(slide_frame(0.5, 300.0), Duration::from_millis(50));
        assert_eq!(slide_frame(2.0, 0.0), LONGEST_SLIDE_FRAME);
        let mut ui = Ui::new(Theme::dark());
        let mut app = TaskManager::new(true, Appearance::default(), false, Page::Performance);
        wait_snapshot(&mut ui, &mut app);
        for per_core in [false, true] {
            app.cpu_per_core = per_core;
            ui.frame(&mut app, WIN, 1.0, 1.0 / 60.0);
            assert!(ui.rect_of(app.widest_chart().as_str()).is_some());
        }
    }

    #[test]
    fn axes_end_on_round_numbers() {
        assert_eq!(round_up(10.0), 10.0);
        assert_eq!(round_up(10.1), 20.0);
        assert_eq!(round_up(230_000.0), 500_000.0);
        assert_eq!(round_up(700.0), 1000.0);
    }

    #[test]
    fn parses_page_cli_names() {
        assert_eq!("processes".parse::<Page>(), Ok(Page::Processes));
        assert_eq!("performance".parse::<Page>(), Ok(Page::Performance));
        assert_eq!("sensors".parse::<Page>(), Ok(Page::Sensors));
        assert_eq!("services".parse::<Page>(), Ok(Page::Services));
        assert_eq!("details".parse::<Page>(), Ok(Page::Details));
        assert!("unknown".parse::<Page>().is_err());
    }

    #[test]
    fn thermal_status_thresholds_adapt_by_group() {
        assert_eq!(
            temp_status(48.0, None, None, SensorGroup::Cpu).0,
            Tone::Success
        );
        assert_eq!(
            temp_status(74.0, None, None, SensorGroup::Cpu).0,
            Tone::Warning
        );
        assert_eq!(
            temp_status(90.0, None, None, SensorGroup::Cpu).0,
            Tone::Danger
        );
        assert_eq!(
            temp_status(58.0, None, None, SensorGroup::Storage).0,
            Tone::Warning
        );
        assert_eq!(
            temp_status(72.0, None, None, SensorGroup::Storage).0,
            Tone::Danger
        );
    }

    #[test]
    fn sensors_page_renders_and_filters() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = TaskManager::new(true, Appearance::default(), false, Page::Sensors);
        wait_snapshot(&mut ui, &mut app);
        for filter in 0..=4 {
            app.sensor_filter = filter;
            app.temp_unit = if filter % 2 == 1 {
                TempUnit::Fahrenheit
            } else {
                TempUnit::Celsius
            };
            ui.frame(&mut app, WIN, 1.0, 1.0 / 60.0);
        }
        assert!(ui.rect_of(ElementId::new("tasks-sensors-scroll")).is_some());
    }
}
