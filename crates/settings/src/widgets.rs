//! The Widgets page: the clock, Spotlight, Tess and the owner's own widgets on or off, and their
//! settings. They are sections of `shell.conf`, which `tess-shell` follows when it changes.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::mpsc::Receiver;

use g1::ui::{Cx, Element, column, label, row};
use g1::uic::{
    Tone, callout, current_theme, muted, segmented, select_scrolling, settings_row,
    settings_section, slider,
};
use tess_bar::{set_key, shell_section};

use crate::appearance::write;
use crate::view::{MENU_ROWS, switch};
use crate::work::{Job, Work};

const CLOCK: &str = "\
[clock]
monitor = all
anchor = top-right
margin = 48 48
";

/// Labels with the value each has in `shell.conf`.
pub(crate) type Options<'a> = &'a [(&'a str, &'a str)];

pub(crate) const ANCHORS: Options = &[
    ("Top left", "top-left"),
    ("Top", "top"),
    ("Top right", "top-right"),
    ("Left", "left"),
    ("Center", "center"),
    ("Right", "right"),
    ("Bottom left", "bottom-left"),
    ("Bottom", "bottom"),
    ("Bottom right", "bottom-right"),
];

const TIMES: Options = &[
    ("14:05", "%H:%M"),
    ("14:05:09", "%H:%M:%S"),
    ("2:05 PM", "%-I:%M %p"),
    ("2:05:09 PM", "%-I:%M:%S %p"),
];

const DATES: Options = &[
    ("Monday 5 January", "%A %-d %B"),
    ("Monday, January 5", "%A, %B %-d"),
    ("Mon 5 Jan", "%a %-d %b"),
    ("5 January 2026", "%-d %B %Y"),
    ("05-01-2026", "%d-%m-%Y"),
    ("01/05/2026", "%m/%d/%Y"),
    ("2026-01-05", "%Y-%m-%d"),
];

const SIZES: Options = &[
    ("Small", "240 106"),
    ("Medium", "340 150"),
    ("Large", "480 212"),
    ("Extra large", "680 300"),
];

/// A widget that a shortcut opens.
struct Launcher {
    section: &'static str,
    title: &'static str,
    about: &'static str,
    show: &'static str,
    /// Adds the section with the settings it ships with.
    add: fn(&str) -> String,
}

const LAUNCHERS: [Launcher; 2] = [
    Launcher {
        section: "search",
        title: "Spotlight",
        about: "Finds apps, files, settings and more.",
        show: "Its shortcut opens it, Alt+Space unless you changed it.",
        add: tess_search::ensure_shell_conf_section,
    },
    Launcher {
        section: "tess",
        title: "Tess",
        about: "The AI that helps with your system.",
        show: "Its shortcut opens it, Super+T unless you changed it.",
        add: tess_chat::ensure_shell_conf_section,
    },
];

/// One change to `shell.conf`.
#[derive(Clone)]
enum Edit {
    Add(fn(&str) -> String),
    /// Section, key and value.
    Set(String, &'static str, String),
}

impl Edit {
    fn apply(&self, text: &str) -> String {
        match self {
            Edit::Add(add) => add(text),
            Edit::Set(section, key, value) => set_key(text, section, key, value),
        }
    }
}

struct Loaded {
    text: Result<String, String>,
    monitors: Vec<String>,
}

pub(crate) struct WidgetsPage {
    /// `shell.conf` with the changes made here; `None` until it was read.
    text: Option<String>,
    monitors: Vec<String>,
    load: Option<Receiver<Loaded>>,
    /// Changes the file doesn't have.
    unsaved: Vec<Edit>,
    saving: Option<Receiver<Result<(), String>>>,
    /// The dropdowns that are open, by id.
    open: HashSet<String>,
    error: String,
}

fn add_clock(text: &str) -> String {
    let kept = text.trim_end();
    let gap = if kept.is_empty() { "" } else { "\n\n" };
    format!("{kept}{gap}{CLOCK}")
}

/// The widgets of `shell.conf` that no other part of the settings has.
fn own_widgets(text: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim) {
        let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) else {
            continue;
        };
        let name = name.trim();
        let known = ["bar", "taskbar", "clock", "search", "tess", "music"].contains(&name)
            || name == tess_bar::DESKTOP_ICONS
            || shell_section(text, name).is_some_and(|keys| keys.get("widget") == Some(&"bar"));
        if !known && !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
        }
    }
    names
}

/// Whether the shell has the widget at all, shown or waiting for its shortcut.
fn enabled(text: &str, section: &str) -> bool {
    shell_section(text, section).is_some_and(|keys| keys.get("enabled") != Some(&"false"))
}

pub(crate) fn path(home: &Path) -> std::path::PathBuf {
    home.join(".config/tessos/shell.conf")
}

pub(crate) fn read(home: &Path) -> Result<String, String> {
    let path = path(home);
    match std::fs::read_to_string(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("can't read {}: {e}", path.display()))
        }
        text => Ok(text.unwrap_or_default()),
    }
}

/// Makes the changes in the file as it is by now, so what others wrote to it stays.
fn save(home: &Path, edits: &[Edit]) -> Result<(), String> {
    let old = read(home)?;
    let new = edits
        .iter()
        .fold(old.clone(), |text, edit| edit.apply(&text));
    if new == old {
        return Ok(());
    }
    write(&path(home), &new)
}

impl WidgetsPage {
    pub(crate) fn new() -> WidgetsPage {
        WidgetsPage {
            text: None,
            monitors: Vec::new(),
            load: None,
            unsaved: Vec::new(),
            saving: None,
            open: HashSet::new(),
            error: String::new(),
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        let Some(home) = work.home.clone() else {
            if self.text.is_none() {
                let text = tess_chat::ensure_shell_conf_section(
                    &tess_search::ensure_shell_conf_section(CLOCK),
                );
                self.text = Some(format!("{text}\n[weather]\nanchor = top-left\n"));
                self.monitors = vec!["DP-1".into(), "HDMI-A-1".into()];
            }
            return;
        };
        // What is being saved is newer than the file.
        if self.saving.is_none() && self.unsaved.is_empty() {
            self.load = Some(work.spawn(move || Loaded {
                text: read(&home),
                monitors: crate::wallpaper::monitors(),
            }));
        }
    }

    pub(crate) fn poll(&mut self, cx: &mut Cx, work: &Work) {
        if let Some(loaded) = self.load.poll() {
            self.monitors = loaded.monitors;
            match loaded.text {
                Ok(text) => self.text = Some(text),
                Err(e) => self.error = e,
            }
        }
        if let Some(Err(e)) = self.saving.poll() {
            self.error = e;
            // The page shows what the file says again.
            self.unsaved.clear();
            self.refresh(work);
        }
        // A slider is saved once it is let go: each change starts the widget again.
        if self.saving.is_none() && !self.unsaved.is_empty() && !cx.mouse_down() {
            let edits = std::mem::take(&mut self.unsaved);
            if let Some(home) = work.home.clone() {
                self.saving = Some(work.spawn(move || save(&home, &edits)));
            }
        }
    }

    fn edit(&mut self, edit: Edit) {
        let Some(text) = &self.text else {
            return;
        };
        self.text = Some(edit.apply(text));
        // Read before the change.
        self.load = None;
        self.error.clear();
        if let Edit::Set(section, key, _) = &edit {
            self.unsaved
                .retain(|old| !matches!(old, Edit::Set(s, k, _) if s == section && k == key));
        }
        self.unsaved.push(edit);
    }

    fn set(&mut self, section: &str, key: &'static str, value: impl Into<String>) {
        self.edit(Edit::Set(section.to_owned(), key, value.into()));
    }

    /// The settings of a section, owned so the page can change them meanwhile.
    fn section(&self, name: &str) -> Option<BTreeMap<String, String>> {
        let keys = shell_section(self.text.as_deref()?, name)?;
        let owned = |(k, v): (&str, &str)| (k.to_owned(), v.to_owned());
        Some(keys.into_iter().map(owned).collect())
    }

    #[cfg(test)]
    pub(crate) fn value(&self, section: &str, key: &str) -> Option<String> {
        self.section(section)?.remove(key)
    }

    pub(crate) fn render(&mut self) -> Element {
        let mut page = column().gap(24.0);
        if !self.error.is_empty() {
            page = page.child(callout(
                "Could not change the widgets",
                &self.error,
                Tone::Danger,
            ));
        }
        let Some(text) = &self.text else {
            return page.child(muted("Reading the widgets…"));
        };
        let own = own_widgets(text);
        page = page.child(self.clock());
        for launcher in &LAUNCHERS {
            page = page.child(self.launcher(launcher));
        }
        if !own.is_empty() {
            page = page.child(self.own(&own));
        }
        page.child(muted(
            "The bar and dock have their own page, and the icons on the desktop are on the \
             Wallpaper page. Widgets of your own are sections in ~/.config/tessos/shell.conf.",
        ))
    }

    fn clock(&mut self) -> Element {
        const CLOCK: &str = "clock";
        let keys = self.section(CLOCK);
        let get = |key: &str, default: &str| {
            let value = keys.as_ref().and_then(|keys| keys.get(key));
            value.map_or_else(|| default.to_owned(), Clone::clone)
        };
        let text = self.text.as_deref().unwrap_or_default();
        let was = tess_bar::shell_shows(text, CLOCK);
        let mut on = was;
        let mut rows = vec![settings_row(
            "Show the clock",
            "The time and date on the wallpaper.",
            switch("widget-clock", &mut on),
        )];
        if on != was {
            if keys.is_none() {
                self.edit(Edit::Add(add_clock));
            } else {
                self.set(CLOCK, "enabled", on.to_string());
                if on && get("hidden", "false") == "true" {
                    self.set(CLOCK, "hidden", "false");
                }
            }
        }
        if was {
            rows.push(self.monitor(CLOCK, &get("monitor", "all"), true));
            for (key, title, options, default) in [
                ("anchor", "Position", ANCHORS, "center"),
                ("time", "Time", TIMES, "%H:%M"),
                ("date", "Date", DATES, "%A %-d %B"),
                ("size", "Size", SIZES, "340 150"),
            ] {
                let control = self.choice(CLOCK, key, options, &get(key, default));
                rows.push(settings_row(title, "", control));
            }
            rows.insert(3, self.distance(CLOCK, &get("margin", "0 0")));
            let styles = segmented(
                "clock-style",
                &["Card", "Plain text"],
                usize::from(get("style", "card") == "plain"),
            );
            if let Some(picked) = styles.selected() {
                self.set(CLOCK, "style", ["card", "plain"][picked.min(1)]);
            }
            rows.push(settings_row(
                "Style",
                "A card in the theme's material, or the text alone.",
                styles,
            ));
        }
        settings_section("Clock", "", rows)
    }

    fn launcher(&mut self, launcher: &Launcher) -> Element {
        let section = launcher.section;
        let keys = self.section(section);
        let was = enabled(self.text.as_deref().unwrap_or_default(), section);
        let mut on = was;
        let mut rows = vec![settings_row(
            &format!("Use {}", launcher.title),
            launcher.show,
            switch(&format!("widget-{section}"), &mut on),
        )];
        if on != was {
            if keys.is_none() {
                self.edit(Edit::Add(launcher.add));
            } else {
                self.set(section, "enabled", on.to_string());
            }
        }
        if was && let Some(keys) = keys {
            let monitor = keys.get("monitor").map_or("all", String::as_str);
            rows.push(self.monitor(section, monitor, false));
            let anchor = keys.get("anchor").map_or("center", String::as_str);
            let control = self.choice(section, "anchor", ANCHORS, anchor);
            rows.push(settings_row("Position", "", control));
            let margin = keys.get("margin").map_or("0 0", String::as_str);
            rows.push(self.distance(section, margin));
        }
        settings_section(launcher.title, launcher.about, rows)
    }

    fn own(&mut self, names: &[String]) -> Element {
        let mut rows = Vec::new();
        for name in names {
            let was = enabled(self.text.as_deref().unwrap_or_default(), name);
            let mut on = was;
            rows.push(settings_row(
                name,
                "",
                switch(&format!("widget-own-{name}"), &mut on),
            ));
            if on != was {
                self.set(name, "enabled", on.to_string());
            }
        }
        settings_section("Your widgets", "The other sections of shell.conf.", rows)
    }

    /// The monitor of a widget; `every` offers one on each.
    fn monitor(&mut self, section: &str, current: &str, every: bool) -> Element {
        let names = self.monitors.clone();
        let mut options = Vec::new();
        if every {
            options.push(("Every monitor", "all"));
        }
        options.push(("The one in use", "any"));
        options.extend(names.iter().map(|name| (name.as_str(), name.as_str())));
        let control = self.choice(section, "monitor", &options, current);
        settings_row("Monitor", "", control)
    }

    /// A dropdown that sets `key`. A value of the owner's own is the last option.
    fn choice(
        &mut self,
        section: &str,
        key: &'static str,
        options: Options,
        current: &str,
    ) -> Element {
        let id = format!("{section}-{key}");
        let mut names: Vec<&str> = options.iter().map(|(name, _)| *name).collect();
        let index = options.iter().position(|(_, value)| *value == current);
        if index.is_none() {
            names.push(if current == "all" {
                "Every monitor"
            } else {
                current
            });
        }
        let mut index = index.unwrap_or(options.len());
        let mut open = self.open.contains(&id);
        let menu = select_scrolling(&id, &names, &mut index, &mut open, MENU_ROWS).width(200.0);
        if menu.changed()
            && let Some((_, value)) = options.get(index)
        {
            self.set(section, key, *value);
        }
        if open {
            self.open.insert(id);
        } else {
            self.open.remove(&id);
        }
        menu
    }

    /// The margin as one distance from the edges the widget is at.
    fn distance(&mut self, section: &str, margin: &str) -> Element {
        let mut numbers = margin.split_whitespace().map(|n| n.parse().unwrap_or(0));
        let (across, down): (i32, i32) = (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0));
        let mut value = across.max(down) as f32;
        let bar = slider(&format!("{section}-margin"), &mut value, 0.0, 300.0).width(140.0);
        if bar.changed() {
            // Steps of 4, so the same distance is easy to find again. The compositor only uses the
            // edges the widget is at.
            let new = (value / 4.0).round() as i32 * 4;
            self.set(section, "margin", format!("{new} {new}"));
        }
        let text = label(format!("{:.0} px", value))
            .text_size(13.0)
            .text_color(current_theme().palette.muted)
            .width(50.0);
        settings_row(
            "Distance from the edges",
            "",
            row().gap(10.0).align_center().child(bar).child(text),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_reach_the_file_as_it_is_by_then() {
        let home = std::env::temp_dir().join(format!("tess-settings-wid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        write(
            &path(&home),
            "# mine\n[bar]\nwidget = bar\n\n[search]\nmargin = 0 7\nhidden = true\n",
        )
        .expect("shell.conf");
        let edits = [
            Edit::Add(add_clock),
            Edit::Set("clock".into(), "style", "plain".into()),
            Edit::Set("search".into(), "enabled", "false".into()),
        ];
        save(&home, &edits).expect("saved");
        assert_eq!(
            read(&home).expect("read"),
            "# mine\n[bar]\nwidget = bar\n\n[search]\nmargin = 0 7\nhidden = true\n\
             enabled = false\n\n[clock]\nmonitor = all\nanchor = top-right\nmargin = 48 48\n\
             style = plain\n"
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn only_widgets_without_a_place_of_their_own_are_listed() {
        let text = "[bar]\n[side]\nwidget = bar\n[desktop]\n[clock]\n[weather]\n[tess]\n[notes]\n";
        assert_eq!(own_widgets(text), ["weather", "notes"]);
        assert!(enabled(text, "weather"));
        assert!(!enabled("[weather]\nenabled = false\n", "weather"));
        assert!(!enabled(text, "missing"));
    }
}
