//! The App Store window: Discover, Search, Installed and Updates views with background work and
//! virtualized package lists.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Arc;

use g1::ui::{
    Color, Cx, Element, ElementId, Justify, Key, TextField, View, Visual, column, div, label, row,
    scroll_y, spacer,
};
use g1::uic::{
    Size, ToastPosition, Toasts, Tone, UiIcon, Variant, app_shell, badge, banner, btn,
    current_theme, empty_state, heading, muted, ornate, panel_frame, search_input, segmented,
    sidebar_item_ui_icon, sidebar_toggle, status_bar, toast_layer, tr, trn, ui_icon, ui_icon_muted,
};
use tess_plugins::Plugin;
use tess_store::catalog::{self, Category, FeaturedApp};
use tess_store::pacman::{InstalledPkg, PkgSource, SearchResult, UpdateReport};
use tess_store::plugins_ui;
use tess_store::progress::Progress;
use tess_store::snapshots::{Action, Listing};
use tess_store::snapshots_ui::SnapshotsView;
use tess_store::updates_ui::{render_update_report, source_tone};
use tess_ui::Appearance;

use crate::auth::{Answer, Auth};
use crate::work::{Event, Worker};

pub(crate) const CONTENT_MIN: f32 = 640.0;
pub(crate) const SIDEBAR_WIDTH: f32 = 216.0;
const SIDEBAR_COLLAPSED: f32 = 58.0;
/// Of the Installed table's tags, as wide as the longest one in any theme.
const TAG_WIDTH: f32 = 110.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Discover,
    Plugins,
    Search,
    Installed,
    Updates,
    Snapshots,
}

impl Page {
    pub(crate) const ALL: [Page; 6] = [
        Page::Discover,
        Page::Plugins,
        Page::Search,
        Page::Installed,
        Page::Updates,
        Page::Snapshots,
    ];

    pub(crate) fn title(self) -> String {
        match self {
            Page::Discover => tr!("Discover"),
            Page::Plugins => tr!("Plugins"),
            Page::Search => tr!("Search"),
            Page::Installed => tr!("Installed"),
            Page::Updates => tr!("Updates"),
            Page::Snapshots => tr!("Snapshots"),
        }
    }

    pub(crate) fn slug(self) -> &'static str {
        match self {
            Page::Discover => "discover",
            Page::Plugins => "plugins",
            Page::Search => "search",
            Page::Installed => "installed",
            Page::Updates => "updates",
            Page::Snapshots => "snapshots",
        }
    }

    fn icon(self) -> UiIcon {
        match self {
            Page::Discover => UiIcon::Sparkles,
            Page::Plugins => UiIcon::Puzzle,
            Page::Search => UiIcon::Search,
            Page::Installed => UiIcon::Layers,
            Page::Updates => UiIcon::Download,
            Page::Snapshots => UiIcon::History,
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

#[derive(Clone, Debug)]
enum PendingAction {
    Install { pkg: String, source: PkgSource },
    Remove { pkg: String },
    UpdateSystem { include_aur: bool },
    Snapshot(Action),
}

impl PendingAction {
    fn description(&self) -> String {
        match self {
            PendingAction::Install { pkg, source } => tr!(
                "Install {pkg} ({source})",
                pkg = pkg,
                source = source.translated_label()
            ),
            PendingAction::Remove { pkg } => tr!("Remove {pkg}", pkg = pkg),
            PendingAction::Snapshot(action) => action.description(),
            PendingAction::UpdateSystem { include_aur: true } => {
                tr!("Update all system and AUR packages")
            }
            PendingAction::UpdateSystem { include_aur: false } => {
                tr!("Update official and TessOS packages")
            }
        }
    }

    fn busy_label(&self) -> String {
        match self {
            PendingAction::Install { pkg, .. } => tr!("Installing {pkg}...", pkg = pkg),
            PendingAction::Remove { pkg } => tr!("Removing {pkg}...", pkg = pkg),
            PendingAction::Snapshot(action) => action.translated_busy_label(),
            PendingAction::UpdateSystem { .. } => tr!("Installing updates..."),
        }
    }
}

#[derive(Default, PartialEq, Eq)]
struct InstalledCacheKey {
    generation: u64,
    filter: usize,
    query: String,
}

pub(crate) struct AppStore {
    simulate: bool,
    look: Appearance,
    worker: Worker,
    waker_sent: bool,

    page: Page,
    sidebar_collapsed: bool,

    // Discover
    category: Category,

    // Search
    search_field: TextField,
    search_include_aur: bool,
    search_id: u64,
    searching: bool,
    search_results: Vec<SearchResult>,
    search_error: Option<String>,
    last_submitted_query: String,

    // Installed (virtualized)
    installed: Arc<Vec<InstalledPkg>>,
    installed_map: Arc<HashMap<String, String>>,
    installed_gen: u64,
    installed_search: TextField,
    installed_filter: usize, // 0 = Installed by you, 1 = TessOS, 2 = AUR, 3 = All
    installed_cache_key: InstalledCacheKey,
    installed_indices: Vec<usize>,

    plugins: Vec<Plugin>,
    plugins_on: Vec<String>,

    // Updates (shared report)
    updates: UpdateReport,
    updates_loaded: bool,
    checking_updates: bool,

    // Snapshots (shared list), none until read
    snapshots: Option<Result<Listing, String>>,
    snapshots_asked: bool,
    snapshots_view: SnapshotsView,

    // Active package operation + password prompt
    busy: Option<String>,
    /// Of the running update, once the password was accepted.
    progress: Option<Progress>,
    /// The action that waits for the password, with its dialog.
    auth: Option<(PendingAction, Auth)>,
    /// What failed last, with what `pacman` or `yay` said, until it is dismissed or another action
    /// starts.
    failure: Option<(String, String)>,

    toasts: Toasts,
}

impl AppStore {
    pub(crate) fn new(simulate: bool, look: Appearance, page: Page) -> AppStore {
        let worker = Worker::spawn(simulate, look);
        let mut toasts = Toasts::default();
        toasts.position = ToastPosition::BottomRight;
        AppStore {
            simulate,
            look,
            worker,
            waker_sent: false,
            page,
            sidebar_collapsed: false,
            category: Category::All,
            search_field: TextField::default(),
            search_include_aur: true,
            search_id: 0,
            searching: false,
            search_results: Vec::new(),
            search_error: None,
            last_submitted_query: String::new(),
            installed: Arc::new(Vec::new()),
            installed_map: Arc::new(HashMap::new()),
            installed_gen: 0,
            installed_search: TextField::default(),
            installed_filter: 0,
            installed_cache_key: InstalledCacheKey::default(),
            installed_indices: Vec::new(),
            plugins: Vec::new(),
            plugins_on: Vec::new(),
            updates: UpdateReport::default(),
            updates_loaded: false,
            checking_updates: false,
            snapshots: None,
            snapshots_asked: false,
            snapshots_view: SnapshotsView::default(),
            busy: None,
            progress: None,
            auth: None,
            failure: None,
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
                Event::Installed { list, map } => {
                    self.installed = list;
                    self.installed_map = map;
                    self.installed_gen += 1;
                    // Refresh installed markers in existing search results.
                    for r in &mut self.search_results {
                        r.installed = self.installed_map.contains_key(&r.name);
                    }
                    changed = true;
                }
                Event::Plugins { all, on } => {
                    self.plugins = all;
                    self.plugins_on = on;
                    changed = true;
                }
                Event::Updates(report) => {
                    self.updates = report;
                    self.updates_loaded = true;
                    self.checking_updates = false;
                    changed = true;
                }
                Event::Snapshots(listing) => {
                    self.snapshots = Some(listing);
                    changed = true;
                }
                Event::SearchResults { id, results } => {
                    if id == self.search_id {
                        self.searching = false;
                        match results {
                            Ok(list) => {
                                self.search_results = list;
                                self.search_error = None;
                            }
                            Err(err) => {
                                self.search_error = Some(err);
                            }
                        }
                        changed = true;
                    }
                }
                Event::Progress(event) => {
                    self.progress.get_or_insert_default().read(event);
                    changed = true;
                }
                Event::ActionDone { ok, title, message } => {
                    self.busy = None;
                    self.progress = None;
                    // Every change of packages takes snapshots.
                    self.snapshots_asked = false;
                    if ok {
                        self.toasts.push(title, message, Tone::Success);
                    } else {
                        self.failure = Some((title, message));
                    }
                    changed = true;
                }
                Event::Theme(fresh) => {
                    if fresh != self.look {
                        self.look = fresh;
                        changed = true;
                    }
                }
            }
        }
        if self.page == Page::Updates && !self.updates_loaded && !self.checking_updates {
            self.checking_updates = true;
            self.worker.check_updates();
        }
        if self.page == Page::Snapshots && !self.snapshots_asked && self.busy.is_none() {
            self.snapshots_asked = true;
            self.worker.read_snapshots();
        }
        if changed {
            cx.request_redraw();
        }
    }

    /// Makes every simulated action fail.
    pub(crate) fn simulate_failure(&self) {
        self.worker.fail_actions();
    }

    fn trigger_action(&mut self, action: PendingAction) {
        if self.busy.is_none() && self.auth.is_none() {
            let removes = match &action {
                PendingAction::Remove { pkg } => Some(pkg.clone()),
                _ => None,
            };
            self.auth = Some((action, Auth::new(removes)));
        }
    }

    fn dispatch_action(&mut self, action: PendingAction, password: Option<String>) {
        self.busy = Some(action.busy_label());
        self.failure = None;
        match action {
            PendingAction::Install { pkg, source } => {
                self.worker.install(pkg, source, password);
            }
            PendingAction::Remove { pkg } => {
                self.worker.remove(pkg, password);
            }
            PendingAction::UpdateSystem { include_aur } => {
                self.worker.update_system(include_aur, password);
            }
            PendingAction::Snapshot(action) => self.worker.snapshot(action, password),
        }
    }

    fn run_search(&mut self) {
        let q = self.search_field.text.trim().to_string();
        if q.is_empty() {
            self.search_results.clear();
            self.search_error = None;
            self.searching = false;
            self.last_submitted_query.clear();
            return;
        }
        self.search_id += 1;
        self.searching = true;
        self.search_error = None;
        self.last_submitted_query = q.clone();
        self.worker
            .search(self.search_id, q, self.search_include_aur);
    }

    fn update_installed_cache(&mut self) {
        let query = self.installed_search.text.trim().to_lowercase();
        let key = InstalledCacheKey {
            generation: self.installed_gen,
            filter: self.installed_filter,
            query,
        };
        if self.installed_cache_key == key {
            return;
        }
        let q = &key.query;
        self.installed_indices.clear();
        for (i, pkg) in self.installed.iter().enumerate() {
            let keep = match key.filter {
                0 => pkg.explicit,
                1 => pkg.is_tess,
                2 => pkg.foreign,
                _ => true,
            };
            if !keep {
                continue;
            }
            if !q.is_empty() && !pkg.name_lower.contains(q.as_str()) {
                continue;
            }
            self.installed_indices.push(i);
        }
        self.installed_cache_key = key;
    }

    fn sidebar(&mut self) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let width = if self.sidebar_collapsed {
            SIDEBAR_COLLAPSED
        } else {
            SIDEBAR_WIDTH
        };

        let toggle = sidebar_toggle("store-sidebar-toggle", &mut self.sidebar_collapsed);
        let header = if self.sidebar_collapsed {
            row().justify(Justify::Center).child(toggle)
        } else {
            row()
                .gap(8.0)
                .align_center()
                .padding_xy(6.0, 4.0)
                .child(ui_icon(UiIcon::Box, 20.0))
                .child(heading(&tr!("App Store"), 3).grow(1.0))
                .child(toggle)
        };

        let mut nav = column().gap(4.0);
        for page in Page::ALL {
            let active = self.page == page;
            if self.sidebar_collapsed {
                let sel_bg = p.selection.unwrap_or_else(|| p.accent.with_alpha(0.16));
                let item = row()
                    .id(ElementId::new(&format!("store-nav-mini-{}", page.slug())))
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
                let badge_text = match page {
                    Page::Installed if !self.installed.is_empty() => {
                        self.installed.len().to_string()
                    }
                    Page::Updates if self.updates.count() > 0 => self.updates.count().to_string(),
                    _ => String::new(),
                };
                let item = sidebar_item_ui_icon(
                    page.slug(),
                    page.icon(),
                    &page.title(),
                    active,
                    &badge_text,
                );
                if item.clicked() {
                    self.page = page;
                }
                nav = nav.child(item);
            }
        }

        let footer = if self.sidebar_collapsed {
            div()
        } else {
            let refresh = btn(&tr!("Check updates"), Variant::Outline, Size::Sm)
                .id("store-check")
                .disabled(self.checking_updates);
            if refresh.clicked() {
                self.checking_updates = true;
                self.worker.check_updates();
                self.worker.load_installed();
            }
            column().gap(6.0).child(refresh)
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
        match self.page {
            Page::Discover => self.render_discover(),
            Page::Plugins => self.render_plugins(),
            Page::Search => self.render_search(cx),
            Page::Installed => self.render_installed(cx),
            Page::Updates => self.render_updates(),
            Page::Snapshots => self.render_snapshots(),
        }
    }

    fn render_discover(&mut self) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let bw = t.style.border_width.max(1.0);

        let mut cats = row().gap(6.0).align_center();
        for cat in Category::ALL {
            let active = self.category == cat;
            let sel_bg = p.selection.unwrap_or_else(|| p.accent.with_alpha(0.18));
            let pill = row()
                .id(ElementId::new(&format!("cat-{}", cat.label())))
                .height(t.dense(30.0))
                .padding_xy(10.0, 0.0)
                .align_center()
                .rounded(999.0)
                .background(if active { sel_bg } else { t.surface_fill() })
                .border(bw, if active { p.accent } else { t.panel_border() })
                .hover(Visual::background(if active { sel_bg } else { p.field }))
                .focusable()
                .child(
                    label(cat.translated_label())
                        .text_size(12.0)
                        .text_color(if active { p.text } else { p.muted })
                        .nowrap(),
                );
            if pill.clicked() {
                self.category = cat;
            }
            cats = cats.child(pill);
        }

        let apps = catalog::by_category(self.category);
        let mut grid = column().gap(12.0);
        for pair in apps.chunks(2) {
            let mut r = row().gap(12.0).full_width();
            for app in pair {
                r = r.child(self.featured_card(app).grow(1.0));
            }
            if pair.len() == 1 {
                r = r.child(div().grow(1.0));
            }
            grid = grid.child(r);
        }

        let open_search = btn(
            &tr!("Search all Arch & AUR packages"),
            Variant::Outline,
            Size::Sm,
        );
        if open_search.clicked() {
            self.page = Page::Search;
        }

        column()
            .padding(20.0)
            .gap(16.0)
            .min_width(CONTENT_MIN)
            .child(
                row()
                    .gap(10.0)
                    .align_center()
                    .child(ui_icon(UiIcon::Sparkles, 22.0))
                    .child(heading(&tr!("Discover"), 1))
                    .child(spacer())
                    .child(open_search),
            )
            .child(muted(&tr!(
                "Curated apps ready to install from Arch repositories and the AUR."
            )))
            .child(cats)
            .child(grid)
    }

    fn featured_card(&mut self, app: &FeaturedApp) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let bw = t.style.border_width.max(1.0);
        let is_installed = self.installed_map.contains_key(app.package);
        let busy = self.busy.is_some();

        let action_el = if is_installed {
            let rm = btn(&tr!("Remove"), Variant::Outline, Size::Sm)
                .id(ElementId::new(&format!("disc-rm-{}", app.package)))
                .disabled(busy);
            if rm.clicked() {
                self.trigger_action(PendingAction::Remove {
                    pkg: app.package.into(),
                });
            }
            row()
                .gap(6.0)
                .align_center()
                .child(badge(&tr!("Installed"), Tone::Success))
                .child(rm)
        } else {
            let inst = btn(&tr!("Install"), Variant::Primary, Size::Sm)
                .id(ElementId::new(&format!("disc-inst-{}", app.package)))
                .disabled(busy);
            if inst.clicked() {
                self.trigger_action(PendingAction::Install {
                    pkg: app.package.into(),
                    source: app.source,
                });
            }
            row().child(inst)
        };

        panel_frame(
            column()
                .full_width()
                .padding(16.0)
                .gap(10.0)
                .background(t.surface_fill())
                .backdrop_blur(t.surface_blur())
                .border(bw, t.panel_border())
                .rounded(t.style.panel_radius)
                .child(
                    row()
                        .gap(12.0)
                        .align_center()
                        .child(
                            row()
                                .size(38.0, 38.0)
                                .align_center()
                                .justify(Justify::Center)
                                .rounded(t.style.radius)
                                .background(p.field)
                                .shrink(0.0)
                                .child(ui_icon(app.icon, 20.0)),
                        )
                        .child(
                            column()
                                .gap(2.0)
                                .grow(1.0)
                                .child(
                                    row()
                                        .gap(8.0)
                                        .align_center()
                                        .child(
                                            label(app.translated_title())
                                                .text_size(14.5)
                                                .text_color(p.text)
                                                .medium(),
                                        )
                                        .child(badge(
                                            &app.source.translated_label(),
                                            source_tone(app.source),
                                        )),
                                )
                                .child(
                                    label(app.package)
                                        .text_size(11.5)
                                        .text_color(p.muted)
                                        .truncate(),
                                ),
                        )
                        .child(action_el.shrink(0.0)),
                )
                .child(
                    label(app.translated_summary())
                        .text_size(12.5)
                        .text_color(p.muted)
                        .line_height(1.4),
                ),
        )
    }

    fn render_plugins(&mut self) -> Element {
        let (list, asked) = plugins_ui::render(
            &self.plugins,
            |plugin| self.installed_map.contains_key(&plugin.package),
            |plugin| self.plugins_on.contains(&plugin.id),
            self.busy.is_some(),
        );
        match asked {
            Some(plugins_ui::Action::Install(plugin)) => {
                self.trigger_action(PendingAction::Install {
                    pkg: plugin.package,
                    source: PkgSource::TessOs,
                });
            }
            Some(plugins_ui::Action::Remove(plugin)) => {
                self.trigger_action(PendingAction::Remove {
                    pkg: plugin.package,
                });
            }
            Some(plugins_ui::Action::Switch(plugin, on)) => {
                self.busy = Some(tr!("Switching {name}...", name = plugin.name));
                self.failure = None;
                self.worker.switch_plugin(plugin, on);
            }
            Some(plugins_ui::Action::Open(plugin)) if !self.simulate => {
                drop(
                    std::process::Command::new("tess-settings")
                        .args(["--page", &plugin.settings])
                        .spawn(),
                );
            }
            Some(plugins_ui::Action::Open(_)) | None => {}
        }
        column()
            .padding(20.0)
            .gap(16.0)
            .min_width(CONTENT_MIN)
            .child(
                row()
                    .gap(10.0)
                    .align_center()
                    .child(ui_icon(UiIcon::Puzzle, 22.0))
                    .child(heading(&tr!("Plugins"), 1)),
            )
            .child(muted(&plugins_ui::about()))
            .child(list)
    }

    fn render_search(&mut self, cx: &Cx) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let bw = t.style.border_width.max(1.0);

        self.search_field.placeholder = tr!("Search Arch repos and AUR (press Enter or Search)");
        let search = search_input("store-pkg-search", &mut self.search_field, "");
        // While the password dialog is open, its keys are not the page's.
        let enter_pressed =
            self.auth.is_none() && cx.key_presses().iter().any(|press| press.key == Key::Enter);
        let search_btn = btn(&tr!("Search"), Variant::Primary, Size::Sm);
        let seg_all = tr!("Official + AUR");
        let seg_official = tr!("Official only");
        let source_seg = segmented(
            "store-search-source",
            &[seg_all.as_str(), seg_official.as_str()],
            usize::from(!self.search_include_aur),
        );
        let mut source_changed = false;
        if let Some(i) = source_seg.selected() {
            self.search_include_aur = i == 0;
            source_changed = true;
        }

        if search_btn.clicked()
            || (enter_pressed && !self.search_field.text.trim().is_empty())
            || (source_changed && !self.last_submitted_query.is_empty())
        {
            self.run_search();
        }

        let busy = self.busy.is_some();
        let body = if self.searching {
            empty_state(
                &tr!("Searching packages"),
                &tr!("Querying official repositories and the AUR."),
                None,
            )
        } else if let Some(err) = &self.search_error {
            empty_state(&tr!("Search failed"), err, None)
        } else if self.search_results.is_empty() {
            let desc = if self.last_submitted_query.is_empty() {
                tr!(
                    "Type a package name or keyword (e.g. firefox, blender, ripgrep) and press Search."
                )
            } else {
                tr!("No packages matched that query.")
            };
            empty_state(&tr!("Search repositories"), &desc, None)
        } else {
            let mut list = column();
            let results = self.search_results.clone();
            for (idx, item) in results.iter().take(100).enumerate() {
                let bg = if idx % 2 == 1 {
                    p.field.with_alpha(0.32)
                } else {
                    Color::TRANSPARENT
                };
                let action_btn = if item.installed {
                    let b = btn(&tr!("Remove"), Variant::Outline, Size::Sm)
                        .id(ElementId::new("sr-rm").child(idx as u64))
                        .disabled(busy);
                    if b.clicked() {
                        self.trigger_action(PendingAction::Remove {
                            pkg: item.name.clone(),
                        });
                    }
                    row()
                        .gap(6.0)
                        .align_center()
                        .child(badge(&tr!("Installed"), Tone::Success))
                        .child(b)
                } else {
                    let b = btn(&tr!("Install"), Variant::Primary, Size::Sm)
                        .id(ElementId::new("sr-inst").child(idx as u64))
                        .disabled(busy);
                    if b.clicked() {
                        self.trigger_action(PendingAction::Install {
                            pkg: item.name.clone(),
                            source: item.source,
                        });
                    }
                    row().child(b)
                };

                let r = row()
                    .padding_xy(14.0, 10.0)
                    .gap(12.0)
                    .align_center()
                    .shrink(0.0)
                    .background(bg)
                    .child(
                        column()
                            .gap(3.0)
                            .grow(1.0)
                            .child(
                                row()
                                    .gap(8.0)
                                    .align_center()
                                    .child(
                                        label(&item.name)
                                            .text_size(13.5)
                                            .text_color(p.text)
                                            .medium(),
                                    )
                                    .child(badge(&item.repo, source_tone(item.source)))
                                    .child(
                                        label(&item.version)
                                            .text_size(11.5)
                                            .text_color(p.muted)
                                            .nowrap(),
                                    ),
                            )
                            .child(
                                label(&item.description)
                                    .text_size(12.0)
                                    .text_color(p.muted)
                                    .truncate(),
                            ),
                    )
                    .child(action_btn.shrink(0.0));

                list = list.child(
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
                    .child(list),
            )
        };

        column()
            .padding(20.0)
            .gap(14.0)
            .min_width(CONTENT_MIN)
            .child(
                row()
                    .gap(10.0)
                    .align_center()
                    .child(ui_icon(UiIcon::Search, 22.0))
                    .child(heading(&tr!("Search"), 1))
                    .child(spacer())
                    .child(badge(
                        &trn!(
                            self.search_results.len() as u64,
                            "{n} result",
                            "{n} results"
                        ),
                        Tone::Neutral,
                    )),
            )
            .child(muted(&tr!(
                "Find and install any package from Arch repos or the AUR."
            )))
            .child(
                row()
                    .gap(8.0)
                    .align_center()
                    .child(search.grow(1.0))
                    .child(source_seg.shrink(0.0))
                    .child(search_btn.shrink(0.0)),
            )
            .child(body)
    }

    fn render_installed(&mut self, cx: &Cx) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let bw = t.style.border_width.max(1.0);

        self.installed_search.placeholder = tr!("Filter installed packages");
        let search = search_input("store-inst-search", &mut self.installed_search, "");
        let filter_own = tr!("Installed by you");
        let filter_all = tr!("All");
        let filter_seg = segmented(
            "store-inst-filter",
            &[filter_own.as_str(), "TessOS", "AUR", filter_all.as_str()],
            self.installed_filter,
        );
        if let Some(i) = filter_seg.selected() {
            self.installed_filter = i;
        }
        let reload = btn(&tr!("Reload"), Variant::Outline, Size::Sm);
        if reload.clicked() {
            self.worker.load_installed();
        }

        self.update_installed_cache();
        let total = self.installed_indices.len();
        let busy = self.busy.is_some();

        let header = row()
            .height(t.dense(32.0))
            .padding_xy(12.0, 0.0)
            .gap(10.0)
            .align_center()
            .background(p.field.with_alpha(0.65))
            .child(
                label(tr!("Package"))
                    .grow(1.0)
                    .text_size(11.5)
                    .text_color(p.muted)
                    .medium(),
            )
            .child(
                label(tr!("Version"))
                    .width(150.0)
                    .shrink(0.0)
                    .text_size(11.5)
                    .text_color(p.muted)
                    .medium(),
            )
            .child(
                label(tr!("Tag"))
                    .width(TAG_WIDTH)
                    .shrink(0.0)
                    .text_size(11.5)
                    .text_color(p.muted)
                    .medium(),
            )
            .child(div().width(82.0).shrink(0.0));

        let scroll_id = "store-inst-scroll";
        let row_h = t.dense(38.0) + bw;
        let list_h = (cx.viewport().height - 230.0).max(240.0);
        let scroll_top = cx.scroll_offset(scroll_id);

        let body = if total == 0 {
            column().padding(24.0).child(empty_state(
                &tr!("No matching packages"),
                &tr!("Try switching the filter or clearing your search."),
                None,
            ))
        } else {
            let first = ((scroll_top / row_h).floor().max(0.0) as usize).min(total);
            let visible = ((list_h / row_h).ceil() as usize) + 3;
            let end = (first + visible).min(total);

            let installed = Arc::clone(&self.installed);
            let mut list = column();
            if first > 0 {
                list = list.child(div().height(first as f32 * row_h).shrink(0.0));
            }
            for vis_idx in first..end {
                let pkg_idx = self.installed_indices[vis_idx];
                let pkg = &installed[pkg_idx];
                let bg = if vis_idx % 2 == 1 {
                    p.field.with_alpha(0.32)
                } else {
                    Color::TRANSPARENT
                };
                let (tag, tone) = if pkg.forked {
                    (tr!("Forked"), Tone::Accent)
                } else if pkg.is_tess {
                    ("TessOS".into(), Tone::Accent)
                } else if pkg.foreign {
                    ("AUR".into(), Tone::Warning)
                } else if pkg.explicit {
                    (tr!("Installed by you"), Tone::Success)
                } else {
                    (tr!("Dependency"), Tone::Neutral)
                };

                let rm_btn = btn(&tr!("Remove"), Variant::Outline, Size::Sm)
                    .id(ElementId::new("inst-rm").child(pkg_idx as u64))
                    .disabled(busy);
                if rm_btn.clicked() {
                    self.trigger_action(PendingAction::Remove {
                        pkg: pkg.name.clone(),
                    });
                }

                let r = row()
                    .height(t.dense(38.0))
                    .padding_xy(12.0, 0.0)
                    .gap(10.0)
                    .align_center()
                    .shrink(0.0)
                    .background(bg)
                    .child(
                        label(&pkg.name)
                            .grow(1.0)
                            .text_size(12.5)
                            .text_color(p.text)
                            .medium()
                            .truncate(),
                    )
                    .child(
                        label(&pkg.version)
                            .width(150.0)
                            .shrink(0.0)
                            .text_size(12.0)
                            .text_color(p.muted)
                            .truncate(),
                    )
                    .child(
                        row()
                            .id(ElementId::new("inst-tags").child(pkg_idx as u64))
                            .width(TAG_WIDTH)
                            .shrink(0.0)
                            .child(
                                badge(&tag, tone)
                                    .id(ElementId::new("inst-tag").child(pkg_idx as u64))
                                    .shrink(0.0),
                            ),
                    )
                    .child(
                        row()
                            .width(82.0)
                            .shrink(0.0)
                            .justify(Justify::End)
                            .child(rm_btn),
                    );

                list = list.child(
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
                    .child(ui_icon(UiIcon::Layers, 22.0))
                    .child(heading(&tr!("Installed"), 1))
                    .child(spacer())
                    .child(badge(
                        &trn!(total as u64, "{n} package", "{n} packages"),
                        Tone::Neutral,
                    ))
                    .child(reload),
            )
            .child(muted(&tr!("Packages installed on this computer.")))
            .child(
                row()
                    .gap(10.0)
                    .align_center()
                    .child(search.grow(1.0))
                    .child(filter_seg.shrink(0.0)),
            )
            .child(table)
    }

    fn render_updates(&mut self) -> Element {
        let busy = self.busy.is_some();
        let check_btn = btn(&tr!("Check for updates"), Variant::Outline, Size::Sm)
            .id("store-check-updates")
            .disabled(self.checking_updates);
        if check_btn.clicked() {
            self.checking_updates = true;
            self.worker.check_updates();
        }

        let mut actions = row().gap(8.0).align_center().child(check_btn);
        if self.updates.count() > 0 {
            let sys_btn = btn(&tr!("Update system"), Variant::Outline, Size::Sm)
                .id("store-update-system")
                .disabled(busy);
            if sys_btn.clicked() {
                self.trigger_action(PendingAction::UpdateSystem { include_aur: false });
            }
            let all_btn = btn(&tr!("Update all"), Variant::Primary, Size::Sm)
                .id("store-update-all")
                .disabled(busy);
            if all_btn.clicked() {
                self.trigger_action(PendingAction::UpdateSystem { include_aur: true });
            }
            actions = actions.child(sys_btn).child(all_btn);
        }

        let progress = self.progress.as_ref().map(Progress::draw);
        let busy = self.busy.as_deref().filter(|_| progress.is_none());
        let body = render_update_report(&self.updates, self.checking_updates, busy);

        column()
            .padding(20.0)
            .gap(14.0)
            .min_width(CONTENT_MIN)
            .child(
                row()
                    .gap(10.0)
                    .align_center()
                    .child(ui_icon(UiIcon::Download, 22.0))
                    .child(heading(&tr!("Updates"), 1))
                    .child(spacer())
                    .child(actions),
            )
            .child(muted(&tr!(
                "TessOS, Arch repository and AUR updates — shared with Settings -> Updates."
            )))
            .children(progress)
            .child(body)
    }

    fn render_snapshots(&mut self) -> Element {
        let (list, asked) = self.snapshots_view.render(
            self.snapshots.as_ref(),
            self.busy.as_deref(),
            self.simulate,
        );
        if let Some(action) = asked {
            self.trigger_action(PendingAction::Snapshot(action));
        }
        column()
            .padding(20.0)
            .gap(14.0)
            .min_width(CONTENT_MIN)
            .child(
                row()
                    .gap(10.0)
                    .align_center()
                    .child(ui_icon(UiIcon::History, 22.0))
                    .child(heading(&tr!("Snapshots"), 1)),
            )
            .child(muted(&tr!(
                "The system as it was before each change of packages. Your home folder is not part of it."
            )))
            .child(list)
    }

    /// The banner of the last failure, over the pages so that no scrolling hides it.
    fn failure_banner(&mut self) -> Option<Element> {
        let (title, message) = self.failure.as_ref()?;
        let t = current_theme();
        let dismiss = btn(&tr!("Dismiss"), Variant::Outline, Size::Sm).id("store-failure-dismiss");
        let dismissed = dismiss.clicked();
        let said = scroll_y("store-failure-text")
            .max_height(140.0)
            .padding_xy(14.0, 8.0)
            .background(t.surface_fill())
            .border(t.style.border_width.max(1.0), t.panel_border())
            .rounded(t.style.radius)
            .child(
                label(message.clone())
                    .text_size(12.0)
                    .text_color(t.palette.text),
            );
        let banner = column()
            .id("store-failure")
            .padding_xy(20.0, 10.0)
            .gap(6.0)
            .child(banner(title, Tone::Danger, Some(dismiss)))
            .child(said);
        if dismissed {
            self.failure = None;
        }
        Some(banner)
    }

    fn bottom_bar(&self) -> Element {
        let t = current_theme();
        let p = &t.palette;
        let mut left = vec![
            label(tr!("Installed: {count}", count = self.installed.len()))
                .text_size(11.5)
                .text_color(p.muted),
        ];
        if self.updates.count() > 0 {
            left.push(badge(
                &trn!(
                    self.updates.count() as u64,
                    "{n} update available",
                    "{n} updates available"
                ),
                Tone::Accent,
            ));
        }
        if self.simulate {
            left.push(badge(&tr!("Simulated"), Tone::Warning));
        }
        let mut right = Vec::new();
        if let Some(msg) = &self.busy {
            right.push(badge(msg, Tone::Accent));
        } else if self.checking_updates {
            right.push(muted(&tr!("Checking for updates...")));
        } else {
            right.push(muted(&tr!("Ready")));
        }
        status_bar(left, right)
    }

    fn overlay(&mut self, cx: &mut Cx) -> Option<Element> {
        let mut layers = Vec::new();
        if let Some((action, auth)) = &mut self.auth {
            match auth.render(cx, &action.description(), self.simulate) {
                Answer::Open(dialog) => layers.push(*dialog),
                Answer::Cancelled => self.auth = None,
                Answer::Confirmed(password) => {
                    if let Some((action, _)) = self.auth.take() {
                        self.dispatch_action(action, Some(password));
                    }
                }
            }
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

impl View for AppStore {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.poll_worker(cx);
        let theme = self.look.theme();
        tess_ui::use_theme(cx, theme);
        cx.set_blur_behind(self.look.see_through());

        let page_before = self.page;
        let cat_before = self.category;
        let collapsed_before = self.sidebar_collapsed;
        let filter_before = (self.installed_filter, self.search_include_aur);
        let failed_before = self.failure.is_some();
        let auth_before = self.auth.is_some();

        let sidebar = ornate(|| self.sidebar());
        let failure = ornate(|| self.failure_banner());
        let content = ornate(|| self.content(cx));
        let bottom = ornate(|| self.bottom_bar());
        let overlay = ornate(|| self.overlay(cx));

        let root = app_shell(Some(sidebar), failure, content, Some(bottom), overlay)
            .background(self.look.window_fill());

        if self.page != page_before
            || self.category != cat_before
            || self.sidebar_collapsed != collapsed_before
            || (self.installed_filter, self.search_include_aur) != filter_before
            || self.auth.is_some() != auth_before
            || self.failure.is_some() != failed_before
        {
            cx.request_redraw();
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    use g1::ui::{InputEvent, MouseButton, Point, Size as UiSize, Theme, Ui};
    use g1::uic::ThemePreset;

    const WIN: UiSize = UiSize::new(1120.0, 720.0);

    fn wait_loaded(ui: &mut Ui, app: &mut AppStore) {
        for _ in 0..30 {
            ui.frame(app, WIN, 1.0, 1.0 / 60.0);
            if !app.installed.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("worker did not deliver initial package list");
    }

    fn click(ui: &mut Ui, app: &mut AppStore, id: impl Into<ElementId>) {
        struct Probe<'a>(&'a mut AppStore, f32);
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
        let rect = ui.rect_of(id.into()).expect("element present");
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

    fn frame(ui: &mut Ui, app: &mut AppStore) {
        ui.frame(app, WIN, 1.0, 1.0 / 60.0);
    }

    /// Types `password` into the open dialog and waits for the check.
    fn authenticate(ui: &mut Ui, app: &mut AppStore, password: &str) {
        assert!(app.auth.is_some(), "no password dialog");
        for _ in 0..200 {
            frame(ui, app);
            if app.auth.as_ref().is_some_and(|(_, auth)| auth.read()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        frame(ui, app);
        ui.push_event(InputEvent::Text(password.into()));
        ui.push_event(InputEvent::KeyDown {
            key: Key::Enter,
            repeat: false,
        });
        for _ in 0..200 {
            frame(ui, app);
            if app.auth.as_ref().is_none_or(|(_, auth)| auth.failed()) {
                frame(ui, app);
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the password was not checked");
    }

    #[test]
    fn a_wrong_password_keeps_the_dialog_for_another_try() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = AppStore::new(true, Appearance::default(), Page::Discover);
        wait_loaded(&mut ui, &mut app);
        click(&mut ui, &mut app, "disc-rm-firefox");
        authenticate(&mut ui, &mut app, "wrong");
        assert!(app.auth.is_some() && app.busy.is_none());
        // The field is empty and has the keyboard, so typing again is all it takes.
        authenticate(&mut ui, &mut app, "right");
        assert!(app.auth.is_none());
        for _ in 0..200 {
            frame(&mut ui, &mut app);
            if !app.installed_map.contains_key("firefox") {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("firefox was not removed");
    }

    #[test]
    fn a_failure_stays_until_dismissed_or_the_next_action() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = AppStore::new(true, Appearance::default(), Page::Discover);
        app.simulate_failure();
        wait_loaded(&mut ui, &mut app);
        let fail = |ui: &mut Ui, app: &mut AppStore| {
            click(ui, app, "disc-rm-firefox");
            authenticate(ui, app, "right");
            for _ in 0..200 {
                frame(ui, app);
                if app.failure.is_some() {
                    frame(ui, app);
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("the action did not fail");
        };
        fail(&mut ui, &mut app);
        assert!(app.toasts.is_empty());
        // Long output scrolls instead of taking the window.
        let said = ui
            .rect_of(ElementId::new("store-failure-text"))
            .expect("said");
        assert!(said.height <= 140.0, "{said:?}");
        click(&mut ui, &mut app, "store-failure-dismiss");
        assert!(app.failure.is_none());
        fail(&mut ui, &mut app);
        app.trigger_action(PendingAction::UpdateSystem { include_aur: false });
        assert!(app.failure.is_some(), "not before the password");
        app.auth = None;
        app.dispatch_action(PendingAction::UpdateSystem { include_aur: false }, None);
        assert!(app.failure.is_none());
    }

    /// Whether Tab reaches the element, which it does not while it is disabled.
    fn reachable(ui: &mut Ui, app: &mut AppStore, id: impl Into<ElementId>) -> bool {
        struct Probe<'a>(&'a mut AppStore, ElementId);
        impl View for Probe<'_> {
            fn render(&mut self, cx: &mut Cx) -> Element {
                self.1 = cx.focused();
                self.0.render(cx)
            }
        }
        let id = id.into();
        let mut probe = Probe(app, ElementId::default());
        (0..200).any(|_| {
            ui.push_event(InputEvent::KeyDown {
                key: Key::Tab,
                repeat: false,
            });
            ui.frame(&mut probe, WIN, 1.0, 1.0 / 60.0);
            ui.frame(&mut probe, WIN, 1.0, 1.0 / 60.0);
            probe.1 == id
        })
    }

    #[test]
    fn buttons_that_would_do_nothing_are_disabled() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = AppStore::new(true, Appearance::default(), Page::Discover);
        wait_loaded(&mut ui, &mut app);
        let check = |ui: &mut Ui, app: &mut AppStore, ids: &[ElementId], enabled: bool| {
            frame(ui, app);
            frame(ui, app);
            for id in ids {
                assert_eq!(reachable(ui, app, *id), enabled, "{id:?}");
            }
        };
        let featured = [
            ElementId::new("disc-rm-firefox"),
            ElementId::new("disc-inst-chromium"),
        ];
        check(&mut ui, &mut app, &featured, true);
        app.busy = Some("Working".into());
        check(&mut ui, &mut app, &featured, false);

        app.page = Page::Updates;
        for _ in 0..200 {
            frame(&mut ui, &mut app);
            if app.updates_loaded {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let updates = ["store-update-system", "store-update-all"].map(ElementId::new);
        check(&mut ui, &mut app, &updates, false);
        app.busy = None;
        check(&mut ui, &mut app, &updates, true);
        let checks = ["store-check", "store-check-updates"].map(ElementId::new);
        check(&mut ui, &mut app, &checks, true);
        app.checking_updates = true;
        check(&mut ui, &mut app, &checks, false);

        app.page = Page::Snapshots;
        for _ in 0..200 {
            frame(&mut ui, &mut app);
            if app.snapshots.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let snapshots = ["snapshot-create", "snapshot-back-12"].map(ElementId::new);
        check(&mut ui, &mut app, &snapshots, true);
        app.busy = Some("Working".into());
        check(&mut ui, &mut app, &snapshots, false);
    }

    #[test]
    fn a_removal_lists_what_goes_and_a_refused_one_asks_no_password() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = AppStore::new(true, Appearance::default(), Page::Discover);
        wait_loaded(&mut ui, &mut app);
        let open = |ui: &mut Ui, app: &mut AppStore, pkg: &str| {
            app.trigger_action(PendingAction::Remove { pkg: pkg.into() });
            for _ in 0..200 {
                frame(ui, app);
                if app.auth.as_ref().is_some_and(|(_, auth)| auth.read()) {
                    frame(ui, app);
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("the removal was not read");
        };
        let has = |ui: &Ui, id: &str| ui.rect_of(ElementId::new(id)).is_some();
        open(&mut ui, &mut app, "firefox");
        assert!(has(&ui, "store-removal-list") && has(&ui, "store-auth-confirm"));
        click(&mut ui, &mut app, "store-auth-cancel");
        assert!(app.auth.is_none());
        open(&mut ui, &mut app, "hyprland");
        assert!(has(&ui, "store-removal-refused") && !has(&ui, "store-auth-confirm"));
        ui.push_event(InputEvent::KeyDown {
            key: Key::Enter,
            repeat: false,
        });
        frame(&mut ui, &mut app);
        assert!(app.busy.is_none());
    }

    #[test]
    fn the_installed_words_fit_in_every_theme() {
        let narrow = UiSize::new(SIDEBAR_WIDTH + CONTENT_MIN, 720.0);
        for preset in ThemePreset::ALL {
            let look = Appearance {
                preset,
                ..Default::default()
            };
            let mut ui = Ui::new(Theme::dark());
            let mut app = AppStore::new(true, look, Page::Installed);
            wait_loaded(&mut ui, &mut app);
            // All packages, so that every kind of tag is there.
            app.installed_filter = 3;
            ui.frame(&mut app, narrow, 1.0, 1.0 / 60.0);
            ui.frame(&mut app, narrow, 1.0, 1.0 / 60.0);
            for i in 0..app.installed.len() as u64 {
                let rect = |name: &str| ui.rect_of(ElementId::new(name).child(i));
                if let (Some(column), Some(tag)) = (rect("inst-tags"), rect("inst-tag")) {
                    assert!(tag.width <= column.width, "{preset:?}: {tag:?} {column:?}");
                }
            }
            let filter = ui
                .rect_of(ElementId::new("store-inst-filter"))
                .expect("filter");
            let search = ui
                .rect_of(ElementId::new("store-inst-search"))
                .expect("search");
            assert!(search.width >= 120.0, "{preset:?}: {search:?}");
            assert!(
                filter.x + filter.width <= narrow.width,
                "{preset:?}: {filter:?}"
            );
        }
    }

    #[test]
    fn enter_in_the_dialog_does_not_search_again() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = AppStore::new(true, Appearance::default(), Page::Search);
        wait_loaded(&mut ui, &mut app);
        app.search_field.set_text("blender");
        app.run_search();
        for _ in 0..200 {
            frame(&mut ui, &mut app);
            if !app.search_results.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let asked = app.search_id;
        click(&mut ui, &mut app, ElementId::new("sr-inst").child(0));
        // The search field had the keyboard until the dialog opened.
        authenticate(&mut ui, &mut app, "right");
        assert!(app.auth.is_none());
        assert_eq!(app.search_id, asked);
    }

    #[test]
    fn renders_all_pages_in_every_theme() {
        for preset in ThemePreset::ALL {
            let look = Appearance {
                preset,
                ..Default::default()
            };
            let mut ui = Ui::new(Theme::dark());
            let mut app = AppStore::new(true, look, Page::Discover);
            wait_loaded(&mut ui, &mut app);
            for page in Page::ALL {
                app.page = page;
                ui.frame(&mut app, WIN, 1.0, 1.0 / 60.0);
                ui.frame(&mut app, WIN, 1.0, 1.0 / 60.0);
            }
        }
    }

    #[test]
    fn switches_category_in_discover() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = AppStore::new(true, Appearance::default(), Page::Discover);
        wait_loaded(&mut ui, &mut app);
        click(&mut ui, &mut app, "cat-Development");
        assert_eq!(app.category, Category::Development);
    }

    #[test]
    fn a_plugin_is_installed_switched_and_removed() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = AppStore::new(true, Appearance::default(), Page::Plugins);
        wait_loaded(&mut ui, &mut app);
        let mut act = |button: &str, installed: bool, on: bool| {
            click(&mut ui, &mut app, button);
            if app.auth.is_some() {
                authenticate(&mut ui, &mut app, "right");
            }
            for _ in 0..100 {
                if app.busy.is_none() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
                ui.frame(&mut app, WIN, 1.0, 1.0 / 60.0);
            }
            // The lists follow the message that the action is done.
            std::thread::sleep(Duration::from_millis(50));
            ui.frame(&mut app, WIN, 1.0, 1.0 / 60.0);
            assert_eq!(app.installed_map.contains_key("tess-dev"), installed);
            assert_eq!(app.plugins_on.contains(&"dev".into()), on, "{button}");
        };
        act("plugin-install-dev", true, true);
        act("plugin-switch-dev", true, false);
        act("plugin-switch-dev", true, true);
        act("plugin-remove-dev", false, false);
    }

    #[test]
    fn an_update_shows_its_progress_until_it_is_done() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = AppStore::new(true, Appearance::default(), Page::Updates);
        wait_loaded(&mut ui, &mut app);
        let id = ElementId::new("update-progress");
        app.progress = Some(Progress::default());
        ui.frame(&mut app, WIN, 1.0, 1.0 / 60.0);
        assert!(ui.rect_of(id).is_some());
        app.trigger_action(PendingAction::UpdateSystem { include_aur: true });
        authenticate(&mut ui, &mut app, "right");
        for _ in 0..500 {
            ui.frame(&mut app, WIN, 1.0, 1.0 / 60.0);
            if app.busy.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        ui.frame(&mut app, WIN, 1.0, 1.0 / 60.0);
        assert!(app.busy.is_none() && ui.rect_of(id).is_none());
    }

    #[test]
    fn rolling_back_waits_for_a_restart() {
        use tess_store::snapshots::State;
        let mut ui = Ui::new(Theme::dark());
        let mut app = AppStore::new(true, Appearance::default(), Page::Snapshots);
        wait_loaded(&mut ui, &mut app);
        let wait = |app: &mut AppStore, ui: &mut Ui, done: &dyn Fn(&Listing) -> bool| {
            for _ in 0..200 {
                ui.frame(app, WIN, 1.0, 1.0 / 60.0);
                if matches!(&app.snapshots, Some(Ok(listing)) if done(listing)) {
                    ui.frame(app, WIN, 1.0, 1.0 / 60.0);
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("the snapshots did not change");
        };
        wait(&mut app, &mut ui, &|l| l.snapshots.len() == 3);
        click(&mut ui, &mut app, "snapshot-create");
        authenticate(&mut ui, &mut app, "right");
        wait(&mut app, &mut ui, &|l| l.snapshots.len() == 4);
        click(&mut ui, &mut app, "snapshot-details-14");
        click(&mut ui, &mut app, "snapshot-back-14");
        authenticate(&mut ui, &mut app, "right");
        wait(&mut app, &mut ui, &|l| l.state == State::Restart);
        assert!(ui.rect_of(ElementId::new("snapshot-restart")).is_some());
        assert!(ui.rect_of(ElementId::new("snapshot-create")).is_none());
        click(&mut ui, &mut app, "snapshot-back-12");
        assert!(app.busy.is_none(), "it waits for the restart");
    }

    #[test]
    fn parses_page_cli_names() {
        assert_eq!("discover".parse::<Page>(), Ok(Page::Discover));
        assert_eq!("search".parse::<Page>(), Ok(Page::Search));
        assert_eq!("installed".parse::<Page>(), Ok(Page::Installed));
        assert_eq!("updates".parse::<Page>(), Ok(Page::Updates));
        assert!("nope".parse::<Page>().is_err());
    }
}
