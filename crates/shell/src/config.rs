//! `shell.conf`: a section for each widget on the desktop.

use std::collections::BTreeMap;
use tess_shell::Placement;

/// What a new config holds: how to write one, with nothing on the desktop.
pub(crate) const TEMPLATE: &str = "\
# The widgets of the desktop, read again whenever this file is saved.
# Take the # away to put a clock on the wallpaper:
#
# [clock]
# monitor = all
# anchor = top-right
# margin = 48 48
#
# monitor: all, any (the compositor chooses) or a name such as DP-1
# anchor:  center, top, bottom, left, right, top-left, top-right, bottom-left or bottom-right
# margin:  pixels across and down from the anchored edges
# layer:   background, bottom (the default, under the windows), top or overlay
# exclusive: pixels reserved along the anchored edge (0 reserves none)
# hidden:  true keeps it closed until `tess-shell toggle <section>`
# persistent: true keeps the process running and forwards toggle requests to it (the default
#          of search)
# enabled: false turns the widget off and keeps its settings
# widget:  the widget to show, if the section is named otherwise
# Other keys are the widget's own settings.

[search]
monitor = any
anchor = top
margin = 0 120
layer = overlay
hidden = true

[tess]
widget = chat
monitor = any
anchor = top
margin = 0 120
layer = overlay
hidden = true
persistent = true
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Monitor {
    All,
    Any,
    Named(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Widget {
    /// The section's name.
    pub(crate) name: String,
    /// The widget to show: the program is `tess-<widget>`.
    pub(crate) widget: String,
    pub(crate) monitor: Monitor,
    pub(crate) placement: Placement,
    pub(crate) hidden: bool,
    pub(crate) persistent: bool,
    /// The widget's own settings.
    pub(crate) options: BTreeMap<String, String>,
}

fn is_name(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The widgets of a config that aren't turned off, and what is wrong with the lines that were left out.
pub(crate) fn parse(text: &str) -> (Vec<Widget>, Vec<String>) {
    let mut widgets: Vec<Widget> = Vec::new();
    let mut problems = Vec::new();
    let mut off = Vec::new();
    // Sections that say themselves whether they are persistent.
    let mut said = Vec::new();
    // Whether the lines read belong to a section that was taken.
    let mut inside = false;
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut wrong = |what: String| problems.push(format!("line {}: {what}", number + 1));
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let name = header.trim();
            inside = is_name(name) && widgets.iter().all(|w| w.name != name);
            if inside {
                widgets.push(Widget {
                    name: name.into(),
                    widget: name.into(),
                    monitor: Monitor::All,
                    placement: Placement::default(),
                    hidden: false,
                    persistent: false,
                    options: BTreeMap::new(),
                });
            } else {
                wrong(format!("`{name}` is no new name for a section"));
            }
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            wrong("expected `key = value`".into());
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        let Some(widget) = widgets.last_mut().filter(|_| inside) else {
            wrong(format!("`{key}` is in no section"));
            continue;
        };
        match key {
            "widget" if is_name(value) => widget.widget = value.into(),
            "widget" => wrong(format!("`{value}` is no widget")),
            "monitor" => {
                widget.monitor = match value {
                    "all" => Monitor::All,
                    "any" => Monitor::Any,
                    name => Monitor::Named(name.into()),
                };
            }
            "hidden" if value == "true" || value == "false" => widget.hidden = value == "true",
            "hidden" => wrong("`hidden` is true or false".into()),
            "enabled" if value == "true" || value == "false" => {
                off.retain(|name| *name != widget.name);
                if value == "false" {
                    off.push(widget.name.clone());
                }
            }
            "enabled" => wrong("`enabled` is true or false".into()),
            "persistent" if value == "true" || value == "false" => {
                widget.persistent = value == "true";
                said.push(widget.name.clone());
            }
            "persistent" => wrong("`persistent` is true or false".into()),
            "anchor" | "margin" | "layer" | "exclusive" => {
                if let Err(e) = widget.placement.set(key, value) {
                    wrong(e);
                }
            }
            _ if is_name(key) && !value.contains('\0') => {
                widget.options.insert(key.into(), value.into());
            }
            _ => wrong(format!("`{key}` is no setting")),
        }
    }
    widgets.retain(|widget| !off.contains(&widget.name));
    // Search stays running once opened, so that it opens again at once.
    for widget in &mut widgets {
        if widget.widget == "search" && !said.contains(&widget.name) {
            widget.persistent = true;
        }
    }
    (widgets, problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_template_shows_nothing_until_uncommented() {
        let (widgets, problems) = parse(TEMPLATE);
        assert!(problems.is_empty(), "{problems:?}");
        assert!(widgets.iter().all(|w| w.hidden));
        assert!(widgets.iter().any(|w| w.name == "search"));
        assert!(widgets.iter().any(|w| w.name == "tess" && w.persistent));
        let example: String = TEMPLATE
            .lines()
            .skip(3)
            .take(4)
            .map(|line| format!("{}\n", line.trim_start_matches("# ")))
            .collect();
        let (widgets, problems) = parse(&example);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(widgets[0].widget, "clock");
        assert_eq!(widgets[0].placement.margin, (48, 48));
    }

    #[test]
    fn search_is_persistent_unless_told_otherwise() {
        let (widgets, _) =
            parse("[search]\n[quick]\nwidget = search\npersistent = false\n[clock]\n");
        let persistent: Vec<bool> = widgets.iter().map(|w| w.persistent).collect();
        assert_eq!(persistent, [true, false, false]);
    }

    #[test]
    fn a_widget_that_is_off_is_left_out() {
        let (widgets, problems) =
            parse("[a]\nenabled = false\nanchor = top\n[b]\nenabled = true\n[a]\n");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(widgets.len(), 1);
        assert_eq!(widgets[0].name, "b");
        assert!(widgets[0].options.is_empty());
    }

    #[test]
    fn a_wrong_line_leaves_the_rest() {
        let (widgets, problems) = parse(
            "x = 1\n[a]\nwidget = clock\nanchor = nowhere\nformat = %H\n[a]\nhidden = true\n\
             [b]\nmonitor = DP-1\nhidden = true\n",
        );
        assert_eq!(problems.len(), 4, "{problems:?}");
        assert_eq!(widgets.len(), 2);
        assert_eq!(widgets[0].options["format"], "%H");
        assert!(!widgets[0].hidden);
        assert_eq!(widgets[1].monitor, Monitor::Named("DP-1".into()));
        assert!(widgets[1].hidden);
    }
}
