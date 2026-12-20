//! File and directory search provider with direct path browsing and bounded tree walk.

use crate::config::SearchConfig;
use crate::match_score;
use crate::provider::{Outcome, Provider, ResultItem};
use crate::providers::{expand_tilde, shorten_home, spawn_detached};
use g1::uic::LucideIcon;
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};

const DEFAULT_ROOTS: &[&str] = &[
    "~/Desktop",
    "~/Documents",
    "~/Downloads",
    "~/Pictures",
    "~/Music",
    "~/Videos",
    "~/Dev",
];

const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    ".cache",
    "__pycache__",
    ".venv",
    "dist",
    "build",
    ".local",
];

const MAX_DEPTH: usize = 4;
const MAX_VISITED: usize = 4000;

pub struct FilesProvider {
    roots: Vec<PathBuf>,
}

impl FilesProvider {
    pub fn new(config: &SearchConfig) -> FilesProvider {
        let roots = config
            .list_option("files", "roots", DEFAULT_ROOTS)
            .into_iter()
            .map(|r| expand_tilde(&r))
            .filter(|p| p.is_dir())
            .collect();
        FilesProvider { roots }
    }

    pub fn with_roots(roots: Vec<PathBuf>) -> FilesProvider {
        FilesProvider { roots }
    }
}

impl Provider for FilesProvider {
    fn id(&self) -> &str {
        "files"
    }

    fn label(&self) -> &str {
        "Files"
    }

    fn prefix(&self) -> Option<&str> {
        Some("files")
    }

    fn aliases(&self) -> Vec<String> {
        vec!["f".into()]
    }

    fn icon(&self) -> LucideIcon {
        LucideIcon::File
    }

    fn priority(&self) -> i32 {
        -40
    }

    fn search(&self, query: &str, active_prefix: Option<&str>, limit: usize) -> Vec<ResultItem> {
        let trimmed = query.trim();
        if trimmed.starts_with('/') || trimmed.starts_with("~/") || trimmed == "~" {
            return browse_path(self.id(), trimmed, limit);
        }
        // In global search, wait for at least 2 characters before walking the filesystem.
        if active_prefix.is_none() && trimmed.len() < 2 {
            return Vec::new();
        }
        if trimmed.is_empty() {
            return self
                .roots
                .iter()
                .take(limit)
                .map(|root| {
                    let name = root
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| shorten_home(root));
                    ResultItem {
                        provider_id: self.id().into(),
                        badge: "Folder".into(),
                        title: name,
                        subtitle: shorten_home(root),
                        payload: root.display().to_string(),
                        icon: LucideIcon::Folder,
                        icon_name: None,
                        score: 400,
                    }
                })
                .collect();
        }

        let mut matches = Vec::new();
        let mut queue: VecDeque<(PathBuf, usize)> =
            self.roots.iter().cloned().map(|r| (r, 0)).collect();
        let mut visited = 0usize;

        while let Some((dir, depth)) = queue.pop_front() {
            if visited >= MAX_VISITED {
                break;
            }
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                visited += 1;
                if visited >= MAX_VISITED {
                    break;
                }
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if name.starts_with('.') || SKIP_DIRS.contains(&name) {
                    continue;
                }
                let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
                let short = shorten_home(&path);
                if let Some(s) = match_score::score_fields(trimmed, name, &[&short]) {
                    matches.push(ResultItem {
                        provider_id: self.id().into(),
                        badge: if is_dir { "Folder" } else { "File" }.into(),
                        title: name.into(),
                        subtitle: short,
                        payload: path.display().to_string(),
                        icon: if is_dir {
                            LucideIcon::Folder
                        } else {
                            LucideIcon::File
                        },
                        icon_name: None,
                        score: s - (depth as i32 * 15),
                    });
                }
                if is_dir && depth + 1 < MAX_DEPTH {
                    queue.push_back((path, depth + 1));
                }
            }
        }

        matches.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
        matches.truncate(limit);
        matches
    }

    fn execute(&self, item: &ResultItem, secondary: bool) -> Result<Outcome, String> {
        if secondary {
            return Ok(Outcome::CopyAndClose(item.payload.clone()));
        }
        spawn_detached("xdg-open", std::slice::from_ref(&item.payload))?;
        Ok(Outcome::Close)
    }
}

fn browse_path(provider_id: &str, raw: &str, limit: usize) -> Vec<ResultItem> {
    let expanded = expand_tilde(raw);
    let (dir, filter) = if raw.ends_with('/') || expanded.is_dir() {
        (expanded, "")
    } else {
        let parent = expanded
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("/"));
        let stem = expanded.file_name().and_then(|n| n.to_str()).unwrap_or("");
        (parent, stem)
    };
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !filter.starts_with('.') && name.starts_with('.') {
            continue;
        }
        if let Some(s) = match_score::score(filter, name) {
            let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
            out.push(ResultItem {
                provider_id: provider_id.into(),
                badge: if is_dir { "Folder" } else { "File" }.into(),
                title: name.into(),
                subtitle: shorten_home(&path),
                payload: path.display().to_string(),
                icon: if is_dir {
                    LucideIcon::Folder
                } else {
                    LucideIcon::File
                },
                icon_name: None,
                score: s,
            });
        }
    }
    out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
    out.truncate(limit);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_files_under_configured_roots() {
        let dir = std::env::temp_dir().join(format!("tess-search-files-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("notes")).expect("mkdir");
        fs::write(dir.join("notes/budget.md"), "100").expect("write");
        fs::create_dir_all(dir.join("node_modules/ignored")).expect("mkdir");
        fs::write(dir.join("node_modules/ignored/budget.js"), "").expect("write");

        let provider = FilesProvider::with_roots(vec![dir.clone()]);
        let items = provider.search("budget", Some("files"), 10);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "budget.md");

        let _ = fs::remove_dir_all(&dir);
    }
}
