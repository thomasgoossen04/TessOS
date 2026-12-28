//! Shell command provider: completes executables on `$PATH` and runs arbitrary commands.

use crate::match_score;
use crate::provider::{Outcome, Provider, ResultItem};
use crate::providers::{shell_quote, spawn_in_terminal, spawn_shell};
use g1::uic::{UiIcon, tr};
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

pub struct CommandsProvider {
    terminal: String,
    binaries: Vec<String>,
}

impl CommandsProvider {
    pub fn new(terminal: String) -> CommandsProvider {
        CommandsProvider {
            terminal,
            binaries: scan_path_executables(),
        }
    }
}

impl Provider for CommandsProvider {
    fn id(&self) -> &str {
        "commands"
    }

    fn label(&self) -> &str {
        "Commands"
    }

    fn translated_label(&self) -> String {
        tr!("Commands")
    }

    fn prefix(&self) -> Option<&str> {
        Some("cmd")
    }

    fn aliases(&self) -> Vec<String> {
        vec!["run".into(), "commands".into()]
    }

    fn global(&self) -> bool {
        false
    }

    fn icon(&self) -> UiIcon {
        UiIcon::Terminal
    }

    fn search(&self, query: &str, _active_prefix: Option<&str>, limit: usize) -> Vec<ResultItem> {
        let trimmed = query.trim();
        let mut out = Vec::new();
        if !trimmed.is_empty() {
            out.push(ResultItem {
                provider_id: self.id().into(),
                badge: tr!("Run"),
                title: trimmed.into(),
                subtitle: tr!("Run command (Shift+Enter: run in terminal)"),
                payload: trimmed.into(),
                icon: UiIcon::Terminal,
                icon_name: None,
                score: 1200,
            });
        }
        let first_word = trimmed.split_whitespace().next().unwrap_or("");
        if !trimmed.contains(' ') {
            for bin in &self.binaries {
                if bin == first_word {
                    continue;
                }
                if let Some(s) = match_score::score(first_word, bin) {
                    out.push(ResultItem {
                        provider_id: self.id().into(),
                        badge: tr!("Bin"),
                        title: bin.clone(),
                        subtitle: tr!("Executable on $PATH (Shift+Enter: run in terminal)"),
                        payload: bin.clone(),
                        icon: UiIcon::Terminal,
                        icon_name: None,
                        score: s,
                    });
                }
                if out.len() >= limit * 3 {
                    break;
                }
            }
        }
        out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
        out.truncate(limit);
        out
    }

    fn execute(&self, item: &ResultItem, secondary: bool) -> Result<Outcome, String> {
        if secondary {
            let prompt = shell_quote(&tr!("Press any key…"));
            let cmd = format!("{}; echo; read -n 1 -s -r -p {prompt}", item.payload);
            spawn_in_terminal(&self.terminal, None, &["sh".into(), "-lc".into(), cmd])?;
        } else {
            spawn_shell(&item.payload)?;
        }
        Ok(Outcome::Close)
    }
}

fn scan_path_executables() -> Vec<String> {
    let mut found = BTreeSet::new();
    let Some(path_var) = std::env::var_os("PATH") else {
        return Vec::new();
    };
    for dir in std::env::split_paths(&path_var) {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path: PathBuf = entry.path();
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            if !meta.is_file() || (meta.permissions().mode() & 0o111 == 0) {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                found.insert(name.to_owned());
            }
        }
    }
    found.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_exact_command_first() {
        let provider = CommandsProvider {
            terminal: "ghostty".into(),
            binaries: vec!["ls".into(), "lsblk".into(), "lscpu".into()],
        };
        let items = provider.search("ls -la", Some("cmd"), 5);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "ls -la");

        let single = provider.search("ls", Some("cmd"), 5);
        assert_eq!(single[0].title, "ls");
        assert!(single.iter().any(|i| i.title == "lsblk"));
    }
}
