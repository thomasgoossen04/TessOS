//! `~/.config/tessos/oled.conf`: how each monitor is protected against burn-in. A monitor without
//! a section has none.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// When a bar or dock is on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PanelMode {
    #[default]
    Always,
    /// Darkened until the mouse is over it.
    Dim,
    /// Hidden until the mouse is at its edge.
    AutoHide,
    /// Hidden while a window is where it goes, until the mouse is at its edge.
    Overlap,
}

impl PanelMode {
    pub const ALL: [PanelMode; 4] = [
        PanelMode::Always,
        PanelMode::Dim,
        PanelMode::AutoHide,
        PanelMode::Overlap,
    ];

    pub fn name(self) -> &'static str {
        match self {
            PanelMode::Always => "always",
            PanelMode::Dim => "dim",
            PanelMode::AutoHide => "auto-hide",
            PanelMode::Overlap => "overlap",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PanelMode::Always => "Always visible",
            PanelMode::Dim => "Dim until hovered",
            PanelMode::AutoHide => "Auto-hide",
            PanelMode::Overlap => "Hide behind windows",
        }
    }

    pub fn parse(name: &str) -> Option<PanelMode> {
        PanelMode::ALL.into_iter().find(|mode| mode.name() == name)
    }

    /// Whether the panel can leave the screen. Windows then use its place too.
    pub fn hides(self) -> bool {
        matches!(self, PanelMode::AutoHide | PanelMode::Overlap)
    }
}

/// The longest delay before a panel shows or hides, in milliseconds.
pub const DELAY_MAX: u32 = 10_000;
/// How bright a dimmed panel can be, in percent.
pub const DIM_LEVELS: std::ops::RangeInclusive<u8> = 10..=90;

/// What protects one monitor. The default is no protection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Protection {
    pub bar: PanelMode,
    /// The mode of the taskbar or dock.
    pub dock: PanelMode,
    /// How long the mouse is at the edge before a hidden panel shows, in milliseconds.
    pub reveal_delay: u32,
    /// How long the mouse is away before a panel hides or dims, in milliseconds.
    pub hide_delay: u32,
    /// The brightness of a dimmed panel, in percent.
    pub dim_level: u8,
    /// Moves what a panel holds by a few pixels every few minutes.
    pub shift: bool,
}

impl Default for Protection {
    fn default() -> Protection {
        Protection {
            bar: PanelMode::Always,
            dock: PanelMode::Always,
            reveal_delay: 150,
            hide_delay: 800,
            dim_level: 40,
            shift: false,
        }
    }
}

impl Protection {
    /// The mode of the panel `section` of `bar.conf`: `taskbar` is the dock, any other a bar.
    pub fn panel(&self, section: &str) -> PanelMode {
        if section == "taskbar" {
            self.dock
        } else {
            self.bar
        }
    }

    /// Changes one setting; a wrong value or key changes nothing.
    fn set(&mut self, key: &str, value: &str) {
        let delay = |old: u32| value.parse().map_or(old, |ms: u32| ms.min(DELAY_MAX));
        let flag = |old: bool| match value {
            "true" => true,
            "false" => false,
            _ => old,
        };
        match key {
            "bar" => self.bar = PanelMode::parse(value).unwrap_or(self.bar),
            "dock" => self.dock = PanelMode::parse(value).unwrap_or(self.dock),
            "reveal-delay" => self.reveal_delay = delay(self.reveal_delay),
            "hide-delay" => self.hide_delay = delay(self.hide_delay),
            "dim-level" => {
                self.dim_level = value.parse().map_or(self.dim_level, |level: u8| {
                    level.clamp(*DIM_LEVELS.start(), *DIM_LEVELS.end())
                });
            }
            "shift" => self.shift = flag(self.shift),
            _ => {}
        }
    }

    fn text(&self) -> String {
        format!(
            "bar = {}\ndock = {}\nreveal-delay = {}\nhide-delay = {}\ndim-level = {}\nshift = {}\n",
            self.bar.name(),
            self.dock.name(),
            self.reveal_delay,
            self.hide_delay,
            self.dim_level,
            self.shift,
        )
    }
}

/// Whether `name` can be a monitor's connector, such as `DP-1`. Names go into commands and Lua.
pub fn is_connector(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// The protection of every monitor, by its connector.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Oled {
    pub monitors: BTreeMap<String, Protection>,
}

impl Oled {
    pub fn file(home: &Path) -> PathBuf {
        home.join(".config/tessos/oled.conf")
    }

    /// Lines that are wrong are left out.
    pub fn parse(text: &str) -> Oled {
        let mut oled = Oled::default();
        let mut monitor: Option<String> = None;
        for line in text.lines().map(str::trim) {
            if line.starts_with('#') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                monitor = Some(name.trim().to_owned()).filter(|name| is_connector(name));
                if let Some(name) = &monitor {
                    oled.monitors.entry(name.clone()).or_default();
                }
            } else if let Some((key, value)) = line.split_once('=')
                && let Some(protection) = monitor.as_ref().and_then(|m| oled.monitors.get_mut(m))
            {
                protection.set(key.trim(), value.trim());
            }
        }
        oled
    }

    pub fn text(&self) -> String {
        let mut text = String::from(
            "# Protection of OLED monitors, read again whenever this file is saved.\n\
             # A [section] is a monitor, such as [DP-1].\n\
             # bar, dock: always, dim, auto-hide or overlap. Delays are in milliseconds.\n",
        );
        for (name, protection) in &self.monitors {
            text += &format!("\n[{name}]\n{}", protection.text());
        }
        text
    }

    pub fn load(home: &Path) -> Oled {
        Oled::parse(&std::fs::read_to_string(Oled::file(home)).unwrap_or_default())
    }

    pub fn save(&self, home: &Path) -> Result<(), String> {
        let path = Oled::file(home);
        g1::fs::write_atomic(&path, self.text().as_bytes())
            .map_err(|e| format!("can't write {}: {e}", path.display()))
    }

    pub fn of(&self, monitor: &str) -> Protection {
        self.monitors.get(monitor).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_monitor_survives_the_file_on_its_own() {
        let mut oled = Oled::default();
        for (name, mode) in ["DP-1", "DP-2", "eDP-1", "HDMI-A-1"]
            .into_iter()
            .zip(PanelMode::ALL)
        {
            let protection = Protection {
                bar: mode,
                dock: PanelMode::Dim,
                reveal_delay: 0,
                hide_delay: 2500,
                dim_level: 25,
                shift: true,
            };
            oled.monitors.insert(name.into(), protection);
        }
        assert_eq!(Oled::parse(&oled.text()), oled);
        assert_eq!(oled.of("eDP-1").panel("bar"), PanelMode::AutoHide);
        assert_eq!(oled.of("eDP-1").panel("taskbar"), PanelMode::Dim);
        assert_eq!(oled.of("DP-9"), Protection::default());
    }

    #[test]
    fn wrong_lines_leave_the_defaults() {
        let text = "bar = dim\n[DP-1\"]\nbar = dim\n[DP-1]\nbar = gone\nhide-delay = 99999\n\
                    dim-level = 0\nshift = maybe\nreveal-delay = -1\n";
        let oled = Oled::parse(text);
        assert_eq!(oled.monitors.len(), 1);
        let expected = Protection {
            hide_delay: DELAY_MAX,
            dim_level: 10,
            ..Protection::default()
        };
        assert_eq!(oled.of("DP-1"), expected);
    }
}
