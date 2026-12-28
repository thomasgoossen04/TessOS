//! TessOS settings pages and configuration shortcuts provider.

use crate::match_score;
use crate::provider::{Outcome, Provider, ResultItem};
use crate::providers::{expand_tilde, spawn_detached, spawn_in_terminal};
use g1::uic::{UiIcon, tr};

struct SettingsPage {
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    keywords: &'static str,
    icon: UiIcon,
    action: SettingsAction,
}

#[derive(Clone, Copy)]
enum SettingsAction {
    Run(&'static str),
    EditConfig(&'static str),
}

const PAGES: &[SettingsPage] = &[
    SettingsPage {
        id: "appearance",
        title: "Appearance & Theme",
        subtitle: "Change TessOS theme, wallpaper, layout and panels (tess-setup)",
        keywords: "theme colors dark light wallpaper layout setup appearance",
        icon: UiIcon::Palette,
        action: SettingsAction::Run("tess-setup"),
    },
    SettingsPage {
        id: "bar",
        title: "Bar & Taskbar Config",
        subtitle: "Edit ~/.config/tessos/bar.conf",
        keywords: "bar taskbar dock panel modules status",
        icon: UiIcon::Monitor,
        action: SettingsAction::EditConfig("~/.config/tessos/bar.conf"),
    },
    SettingsPage {
        id: "widgets",
        title: "Desktop Widgets (shell.conf)",
        subtitle: "Edit ~/.config/tessos/shell.conf",
        keywords: "widgets shell clock monitors placement",
        icon: UiIcon::Grid,
        action: SettingsAction::EditConfig("~/.config/tessos/shell.conf"),
    },
    SettingsPage {
        id: "search",
        title: "Spotlight Search Providers",
        subtitle: "Edit ~/.config/tessos/search.conf",
        keywords: "spotlight search launcher providers prefixes",
        icon: UiIcon::Search,
        action: SettingsAction::EditConfig("~/.config/tessos/search.conf"),
    },
    SettingsPage {
        id: "desktop",
        title: "Hyprland & Keybinds",
        subtitle: "Edit ~/.config/tessos/desktop.lua",
        keywords: "hyprland keybinds shortcuts keyboard mouse layout window rules",
        icon: UiIcon::Keyboard,
        action: SettingsAction::EditConfig("~/.config/tessos/desktop.lua"),
    },
    SettingsPage {
        id: "strata",
        title: "AI & Strata Settings",
        subtitle: "Edit ~/.config/tessos/strata.conf",
        keywords: "ai llm strata model local server agent",
        icon: UiIcon::Sparkles,
        action: SettingsAction::EditConfig("~/.config/tessos/strata.conf"),
    },
    SettingsPage {
        id: "system-notes",
        title: "System Notes",
        subtitle: "Edit ~/.local/share/tessos/system/AGENTS.md",
        keywords: "notes docs system agents troubleshooting hardware",
        icon: UiIcon::FileText,
        action: SettingsAction::EditConfig("~/.local/share/tessos/system/AGENTS.md"),
    },
];

impl SettingsPage {
    fn translated_title(&self) -> String {
        match self.id {
            "appearance" => tr!("Appearance & Theme"),
            "bar" => tr!("Bar & Taskbar Config"),
            "widgets" => tr!("Desktop Widgets (shell.conf)"),
            "search" => tr!("Spotlight Search Providers"),
            "desktop" => tr!("Hyprland & Keybinds"),
            "strata" => tr!("AI & Strata Settings"),
            "system-notes" => tr!("System Notes"),
            _ => self.title.into(),
        }
    }

    fn translated_subtitle(&self) -> String {
        match self.action {
            SettingsAction::Run(_) => {
                tr!("Change TessOS theme, wallpaper, layout and panels (tess-setup)")
            }
            SettingsAction::EditConfig(path) => tr!("Edit {path}", path = path),
        }
    }
}

pub struct SettingsProvider {
    terminal: String,
}

impl SettingsProvider {
    pub fn new(terminal: String) -> SettingsProvider {
        SettingsProvider { terminal }
    }
}

impl Provider for SettingsProvider {
    fn id(&self) -> &str {
        "settings"
    }

    fn label(&self) -> &str {
        "Settings"
    }

    fn translated_label(&self) -> String {
        tr!("Settings")
    }

    fn prefix(&self) -> Option<&str> {
        Some("settings")
    }

    fn aliases(&self) -> Vec<String> {
        vec!["set".into(), "config".into()]
    }

    fn icon(&self) -> UiIcon {
        UiIcon::Settings
    }

    fn priority(&self) -> i32 {
        30
    }

    fn search(&self, query: &str, active_prefix: Option<&str>, limit: usize) -> Vec<ResultItem> {
        if active_prefix.is_none() && query.trim().is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for page in PAGES {
            let title = page.translated_title();
            let subtitle = page.translated_subtitle();
            if let Some(s) = match_score::score_fields(
                query,
                &title,
                &[&subtitle, page.title, page.subtitle, page.keywords],
            ) {
                out.push(ResultItem {
                    provider_id: self.id().into(),
                    badge: tr!("Settings"),
                    title,
                    subtitle,
                    payload: page.id.into(),
                    icon: page.icon,
                    icon_name: None,
                    score: s,
                });
            }
        }
        out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
        out.truncate(limit);
        out
    }

    fn execute(&self, item: &ResultItem, _secondary: bool) -> Result<Outcome, String> {
        let Some(page) = PAGES.iter().find(|p| p.id == item.payload) else {
            return Err(tr!("unknown settings page `{page}`", page = item.payload));
        };
        match page.action {
            SettingsAction::Run(program) => {
                spawn_detached(program, &[])?;
            }
            SettingsAction::EditConfig(path) => {
                let full = expand_tilde(path);
                let editor = std::env::var("EDITOR")
                    .ok()
                    .filter(|e| !e.trim().is_empty())
                    .unwrap_or_else(|| "nano".into());
                spawn_in_terminal(
                    &self.terminal,
                    full.parent(),
                    &[editor, full.display().to_string()],
                )?;
            }
        }
        Ok(Outcome::Close)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_settings_pages_by_keyword() {
        let provider = SettingsProvider::new("ghostty".into());
        let results = provider.search("wallpaper", None, 5);
        assert!(!results.is_empty());
        assert_eq!(results[0].payload, "appearance");
    }
}
