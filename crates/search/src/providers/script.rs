//! Custom script provider configured in `search.conf` (`[provider.<name>]`), modeled on
//! noctalia's dmenu launcher entries.

use crate::config::{ProviderConfig, parse_icon};
use crate::match_score;
use crate::provider::{Outcome, Provider, ResultItem};
use crate::providers::{expand_tilde, shell_quote, spawn_shell};
use g1::uic::{UiIcon, tr};
use std::process::Command;

pub struct ScriptProvider {
    id: String,
    label: String,
    prefix: String,
    icon: UiIcon,
    global: bool,
    freeform: bool,
    priority: i32,
    command: Option<String>,
    exec: Option<String>,
}

impl ScriptProvider {
    pub fn new(id: String, cfg: ProviderConfig) -> ScriptProvider {
        let label = cfg.label.unwrap_or_else(|| id.clone());
        let prefix = cfg.prefix.unwrap_or_else(|| id.clone());
        let icon = cfg
            .icon
            .as_deref()
            .map(parse_icon)
            .unwrap_or(UiIcon::Command);
        ScriptProvider {
            id,
            label,
            prefix,
            icon,
            global: cfg.global.unwrap_or(false),
            freeform: cfg.freeform.unwrap_or(false),
            priority: cfg.priority.unwrap_or(0),
            command: cfg.command,
            exec: cfg.exec,
        }
    }

    fn run_candidates(&self, query: &str) -> Vec<(String, String)> {
        let Some(cmd_template) = &self.command else {
            return Vec::new();
        };
        let expanded = expand_command_tilde(cmd_template);
        let cmd = expanded.replace("{query}", &shell_quote(query));
        let Ok(out) = Command::new("sh").args(["-c", &cmd]).output() else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        parse_candidate_lines(&stdout)
    }
}

impl Provider for ScriptProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn label(&self) -> &str {
        &self.label
    }

    fn prefix(&self) -> Option<&str> {
        Some(&self.prefix)
    }

    fn global(&self) -> bool {
        self.global
    }

    fn icon(&self) -> UiIcon {
        self.icon
    }

    fn priority(&self) -> i32 {
        self.priority
    }

    fn search(&self, query: &str, active_prefix: Option<&str>, limit: usize) -> Vec<ResultItem> {
        let trimmed = query.trim();
        if active_prefix.is_none() && trimmed.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (title, value) in self.run_candidates(trimmed) {
            if let Some(s) = match_score::score_fields(trimmed, &title, &[&value]) {
                let raw_line = if value == title {
                    title.clone()
                } else {
                    format!("{title}\t{value}")
                };
                out.push(ResultItem {
                    provider_id: self.id.clone(),
                    badge: self.label.clone(),
                    title,
                    subtitle: value,
                    payload: raw_line,
                    icon: self.icon,
                    icon_name: None,
                    score: s,
                });
            }
        }
        out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
        out.truncate(limit);

        if out.is_empty() && self.freeform && !trimmed.is_empty() {
            out.push(ResultItem {
                provider_id: self.id.clone(),
                badge: self.label.clone(),
                title: trimmed.into(),
                subtitle: tr!(
                    "Run {label} with `{query}`",
                    label = self.label,
                    query = trimmed
                ),
                payload: trimmed.into(),
                icon: self.icon,
                icon_name: None,
                score: 600,
            });
        }
        out
    }

    fn execute(&self, item: &ResultItem, _secondary: bool) -> Result<Outcome, String> {
        let Some(exec_template) = &self.exec else {
            return Ok(Outcome::CopyAndClose(item.payload.clone()));
        };
        let value = item
            .payload
            .split_once('\t')
            .map(|(_, v)| v)
            .unwrap_or(&item.payload);
        let cmd = expand_command_tilde(exec_template)
            .replace("{selection}", &shell_quote(&item.payload))
            .replace("{value}", &shell_quote(value))
            .replace("{query}", &shell_quote(&item.title));
        spawn_shell(&cmd)?;
        Ok(Outcome::Close)
    }
}

fn expand_command_tilde(cmd: &str) -> String {
    if cmd.starts_with("~/") {
        let mut parts = cmd.splitn(2, char::is_whitespace);
        let first = parts.next().unwrap_or(cmd);
        let expanded = expand_tilde(first);
        if let Some(rest) = parts.next() {
            format!("{} {rest}", shell_quote(&expanded.display().to_string()))
        } else {
            shell_quote(&expanded.display().to_string())
        }
    } else {
        cmd.into()
    }
}

fn parse_candidate_lines(stdout: &str) -> Vec<(String, String)> {
    stdout
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty())
        .map(|line| match line.split_once('\t') {
            Some((title, value)) => (title.trim().into(), value.trim().into()),
            None => (line.trim().into(), line.trim().into()),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_script_candidates_and_supports_freeform() {
        let cfg = ProviderConfig {
            label: Some("Notes".into()),
            prefix: Some("notes".into()),
            freeform: Some(true),
            command: Some("printf 'Alpha\\t/tmp/a.md\\nBeta\\t/tmp/b.md\\n'".into()),
            exec: Some("echo {value}".into()),
            ..ProviderConfig::default()
        };
        let provider = ScriptProvider::new("notes".into(), cfg);
        let found = provider.search("alp", Some("notes"), 5);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Alpha");
        assert_eq!(found[0].subtitle, "/tmp/a.md");

        let free = provider.search("new-note", Some("notes"), 5);
        assert_eq!(free.len(), 1);
        assert_eq!(free[0].title, "new-note");
    }
}
