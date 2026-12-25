//! The room around a maximized floating window: as much as the bars keep from the monitor's edges,
//! so that the window lines up with them.

use crate::{BarConfig, BarMode, Edge, SetupPanels};
use std::path::Path;
use tess_ui::oled::Oled;

/// The gaps at the top, right, bottom and left. Hyprland adds them to what the bars reserve, and a
/// bar reserves its margin on both sides, so an edge with a bar needs none.
fn gaps<'a>(panels: impl Iterator<Item = &'a BarConfig> + Clone) -> [i32; 4] {
    let mut gaps = [0; 4];
    // A dock is as long as its apps, so it has no ends to line up with.
    for bar in panels.clone().filter(|bar| bar.mode == BarMode::Bar) {
        let (x, y) = bar.margin;
        for (gap, margin) in gaps.iter_mut().zip([y, x, y, x]) {
            *gap = margin.max(*gap);
        }
    }
    for bar in panels {
        gaps[match bar.edge {
            Edge::Top => 0,
            Edge::Right => 1,
            Edge::Bottom => 2,
            Edge::Left => 3,
        }] = 0;
    }
    gaps
}

fn lua(bar_conf: &str, shell_conf: &str, oled: &Oled) -> String {
    let shown = SetupPanels::read(bar_conf, shell_conf);
    let bars = crate::parse(bar_conf).0.bars;
    // A bar that hides leaves the edge to the window. Hyprland has one value for all monitors.
    let stays = |section: &str| !oled.monitors.values().any(|p| p.panel(section).hides());
    let panels = [
        ("bar", shown.bar_enabled),
        ("taskbar", shown.taskbar_enabled),
    ];
    let panels = panels
        .iter()
        .filter(|(section, shown)| *shown && stays(section))
        .filter_map(|(section, _)| bars.get(*section));
    let [top, right, bottom, left] = gaps(panels);
    format!(
        "hl.config({{ general = {{ float_gaps = {{ top = {top}, right = {right}, bottom = {bottom}, left = {left} }} }} }})"
    )
}

/// The Lua that gives a running Hyprland the gaps that go with the bars of the owner in `home`;
/// none when their `desktop.lua` sets `float_gaps` itself.
pub fn float_gaps_lua(home: &Path) -> Option<String> {
    let config = home.join(".config/tessos");
    let read = |name: &str| std::fs::read_to_string(config.join(name)).unwrap_or_default();
    (!read("desktop.lua").contains("float_gaps"))
        .then(|| lua(&read("bar.conf"), &read("shell.conf"), &Oled::load(home)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Preset;

    fn of(panels: SetupPanels, oled: &str) -> String {
        let bar = crate::format_config(&panels.to_config());
        let shell = crate::update_shell_conf("", panels);
        let lua = lua(&bar, &shell, &Oled::parse(oled));
        let (_, gaps) = lua.split_once("float_gaps = ").expect("float_gaps");
        gaps.trim_end_matches(" } })").to_owned()
    }

    #[test]
    fn a_maximized_window_lines_up_with_the_bars() {
        let preset = SetupPanels::from_preset;
        let top = preset(Preset::TopBar);
        assert_eq!(of(top, ""), "{ top = 0, right = 8, bottom = 6, left = 8 }");
        // The dock keeps its own margin.
        let mac = of(preset(Preset::Mac), "");
        assert_eq!(mac, "{ top = 0, right = 8, bottom = 0, left = 8 }");
        let left = SetupPanels {
            bar_edge: Edge::Left,
            ..top
        };
        assert_eq!(of(left, ""), "{ top = 8, right = 6, bottom = 8, left = 0 }");
        let none = "{ top = 0, right = 0, bottom = 0, left = 0 }";
        assert_eq!(of(preset(Preset::Windows), ""), none);
        assert_eq!(of(preset(Preset::None), ""), none);
        assert_eq!(of(top, "[DP-1]\nbar = auto-hide\n"), none);
    }
}
