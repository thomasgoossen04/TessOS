//! App icons and launchers from `.desktop` entries, icon files rasterized off the UI thread, and
//! Lucide icon mapping for bar and taskbar modules.

use g1::ui::{Image, Waker};
use g1::uic::LucideIcon;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};

/// Rasterized large enough to stay sharp at twice a dock icon's logical size.
const ICON_PX: u32 = 64;

#[derive(Clone)]
pub(crate) enum AppIcon {
    Image(Image),
    Glyph(LucideIcon),
}

/// What a `.desktop` entry says about an app.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DesktopApp {
    pub(crate) name: String,
    pub(crate) icon: String,
    /// `Exec=` without its field codes (`%u`, `%F`, ...).
    pub(crate) exec: String,
    pub(crate) wm_class: Option<String>,
    pub(crate) categories: Vec<String>,
}

enum Loaded {
    Apps(HashMap<String, DesktopApp>),
    Icon(String, Option<Image>),
}

/// Icons and `.desktop` entries, loaded by a worker thread that wakes the view when one is ready.
/// Until then `get` answers with a fitting Lucide glyph.
#[derive(Default)]
pub(crate) struct IconCache {
    /// Lowercase desktop file stem, `StartupWMClass` and name -> entry.
    apps: HashMap<String, DesktopApp>,
    /// Every app once, by name.
    sorted: Vec<DesktopApp>,
    resolved: HashMap<String, Option<Image>>,
    pending: HashSet<String>,
    tx: Option<Sender<String>>,
    rx: Option<Receiver<Loaded>>,
}

impl IconCache {
    pub(crate) fn start(&mut self, waker: Waker) {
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
            while let Ok(key) = req_rx.recv() {
                let name = icon_name_for(&lookup, &key);
                let image = find_icon_file(&name).and_then(|path| rasterize_icon(&path, ICON_PX));
                if res_tx.send(Loaded::Icon(key, image)).is_err() {
                    break;
                }
                waker.wake();
            }
        });
        self.tx = Some(req_tx);
        self.rx = Some(res_rx);
    }

    /// Takes in what the worker has loaded since the last frame.
    pub(crate) fn poll(&mut self) {
        let Some(rx) = &self.rx else {
            return;
        };
        while let Ok(loaded) = rx.try_recv() {
            match loaded {
                Loaded::Apps(apps) => {
                    self.sorted = sorted_apps(&apps);
                    self.apps = apps;
                }
                Loaded::Icon(key, image) => {
                    self.pending.remove(&key);
                    self.resolved.insert(key, image);
                }
            }
        }
    }

    /// The icon of an app class, desktop id or icon name.
    pub(crate) fn get(&mut self, app: &str) -> AppIcon {
        let key = app.trim().to_ascii_lowercase();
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
    pub(crate) fn app(&self, app: &str) -> Option<&DesktopApp> {
        find_app(&self.apps, &app.trim().to_ascii_lowercase())
    }

    /// The command that starts a pinned app: its `.desktop` entry's `Exec`, or the name itself.
    pub(crate) fn launch_command(&self, app: &str) -> String {
        self.app(app)
            .map(|entry| entry.exec.clone())
            .filter(|exec| !exec.is_empty())
            .unwrap_or_else(|| app.trim().to_owned())
    }

    /// Every app with a `.desktop` entry once, by name.
    pub(crate) fn all_apps(&self) -> &[DesktopApp] {
        &self.sorted
    }

    /// The app a pinned name stands for: a desktop id, a class, or one of the kinds `terminal`,
    /// `browser`, `files`, `code`, `music`, `video`, `mail`, `settings`, which pick the first
    /// installed app of that kind.
    pub(crate) fn resolve_pin(&self, pin: &str) -> Option<DesktopApp> {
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
    pub(crate) fn display_name(&self, app: &str) -> String {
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
            let Some(app) = parse_desktop_entry(&text) else {
                continue;
            };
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
    let mut app = DesktopApp::default();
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

/// Finds an icon by name or path in the user's and the system's icon themes.
pub(crate) fn find_icon_file(name: &str) -> Option<PathBuf> {
    let direct = Path::new(name);
    if direct.is_absolute() {
        return direct.is_file().then(|| direct.to_path_buf());
    }
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let mut bases = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        bases.push(PathBuf::from(&home).join(".local/share/icons"));
        bases.push(PathBuf::from(home).join(".icons"));
    }
    bases.push(PathBuf::from("/usr/share/icons"));
    let themes = ["hicolor", "Adwaita", "breeze", "Papirus"];
    let sizes = [
        "scalable", "256x256", "128x128", "96x96", "64x64", "48x48", "32x32", "24x24", "22x22",
        "16x16",
    ];
    let kinds = ["apps", "status", "devices", "places", "categories", "panel"];
    for base in &bases {
        for theme in themes {
            for size in sizes {
                for kind in kinds {
                    for ext in ["svg", "png"] {
                        let candidate = base
                            .join(theme)
                            .join(size)
                            .join(kind)
                            .join(format!("{name}.{ext}"));
                        if candidate.is_file() {
                            return Some(candidate);
                        }
                    }
                }
            }
        }
    }
    for ext in ["svg", "png", "xpm"] {
        let pixmap = PathBuf::from("/usr/share/pixmaps").join(format!("{name}.{ext}"));
        if pixmap.is_file() {
            return Some(pixmap);
        }
    }
    None
}

pub(crate) fn rasterize_icon(path: &Path, px: u32) -> Option<Image> {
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
pub(crate) fn pixmap_image(width: u32, height: u32, argb: &[u8]) -> Option<Image> {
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
pub(crate) fn fallback_app_glyph(class: &str) -> LucideIcon {
    let c = class.to_ascii_lowercase();
    if c.contains("ghostty")
        || c.contains("kitty")
        || c.contains("alacritty")
        || c.contains("foot")
        || c.contains("wezterm")
        || c.contains("terminal")
    {
        LucideIcon::Terminal
    } else if c.contains("firefox")
        || c.contains("chromium")
        || c.contains("chrome")
        || c.contains("falkon")
        || c.contains("brave")
        || c.contains("browser")
        || c.contains("zen")
    {
        LucideIcon::Globe
    } else if c.contains("nautilus")
        || c.contains("dolphin")
        || c.contains("thunar")
        || c.contains("files")
        || c.contains("pcmanfm")
    {
        LucideIcon::Folder
    } else if c.contains("code")
        || c.contains("nvim")
        || c.contains("vim")
        || c.contains("zed")
        || c.contains("cursor")
        || c.contains("kate")
    {
        LucideIcon::Code
    } else if c.contains("spotify") || c.contains("music") || c.contains("rhythmbox") {
        LucideIcon::Music
    } else if c.contains("vlc") || c.contains("mpv") || c.contains("video") {
        LucideIcon::Video
    } else if c.contains("discord")
        || c.contains("slack")
        || c.contains("telegram")
        || c.contains("signal")
        || c.contains("element")
    {
        LucideIcon::MessageSquare
    } else if c.contains("steam") || c.contains("lutris") || c.contains("heroic") {
        LucideIcon::Gamepad2
    } else if c.contains("obsidian") || c.contains("zathura") || c.contains("evince") {
        LucideIcon::BookOpen
    } else if c.contains("thunderbird") || c.contains("mail") {
        LucideIcon::Mail
    } else if c.contains("settings") || c.contains("pavucontrol") || c.contains("control") {
        LucideIcon::Settings
    } else if c.contains("gimp") || c.contains("inkscape") || c.contains("loupe") {
        LucideIcon::Image
    } else if c.contains("calc") {
        LucideIcon::Calculator
    } else {
        LucideIcon::AppWindow
    }
}

/// Parses a Lucide icon name from `bar.conf` or custom module JSON.
pub(crate) fn parse_icon(name: &str) -> Option<LucideIcon> {
    match name.trim().to_ascii_lowercase().as_str() {
        "layout-grid" | "grid" => Some(LucideIcon::LayoutGrid),
        "menu" => Some(LucideIcon::Menu),
        "app-window" | "window" => Some(LucideIcon::AppWindow),
        "columns-3" | "scroll" => Some(LucideIcon::Columns3),
        "sparkles" | "ai" => Some(LucideIcon::Sparkles),
        "bot" | "robot" => Some(LucideIcon::Bot),
        "cpu" => Some(LucideIcon::Cpu),
        "terminal" => Some(LucideIcon::Terminal),
        "monitor" | "screen" => Some(LucideIcon::Monitor),
        "power" => Some(LucideIcon::Power),
        "clock" => Some(LucideIcon::Clock),
        "settings" => Some(LucideIcon::Settings),
        "sliders" => Some(LucideIcon::Sliders),
        "search" => Some(LucideIcon::Search),
        "globe" | "web" => Some(LucideIcon::Globe),
        "folder" | "files" => Some(LucideIcon::Folder),
        "home" => Some(LucideIcon::Home),
        "bell" | "notifications" => Some(LucideIcon::Bell),
        "layers" | "tray" => Some(LucideIcon::Layers),
        "wifi" => Some(LucideIcon::Wifi),
        "wifi-off" => Some(LucideIcon::WifiOff),
        "ethernet" => Some(LucideIcon::EthernetPort),
        "volume" | "volume-2" => Some(LucideIcon::Volume2),
        "volume-x" => Some(LucideIcon::VolumeX),
        "battery" => Some(LucideIcon::BatteryFull),
        "code" => Some(LucideIcon::Code),
        "music" => Some(LucideIcon::Music),
        "video" => Some(LucideIcon::Video),
        "chat" | "message" => Some(LucideIcon::MessageSquare),
        "game" | "gamepad" => Some(LucideIcon::Gamepad2),
        "book" => Some(LucideIcon::BookOpen),
        "mail" => Some(LucideIcon::Mail),
        "image" => Some(LucideIcon::Image),
        "calculator" => Some(LucideIcon::Calculator),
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
    fn fallback_glyphs_match_common_apps() {
        assert_eq!(
            fallback_app_glyph("com.mitchellh.ghostty"),
            LucideIcon::Terminal
        );
        assert_eq!(fallback_app_glyph("firefox"), LucideIcon::Globe);
        assert_eq!(fallback_app_glyph("org.gnome.Nautilus"), LucideIcon::Folder);
        assert_eq!(fallback_app_glyph("unknown-app"), LucideIcon::AppWindow);
    }
}
