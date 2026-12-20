//! App icon lookup (`.desktop` entries + `/usr/share/icons` rasterization) and Lucide icon
//! mapping for bar and taskbar modules.

use g1::ui::Image;
use g1::uic::LucideIcon;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const ICON_PX: u32 = 20;

#[derive(Clone)]
pub(crate) enum AppIcon {
    Image(Image),
    Glyph(LucideIcon),
}

#[derive(Default)]
pub(crate) struct IconCache {
    desktop_scanned: bool,
    /// Lowercase app class or desktop stem -> `Icon=` value from `.desktop`.
    desktop_icons: HashMap<String, String>,
    /// Lowercase app class -> resolved icon.
    resolved: HashMap<String, AppIcon>,
}

impl IconCache {
    pub(crate) fn get(&mut self, app_class: &str) -> AppIcon {
        let key = app_class.trim().to_ascii_lowercase();
        if let Some(icon) = self.resolved.get(&key) {
            return icon.clone();
        }
        if !self.desktop_scanned {
            self.scan_desktop_files();
            self.desktop_scanned = true;
        }
        let icon = self
            .resolve_image(&key)
            .map(AppIcon::Image)
            .unwrap_or_else(|| AppIcon::Glyph(fallback_app_glyph(&key)));
        self.resolved.insert(key, icon.clone());
        icon
    }

    fn scan_desktop_files(&mut self) {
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
                if let Some((icon, wm_class)) = parse_desktop_entry(&text) {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        self.desktop_icons
                            .entry(stem.to_ascii_lowercase())
                            .or_insert_with(|| icon.clone());
                    }
                    if let Some(wm) = wm_class {
                        self.desktop_icons
                            .entry(wm.to_ascii_lowercase())
                            .or_insert(icon);
                    }
                }
            }
        }
    }

    fn resolve_image(&self, key: &str) -> Option<Image> {
        let icon_name = self
            .desktop_icons
            .get(key)
            .or_else(|| {
                key.rsplit('.')
                    .next()
                    .and_then(|short| self.desktop_icons.get(short))
            })
            .map(String::as_str)
            .unwrap_or(key);
        let path = find_icon_file(icon_name)?;
        rasterize_icon(&path, ICON_PX)
    }
}

fn parse_desktop_entry(text: &str) -> Option<(String, Option<String>)> {
    let mut in_entry = false;
    let mut icon = None;
    let mut wm_class = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_entry = trimmed == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(val) = trimmed.strip_prefix("Icon=") {
            let val = val.trim();
            if !val.is_empty() {
                icon = Some(val.to_owned());
            }
        } else if let Some(val) = trimmed.strip_prefix("StartupWMClass=") {
            let val = val.trim();
            if !val.is_empty() {
                wm_class = Some(val.to_owned());
            }
        }
    }
    icon.map(|i| (i, wm_class))
}

fn find_icon_file(name: &str) -> Option<PathBuf> {
    let direct = Path::new(name);
    if direct.is_absolute() && direct.is_file() {
        return Some(direct.to_path_buf());
    }
    let mut roots = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        roots.push(PathBuf::from(home).join(".local/share/icons/hicolor"));
    }
    roots.push(PathBuf::from("/usr/share/icons/hicolor"));
    for root in &roots {
        for size in ["48x48", "64x64", "32x32", "128x128", "256x256", "scalable"] {
            for ext in ["png", "svg"] {
                let candidate = root.join(size).join("apps").join(format!("{name}.{ext}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    for ext in ["png", "svg"] {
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
    fn parses_desktop_icon_and_wm_class() {
        let entry = "\
[Desktop Entry]
Name=Ghostty
Icon=com.mitchellh.ghostty
StartupWMClass=com.mitchellh.ghostty
[Desktop Action new-window]
Icon=ignored
";
        assert_eq!(
            parse_desktop_entry(entry),
            Some((
                "com.mitchellh.ghostty".into(),
                Some("com.mitchellh.ghostty".into())
            ))
        );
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
