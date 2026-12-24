//! App icons and launchers from `.desktop` entries, icon files rasterized off the UI thread, and
//! Lucide icon mapping for bar and taskbar modules.

use g1::ui::{Image, Waker};
use g1::uic::UiIcon;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant, UNIX_EPOCH};

/// Rasterized large enough to stay sharp at twice a dock icon's logical size.
const ICON_PX: u32 = 64;

#[derive(Clone)]
pub enum AppIcon {
    Image(Image),
    Glyph(UiIcon),
}

/// What a `.desktop` entry says about an app.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesktopApp {
    /// The name of its file without the ending.
    pub id: String,
    pub name: String,
    pub icon: String,
    /// `Exec=` without its field codes (`%u`, `%F`, ...).
    pub exec: String,
    pub wm_class: Option<String>,
    pub categories: Vec<String>,
    /// Whether it starts on the dedicated graphics card (`tess_gpu::demanding`).
    pub demanding: bool,
}

enum Loaded {
    Apps(HashMap<String, DesktopApp>),
    Icon(String, Option<Image>),
}

/// Icons and `.desktop` entries, loaded by a worker thread that wakes the view when one is ready.
/// Until then `get` answers with a fitting Lucide glyph.
#[derive(Default)]
pub struct IconCache {
    /// Lowercase desktop file stem, `StartupWMClass` and name -> entry.
    apps: HashMap<String, DesktopApp>,
    /// Every app once, by name.
    sorted: Vec<DesktopApp>,
    apps_version: u64,
    resolved: HashMap<String, Option<Image>>,
    pending: HashSet<String>,
    tx: Option<Sender<String>>,
    rx: Option<Receiver<Loaded>>,
}

impl IconCache {
    pub fn start(&mut self, waker: Waker) {
        if self.tx.is_some() {
            return;
        }
        let (req_tx, req_rx) = mpsc::channel::<String>();
        let (res_tx, res_rx) = mpsc::channel::<Loaded>();
        std::thread::spawn(move || {
            let apps = scan_desktop_files();
            let lookup = apps.clone();
            if res_tx.send(Loaded::Apps(apps)).is_err() {
                return;
            }
            waker.wake();
            let search_dirs = icon_search_dirs();
            let cache_dir = icon_cache_dir();
            let mut last_wake = Instant::now();
            let mut dirty = false;
            loop {
                let key = if dirty {
                    match req_rx.try_recv() {
                        Ok(key) => key,
                        Err(TryRecvError::Empty) => {
                            waker.wake();
                            last_wake = Instant::now();
                            match req_rx.recv() {
                                Ok(key) => key,
                                Err(_) => break,
                            }
                        }
                        Err(TryRecvError::Disconnected) => break,
                    }
                } else {
                    match req_rx.recv() {
                        Ok(key) => key,
                        Err(_) => break,
                    }
                };
                let name = icon_name_for(&lookup, &key);
                let image = find_icon_file_in(&name, &search_dirs)
                    .and_then(|path| rasterize_icon_cached(&path, ICON_PX, cache_dir.as_deref()));
                if res_tx.send(Loaded::Icon(key, image)).is_err() {
                    break;
                }
                dirty = true;
                if last_wake.elapsed() >= Duration::from_millis(32) {
                    waker.wake();
                    dirty = false;
                    last_wake = Instant::now();
                }
            }
        });
        self.tx = Some(req_tx);
        self.rx = Some(res_rx);
    }

    /// Takes in what the worker has loaded since the last frame.
    pub fn poll(&mut self) {
        let Some(rx) = &self.rx else {
            return;
        };
        while let Ok(loaded) = rx.try_recv() {
            match loaded {
                Loaded::Apps(apps) => {
                    self.sorted = sorted_apps(&apps);
                    self.apps = apps;
                    self.apps_version = self.apps_version.wrapping_add(1);
                }
                Loaded::Icon(key, image) => {
                    self.pending.remove(&key);
                    self.resolved.insert(key, image);
                }
            }
        }
    }

    /// Increments whenever the scanned `.desktop` app list updates.
    pub fn apps_version(&self) -> u64 {
        self.apps_version
    }

    /// The icon of an app class, desktop id or icon name. Ghostty, the system's terminal, has the
    /// terminal glyph of the owner's icon set instead of its own icon.
    pub fn get(&mut self, app: &str) -> AppIcon {
        let key = app.trim().to_ascii_lowercase();
        if key.contains("ghostty") {
            return AppIcon::Glyph(UiIcon::Terminal);
        }
        if let Some(Some(image)) = self.resolved.get(&key) {
            return AppIcon::Image(image.clone());
        }
        if !key.is_empty()
            && !self.resolved.contains_key(&key)
            && self.pending.insert(key.clone())
            && let Some(tx) = &self.tx
        {
            let _ = tx.send(key.clone());
        }
        AppIcon::Glyph(fallback_app_glyph(&key))
    }

    /// The `.desktop` entry of an app class or desktop id.
    pub fn app(&self, app: &str) -> Option<&DesktopApp> {
        find_app(&self.apps, &app.trim().to_ascii_lowercase())
    }

    /// The command that starts a pinned app: its `.desktop` entry's `Exec`, or the name itself.
    pub fn launch_command(&self, app: &str) -> String {
        self.app(app)
            .map(|entry| entry.exec.clone())
            .filter(|exec| !exec.is_empty())
            .unwrap_or_else(|| app.trim().to_owned())
    }

    /// Every app with a `.desktop` entry once, by name.
    pub fn all_apps(&self) -> &[DesktopApp] {
        &self.sorted
    }

    /// The app a pinned name stands for: a desktop id, a class, or one of the kinds `terminal`,
    /// `browser`, `files`, `code`, `music`, `video`, `mail`, `settings`, which pick the first
    /// installed app of that kind.
    pub fn resolve_pin(&self, pin: &str) -> Option<DesktopApp> {
        if let Some(app) = self.app(pin) {
            return Some(app.clone());
        }
        // TessOS's own settings app comes before the others of its kind, such as qt6ct.
        if pin.trim().eq_ignore_ascii_case("settings")
            && let Some(app) = self.app("tess-settings")
        {
            return Some(app.clone());
        }
        let wanted: &[&str] = match pin.trim().to_ascii_lowercase().as_str() {
            "terminal" => &["TerminalEmulator"],
            "browser" | "web" => &["WebBrowser"],
            "files" | "file-manager" => &["FileManager"],
            "code" | "editor" => &["IDE", "TextEditor"],
            "music" => &["Music", "Player"],
            "video" => &["Video", "Player"],
            "mail" | "email" => &["Email"],
            "settings" => &["Settings"],
            _ => return None,
        };
        let apps = self.all_apps();
        apps.iter()
            .find(|app| wanted.iter().all(|w| app.categories.iter().any(|c| c == w)))
            .or_else(|| {
                apps.iter()
                    .find(|app| app.categories.iter().any(|c| c == wanted[0]))
            })
            .cloned()
    }

    /// A readable name for an app class or desktop id.
    pub fn display_name(&self, app: &str) -> String {
        self.app(app)
            .map(|entry| entry.name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| {
                let short = app.rsplit('.').next().unwrap_or(app);
                let mut chars = short.chars();
                chars
                    .next()
                    .map(|c| c.to_uppercase().chain(chars).collect())
                    .unwrap_or_default()
            })
    }
}

fn sorted_apps(apps: &HashMap<String, DesktopApp>) -> Vec<DesktopApp> {
    let mut sorted: Vec<DesktopApp> = apps
        .values()
        .filter(|app| !app.name.is_empty() && !app.exec.is_empty())
        .cloned()
        .collect();
    sorted.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.exec.cmp(&b.exec))
    });
    sorted.dedup_by(|a, b| a.name == b.name && a.exec == b.exec);
    sorted
}

/// Finds the entry for a lowercase class or id: whole, or by its last dotted part.
fn find_app<'a>(apps: &'a HashMap<String, DesktopApp>, key: &str) -> Option<&'a DesktopApp> {
    apps.get(key).or_else(|| {
        key.rsplit('.')
            .next()
            .filter(|short| *short != key)
            .and_then(|short| apps.get(short))
    })
}

fn icon_name_for(apps: &HashMap<String, DesktopApp>, key: &str) -> String {
    find_app(apps, key)
        .map(|entry| entry.icon.clone())
        .filter(|icon| !icon.is_empty())
        .unwrap_or_else(|| key.to_owned())
}

/// The entry whose `Exec` line is `command`.
pub fn entry_for_command(command: &str) -> Option<DesktopApp> {
    scan_desktop_files()
        .into_values()
        .filter(|app| app.exec == command)
        .min_by(|a, b| a.id.cmp(&b.id))
}

fn scan_desktop_files() -> HashMap<String, DesktopApp> {
    let mut apps = HashMap::new();
    let mut dirs = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share/applications"));
    }
    dirs.push(PathBuf::from("/usr/share/applications"));
    for dir in dirs {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let Some(mut app) = parse_desktop_entry(&text) else {
                continue;
            };
            let stem = path.file_stem().and_then(|s| s.to_str());
            app.id = stem.unwrap_or_default().to_owned();
            let mut keys = Vec::new();
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                keys.push(stem.to_ascii_lowercase());
            }
            if let Some(wm) = &app.wm_class {
                keys.push(wm.to_ascii_lowercase());
            }
            if !app.name.is_empty() {
                keys.push(app.name.to_ascii_lowercase());
            }
            for key in keys {
                apps.entry(key).or_insert_with(|| app.clone());
            }
        }
    }
    apps
}

fn parse_desktop_entry(text: &str) -> Option<DesktopApp> {
    let mut in_entry = false;
    let mut app = DesktopApp {
        demanding: tess_gpu::demanding(text),
        ..DesktopApp::default()
    };
    let mut hidden = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_entry = trimmed == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((key, value)) = trimmed.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "Name" => app.name = value.to_owned(),
            "Icon" => app.icon = value.to_owned(),
            "Exec" => app.exec = strip_field_codes(value),
            "StartupWMClass" if !value.is_empty() => app.wm_class = Some(value.to_owned()),
            "Categories" => {
                app.categories = value
                    .split(';')
                    .filter(|c| !c.is_empty())
                    .map(ToOwned::to_owned)
                    .collect();
            }
            "NoDisplay" | "Hidden" => hidden |= value == "true",
            _ => {}
        }
    }
    (!hidden && (!app.icon.is_empty() || !app.exec.is_empty())).then_some(app)
}

/// `Exec=` without the field codes a launcher fills in with files or URLs.
fn strip_field_codes(exec: &str) -> String {
    exec.split_whitespace()
        .filter(|part| !(part.len() == 2 && part.starts_with('%')))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Collects the existing icon theme directories once so lookups skip missing trees.
fn icon_search_dirs() -> Vec<PathBuf> {
    let mut bases = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        bases.push(PathBuf::from(&home).join(".local/share/icons"));
        bases.push(PathBuf::from(home).join(".icons"));
    }
    let data = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    bases.extend(
        data.split(':')
            .filter(|dir| dir.starts_with('/'))
            .map(|dir| Path::new(dir).join("icons")),
    );
    let system = PathBuf::from("/usr/share/icons");
    if !bases.contains(&system) {
        bases.push(system);
    }
    let themes = ["hicolor", "Adwaita", "breeze", "Papirus"];
    let sizes = [
        "scalable", "256x256", "512x512", "128x128", "96x96", "64x64", "48x48", "32x32", "24x24",
        "22x22", "16x16",
    ];
    let kinds = ["apps", "status", "devices", "places", "categories", "panel"];
    let mut dirs = Vec::new();
    for base in &bases {
        if !base.is_dir() {
            continue;
        }
        for theme in themes {
            let theme_dir = base.join(theme);
            if !theme_dir.is_dir() {
                continue;
            }
            for size in sizes {
                let size_dir = theme_dir.join(size);
                if !size_dir.is_dir() {
                    continue;
                }
                for kind in kinds {
                    let kind_dir = size_dir.join(kind);
                    if kind_dir.is_dir() {
                        dirs.push(kind_dir);
                    }
                }
            }
        }
    }
    dirs
}

fn find_icon_file_in(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let direct = Path::new(name);
    if direct.is_absolute() {
        return direct.is_file().then(|| direct.to_path_buf());
    }
    if name.is_empty() || name.contains('/') {
        return None;
    }
    for dir in dirs {
        for ext in ["svg", "png"] {
            let candidate = dir.join(format!("{name}.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let pixmaps = Path::new("/usr/share/pixmaps");
    if pixmaps.is_dir() {
        for ext in ["svg", "png", "xpm"] {
            let pixmap = pixmaps.join(format!("{name}.{ext}"));
            if pixmap.is_file() {
                return Some(pixmap);
            }
        }
    }
    None
}

/// Finds an icon by name or path in the user's and the system's icon themes.
#[allow(dead_code)]
pub fn find_icon_file(name: &str) -> Option<PathBuf> {
    find_icon_file_in(name, &icon_search_dirs())
}

fn icon_cache_dir() -> Option<PathBuf> {
    if let Some(cache) = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(cache).join("tessos/icons"));
    }
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".cache/tessos/icons"))
}

fn cache_filename(path: &Path, px: u32) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .unwrap_or_default();
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
    };
    feed(path.as_os_str().as_encoded_bytes());
    feed(&px.to_le_bytes());
    feed(&meta.len().to_le_bytes());
    feed(&modified.as_secs().to_le_bytes());
    feed(&modified.subsec_nanos().to_le_bytes());
    Some(format!("{hash:016x}-{px}.rgba"))
}

fn rasterize_icon_cached(path: &Path, px: u32, cache_dir: Option<&Path>) -> Option<Image> {
    let expected = (px as usize) * (px as usize) * 4;
    let cached_path = cache_dir.and_then(|dir| Some(dir.join(cache_filename(path, px)?)));
    if let Some(ref cached) = cached_path
        && let Ok(bytes) = fs::read(cached)
        && bytes.len() == expected
    {
        return Some(Image::from_rgba(px, px, bytes));
    }
    let image = rasterize_icon(path, px)?;
    if let Some(cached) = cached_path
        && let Some(dir) = cached.parent()
        && fs::create_dir_all(dir).is_ok()
    {
        let tmp = cached.with_extension(format!("{}.tmp", std::process::id()));
        if fs::write(&tmp, image.pixels()).is_ok() {
            let _ = fs::rename(&tmp, &cached);
        }
    }
    Some(image)
}

pub fn rasterize_icon(path: &Path, px: u32) -> Option<Image> {
    let expected = (px as usize) * (px as usize) * 4;
    let size = format!("{px}x{px}");
    for tool in ["magick", "convert"] {
        let Ok(out) = Command::new(tool)
            .args(["-background", "none", "-density", "384"])
            .arg(path)
            .args(["-resize", &size, "-gravity", "center", "-extent", &size])
            .args(["-depth", "8", "rgba:-"])
            .output()
        else {
            continue;
        };
        if out.status.success() && out.stdout.len() == expected {
            return Some(Image::from_rgba(px, px, out.stdout));
        }
    }
    None
}

/// The largest of a StatusNotifierItem's `IconPixmap`s, from ARGB32 in network byte order.
pub fn pixmap_image(width: u32, height: u32, argb: &[u8]) -> Option<Image> {
    let len = width as usize * height as usize * 4;
    if width == 0 || height == 0 || argb.len() < len {
        return None;
    }
    let mut rgba = Vec::with_capacity(len);
    for px in argb[..len].as_chunks::<4>().0 {
        rgba.extend_from_slice(&[px[1], px[2], px[3], px[0]]);
    }
    Some(Image::from_rgba(width, height, rgba))
}

/// Maps an app's class or name to a fitting Lucide icon when no `.desktop` image is available.
pub fn fallback_app_glyph(class: &str) -> UiIcon {
    let c = class.to_ascii_lowercase();
    if c.contains("ghostty")
        || c.contains("kitty")
        || c.contains("alacritty")
        || c.contains("foot")
        || c.contains("wezterm")
        || c.contains("terminal")
    {
        UiIcon::Terminal
    } else if c.contains("firefox")
        || c.contains("chromium")
        || c.contains("chrome")
        || c.contains("falkon")
        || c.contains("brave")
        || c.contains("browser")
        || c.contains("zen")
    {
        UiIcon::Globe
    } else if c.contains("nautilus")
        || c.contains("dolphin")
        || c.contains("thunar")
        || c.contains("files")
        || c.contains("pcmanfm")
    {
        UiIcon::Folder
    } else if c.contains("code")
        || c.contains("nvim")
        || c.contains("vim")
        || c.contains("zed")
        || c.contains("cursor")
        || c.contains("kate")
    {
        UiIcon::Code
    } else if c.contains("spotify") || c.contains("music") || c.contains("rhythmbox") {
        UiIcon::Music
    } else if c.contains("vlc") || c.contains("mpv") || c.contains("video") {
        UiIcon::Video
    } else if c.contains("discord")
        || c.contains("slack")
        || c.contains("telegram")
        || c.contains("signal")
        || c.contains("element")
    {
        UiIcon::MessageSquare
    } else if c.contains("steam") || c.contains("lutris") || c.contains("heroic") {
        UiIcon::Gamepad2
    } else if c.contains("obsidian") || c.contains("zathura") || c.contains("evince") {
        UiIcon::BookOpen
    } else if c.contains("thunderbird") || c.contains("mail") {
        UiIcon::Mail
    } else if c.contains("settings") || c.contains("pavucontrol") || c.contains("control") {
        UiIcon::Settings
    } else if c.contains("gimp") || c.contains("inkscape") || c.contains("loupe") {
        UiIcon::Image
    } else if c.contains("calc") {
        UiIcon::Calculator
    } else {
        UiIcon::AppWindow
    }
}

/// Parses a Lucide icon name from `bar.conf` or custom module JSON.
pub fn parse_icon(name: &str) -> Option<UiIcon> {
    match name.trim().to_ascii_lowercase().as_str() {
        "layout-grid" | "grid" => Some(UiIcon::Grid),
        "menu" => Some(UiIcon::Menu),
        "app-window" | "window" => Some(UiIcon::AppWindow),
        "columns-3" | "scroll" => Some(UiIcon::Columns3),
        "sparkles" | "ai" => Some(UiIcon::Sparkles),
        "bot" | "robot" => Some(UiIcon::Bot),
        "cpu" => Some(UiIcon::Cpu),
        "terminal" => Some(UiIcon::Terminal),
        "monitor" | "screen" => Some(UiIcon::Monitor),
        "power" => Some(UiIcon::Power),
        "clock" => Some(UiIcon::Clock),
        "settings" => Some(UiIcon::Settings),
        "sliders" => Some(UiIcon::Sliders),
        "search" => Some(UiIcon::Search),
        "globe" | "web" => Some(UiIcon::Globe),
        "folder" | "files" => Some(UiIcon::Folder),
        "home" => Some(UiIcon::Home),
        "bell" | "notifications" => Some(UiIcon::Bell),
        "layers" | "tray" => Some(UiIcon::Layers),
        "wifi" => Some(UiIcon::Wifi),
        "wifi-off" => Some(UiIcon::WifiOff),
        "ethernet" => Some(UiIcon::EthernetPort),
        "volume" | "volume-2" => Some(UiIcon::Volume),
        "volume-x" => Some(UiIcon::Mute),
        "battery" => Some(UiIcon::BatteryFull),
        "code" => Some(UiIcon::Code),
        "music" => Some(UiIcon::Music),
        "video" => Some(UiIcon::Video),
        "chat" | "message" => Some(UiIcon::MessageSquare),
        "game" | "gamepad" => Some(UiIcon::Gamepad2),
        "book" => Some(UiIcon::BookOpen),
        "mail" => Some(UiIcon::Mail),
        "image" => Some(UiIcon::Image),
        "calculator" => Some(UiIcon::Calculator),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_desktop_entry_without_field_codes() {
        let entry = "\
[Desktop Entry]
Name=Ghostty
Icon=com.mitchellh.ghostty
Exec=ghostty --gtk-single-instance=true %U
StartupWMClass=com.mitchellh.ghostty
[Desktop Action new-window]
Icon=ignored
";
        assert_eq!(
            parse_desktop_entry(entry),
            Some(DesktopApp {
                name: "Ghostty".into(),
                icon: "com.mitchellh.ghostty".into(),
                exec: "ghostty --gtk-single-instance=true".into(),
                wm_class: Some("com.mitchellh.ghostty".into()),
                categories: Vec::new(),
                ..DesktopApp::default()
            })
        );
        assert_eq!(
            parse_desktop_entry("[Desktop Entry]\nName=X\nExec=x\nNoDisplay=true\n"),
            None
        );
    }

    #[test]
    fn finds_apps_by_class_or_its_last_part() {
        let mut apps = HashMap::new();
        let firefox = DesktopApp {
            name: "Firefox".into(),
            icon: "firefox".into(),
            exec: "firefox".into(),
            wm_class: None,
            categories: vec!["Network".into(), "WebBrowser".into()],
            ..DesktopApp::default()
        };
        apps.insert("firefox".to_owned(), firefox.clone());
        assert_eq!(find_app(&apps, "org.mozilla.firefox"), Some(&firefox));
        assert_eq!(icon_name_for(&apps, "org.mozilla.firefox"), "firefox");
        assert_eq!(icon_name_for(&apps, "unknown"), "unknown");
    }

    #[test]
    fn pixmaps_turn_argb_into_rgba() {
        let image = pixmap_image(1, 1, &[0xff, 0x10, 0x20, 0x30]).expect("one pixel");
        assert_eq!(image.pixels(), &[0x10, 0x20, 0x30, 0xff]);
        assert!(pixmap_image(2, 2, &[0; 4]).is_none());
    }

    #[test]
    fn ghostty_keeps_the_terminal_glyph_over_its_own_icon() {
        let mut icons = IconCache::default();
        for key in ["com.mitchellh.ghostty", "firefox"] {
            let image = Image::from_rgba(1, 1, vec![0; 4]);
            icons.resolved.insert(key.into(), Some(image));
        }
        let ghostty = icons.get("com.mitchellh.Ghostty");
        assert!(matches!(ghostty, AppIcon::Glyph(UiIcon::Terminal)));
        assert!(matches!(icons.get("firefox"), AppIcon::Image(_)));
    }

    #[test]
    fn fallback_glyphs_match_common_apps() {
        assert_eq!(
            fallback_app_glyph("com.mitchellh.ghostty"),
            UiIcon::Terminal
        );
        assert_eq!(fallback_app_glyph("firefox"), UiIcon::Globe);
        assert_eq!(fallback_app_glyph("org.gnome.Nautilus"), UiIcon::Folder);
        assert_eq!(fallback_app_glyph("unknown-app"), UiIcon::AppWindow);
    }

    #[test]
    fn finds_icons_in_existing_dirs_and_reuses_rgba_cache() {
        let root = std::env::temp_dir().join(format!("tess-bar-icons-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let icons_dir = root.join("icons");
        let cache_dir = root.join("cache");
        fs::create_dir_all(&icons_dir).expect("icons dir");
        fs::create_dir_all(&cache_dir).expect("cache dir");

        let icon = icons_dir.join("demo.png");
        fs::write(&icon, b"not-a-real-png").expect("icon");
        assert_eq!(
            find_icon_file_in("demo", std::slice::from_ref(&icons_dir)),
            Some(icon.clone())
        );
        assert_eq!(
            find_icon_file_in("missing", std::slice::from_ref(&icons_dir)),
            None
        );

        let key = cache_filename(&icon, 2).expect("cache key");
        let pixels = vec![0xaa; 2 * 2 * 4];
        fs::write(cache_dir.join(&key), &pixels).expect("cache write");
        let loaded = rasterize_icon_cached(&icon, 2, Some(&cache_dir)).expect("cached image");
        assert_eq!(loaded.pixels(), pixels.as_slice());

        let _ = fs::remove_dir_all(&root);
    }
}
