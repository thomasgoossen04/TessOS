//! The Wallpaper page: a shipped picture, a live scene, a video of the catalog, a wallpaper of
//! Wallpaper Engine or a file of the owner's for every monitor or one of them, how moving wallpapers
//! play and when they pause, what can be changed of a scene, the space downloads take, and the icons on
//! the desktop. `tess-wallpaper` shows what the page writes.

use crate::words::in_language;
use g1::uic::tr;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use g1::ui::{Color, Cx, Element, Image, TextField, column, div, image, label, row};
use g1::uic::{
    Size, ThemePreset, Tone, Variant, btn, callout, current_theme, muted, progress_bar,
    search_input, segmented, select_scrolling, settings_row, settings_section, slider, text_field,
};
use tess_files::picker::{self, Filter, Request};
use tess_ui::Appearance;
use tess_wallpaper::catalog::{self, Item, Progress};
use tess_wallpaper::config::{IMAGES, Playback, Scaling, VIDEOS, check_path, is_video};
use tess_wallpaper::engine::{self, Control, Kind, Library, Property};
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
const RATES: [u32; 10] = [10, 15, 24, 30, 45, 60, 75, 120, 144, 240];
const SPEEDS: [u32; 8] = [25, 50, 75, 100, 125, 150, 200, 400];
const VOLUMES: [u32; 6] = [0, 10, 25, 50, 75, 100];
const RESOLUTIONS: [u32; 5] = [25, 50, 75, 100, 200];
const LIMITS: [u32; 6] = [1, 2, 5, 10, 20, 50];
/// How long how wallpapers play has to stay the same before it is saved, since a scene starts anew then.
const SETTLE: Duration = Duration::from_millis(500);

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
    /// The file dialog, and the monitor the file is for.
    picking: Option<(Option<String>, Option<Receiver<Picked>>)>,
    download: Option<Download>,
    /// By the file they show.
    pictures: HashMap<PathBuf, Image>,
    /// The files of the shipped pictures.
    presets: Vec<Option<PathBuf>>,
    reading: Option<Receiver<(PathBuf, Image)>>,
    icons: bool,
    icons_applied: bool,
    icons_job: Option<Receiver<Result<(), String>>>,
    /// The id of the list that is open.
    menu: Option<String>,
    /// A choice that isn't saved, and since when it is the same.
    settling: Option<(Config, Instant)>,
    /// What can be changed of the scene that is shown, by its id.
    properties: Option<(String, Vec<Property>)>,
    properties_job: Option<Receiver<(String, Vec<Property>)>>,
    /// The fields of its colors, and what each last held.
    colors: HashMap<String, (TextField, String)>,
    /// What the owner has of Wallpaper Engine; `None` without its plugin.
    pub(crate) engine: Option<Library>,
    pub(crate) engine_search: TextField,
    /// The one the renderer is trying, and the monitor it is for.
    trying: Option<Trying>,
}

type Picked = Result<Option<PathBuf>, String>;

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
            search: TextField::default(),
            group: 0,
            group_open: false,
            picking: None,
            download: None,
            pictures: HashMap::new(),
            presets: ThemePreset::ALL.into_iter().map(preset_file).collect(),
            reading: None,
            icons: false,
            icons_applied: false,
            icons_job: None,
            menu: None,
            settling: None,
            properties: None,
            properties_job: None,
            colors: HashMap::new(),
            engine: None,
            engine_search: TextField::default(),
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
        if let Some((target, job)) = &mut self.picking
            && let Some(result) = job.poll()
        {
            let target = target.take();
            self.picking = None;
            self.picked(target, result);
        }
        if self.picking.as_ref().is_some_and(|(_, job)| job.is_none()) {
            self.picking = None;
        }
        self.read_properties(work);
        if self.job.is_none() && self.settled() {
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

    /// Whether there is a choice to save.
    fn settled(&mut self) -> bool {
        let Some(applied) = self.applied.as_ref().filter(|a| **a != self.config) else {
            self.settling = None;
            return false;
        };
        let at_once = applied.playback == self.config.playback
            && applied.properties == self.config.properties;
        if at_once {
            return true;
        }
        match &self.settling {
            Some((config, since)) if *config == self.config => since.elapsed() >= SETTLE,
            _ => {
                self.settling = Some((self.config.clone(), Instant::now()));
                false
            }
        }
    }

    fn picked(&mut self, target: Option<String>, result: Picked) {
        let checked = match result {
            Ok(None) => return,
            Ok(Some(file)) => file
                .to_str()
                .ok_or_else(|| tr!("The name of the file can't be read."))
                .and_then(check_path),
            Err(e) => Err(e),
        };
        match checked {
            Ok(file) => self.show_on(target, Source::File(file)),
            Err(e) => self.error = e,
        }
    }

    /// Reads what can be changed of the scene that is shown, once for each.
    fn read_properties(&mut self, work: &Work) {
        if let Some(read) = self.properties_job.poll() {
            self.properties = Some(read);
            self.colors.clear();
        }
        let Source::Engine(id) = self.shown() else {
            return;
        };
        let known = self.properties.as_ref().is_some_and(|(of, _)| of == id);
        if known || self.properties_job.is_some() {
            return;
        }
        let library = self.engine.iter().flat_map(|e| &e.wallpapers);
        let Some(wallpaper) = library.clone().find(|w| w.id == *id).cloned() else {
            return;
        };
        let simulated = work.simulated();
        self.properties_job = Some(work.spawn(move || {
            let properties = if simulated {
                sample_properties()
            } else {
                wallpaper.properties(&wallpaper.words())
            };
            (wallpaper.id, properties)
        }));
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
        if self.settling.is_some() {
            cx.request_redraw_after(Duration::from_millis(100));
        }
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
            return muted(&tr!("Reading the wallpaper's settings…"));
        }
        self.animate(cx);
        let inner = (cx.viewport().width - SIDEBAR).clamp(CONTENT_MIN, 780.0) - 56.0;
        let grid = Grid::new(inner);
        let mut page = column().gap(24.0);
        if !self.error.is_empty() {
            page = page.child(callout(
                &tr!("Could not change the wallpaper"),
                &self.error,
                Tone::Danger,
            ));
        }
        let kinds = if self.engine.is_some() {
            &KINDS[..]
        } else {
            &KINDS[..ENGINE]
        };
        let kind = segmented(
            "wallpaper-kind",
            &kinds
                .iter()
                .map(|kind| in_language(kind))
                .collect::<Vec<_>>()
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            self.kind,
        );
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
            .child(self.own_file(work))
            .children(self.changes())
            .child(self.playing())
            .children(self.engine.is_some().then(|| self.scenes_of_engine()))
            .child(self.pausing())
            .child(self.storage(work))
            .child(settings_section(
                &tr!("Desktop icons"),
                "",
                vec![settings_row(
                    &tr!("Show icons on the desktop"),
                    &tr!(
                        "The files and folders of ~/Desktop. They need a graphics card with Vulkan."
                    ),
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
                tr!("A picture that ships with TessOS."),
            ),
            (Source::Live(scene), _) => (
                scene.title().to_owned(),
                tr!("A live scene in the colors of your theme."),
            ),
            (Source::Engine(id), _) => (
                self.engine
                    .iter()
                    .flat_map(|e| &e.wallpapers)
                    .find(|w| w.id == *id)
                    .map_or(id.clone(), |w| w.title.clone()),
                tr!("From Wallpaper Engine."),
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
            let open = btn(&tr!("Source"), Variant::Secondary, Size::Sm);
            if open.clicked() {
                open_page(&item.page);
            }
            control = control.child(open);
        }
        // Only those of the Workshop have a number.
        if let Source::Engine(id) = &shown
            && id.bytes().all(|b| b.is_ascii_digit())
        {
            let open = btn(&tr!("Workshop page"), Variant::Secondary, Size::Sm);
            if open.clicked() {
                open_page(&format!("steam://url/CommunityFilePage/{id}"));
            }
            control = control.child(open);
        }
        let mut rows = vec![settings_row(&title, &hint, control)];
        if self.monitors.len() > 1 || !self.config.monitors.is_empty() {
            rows.insert(0, self.targets());
        }
        settings_section(&tr!("On the desktop"), "", rows)
    }

    fn targets(&mut self) -> Element {
        let mut names = vec![tr!("Every monitor")];
        names.extend(self.monitors.iter().map(|name| {
            if self.config.monitors.contains_key(name) {
                tr!("{name} (its own)", name = name)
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
            let same = btn(&tr!("Same as the others"), Variant::Ghost, Size::Sm);
            if same.clicked() {
                self.config.monitors.remove(monitor);
            }
            control = control.child(same);
        }
        settings_row(
            &tr!("Monitor"),
            &tr!("A choice for every monitor replaces those of single ones."),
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
            return muted(&tr!(
                "The list of videos is missing. Reinstall the package tess-wallpaper."
            ));
        }
        let everything = tr!("Everything");
        let mut groups: Vec<&str> = vec![&everything];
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
        self.search.placeholder = tr!("Search videos");
        let search = search_input("wallpaper-search", &mut self.search, "").grow(1.0);
        let bar = row().gap(8.0).align_center().child(search).child(list);
        let body = if found.is_empty() {
            muted(&tr!("No videos match."))
        } else {
            let tiles = found
                .iter()
                .map(|item| self.video(grid, item, work))
                .collect();
            grid.lay_out(tiles)
        };
        column().gap(12.0).child(bar).child(body).child(muted(&tr!(
            "A video is downloaded from its publisher when you pick it, then plays from this \
                 computer."
        )))
    }

    fn video(&mut self, grid: &Grid, item: &Item, work: &Work) -> Element {
        let shown = matches!(self.shown(), Source::File(path)
            if self.item_of(path).is_some_and(|on| on.id == item.id));
        let here = self
            .downloads
            .iter()
            .any(|(file, _)| file.file_stem().is_some_and(|s| *s == *item.id));
        let line = if here {
            tr!("Downloaded")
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
        let again = btn(&tr!("Refresh"), Variant::Ghost, Size::Sm);
        if again.clicked() {
            self.refresh(work);
        }
        if !library.installed {
            let steam = btn(&tr!("Open in Steam"), Variant::Primary, Size::Sm);
            if steam.clicked() {
                open_page(&format!("steam://store/{}", engine::APP));
            }
            return column()
                .gap(12.0)
                .child(muted(&tr!(
                    "Wallpaper Engine is not installed. Get it on Steam and install it there; it \
                     doesn't have to run."
                )))
                .child(row().gap(8.0).child(steam).child(again));
        }
        let workshop = btn(&tr!("Workshop"), Variant::Secondary, Size::Sm);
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
                tr!("Trying it…")
            } else if wallpaper.kind == Kind::Video {
                tr!("Video")
            } else {
                tr!("Scene")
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
        self.engine_search.placeholder = tr!("Search your wallpapers");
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
            muted(&tr!(
                "Nothing here yet. Subscribe to wallpapers in the Workshop."
            ))
        } else {
            muted(&tr!("No wallpapers match."))
        });
        let left_out = match library.left_out {
            0 => String::new(),
            1 => " One is left out, since web pages and programs can't be shown.".into(),
            n => format!(" {n} are left out, since web pages and programs can't be shown."),
        };
        page.child(muted(&tr!(
            "What you subscribe to in the Workshop is here once Steam has downloaded it.{left_out}",
            left_out = left_out
        )))
    }

    fn own_file(&mut self, work: &Work) -> Element {
        let choose = btn(&tr!("Choose file…"), Variant::Secondary, Size::Sm).id("wallpaper-file");
        if choose.clicked() && self.picking.is_none() && !work.simulated() {
            self.error.clear();
            let job = work.spawn(|| {
                let globs = |known: &[&str]| known.iter().map(|e| format!("*.{e}")).collect();
                let filter = |name: &str, known: &[&str]| Filter {
                    name: name.into(),
                    globs: globs(known),
                    mimes: Vec::new(),
                };
                picker::pick_file(&Request {
                    title: tr!("Choose a wallpaper"),
                    accept: tr!("Use"),
                    filters: vec![
                        filter(
                            &tr!("Pictures and videos"),
                            &[&IMAGES[..], &VIDEOS[..]].concat(),
                        ),
                        filter(&tr!("Pictures"), &IMAGES),
                        filter(&tr!("Videos"), &VIDEOS),
                    ],
                    ..Request::default()
                })
            });
            self.picking = Some((self.target.clone(), Some(job)));
        }
        settings_section(
            &tr!("Your own"),
            "",
            vec![settings_row(
                &tr!("A file"),
                &tr!("A picture (PNG, JPEG, WebP) or a video (MP4, WebM, MKV, MOV, GIF)."),
                choose,
            )],
        )
    }

    /// What the author of the scene that is shown lets an owner change.
    fn changes(&mut self) -> Option<Element> {
        let Source::Engine(id) = self.shown().clone() else {
            return None;
        };
        let (_, properties) = self.properties.clone().filter(|(of, _)| *of == id)?;
        if properties.is_empty() {
            return None;
        }
        let mut rows = Vec::new();
        for property in &properties {
            let before = property.now(self.config.properties.get(&id)).to_owned();
            let now = self.control(property, &before);
            let (now, control) = now;
            if now != before && property.takes(&now) {
                let changes = self.config.properties.entry(id.clone()).or_default();
                changes.insert(property.name.clone(), now);
                changes.retain(|name, value| *name != property.name || *value != property.value);
            }
            rows.push(settings_row(&property.label, "", control));
        }
        let reset = btn(&tr!("Reset"), Variant::Ghost, Size::Sm).id("wallpaper-property-reset");
        if reset.clicked() {
            self.config.properties.remove(&id);
            self.colors.clear();
        }
        rows.push(settings_row(
            &tr!("As the author made it"),
            &tr!("Undoes the changes above."),
            reset,
        ));
        self.config
            .properties
            .retain(|_, changes| !changes.is_empty());
        Some(settings_section(
            &tr!("This wallpaper"),
            &tr!("What its author lets you change."),
            rows,
        ))
    }

    /// The control of `property`, and what it is set to after this frame.
    fn control(&mut self, property: &Property, now: &str) -> (String, Element) {
        let key = format!("wallpaper-property {}", property.name);
        let muted_text = |text: String| {
            label(text)
                .text_size(13.0)
                .text_color(current_theme().palette.muted)
        };
        match &property.control {
            Control::Switch => {
                let mut on = now == "true";
                let control = switch(&key, &mut on);
                (on.to_string(), control)
            }
            Control::Slider { min, max, step } => {
                let mut value = now.parse().unwrap_or(*min);
                let bar = slider(&key, &mut value, *min, *max).width(200.0);
                let text = if bar.changed() {
                    snap(value, *min, *max, *step)
                } else {
                    now.to_owned()
                };
                let shown = muted_text(text.clone()).width(48.0);
                (text, row().gap(10.0).align_center().child(bar).child(shown))
            }
            Control::Choice(options) => {
                let mut index = options.iter().position(|(_, v)| v == now).unwrap_or(0);
                let names: Vec<&str> = options.iter().map(|(name, _)| name.as_str()).collect();
                let list = menu(&mut self.menu, &key, &names, &mut index);
                let value = options.get(index).filter(|_| list.changed());
                (value.map_or(now, |(_, v)| v).to_owned(), list)
            }
            Control::Color => {
                let [r, g, b] = engine::color(now).unwrap_or_default();
                let shown = Color::rgb(r, g, b);
                let (field, last) = self.colors.entry(property.name.clone()).or_insert_with(|| {
                    let text = shown.to_hex();
                    (TextField::new(text.clone()), text)
                });
                let mut value = now.to_owned();
                if field.text != *last {
                    last.clone_from(&field.text);
                    if let Some(color) = from_hex(&field.text) {
                        value = engine::color_text(color);
                    }
                }
                let swatch = div().size(24.0, 24.0).rounded(6.0).background(shown);
                let control = row()
                    .gap(8.0)
                    .align_center()
                    .child(swatch)
                    .child(text_field(field).width(110.0));
                (value, control)
            }
        }
    }

    fn playing(&mut self) -> Element {
        let play = &mut self.config.playback;
        let open = &mut self.menu;
        let percent = |n: u32| format!("{n}%");
        let rate = number_menu(open, "wallpaper-fps", &RATES, &mut play.fps, |n| {
            tr!("{n} a second", n = n)
        });
        let speed = number_menu(open, "wallpaper-speed", &SPEEDS, &mut play.speed, percent);
        let volume = number_menu(open, "wallpaper-volume", &VOLUMES, &mut play.volume, |n| {
            if n == 0 { tr!("Off") } else { percent(n) }
        });
        let mut index = Scaling::ALL
            .iter()
            .position(|s| *s == play.scaling)
            .unwrap_or(0);
        let names = [tr!("Fill"), tr!("Fit"), tr!("Stretch")];
        let scaling = menu(
            open,
            "wallpaper-scaling",
            &names.each_ref().map(String::as_str),
            &mut index,
        );
        play.scaling = Scaling::ALL[index];
        settings_section(
            &tr!("Live wallpapers and videos"),
            &tr!("How everything that moves is played."),
            vec![
                settings_row(
                    &tr!("Frame rate"),
                    &tr!(
                        "Of live scenes and those of Wallpaper Engine. More is smoother and takes more power. Videos have their own."
                    ),
                    rate,
                ),
                settings_row(&tr!("Speed"), &tr!("How fast they move."), speed),
                settings_row(
                    &tr!("Size"),
                    &tr!(
                        "Fill covers the monitor and cuts off the edges, Fit shows everything with bars beside it."
                    ),
                    scaling,
                ),
                settings_row(
                    &tr!("Sound"),
                    &tr!(
                        "Of videos and Wallpaper Engine. The same wallpaper on several monitors sounds once."
                    ),
                    volume,
                ),
            ],
        )
    }

    fn scenes_of_engine(&mut self) -> Element {
        let play = &mut self.config.playback;
        let resolution = number_menu(
            &mut self.menu,
            "wallpaper-resolution",
            &RESOLUTIONS,
            &mut play.resolution,
            |n| format!("{n}%"),
        );
        let mut rows = vec![
            settings_row(
                &tr!("Resolution"),
                &tr!("Of the size its author gave a scene. Less takes less of the graphics card."),
                resolution,
            ),
            settings_row(
                &tr!("Particles"),
                &tr!("Such as snow, sparks and dust."),
                switch("wallpaper-particles", &mut play.particles),
            ),
            settings_row(
                &tr!("React to the mouse"),
                &tr!("In scenes that follow it."),
                switch("wallpaper-mouse", &mut play.mouse),
            ),
            settings_row(
                &tr!("Depth"),
                &tr!("Moves the layers of a scene against each other with the mouse."),
                switch("wallpaper-parallax", &mut play.parallax),
            ),
        ];
        if *play != Playback::default() {
            let reset = btn(&tr!("Reset"), Variant::Ghost, Size::Sm).id("wallpaper-playback-reset");
            if reset.clicked() {
                *play = Playback::default();
            }
            rows.push(settings_row(
                &tr!("Defaults"),
                &tr!("Of these settings and those of live wallpapers and videos."),
                reset,
            ));
        }
        settings_section(&tr!("Scenes of Wallpaper Engine"), "", rows)
    }

    fn pausing(&mut self) -> Element {
        settings_section(
            &tr!("Pausing"),
            &tr!("What moves always pauses while the screen is locked or off."),
            vec![
                settings_row(
                    &tr!("Pause behind windows"),
                    &tr!("While a window covers the monitor, so nobody can see them."),
                    switch("wallpaper-covered", &mut self.config.pause_covered),
                ),
                settings_row(
                    &tr!("Pause during games"),
                    &tr!("Leaves the whole graphics card to a full-screen game, on every monitor."),
                    switch("wallpaper-games", &mut self.config.pause_games),
                ),
                settings_row(
                    &tr!("Pause on battery"),
                    &tr!("Saves power while the charger is out."),
                    switch("wallpaper-battery", &mut self.config.pause_battery),
                ),
            ],
        )
    }

    fn storage(&mut self, work: &Work) -> Element {
        let limit = number_menu(
            &mut self.menu,
            "wallpaper-limit",
            &LIMITS,
            &mut self.config.keep_gb,
            |gb| tr!("{gb} GB", gb = gb),
        );
        let used: u64 = self.downloads.iter().map(|(_, bytes)| bytes).sum();
        let mut rows = vec![settings_row(
            &tr!("Space for downloads"),
            &tr!(
                "{used} in use. Over the limit the oldest go, never one that is on a monitor.",
                used = megabytes(used)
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
                muted(&tr!("In use"))
            } else {
                let remove = btn(&tr!("Remove"), Variant::Ghost, Size::Sm);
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
                self.error = tr!("can't remove {file}: {e}", file = file.display(), e = e);
            }
        }
        settings_section(&tr!("Downloaded videos"), "", rows)
    }
}

/// A list of which `open` says whether its menu is shown.
fn menu(open: &mut Option<String>, id: &str, names: &[&str], index: &mut usize) -> Element {
    let was = open.as_deref() == Some(id);
    let mut is = was;
    let list = select_scrolling(id, names, index, &mut is, MENU_ROWS).width(150.0);
    if is != was {
        *open = is.then(|| id.to_owned());
    }
    list
}

/// A list of `offered` numbers, with `value` at its end when it is another.
fn number_menu(
    open: &mut Option<String>,
    id: &str,
    offered: &[u32],
    value: &mut u32,
    text: impl Fn(u32) -> String,
) -> Element {
    let mut numbers = offered.to_vec();
    if !numbers.contains(value) {
        numbers.push(*value);
    }
    let names: Vec<String> = numbers.iter().map(|n| text(*n)).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut index = numbers.iter().position(|n| n == value).unwrap_or(0);
    let list = menu(open, id, &names, &mut index);
    *value = numbers.get(index).copied().unwrap_or(*value);
    list
}

/// `value` on the nearest of a slider's steps, without the noise of its arithmetic.
fn snap(value: f32, min: f32, max: f32, step: f32) -> String {
    let near = min + ((value - min) / step).round() * step;
    let near = (f64::from(near) * 1e4).round() / 1e4;
    (near as f32).clamp(min, max).to_string()
}

/// `#rrggbb`, with or without its sign.
fn from_hex(text: &str) -> Option<[f32; 3]> {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let color = Color::hex(u32::from_str_radix(digits, 16).ok()?);
    Some([color.r, color.g, color.b])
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
        tr!("{e9} GB", e9 = format!("{:.1}", bytes as f64 / 1e9))
    } else {
        tr!("{_000_000} MB", _000_000 = bytes.div_ceil(1_000_000))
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

fn sample_properties() -> Vec<Property> {
    let property = |name: &str, label: &str, control, value: &str| Property {
        name: name.into(),
        label: label.into(),
        control,
        value: value.into(),
    };
    let glow = Control::Slider {
        min: 0.0,
        max: 5.0,
        step: 0.1,
    };
    let sizes = [(tr!("Large"), "0"), (tr!("Small"), "1")].map(|(a, b)| (a, b.into()));
    vec![
        property(
            "schemecolor",
            &tr!("Scheme color"),
            Control::Color,
            "0.8000 0.4000 0.0000",
        ),
        property("glow", &tr!("Glow"), glow, "2"),
        property("style", &tr!("Style"), Control::Choice(sizes.into()), "0"),
        property("rays", &tr!("Rays of light"), Control::Switch, "true"),
    ]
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
                ("beach", tr!("Beach"), Kind::Scene),
                ("1155502386", tr!("Night Sea"), Kind::Video),
            ]
            .map(|(id, title, kind)| engine::Wallpaper {
                id: id.into(),
                title,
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
            return Err(tr!("can't read {path}: {e}", path = path.display(), e = e));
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
    fn numbers_and_colors_are_written_plainly() {
        assert_eq!(snap(0.7400001, 0.1, 5.0, 0.1), "0.7");
        assert_eq!(snap(9.0, 0.0, 2.0, 0.5), "2");
        assert_eq!(
            from_hex(" #ff0080").map(engine::color_text).as_deref(),
            Some("1.0000 0.0000 0.5020")
        );
        assert_eq!(from_hex("#ff00"), None);
        assert_eq!(from_hex("ü0ff00"), None);
    }

    #[test]
    fn what_starts_a_scene_anew_waits_until_it_settles() {
        let mut page = page();
        assert!(!page.settled());
        page.config.playback.speed = 50;
        assert!(!page.settled());
        page.settling = page.settling.take().map(|(c, t)| (c, t - SETTLE));
        assert!(page.settled());
        page.config.playback.speed = 75;
        assert!(!page.settled());
        page.config.playback.speed = 100;
        page.show(Source::Live(Scene::Rain));
        assert!(page.settled());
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
