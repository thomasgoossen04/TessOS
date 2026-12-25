//! The Wallpaper page: a shipped picture, a live scene, a video of the catalog, a wallpaper of
//! Wallpaper Engine or a file of the owner's for every monitor or one of them, when moving wallpapers pause, the space downloads
//! take, and the icons on the desktop. `tess-wallpaper` shows what the page writes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use g1::ui::{Color, Cx, Element, Image, TextField, column, div, image, label, row};
use g1::uic::{
    Size, ThemePreset, Tone, Variant, btn, callout, current_theme, muted, progress_bar,
    search_input, segmented, select_scrolling, settings_row, settings_section, text_field,
};
use tess_ui::Appearance;
use tess_wallpaper::catalog::{self, Item, Progress};
use tess_wallpaper::config::{check_path, is_video};
use tess_wallpaper::engine::{self, Kind, Library};
use tess_wallpaper::scenes::Scene;
use tess_wallpaper::{Config, Source};

use crate::appearance::{json_escape, pick, save_setup_state, write};
use crate::view::{CONTENT_MIN, MENU_ROWS, SIDEBAR, switch};
use crate::work::{Job, Work};

/// The size pictures are held in, twice what a tile shows.
const PREVIEW: (u32, u32) = (320, 180);
/// The last is there while the plugin of Wallpaper Engine is installed.
const KINDS: [&str; 4] = ["Pictures", "Live", "Videos", "Wallpaper Engine"];
const ENGINE: usize = 3;
const RATES: [u32; 5] = [15, 24, 30, 60, 120];
const LIMITS: [u32; 6] = [1, 2, 5, 10, 20, 50];

/// The name a shipped picture's file has.
pub(crate) fn slug(preset: ThemePreset) -> String {
    preset.name().to_ascii_lowercase().replace(' ', "-")
}

struct Loaded {
    config: Config,
    monitors: Vec<String>,
    items: Vec<Item>,
    downloads: Vec<(PathBuf, u64)>,
    icons: bool,
    engine: Option<Library>,
}

/// The one download at a time.
struct Download {
    id: String,
    bytes: u64,
    /// The monitor it is for, or every one.
    target: Option<String>,
    progress: Arc<Progress>,
    job: Option<Receiver<Result<PathBuf, String>>>,
}

pub(crate) struct WallpaperPage {
    pub(crate) config: Config,
    /// What the system has or is being given; `None` until it is read.
    applied: Option<Config>,
    load: Option<Receiver<Loaded>>,
    job: Option<Receiver<Result<(), String>>>,
    error: String,
    monitors: Vec<String>,
    /// The monitor the choice is for; `None` is every monitor.
    target: Option<String>,
    target_open: bool,
    kind: usize,
    items: Vec<Item>,
    downloads: Vec<(PathBuf, u64)>,
    pub(crate) search: TextField,
    group: usize,
    group_open: bool,
    path: TextField,
    download: Option<Download>,
    /// By the file they show.
    pictures: HashMap<PathBuf, Image>,
    /// The files of the shipped pictures.
    presets: Vec<Option<PathBuf>>,
    reading: Option<Receiver<(PathBuf, Image)>>,
    icons: bool,
    icons_applied: bool,
    icons_job: Option<Receiver<Result<(), String>>>,
    rate_open: bool,
    limit_open: bool,
    /// What the owner has of Wallpaper Engine; `None` without its plugin.
    engine: Option<Library>,
    pub(crate) engine_search: TextField,
    /// The one the renderer is trying, and the monitor it is for.
    trying: Option<Trying>,
}

struct Trying {
    id: String,
    target: Option<String>,
    job: Option<Receiver<Result<(), String>>>,
}

impl WallpaperPage {
    pub(crate) fn new() -> WallpaperPage {
        WallpaperPage {
            config: Config::default(),
            applied: None,
            load: None,
            job: None,
            error: String::new(),
            monitors: Vec::new(),
            target: None,
            target_open: false,
            kind: 0,
            items: Vec::new(),
            downloads: Vec::new(),
            search: TextField::default().with_placeholder("Search videos"),
            group: 0,
            group_open: false,
            path: TextField::default().with_placeholder("/path/to/a picture or video"),
            download: None,
            pictures: HashMap::new(),
            presets: ThemePreset::ALL.into_iter().map(preset_file).collect(),
            reading: None,
            icons: false,
            icons_applied: false,
            icons_job: None,
            rate_open: false,
            limit_open: false,
            engine: None,
            engine_search: TextField::default().with_placeholder("Search your wallpapers"),
            trying: None,
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        let home = work.home.clone();
        self.load = Some(work.spawn(move || home.map_or_else(sample, |home| read(&home))));
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(loaded) = self.load.poll()
            && self.job.is_none()
        {
            if self.applied.is_none() {
                self.kind = match loaded.config.all {
                    Source::Live(_) => 1,
                    Source::File(ref path) if is_video(path) => 2,
                    Source::Engine(_) => ENGINE,
                    _ => 0,
                };
            }
            self.config = loaded.config.clone();
            self.applied = Some(loaded.config);
            self.monitors = loaded.monitors;
            self.items = loaded.items;
            self.downloads = loaded.downloads;
            self.icons = loaded.icons;
            self.icons_applied = loaded.icons;
            self.engine = loaded.engine;
            if self.engine.is_none() && self.kind == ENGINE {
                self.kind = 0;
            }
            if !work.simulated() {
                self.read_pictures(work);
            }
        }
        while let Some(Ok((file, picture))) = self.reading.as_ref().map(Receiver::try_recv) {
            self.pictures.insert(file, picture);
        }
        if let Some(result) = self.job.poll() {
            self.error = result.err().unwrap_or_default();
        }
        if let Some(result) = self.icons_job.poll() {
            self.error = result.err().unwrap_or_default();
        }
        self.poll_download(work);
        if let Some(trying) = &mut self.trying
            && let Some(result) = trying.job.poll()
        {
            let (id, target) = (trying.id.clone(), trying.target.clone());
            self.trying = None;
            match result {
                Ok(()) => self.show_on(target, Source::Engine(id)),
                Err(e) => self.error = e,
            }
        }
        if self.job.is_none() && self.applied.as_ref().is_some_and(|a| *a != self.config) {
            self.applied = Some(self.config.clone());
            // Older than the choice.
            self.load = None;
            if let Some(home) = work.home.clone() {
                let config = self.config.clone();
                self.job = Some(work.spawn(move || apply(&home, &config)));
            }
        }
        if self.icons_job.is_none() && self.icons != self.icons_applied {
            self.icons_applied = self.icons;
            if let Some(home) = work.home.clone() {
                let on = self.icons;
                self.icons_job = Some(work.spawn(move || set_icons(&home, on)));
            }
        }
    }

    /// Decodes the pictures of the tiles that aren't there yet on one thread, each shown as soon as it is there.
    fn read_pictures(&mut self, work: &Work) {
        let presets = self.presets.iter().flatten().cloned();
        let files: Vec<PathBuf> = presets
            .chain(self.items.iter().map(Item::picture))
            .chain(
                self.engine
                    .iter()
                    .flat_map(|e| &e.wallpapers)
                    .filter_map(|w| w.preview.clone()),
            )
            .filter(|file| !self.pictures.contains_key(file))
            .collect();
        if files.is_empty() {
            return;
        }
        let (send, receive) = channel();
        let waker = work.waker.clone();
        std::thread::spawn(move || {
            for file in files {
                if let Some(picture) = decode(&file) {
                    if send.send((file, picture)).is_err() {
                        return;
                    }
                    waker.wake();
                }
            }
        });
        self.reading = Some(receive);
    }

    fn poll_download(&mut self, work: &Work) {
        let Some(download) = &mut self.download else {
            return;
        };
        let result = download.job.poll();
        if download.job.is_some() {
            return;
        }
        let target = download.target.clone();
        let stopped = download.progress.stop.load(Ordering::Relaxed);
        self.download = None;
        match result {
            Some(Ok(file)) => {
                self.show_on(target, Source::File(file.clone()));
                if let Some(home) = &work.home {
                    catalog::tidy(home, &self.config, &file);
                    self.downloads = catalog::downloads(home);
                }
            }
            Some(Err(e)) if !stopped => self.error = e,
            _ => {}
        }
    }

    /// Asks for frames while something on the page moves by itself.
    pub(crate) fn animate(&self, cx: &mut Cx) {
        if self.kind == 1 {
            cx.request_redraw_after(Duration::from_millis(33));
        } else if self.download.is_some() {
            cx.request_redraw_after(Duration::from_millis(200));
        }
    }

    fn shown(&self) -> &Source {
        match &self.target {
            Some(monitor) => self.config.of(monitor),
            None => &self.config.all,
        }
    }

    fn show_on(&mut self, target: Option<String>, source: Source) {
        self.error.clear();
        // A later choice counts.
        self.trying = None;
        match target {
            Some(monitor) => {
                self.config.monitors.insert(monitor, source);
            }
            // The choice for every monitor is one for those with their own too.
            None => {
                self.config.monitors.clear();
                self.config.all = source;
            }
        }
    }

    fn show(&mut self, source: Source) {
        self.show_on(self.target.clone(), source);
    }

    /// Shows a video that is there and downloads one that isn't.
    fn choose(&mut self, item: &Item, work: &Work) {
        let home = work.home.clone().unwrap_or_default();
        let file = item.file(&home);
        if work.simulated() || file.is_file() {
            return self.show(Source::File(file));
        }
        if self.download.is_some() {
            return;
        }
        self.error.clear();
        let progress = Arc::new(Progress::default());
        let job = {
            let (item, progress) = (item.clone(), Arc::clone(&progress));
            work.spawn(move || item.download(&home, &progress))
        };
        self.download = Some(Download {
            id: item.id.clone(),
            bytes: item.bytes,
            target: self.target.clone(),
            progress,
            job: Some(job),
        });
    }

    pub(crate) fn render(&mut self, cx: &mut Cx, work: &Work, look: Appearance) -> Element {
        if self.applied.is_none() {
            return muted("Reading the wallpaper's settings…");
        }
        self.animate(cx);
        let inner = (cx.viewport().width - SIDEBAR).clamp(CONTENT_MIN, 780.0) - 56.0;
        let grid = Grid::new(inner);
        let mut page = column().gap(24.0);
        if !self.error.is_empty() {
            page = page.child(callout(
                "Could not change the wallpaper",
                &self.error,
                Tone::Danger,
            ));
        }
        let kinds = if self.engine.is_some() {
            &KINDS[..]
        } else {
            &KINDS[..ENGINE]
        };
        let kind = segmented("wallpaper-kind", kinds, self.kind);
        if let Some(picked) = kind.selected() {
            self.kind = picked;
        }
        let tiles = match self.kind {
            0 => self.presets(&grid, look),
            1 => self.scenes(&grid, look, cx.time() as f32),
            ENGINE => self.engine(&grid, work),
            _ => self.videos(&grid, work),
        };
        page.child(self.now())
            .child(column().gap(12.0).child(row().child(kind)).child(tiles))
            .child(self.own_file())
            .child(self.pausing())
            .child(self.storage(work))
            .child(settings_section(
                "Desktop icons",
                "",
                vec![settings_row(
                    "Show icons on the desktop",
                    "The files and folders of ~/Desktop. They need a graphics card with Vulkan.",
                    switch("desktop-icons", &mut self.icons),
                )],
            ))
    }

    /// The monitor the choice is for and what it shows, with the credit a video's license asks for.
    fn now(&mut self) -> Element {
        let shown = self.shown().clone();
        let item = match &shown {
            Source::File(path) => self.item_of(path).cloned(),
            _ => None,
        };
        let (title, hint) = match (&shown, &item) {
            (_, Some(item)) => (
                item.title.clone(),
                format!("{} · {}", item.credit, item.license),
            ),
            (Source::Preset(name), _) => (
                ThemePreset::ALL
                    .into_iter()
                    .find(|p| slug(*p) == *name)
                    .map_or(name.clone(), |p| p.name().to_owned()),
                "A picture that ships with TessOS.".into(),
            ),
            (Source::Live(scene), _) => (
                scene.title().to_owned(),
                "A live scene in the colors of your theme.".into(),
            ),
            (Source::Engine(id), _) => (
                self.engine
                    .iter()
                    .flat_map(|e| &e.wallpapers)
                    .find(|w| w.id == *id)
                    .map_or(id.clone(), |w| w.title.clone()),
                "From Wallpaper Engine.".into(),
            ),
            (Source::File(path), _) => (
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                path.display().to_string(),
            ),
        };
        let mut control = row().gap(8.0);
        if let Some(item) = item {
            let open = btn("Source", Variant::Secondary, Size::Sm);
            if open.clicked() {
                open_page(&item.page);
            }
            control = control.child(open);
        }
        // Only those of the Workshop have a number.
        if let Source::Engine(id) = &shown
            && id.bytes().all(|b| b.is_ascii_digit())
        {
            let open = btn("Workshop page", Variant::Secondary, Size::Sm);
            if open.clicked() {
                open_page(&format!("steam://url/CommunityFilePage/{id}"));
            }
            control = control.child(open);
        }
        let mut rows = vec![settings_row(&title, &hint, control)];
        if self.monitors.len() > 1 || !self.config.monitors.is_empty() {
            rows.insert(0, self.targets());
        }
        settings_section("On the desktop", "", rows)
    }

    fn targets(&mut self) -> Element {
        let mut names = vec!["Every monitor".to_owned()];
        names.extend(self.monitors.iter().map(|name| {
            if self.config.monitors.contains_key(name) {
                format!("{name} (its own)")
            } else {
                name.clone()
            }
        }));
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut index = self
            .target
            .as_ref()
            .and_then(|t| self.monitors.iter().position(|m| m == t))
            .map_or(0, |i| i + 1);
        let list = select_scrolling(
            "wallpaper-monitor",
            &names,
            &mut index,
            &mut self.target_open,
            MENU_ROWS,
        )
        .width(180.0);
        if list.changed() {
            self.target = index.checked_sub(1).map(|i| self.monitors[i].clone());
        }
        let mut control = row().gap(8.0).align_center();
        if let Some(monitor) = &self.target
            && self.config.monitors.contains_key(monitor)
        {
            let same = btn("Same as the others", Variant::Ghost, Size::Sm);
            if same.clicked() {
                self.config.monitors.remove(monitor);
            }
            control = control.child(same);
        }
        settings_row(
            "Monitor",
            "A choice for every monitor replaces those of single ones.",
            control.child(list),
        )
    }

    fn item_of(&self, path: &Path) -> Option<&Item> {
        let stem = path.file_stem()?.to_str()?;
        let ours = path
            .parent()
            .is_some_and(|p| p.ends_with("tessos/wallpapers"));
        self.items.iter().find(|item| ours && item.id == stem)
    }

    fn presets(&mut self, grid: &Grid, look: Appearance) -> Element {
        let shown = self.shown().clone();
        let mut tiles = Vec::new();
        for (preset, file) in ThemePreset::ALL.into_iter().zip(&self.presets.clone()) {
            let name = slug(preset);
            let colors = Appearance { preset, ..look }.theme().colors();
            let picture = file.as_ref().and_then(|file| self.pictures.get(file));
            let source = Source::Preset(name.clone());
            let tile = grid.tile(
                &format!("wallpaper {name}"),
                shown == source,
                grid.picture(picture, colors.accent),
                preset.name(),
            );
            if tile.clicked() {
                self.show(source);
            }
            tiles.push(tile);
        }
        grid.lay_out(tiles)
    }

    fn scenes(&mut self, grid: &Grid, look: Appearance, seconds: f32) -> Element {
        let shown = self.shown().clone();
        let colors = look.theme().colors();
        let mut tiles = Vec::new();
        for scene in Scene::ALL {
            let source = Source::Live(scene);
            let picture = scene
                .draw(&colors, 40.0 + seconds)
                .size(grid.width, grid.height)
                .rounded(6.0);
            let tile = grid.tile(
                &format!("wallpaper-live {}", scene.slug()),
                shown == source,
                picture,
                scene.title(),
            );
            if tile.clicked() {
                self.show(source);
            }
            tiles.push(tile);
        }
        grid.lay_out(tiles)
    }

    fn videos(&mut self, grid: &Grid, work: &Work) -> Element {
        if self.items.is_empty() {
            return muted("The list of videos is missing. Reinstall the package tess-wallpaper.");
        }
        let mut groups: Vec<&str> = vec!["Everything"];
        for item in &self.items {
            if !groups.contains(&item.group.as_str()) {
                groups.push(&item.group);
            }
        }
        let list = select_scrolling(
            "wallpaper-group",
            &groups,
            &mut self.group,
            &mut self.group_open,
            MENU_ROWS,
        )
        .width(150.0);
        let group = groups.get(self.group).copied().unwrap_or_default();
        let group = (self.group > 0).then(|| group.to_owned());
        let query = self.search.text.trim().to_owned();
        let found: Vec<Item> = self
            .items
            .iter()
            .filter(|item| group.as_ref().is_none_or(|g| *g == item.group) && item.matches(&query))
            .cloned()
            .collect();
        let search = search_input("wallpaper-search", &mut self.search, "").grow(1.0);
        let bar = row().gap(8.0).align_center().child(search).child(list);
        let body = if found.is_empty() {
            muted("No videos match.")
        } else {
            let tiles = found
                .iter()
                .map(|item| self.video(grid, item, work))
                .collect();
            grid.lay_out(tiles)
        };
        column().gap(12.0).child(bar).child(body).child(muted(
            "A video is downloaded from its publisher when you pick it, then plays from this \
                 computer.",
        ))
    }

    fn video(&mut self, grid: &Grid, item: &Item, work: &Work) -> Element {
        let shown = matches!(self.shown(), Source::File(path)
            if self.item_of(path).is_some_and(|on| on.id == item.id));
        let here = self
            .downloads
            .iter()
            .any(|(file, _)| file.file_stem().is_some_and(|s| *s == *item.id));
        let line = if here {
            "Downloaded".to_owned()
        } else {
            format!("{} · {}", quality(item.width), megabytes(item.bytes))
        };
        let picture = grid.picture(
            self.pictures.get(&item.picture()),
            current_theme().palette.field,
        );
        let coming = self.download.as_ref().filter(|d| d.id == item.id);
        let mut content = column().gap(4.0).child(picture).child(
            label(item.title.as_str())
                .text_size(12.0)
                .width(grid.width)
                .truncate(),
        );
        let mut stop = false;
        if let Some(download) = coming {
            let done = download.progress.done.load(Ordering::Relaxed);
            content = content.child(
                progress_bar(done as f32 / download.bytes as f32, Tone::Accent).width(grid.width),
            );
        } else {
            content = content.child(
                label(line)
                    .text_size(11.0)
                    .text_color(current_theme().palette.muted),
            );
        }
        let tile = grid.frame(&format!("wallpaper-video {}", item.id), shown, content);
        if tile.clicked() {
            if let Some(download) = &self.download
                && download.id == item.id
            {
                stop = true;
            } else {
                self.choose(item, work);
            }
        }
        if stop && let Some(download) = &self.download {
            download.progress.stop.store(true, Ordering::Relaxed);
        }
        tile
    }

    fn engine(&mut self, grid: &Grid, work: &Work) -> Element {
        let Some(library) = self.engine.clone() else {
            return column();
        };
        let again = btn("Refresh", Variant::Ghost, Size::Sm);
        if again.clicked() {
            self.refresh(work);
        }
        if !library.installed {
            let steam = btn("Open in Steam", Variant::Primary, Size::Sm);
            if steam.clicked() {
                open_page(&format!("steam://store/{}", engine::APP));
            }
            return column()
                .gap(12.0)
                .child(muted(
                    "Wallpaper Engine is not installed. Get it on Steam and install it there; it \
                     doesn't have to run.",
                ))
                .child(row().gap(8.0).child(steam).child(again));
        }
        let workshop = btn("Workshop", Variant::Secondary, Size::Sm);
        if workshop.clicked() {
            open_page(&format!("steam://url/SteamWorkshopPage/{}", engine::APP));
        }
        let query = self.engine_search.text.to_lowercase();
        let found = library.wallpapers.iter().filter(|w| {
            let title = w.title.to_lowercase();
            query.split_whitespace().all(|word| title.contains(word))
        });
        let shown = self.shown().clone();
        let mut picked = None;
        let mut tiles = Vec::new();
        for wallpaper in found {
            let picture = wallpaper.preview.as_ref();
            let line = if self.trying.as_ref().is_some_and(|t| t.id == wallpaper.id) {
                "Trying it…"
            } else if wallpaper.kind == Kind::Video {
                "Video"
            } else {
                "Scene"
            };
            let content = column()
                .gap(4.0)
                .child(grid.picture(
                    picture.and_then(|file| self.pictures.get(file)),
                    current_theme().palette.field,
                ))
                .child(
                    label(wallpaper.title.as_str())
                        .text_size(12.0)
                        .width(grid.width)
                        .truncate(),
                )
                .child(
                    label(line)
                        .text_size(11.0)
                        .text_color(current_theme().palette.muted),
                );
            let active = matches!(&shown, Source::Engine(id) if *id == wallpaper.id);
            let tile = grid.frame(
                &format!("wallpaper-engine {}", wallpaper.id),
                active,
                content,
            );
            if tile.clicked() {
                picked = Some(wallpaper.clone());
            }
            tiles.push(tile);
        }
        if let Some(wallpaper) = picked {
            self.error.clear();
            self.trying = Some(Trying {
                id: wallpaper.id.clone(),
                target: self.target.clone(),
                job: Some(if work.simulated() {
                    work.spawn(|| Ok(()))
                } else {
                    work.spawn(move || wallpaper.check())
                }),
            });
        }
        let search = search_input("wallpaper-engine-search", &mut self.engine_search, "").grow(1.0);
        let bar = row()
            .gap(8.0)
            .align_center()
            .child(search)
            .child(workshop)
            .child(again);
        let mut page = column().gap(12.0).child(bar);
        page = page.child(if !tiles.is_empty() {
            grid.lay_out(tiles)
        } else if library.wallpapers.is_empty() {
            muted("Nothing here yet. Subscribe to wallpapers in the Workshop.")
        } else {
            muted("No wallpapers match.")
        });
        let left_out = match library.left_out {
            0 => String::new(),
            1 => " One is left out, since web pages and programs can't be shown.".into(),
            n => format!(" {n} are left out, since web pages and programs can't be shown."),
        };
        page.child(muted(&format!(
            "What you subscribe to in the Workshop is here once Steam has downloaded it.{left_out}"
        )))
    }

    fn own_file(&mut self) -> Element {
        let input = text_field(&mut self.path).width(250.0);
        let use_it = btn("Use", Variant::Secondary, Size::Sm);
        if use_it.clicked() {
            let checked = check_path(self.path.text.trim()).and_then(|path| {
                if path.is_file() {
                    Ok(path)
                } else {
                    Err("There is no such file.".into())
                }
            });
            match checked {
                Ok(path) => self.show(Source::File(path)),
                Err(e) => self.error = e,
            }
        }
        settings_section(
            "Your own",
            "",
            vec![settings_row(
                "A file",
                "A picture (PNG, JPEG, WebP) or a video (MP4, WebM, MKV, MOV, GIF).",
                row().gap(8.0).align_center().child(input).child(use_it),
            )],
        )
    }

    fn pausing(&mut self) -> Element {
        let rates = RATES.map(|rate| format!("{rate} a second"));
        let mut names: Vec<&str> = rates.iter().map(String::as_str).collect();
        let own = format!("{} a second", self.config.fps);
        let mut index = RATES
            .iter()
            .position(|rate| *rate == self.config.fps)
            .unwrap_or_else(|| {
                names.push(&own);
                names.len() - 1
            });
        let rate = select_scrolling(
            "wallpaper-fps",
            &names,
            &mut index,
            &mut self.rate_open,
            MENU_ROWS,
        )
        .width(150.0);
        if rate.changed()
            && let Some(rate) = RATES.get(index)
        {
            self.config.fps = *rate;
        }
        settings_section(
            "Live wallpapers and videos",
            "They always pause while the screen is locked or off.",
            vec![
                settings_row(
                    "Pause behind windows",
                    "While a window covers the monitor, so nobody can see them.",
                    switch("wallpaper-covered", &mut self.config.pause_covered),
                ),
                settings_row(
                    "Pause during games",
                    "Leaves the whole graphics card to a full-screen game, on every monitor.",
                    switch("wallpaper-games", &mut self.config.pause_games),
                ),
                settings_row(
                    "Pause on battery",
                    "Saves power while the charger is out.",
                    switch("wallpaper-battery", &mut self.config.pause_battery),
                ),
                settings_row(
                    "Frames of live scenes",
                    "More is smoother and takes more power. Videos have their own.",
                    rate,
                ),
            ],
        )
    }

    fn storage(&mut self, work: &Work) -> Element {
        let limits = LIMITS.map(|gb| format!("{gb} GB"));
        let mut names: Vec<&str> = limits.iter().map(String::as_str).collect();
        let own = format!("{} GB", self.config.keep_gb);
        let mut index = LIMITS
            .iter()
            .position(|gb| *gb == self.config.keep_gb)
            .unwrap_or_else(|| {
                names.push(&own);
                names.len() - 1
            });
        let limit = select_scrolling(
            "wallpaper-limit",
            &names,
            &mut index,
            &mut self.limit_open,
            MENU_ROWS,
        )
        .width(110.0);
        if limit.changed()
            && let Some(gb) = LIMITS.get(index)
        {
            self.config.keep_gb = *gb;
        }
        let used: u64 = self.downloads.iter().map(|(_, bytes)| bytes).sum();
        let mut rows = vec![settings_row(
            "Space for downloads",
            &format!(
                "{} in use. Over the limit the oldest go, never one that is on a monitor.",
                megabytes(used)
            ),
            limit,
        )];
        let mut gone = None;
        for (i, (file, bytes)) in self.downloads.iter().enumerate() {
            let title = self.item_of(file).map_or_else(
                || {
                    file.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                },
                |item| item.title.clone(),
            );
            let control = if self.config.shows(file) {
                muted("In use")
            } else {
                let remove = btn("Remove", Variant::Ghost, Size::Sm);
                if remove.clicked() {
                    gone = Some(i);
                }
                remove
            };
            rows.push(settings_row(&title, &megabytes(*bytes), control));
        }
        if let Some(i) = gone {
            let (file, _) = self.downloads.remove(i);
            if !work.simulated()
                && let Err(e) = std::fs::remove_file(&file)
            {
                self.error = format!("can't remove {}: {e}", file.display());
            }
        }
        settings_section("Downloaded videos", "", rows)
    }
}

/// Tiles side by side, as many as fit.
struct Grid {
    columns: usize,
    /// The size of a tile's picture.
    width: f32,
    height: f32,
}

const GAP: f32 = 8.0;
/// Around a tile's picture: its padding and border.
const FRAME: f32 = 16.0;

impl Grid {
    fn new(inner: f32) -> Grid {
        let columns = if inner < 600.0 { 3 } else { 4 };
        let tile = (inner - GAP * (columns - 1) as f32) / columns as f32;
        let width = (tile - FRAME).floor();
        Grid {
            columns,
            width,
            height: (width * 9.0 / 16.0).floor(),
        }
    }

    fn picture(&self, picture: Option<&Image>, empty: Color) -> Element {
        picture
            .map_or_else(|| div().background(empty), image)
            .size(self.width, self.height)
            .rounded(6.0)
    }

    fn frame(&self, key: &str, active: bool, content: Element) -> Element {
        pick(key, active, content)
            .padding(6.0)
            .width(self.width + FRAME)
            .shrink(0.0)
    }

    fn tile(&self, key: &str, active: bool, picture: Element, name: &str) -> Element {
        let content = column()
            .gap(4.0)
            .child(picture)
            .child(label(name).text_size(12.0));
        self.frame(key, active, content)
    }

    fn lay_out(&self, tiles: Vec<Element>) -> Element {
        let mut all = column().gap(GAP);
        let mut line = row().gap(GAP);
        let count = tiles.len();
        for (i, tile) in tiles.into_iter().enumerate() {
            line = line.child(tile);
            if i % self.columns == self.columns - 1 || i + 1 == count {
                all = all.child(std::mem::replace(&mut line, row().gap(GAP)));
            }
        }
        all
    }
}

fn quality(width: u32) -> &'static str {
    match width {
        3840.. => "4K",
        2560.. => "1440p",
        _ => "1080p",
    }
}

fn megabytes(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else {
        format!("{} MB", bytes.div_ceil(1_000_000))
    }
}

fn open_page(page: &str) {
    let child = Command::new("xdg-open")
        .arg(page)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut child) = child {
        std::thread::spawn(move || child.wait());
    }
}

fn preset_file(preset: ThemePreset) -> Option<PathBuf> {
    Source::Preset(slug(preset)).file()
}

/// `file` in the size of [`PREVIEW`]. ImageMagick is told the format, so a file can't pass for one
/// of its scripts.
fn decode(file: &Path) -> Option<Image> {
    let format = match file.extension()?.to_str()? {
        "jpg" | "jpeg" => "jpeg",
        "png" => "png",
        "webp" => "webp",
        "gif" => "gif",
        _ => return None,
    };
    let (width, height) = PREVIEW;
    let size = format!("{width}x{height}");
    let out = Command::new("magick")
        // The first picture of one that moves.
        .arg(format!("{format}:{}[0]", file.display()))
        .args(["-resize", &format!("{size}^"), "-gravity", "center"])
        .args(["-extent", &size, "-depth", "8", "rgba:-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    (out.stdout.len() == (width * height * 4) as usize)
        .then(|| Image::from_rgba(width, height, out.stdout))
}

#[derive(g1::llm::DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Monitor {
    name: String,
}

pub(crate) fn monitors() -> Vec<String> {
    use g1::llm::DeJson;

    crate::hypr::request("j/monitors")
        .ok()
        .and_then(|json| Vec::<Monitor>::deserialize_json(&json).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|m| m.name)
        .collect()
}

fn shell_conf(home: &Path) -> PathBuf {
    home.join(".config/tessos/shell.conf")
}

fn read(home: &Path) -> Loaded {
    let shell = std::fs::read_to_string(shell_conf(home)).unwrap_or_default();
    Loaded {
        config: Config::load(home),
        monitors: monitors(),
        items: catalog::load().unwrap_or_default(),
        downloads: catalog::downloads(home),
        icons: tess_bar::shell_shows(&shell, tess_bar::DESKTOP_ICONS),
        engine: engine::available().then(|| engine::library(home)),
    }
}

fn sample() -> Loaded {
    const CATALOG: &str = include_str!("../../../assets/live-wallpapers/catalog.json");
    let items = catalog::parse(CATALOG).unwrap_or_default();
    let downloads = items
        .iter()
        .take(2)
        .map(|item| (item.file(Path::new("")), item.bytes))
        .collect();
    Loaded {
        config: Config::default(),
        monitors: vec!["DP-1".into(), "HDMI-A-1".into()],
        items,
        downloads,
        icons: true,
        engine: Some(Library {
            installed: true,
            wallpapers: [
                ("beach", "Beach", Kind::Scene),
                ("1155502386", "Night Sea", Kind::Video),
            ]
            .map(|(id, title, kind)| engine::Wallpaper {
                id: id.into(),
                title: title.into(),
                kind,
                folder: PathBuf::new(),
                file: PathBuf::new(),
                preview: None,
                assets: PathBuf::new(),
            })
            .into(),
            left_out: 1,
        }),
    }
}

/// Saves `config` and has the service show it. Desktop setup starts from the picture it holds.
fn apply(home: &Path, config: &Config) -> Result<(), String> {
    config.save(home)?;
    let picture = match &config.all {
        Source::Preset(name) => Some((name.as_str(), String::new())),
        Source::File(path) if !is_video(path) => Some(("glass", path.display().to_string())),
        _ => None,
    };
    if let Some((preset, picture)) = picture {
        save_setup_state(
            home,
            &[
                ("wallpaper", json_escape(preset)),
                ("picture", json_escape(&picture)),
            ],
        )?;
    }
    tess_wallpaper::start()
}

fn set_icons(home: &Path, on: bool) -> Result<(), String> {
    let path = shell_conf(home);
    let text = match std::fs::read_to_string(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(format!("can't read {}: {e}", path.display()));
        }
        text => text.unwrap_or_default(),
    };
    write(&path, &tess_bar::set_desktop_icons(&text, on))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> WallpaperPage {
        let mut page = WallpaperPage::new();
        let work = Work {
            home: None,
            waker: Default::default(),
        };
        page.refresh(&work);
        while page.applied.is_none() {
            page.poll(&work);
            std::thread::yield_now();
        }
        page
    }

    #[test]
    fn one_monitor_gets_its_own_and_all_take_it_back() {
        let mut page = page();
        page.target = Some("DP-1".into());
        page.show(Source::Live(Scene::Rain));
        assert_eq!(page.config.of("DP-1"), &Source::Live(Scene::Rain));
        assert_eq!(page.config.of("HDMI-A-1"), &Source::default());
        page.target = None;
        page.show(Source::Live(Scene::Waves));
        assert_eq!(page.config.of("DP-1"), &Source::Live(Scene::Waves));
    }

    #[test]
    fn a_download_is_known_by_its_place_and_name() {
        let page = page();
        let item = page.items.first().expect("a video").clone();
        let file = item.file(Path::new("/home/me"));
        assert_eq!(page.item_of(&file).map(|i| &i.id), Some(&item.id));
        let other = Path::new("/home/me/Videos").join(file.file_name().expect("a name"));
        assert!(page.item_of(&other).is_none());
    }

    #[test]
    fn a_choice_reaches_the_config_and_desktop_setup() {
        let home = std::env::temp_dir().join(format!("tess-settings-wall-{}", std::process::id()));
        let state = home.join(".local/state/tessos/completed.json");
        write(
            &state,
            r#"{"page":7,"wallpaper":"dusk","picture":"","layout":1}"#,
        )
        .expect("state");
        let mut config = Config::load(&home);
        assert_eq!(config.all, Source::Preset("dusk".into()));
        config.all = Source::File("/home/me/my \"wall\".png".into());
        // Starting the service fails where it isn't installed.
        let _ = apply(&home, &config);
        assert_eq!(Config::load(&home), config);
        let saved = std::fs::read_to_string(&state).expect("state");
        assert!(saved.contains(r#""picture":"/home/me/my \"wall\".png","layout":1"#));
        set_icons(&home, true).expect("icons");
        assert!(read(&home).icons);
        set_icons(&home, false).expect("icons");
        assert!(!read(&home).icons);
        std::fs::remove_dir_all(&home).expect("clean");
    }

    #[test]
    fn the_tiles_fit_the_page() {
        for inner in [CONTENT_MIN - 56.0, 599.0, 600.0, 724.0] {
            let grid = Grid::new(inner);
            let columns = grid.columns as f32;
            assert!(columns * (grid.width + FRAME) + (columns - 1.0) * GAP <= inner);
        }
    }
}
