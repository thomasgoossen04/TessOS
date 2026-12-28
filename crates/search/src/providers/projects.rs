//! Project picker provider: lists project folders and presets and opens an AI coding CLI in the
//! chosen folder, modeled on the owner's `~/Dev/dotfiles/.config/noctalia/` picker.

use crate::config::{DEFAULT_CLIS, SearchConfig};
use crate::match_score;
use crate::provider::{Outcome, Provider, ResultItem};
use crate::providers::{expand_tilde, shorten_home, spawn_in_terminal};
use g1::uic::{UiIcon, tr};
use std::fs;
use std::path::PathBuf;

const DEFAULT_ROOTS: &[&str] = &["~/Dev"];
const DEFAULT_PRESETS: &[&str] = &["~/Dev/dotfiles/claude/presets"];

#[derive(Debug, Clone)]
struct ProjectEntry {
    title: String,
    path: PathBuf,
    is_preset: bool,
}

pub struct ProjectsProvider {
    terminal: String,
    clis: Vec<String>,
    entries: Vec<ProjectEntry>,
}

impl ProjectsProvider {
    pub fn new(config: &SearchConfig) -> ProjectsProvider {
        let clis = config.list_option("projects", "clis", DEFAULT_CLIS);
        let roots: Vec<PathBuf> = config
            .list_option("projects", "roots", DEFAULT_ROOTS)
            .into_iter()
            .map(|r| expand_tilde(&r))
            .collect();
        let presets: Vec<PathBuf> = config
            .list_option("projects", "presets", DEFAULT_PRESETS)
            .into_iter()
            .map(|r| expand_tilde(&r))
            .collect();
        let mut entries = scan_projects(&roots, &presets);
        if let Some(home) = std::env::var_os("HOME") {
            let sys_notes = PathBuf::from(home).join(".local/share/tessos/system");
            if sys_notes.is_dir() {
                entries.push(ProjectEntry {
                    title: tr!("Preset: TessOS system"),
                    path: sys_notes,
                    is_preset: true,
                });
                entries.sort_by_key(|a| a.title.to_lowercase());
            }
        }
        ProjectsProvider {
            terminal: config.terminal.clone(),
            clis,
            entries,
        }
    }

    pub fn with_entries(
        terminal: String,
        clis: Vec<String>,
        roots: &[PathBuf],
        presets: &[PathBuf],
    ) -> ProjectsProvider {
        ProjectsProvider {
            terminal,
            clis,
            entries: scan_projects(roots, presets),
        }
    }

    fn selected_cli<'a>(&'a self, active_prefix: Option<&str>) -> &'a str {
        if let Some(prefix) = active_prefix
            && let Some(cli) = self.clis.iter().find(|c| c.eq_ignore_ascii_case(prefix))
        {
            return cli.as_str();
        }
        self.clis.first().map(String::as_str).unwrap_or("claude")
    }
}

impl Provider for ProjectsProvider {
    fn id(&self) -> &str {
        "projects"
    }

    fn label(&self) -> &str {
        "Projects (AI CLI)"
    }

    fn translated_label(&self) -> String {
        tr!("Projects (AI CLI)")
    }

    fn prefix(&self) -> Option<&str> {
        Some("projects")
    }

    fn aliases(&self) -> Vec<String> {
        let mut out = vec!["p".into()];
        out.extend(self.clis.iter().cloned());
        out
    }

    fn global(&self) -> bool {
        false
    }

    fn icon(&self) -> UiIcon {
        UiIcon::Bot
    }

    fn search(&self, query: &str, active_prefix: Option<&str>, limit: usize) -> Vec<ResultItem> {
        let cli = self.selected_cli(active_prefix);
        let trimmed = query.trim();
        let mut out = Vec::new();
        for entry in &self.entries {
            let short = shorten_home(&entry.path);
            if let Some(s) = match_score::score_fields(trimmed, &entry.title, &[&short]) {
                out.push(ResultItem {
                    provider_id: self.id().into(),
                    badge: cli.into(),
                    title: entry.title.clone(),
                    subtitle: tr!(
                        "{path}  (Tab: switch CLI, Shift+Enter: shell)",
                        path = short
                    ),
                    payload: format!("{cli}\t{}", entry.path.display()),
                    icon: if entry.is_preset {
                        UiIcon::Sparkles
                    } else {
                        UiIcon::Code
                    },
                    icon_name: None,
                    score: s + if entry.is_preset { 15 } else { 0 },
                });
            }
        }
        out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
        out.truncate(limit);

        // Freeform path entry when nothing matched or the user typed a path.
        if !trimmed.is_empty()
            && (out.is_empty() || trimmed.starts_with('/') || trimmed.starts_with('~'))
        {
            let expanded = expand_tilde(trimmed);
            if expanded.is_dir() {
                out.insert(
                    0,
                    ResultItem {
                        provider_id: self.id().into(),
                        badge: cli.into(),
                        title: tr!(
                            "Open {cli} in {path}",
                            cli = cli,
                            path = shorten_home(&expanded)
                        ),
                        subtitle: expanded.display().to_string(),
                        payload: format!("{cli}\t{}", expanded.display()),
                        icon: UiIcon::Folder,
                        icon_name: None,
                        score: 1200,
                    },
                );
                out.truncate(limit);
            }
        }
        out
    }

    fn execute(&self, item: &ResultItem, secondary: bool) -> Result<Outcome, String> {
        let (cli, raw_path) = item
            .payload
            .split_once('\t')
            .unwrap_or(("claude", item.payload.as_str()));
        let path = expand_tilde(raw_path);
        if !path.is_dir() {
            return Err(tr!("not a directory: {path}", path = path.display()));
        }
        if secondary {
            spawn_in_terminal(&self.terminal, Some(&path), &[])?;
        } else {
            let resolved_cli = resolve_cli_binary(cli);
            spawn_in_terminal(&self.terminal, Some(&path), &[resolved_cli])?;
        }
        Ok(Outcome::Close)
    }
}

fn resolve_cli_binary(cli: &str) -> String {
    if let Some(home) = std::env::var_os("HOME") {
        let local = PathBuf::from(home).join(".local/bin").join(cli);
        if local.is_file() {
            return local.display().to_string();
        }
    }
    cli.into()
}

fn scan_projects(roots: &[PathBuf], presets: &[PathBuf]) -> Vec<ProjectEntry> {
    let mut entries = Vec::new();
    for preset_root in presets {
        let Ok(read) = fs::read_dir(preset_root) else {
            continue;
        };
        for item in read.flatten() {
            let path = item.path();
            if !path.is_dir() {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.starts_with('.') {
                    continue;
                }
                entries.push(ProjectEntry {
                    title: tr!("Preset: {name}", name = name),
                    path,
                    is_preset: true,
                });
            }
        }
    }
    for root in roots {
        let Ok(read) = fs::read_dir(root) else {
            continue;
        };
        for item in read.flatten() {
            let path = item.path();
            if !path.is_dir() {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.starts_with('.') {
                    continue;
                }
                entries.push(ProjectEntry {
                    title: name.into(),
                    path,
                    is_preset: false,
                });
            }
        }
    }
    entries.sort_by_key(|a| a.title.to_lowercase());
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_projects_and_switches_cli_by_prefix() {
        let dir = std::env::temp_dir().join(format!("proj-picker-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("TessOS")).expect("mkdir");
        fs::create_dir_all(dir.join("g1")).expect("mkdir");

        let provider = ProjectsProvider::with_entries(
            "ghostty".into(),
            vec!["claude".into(), "agy".into(), "codex".into(), "qwen".into()],
            std::slice::from_ref(&dir),
            &[],
        );

        let items = provider.search("tess", Some("agy"), 5);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "TessOS");
        assert_eq!(items[0].badge, "agy");
        assert!(items[0].payload.starts_with("agy\t"));

        let _ = fs::remove_dir_all(&dir);
    }
}
