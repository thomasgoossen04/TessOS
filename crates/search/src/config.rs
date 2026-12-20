//! Configuration for `tess-search` (`~/.config/tessos/search.conf`).
//!
//! Controls which providers are enabled, their order and options, and defines custom script
//! providers on the model of noctalia's dmenu launcher entries.

use g1::uic::LucideIcon;
use std::collections::BTreeMap;

/// Default `search.conf` template showing how to configure or add providers.
pub const TEMPLATE: &str = "\
# Spotlight search configuration (`~/.config/tessos/search.conf`).
#
# Built-in providers: apps, windows, calc, settings, files, commands, projects.
# Add custom script providers with `[provider.<name>]` sections (requires `command` and `exec`).
#
# [search]
# providers = apps, windows, calc, settings, files, commands, projects
# disabled =
# max_results = 10
# terminal = ghostty
#
# [provider.projects]
# roots = ~/Dev
# clis = claude, agy, codex, qwen
#
# Example custom provider:
# [provider.notes]
# label = Notes
# prefix = notes
# icon = file-text
# global = false
# freeform = true
# command = ~/.config/tessos/search-notes.sh
# exec = ghostty -e nvim {selection}
";

/// Default order of built-in providers.
pub const DEFAULT_PROVIDERS: &[&str] = &[
    "apps", "windows", "calc", "settings", "files", "commands", "projects",
];

/// Default AI coding CLIs offered by the project picker.
pub const DEFAULT_CLIS: &[&str] = &["claude", "agy", "codex", "qwen"];

/// Top-level spotlight configuration parsed from `search.conf`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchConfig {
    /// Ordered list of enabled provider ids (built-in or custom).
    pub providers: Vec<String>,
    /// Provider ids explicitly disabled even if listed or built-in.
    pub disabled: Vec<String>,
    /// Maximum results shown in the list at once.
    pub max_results: usize,
    /// Terminal emulator used for terminal apps, commands and project CLIs.
    pub terminal: String,
    /// Per-provider overrides and custom script provider definitions.
    pub provider_configs: BTreeMap<String, ProviderConfig>,
}

impl Default for SearchConfig {
    fn default() -> SearchConfig {
        SearchConfig {
            providers: DEFAULT_PROVIDERS.iter().map(|s| (*s).into()).collect(),
            disabled: Vec::new(),
            max_results: 10,
            terminal: "ghostty".into(),
            provider_configs: BTreeMap::new(),
        }
    }
}

/// Settings for a built-in provider override or a custom script provider.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderConfig {
    pub enabled: Option<bool>,
    pub label: Option<String>,
    pub prefix: Option<String>,
    pub icon: Option<String>,
    pub global: Option<bool>,
    pub freeform: Option<bool>,
    pub priority: Option<i32>,
    /// Shell command that prints candidate lines (`title<TAB>value` or `title`).
    pub command: Option<String>,
    /// Shell command run on selection (`{selection}`, `{value}`, `{query}`).
    pub exec: Option<String>,
    /// Extra provider-specific keys (such as `roots`, `clis`, `presets`).
    pub extra: BTreeMap<String, String>,
}

impl ProviderConfig {
    /// True when this section defines a custom script provider.
    pub fn is_script(&self) -> bool {
        self.command.is_some() || self.exec.is_some()
    }
}

impl SearchConfig {
    /// Whether `id` is enabled under this configuration.
    pub fn is_enabled(&self, id: &str) -> bool {
        if self.disabled.iter().any(|d| d == id) {
            return false;
        }
        if let Some(cfg) = self.provider_configs.get(id)
            && let Some(enabled) = cfg.enabled
        {
            return enabled;
        }
        if self.providers.iter().any(|p| p == id) {
            return true;
        }
        // Custom script providers defined in `[provider.<id>]` are enabled by default unless
        // disabled or omitted when `enabled = false`.
        self.provider_configs
            .get(id)
            .is_some_and(ProviderConfig::is_script)
    }

    /// Returns the configured list of roots for a provider, falling back to `default`.
    pub fn list_option(&self, id: &str, key: &str, default: &[&str]) -> Vec<String> {
        self.provider_configs
            .get(id)
            .and_then(|c| c.extra.get(key))
            .map(|v| parse_list(v))
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| default.iter().map(|s| (*s).into()).collect())
    }
}

/// Maps an icon name from `search.conf` to a `LucideIcon`.
pub fn parse_icon(name: &str) -> LucideIcon {
    match name.trim().to_ascii_lowercase().as_str() {
        "search" => LucideIcon::Search,
        "app" | "apps" | "grid" | "layout-grid" => LucideIcon::LayoutGrid,
        "window" | "windows" | "app-window" => LucideIcon::AppWindow,
        "calc" | "calculator" => LucideIcon::Calculator,
        "terminal" | "cmd" | "command" => LucideIcon::Terminal,
        "file" | "files" => LucideIcon::File,
        "file-text" | "notes" => LucideIcon::FileText,
        "folder" | "dir" => LucideIcon::Folder,
        "settings" | "gear" => LucideIcon::Settings,
        "bot" | "robot" => LucideIcon::Bot,
        "sparkles" | "ai" => LucideIcon::Sparkles,
        "code" | "project" | "projects" => LucideIcon::Code,
        "palette" | "theme" => LucideIcon::Palette,
        "keyboard" => LucideIcon::Keyboard,
        "monitor" | "display" => LucideIcon::Monitor,
        _ => LucideIcon::Command,
    }
}

fn parse_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "1" => Some(true),
        "false" | "no" | "0" => Some(false),
        _ => None,
    }
}

/// Parses `search.conf`, returning the configuration and any skipped invalid lines.
pub fn parse(text: &str) -> (SearchConfig, Vec<String>) {
    enum Section {
        None,
        Search,
        Provider(String),
    }

    let mut config = SearchConfig::default();
    let mut problems = Vec::new();
    let mut current = Section::None;

    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut wrong = |msg: String| problems.push(format!("line {}: {msg}", index + 1));
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let name = header.trim();
            if name == "search" {
                current = Section::Search;
            } else if let Some(id) = name.strip_prefix("provider.") {
                let id = id.trim();
                if id.is_empty() {
                    wrong("empty provider name".into());
                    current = Section::None;
                } else {
                    config.provider_configs.entry(id.into()).or_default();
                    current = Section::Provider(id.into());
                }
            } else {
                wrong(format!("unknown section `[{name}]`"));
                current = Section::None;
            }
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            wrong("expected `key = value`".into());
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match &current {
            Section::None => wrong(format!("`{key}` is outside any section")),
            Section::Search => match key {
                "providers" => config.providers = parse_list(value),
                "disabled" => config.disabled = parse_list(value),
                "max_results" => match value.parse::<usize>() {
                    Ok(n) if (1..=100).contains(&n) => config.max_results = n,
                    _ => wrong(format!("`{value}` is no max_results (1..100)")),
                },
                "terminal" if !value.is_empty() => config.terminal = value.into(),
                _ => wrong(format!("`{key}` is no search setting")),
            },
            Section::Provider(id) => {
                let entry = config.provider_configs.entry(id.clone()).or_default();
                match key {
                    "enabled" => match parse_bool(value) {
                        Some(b) => entry.enabled = Some(b),
                        None => wrong("`enabled` must be true or false".into()),
                    },
                    "label" => entry.label = Some(value.into()),
                    "prefix" => entry.prefix = Some(value.trim_start_matches('/').into()),
                    "icon" => entry.icon = Some(value.into()),
                    "global" => match parse_bool(value) {
                        Some(b) => entry.global = Some(b),
                        None => wrong("`global` must be true or false".into()),
                    },
                    "freeform" => match parse_bool(value) {
                        Some(b) => entry.freeform = Some(b),
                        None => wrong("`freeform` must be true or false".into()),
                    },
                    "priority" => match value.parse::<i32>() {
                        Ok(p) => entry.priority = Some(p),
                        Err(_) => wrong(format!("`{value}` is no priority")),
                    },
                    "command" => entry.command = Some(value.into()),
                    "exec" => entry.exec = Some(value.into()),
                    _ => {
                        entry.extra.insert(key.into(), value.into());
                    }
                }
            }
        }
    }

    (config, problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_parses_cleanly_to_defaults() {
        let (cfg, problems) = parse(TEMPLATE);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(cfg, SearchConfig::default());
    }

    #[test]
    fn parses_custom_provider_and_disabled_builtin() {
        let text = "\
[search]
disabled = files
max_results = 15
terminal = alacritty

[provider.notes]
label = Notes
prefix = /notes
icon = file-text
global = false
freeform = true
command = ~/.config/tessos/notes.sh
exec = ghostty -e nvim {selection}
";
        let (cfg, problems) = parse(text);
        assert!(problems.is_empty(), "{problems:?}");
        assert!(!cfg.is_enabled("files"));
        assert!(cfg.is_enabled("apps"));
        assert!(cfg.is_enabled("notes"));
        assert_eq!(cfg.max_results, 15);
        assert_eq!(cfg.terminal, "alacritty");
        let notes = &cfg.provider_configs["notes"];
        assert_eq!(notes.prefix.as_deref(), Some("notes"));
        assert_eq!(notes.freeform, Some(true));
        assert!(notes.is_script());
    }
}
