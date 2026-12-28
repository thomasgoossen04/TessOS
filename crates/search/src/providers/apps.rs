//! Desktop application provider reading XDG `.desktop` entries.

use crate::match_score;
use crate::provider::{Outcome, Provider, ResultItem};
use crate::providers::{spawn, terminal_command};
use g1::uic::{UiIcon, tr};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone)]
struct DesktopApp {
    /// The name of its file without the ending.
    id: String,
    /// Whether it starts on the dedicated graphics card (`tess_gpu::demanding`).
    demanding: bool,
    name: String,
    comment: String,
    keywords: String,
    exec: String,
    terminal: bool,
    icon: UiIcon,
    icon_name: Option<String>,
}

pub struct AppsProvider {
    terminal: String,
    apps: Vec<DesktopApp>,
}

impl AppsProvider {
    pub fn new(terminal: String, simulate: bool) -> AppsProvider {
        let mut apps = scan_desktop_dirs(&xdg_application_dirs());
        if apps.is_empty() && simulate {
            apps = sample_apps();
        }
        AppsProvider { terminal, apps }
    }
}

impl Provider for AppsProvider {
    fn id(&self) -> &str {
        "apps"
    }

    fn label(&self) -> &str {
        "Applications"
    }

    fn translated_label(&self) -> String {
        tr!("Applications")
    }

    fn prefix(&self) -> Option<&str> {
        Some("apps")
    }

    fn icon(&self) -> UiIcon {
        UiIcon::Grid
    }

    fn priority(&self) -> i32 {
        80
    }

    fn search(&self, query: &str, _active_prefix: Option<&str>, limit: usize) -> Vec<ResultItem> {
        let mut out = Vec::new();
        for app in &self.apps {
            if let Some(s) =
                match_score::score_fields(query, &app.name, &[&app.comment, &app.keywords])
            {
                let payload = if app.terminal {
                    format!("term:{}", app.exec)
                } else {
                    format!("gui:{}", app.exec)
                };
                out.push(ResultItem {
                    provider_id: self.id().into(),
                    badge: tr!("App"),
                    title: app.name.clone(),
                    subtitle: app.comment.clone(),
                    payload,
                    icon: app.icon,
                    icon_name: app.icon_name.clone(),
                    score: s,
                });
            }
        }
        out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
        out.truncate(limit);
        out
    }

    fn execute(&self, item: &ResultItem, secondary: bool) -> Result<Outcome, String> {
        let (is_term, exec_str) = if let Some(rest) = item.payload.strip_prefix("term:") {
            (true, rest)
        } else if let Some(rest) = item.payload.strip_prefix("gui:") {
            (false, rest)
        } else {
            (false, item.payload.as_str())
        };
        let args = split_exec(exec_str);
        let Some((program, rest)) = args.split_first() else {
            return Err(tr!("empty Exec command"));
        };
        let mut command = if is_term || secondary {
            terminal_command(&self.terminal, None, &args)
        } else {
            let mut command = Command::new(program);
            command.args(rest);
            command
        };
        let app = self
            .apps
            .iter()
            .find(|app| app.name == item.title && app.exec == exec_str);
        if let Some(app) = app {
            tess_gpu::prepare(&mut command, &app.id, app.demanding);
        }
        spawn(command)?;
        Ok(Outcome::Close)
    }
}

fn xdg_application_dirs() -> Vec<PathBuf> {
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
    dirs
}

fn scan_desktop_dirs(dirs: &[PathBuf]) -> Vec<DesktopApp> {
    let mut seen_files = HashSet::new();
    let mut apps = Vec::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Some(file_name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
                continue;
            };
            // User entries shadow system entries with the same desktop id.
            if !seen_files.insert(file_name) {
                continue;
            }
            if let Some(app) = parse_desktop_file(&path) {
                apps.push(app);
            }
        }
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

fn parse_desktop_file(path: &Path) -> Option<DesktopApp> {
    let text = fs::read_to_string(path).ok()?;
    let mut app = parse_desktop_text(&text)?;
    let stem = path.file_stem().and_then(|s| s.to_str());
    app.id = stem.unwrap_or_default().to_owned();
    Some(app)
}

fn parse_desktop_text(text: &str) -> Option<DesktopApp> {
    let mut in_entry = false;
    let mut app_type = String::new();
    let mut name = String::new();
    let mut generic = String::new();
    let mut comment = String::new();
    let mut keywords = String::new();
    let mut exec = String::new();
    let mut icon_name = String::new();
    let mut terminal = false;
    let mut no_display = false;
    let mut hidden = false;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "Type" => app_type = value.into(),
            "Name" => name = value.into(),
            "GenericName" => generic = value.into(),
            "Comment" => comment = value.into(),
            "Keywords" => keywords = value.replace(';', " "),
            "Exec" => exec = value.into(),
            "Icon" => icon_name = value.into(),
            "Terminal" => terminal = value.eq_ignore_ascii_case("true"),
            "NoDisplay" => no_display = value.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = value.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }

    if app_type != "Application" || no_display || hidden || name.is_empty() || exec.is_empty() {
        return None;
    }
    let subtitle = if !comment.is_empty() {
        comment
    } else {
        generic
    };
    let icon = guess_app_icon(&name, &icon_name, terminal);
    let icon_name = (!icon_name.is_empty()).then_some(icon_name);
    Some(DesktopApp {
        id: String::new(),
        demanding: tess_gpu::demanding(text),
        name,
        comment: subtitle,
        keywords,
        exec,
        terminal,
        icon,
        icon_name,
    })
}

fn guess_app_icon(name: &str, icon_name: &str, terminal: bool) -> UiIcon {
    if terminal {
        return UiIcon::Terminal;
    }
    let hay = format!(
        "{} {}",
        name.to_ascii_lowercase(),
        icon_name.to_ascii_lowercase()
    );
    if hay.contains("term") || hay.contains("ghostty") || hay.contains("kitty") {
        UiIcon::Terminal
    } else if hay.contains("code") || hay.contains("vim") || hay.contains("editor") {
        UiIcon::Code
    } else if hay.contains("file") || hay.contains("dolphin") || hay.contains("thunar") {
        UiIcon::Folder
    } else if hay.contains("setting") || hay.contains("config") {
        UiIcon::Settings
    } else if hay.contains("calc") {
        UiIcon::Calculator
    } else {
        UiIcon::Grid
    }
}

/// Splits a `.desktop` `Exec=` line into argv, removing `%u`/`%f`/etc. field codes.
pub(crate) fn split_exec(exec: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = exec.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) if c == q => quote = None,
            Some('"') if c == '\\' => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            Some(_) => current.push(c),
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c.is_ascii_whitespace() => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            None => current.push(c),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args.into_iter()
        .filter(|arg| {
            !(arg.starts_with('%')
                && arg.len() == 2
                && matches!(
                    arg.as_bytes()[1],
                    b'f' | b'F' | b'u' | b'U' | b'd' | b'D' | b'n' | b'N' | b'i' | b'c' | b'k'
                ))
        })
        .collect()
}

fn sample_apps() -> Vec<DesktopApp> {
    vec![
        DesktopApp {
            id: "com.mitchellh.ghostty".into(),
            demanding: false,
            name: "Ghostty".into(),
            comment: "Fast GPU-accelerated terminal".into(),
            keywords: "terminal shell".into(),
            exec: "ghostty".into(),
            terminal: false,
            icon: UiIcon::Terminal,
            icon_name: Some("com.mitchellh.ghostty".into()),
        },
        DesktopApp {
            id: "firefox".into(),
            demanding: false,
            name: "Firefox".into(),
            comment: "Web Browser".into(),
            keywords: "web internet browser".into(),
            exec: "firefox".into(),
            terminal: false,
            icon: UiIcon::Grid,
            icon_name: Some("firefox".into()),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_desktop_entry_and_strips_field_codes() {
        let text = "\
[Desktop Entry]
Type=Application
Name=Ghostty
Comment=Terminal emulator
Keywords=shell;console;
Exec=ghostty --gtk-single-instance=true %U
Icon=com.mitchellh.ghostty
Terminal=false
";
        let app = parse_desktop_text(text).expect("desktop app");
        assert_eq!(app.name, "Ghostty");
        assert_eq!(app.icon, UiIcon::Terminal);
        assert_eq!(
            split_exec(&app.exec),
            vec!["ghostty", "--gtk-single-instance=true"]
        );
    }

    #[test]
    fn skips_nodisplay_entries() {
        let text = "\
[Desktop Entry]
Type=Application
Name=HiddenHelper
Exec=/usr/bin/helper
NoDisplay=true
";
        assert!(parse_desktop_text(text).is_none());
    }
}
