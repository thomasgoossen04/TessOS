//! Non-blocking app icon resolver and rasterizer for `.desktop` `Icon=` names and window classes.

use g1::ui::{Image, Waker};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};

/// Rasterize at 2x logical size (20px) so icons stay sharp on HiDPI displays.
const ICON_PX: u32 = 40;

/// Cached, background-loaded app icons keyed by icon name or window class.
pub(crate) struct IconLoader {
    cache: HashMap<String, Option<Image>>,
    pending: HashSet<String>,
    tx: Option<Sender<String>>,
    rx: Option<Receiver<(String, Option<Image>)>>,
    /// Of the window that is open, which the worker wakes.
    waker: Arc<Mutex<Option<Waker>>>,
}

impl IconLoader {
    pub(crate) fn new() -> IconLoader {
        IconLoader {
            cache: HashMap::new(),
            pending: HashSet::new(),
            tx: None,
            rx: None,
            waker: Arc::default(),
        }
    }

    pub(crate) fn ensure_worker(&mut self, waker: Waker) {
        *self.waker.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker);
        if self.tx.is_some() || cfg!(test) {
            return;
        }
        let (req_tx, req_rx) = mpsc::channel::<String>();
        let (res_tx, res_rx) = mpsc::channel::<(String, Option<Image>)>();
        let waker = Arc::clone(&self.waker);
        std::thread::spawn(move || {
            let desktop_map = scan_desktop_wm_classes();
            while let Ok(name) = req_rx.recv() {
                let resolved_name = desktop_map
                    .get(&name.to_ascii_lowercase())
                    .map(String::as_str)
                    .unwrap_or(&name);
                let img = find_icon_file(resolved_name).and_then(|p| rasterize_icon(&p, ICON_PX));
                if res_tx.send((name, img)).is_err() {
                    break;
                }
                if let Some(waker) = &*waker.lock().unwrap_or_else(PoisonError::into_inner) {
                    waker.wake();
                }
            }
        });
        self.tx = Some(req_tx);
        self.rx = Some(res_rx);
    }

    pub(crate) fn poll(&mut self) {
        let Some(rx) = &self.rx else {
            return;
        };
        while let Ok((name, img)) = rx.try_recv() {
            self.pending.remove(&name);
            self.cache.insert(name, img);
        }
    }

    /// Returns the cached `Image` for `name`, or queues a background load and returns `None`.
    pub(crate) fn get(&mut self, name: &str) -> Option<Image> {
        let key = name.trim();
        if key.is_empty() {
            return None;
        }
        if let Some(entry) = self.cache.get(key) {
            return entry.clone();
        }
        if self.pending.insert(key.to_owned())
            && let Some(tx) = &self.tx
        {
            let _ = tx.send(key.to_owned());
        }
        None
    }
}

fn scan_desktop_wm_classes() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut dirs = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share/applications"));
    }
    if let Ok(data_dirs) = std::env::var("XDG_DATA_DIRS") {
        for dir in data_dirs.split(':').filter(|d| !d.is_empty()) {
            dirs.push(PathBuf::from(dir).join("applications"));
        }
    } else {
        dirs.push(PathBuf::from("/usr/local/share/applications"));
        dirs.push(PathBuf::from("/usr/share/applications"));
    }
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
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
            if let Some((icon, wm_class)) = parse_desktop_icon(&text) {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    map.entry(stem.to_ascii_lowercase())
                        .or_insert_with(|| icon.clone());
                }
                if let Some(wm) = wm_class {
                    map.entry(wm.to_ascii_lowercase()).or_insert(icon);
                }
            }
        }
    }
    map
}

fn parse_desktop_icon(text: &str) -> Option<(String, Option<String>)> {
    let mut in_entry = false;
    let mut icon = None;
    let mut wm_class = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(val) = line.strip_prefix("Icon=") {
            let val = val.trim();
            if !val.is_empty() {
                icon = Some(val.to_owned());
            }
        } else if let Some(val) = line.strip_prefix("StartupWMClass=") {
            let val = val.trim();
            if !val.is_empty() {
                wm_class = Some(val.to_owned());
            }
        }
    }
    icon.map(|i| (i, wm_class))
}

/// Locates an icon file for `name` across XDG icon themes and `/usr/share/pixmaps`.
pub(crate) fn find_icon_file(name: &str) -> Option<PathBuf> {
    let direct = Path::new(name);
    if direct.is_absolute() && direct.is_file() {
        return Some(direct.to_path_buf());
    }

    let mut icon_bases = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        icon_bases.push(PathBuf::from(&home).join(".local/share/icons"));
        icon_bases.push(PathBuf::from(home).join(".local/share/flatpak/exports/share/icons"));
    }
    if let Ok(data_dirs) = std::env::var("XDG_DATA_DIRS") {
        for dir in data_dirs.split(':').filter(|d| !d.is_empty()) {
            icon_bases.push(PathBuf::from(dir).join("icons"));
        }
    } else {
        icon_bases.push(PathBuf::from("/usr/local/share/icons"));
        icon_bases.push(PathBuf::from("/usr/share/icons"));
    }
    icon_bases.push(PathBuf::from("/var/lib/flatpak/exports/share/icons"));

    // Prioritize hicolor, then common desktop themes.
    let mut theme_dirs = Vec::new();
    for base in &icon_bases {
        let hicolor = base.join("hicolor");
        if hicolor.is_dir() {
            theme_dirs.push(hicolor);
        }
    }
    for base in &icon_bases {
        let Ok(entries) = fs::read_dir(base) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.file_name().and_then(|n| n.to_str()) != Some("hicolor") {
                theme_dirs.push(path);
            }
        }
    }

    let sizes = [
        "48x48", "64x64", "32x32", "128x128", "256x256", "512x512", "scalable", "48", "64", "32",
    ];
    let categories = ["apps", "categories", "places", "devices", "status"];
    let exts = ["png", "svg", "webp", "xpm"];

    for theme in &theme_dirs {
        for size in &sizes {
            for cat in &categories {
                let dir = theme.join(size).join(cat);
                if !dir.is_dir() {
                    continue;
                }
                for ext in &exts {
                    let candidate = dir.join(format!("{name}.{ext}"));
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
        // Also support themes organized as `<theme>/apps/<size>/<name>.<ext>`.
        for cat in &categories {
            for size in &sizes {
                let dir = theme.join(cat).join(size);
                if !dir.is_dir() {
                    continue;
                }
                for ext in &exts {
                    let candidate = dir.join(format!("{name}.{ext}"));
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
    }

    for ext in &exts {
        let pixmap = PathBuf::from("/usr/share/pixmaps").join(format!("{name}.{ext}"));
        if pixmap.is_file() {
            return Some(pixmap);
        }
    }
    None
}

fn rasterize_icon(path: &Path, px: u32) -> Option<Image> {
    let expected = (px as usize) * (px as usize) * 4;
    let size = format!("{px}x{px}!");
    for tool in ["magick", "convert"] {
        let Ok(out) = Command::new(tool)
            .args(["-background", "none"])
            .arg(path)
            .args(["-resize", &size, "-depth", "8", "rgba:-"])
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
