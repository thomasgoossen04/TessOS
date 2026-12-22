//! The OLED protection of each monitor on the Displays page (`tess_ui::oled`). A change is saved at
//! once, and the bars follow the file.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use g1::ui::Element;
use g1::uic::{select_scrolling, settings_row, settings_section};
use tess_ui::oled::{Oled, PanelMode, Protection};

use crate::view::switch;
use crate::work::{Job, Work};

const REVEAL: [u32; 6] = [0, 150, 300, 500, 1000, 2000];
const HIDE: [u32; 6] = [300, 800, 1500, 3000, 5000, 10_000];
const LEVELS: [u8; 6] = [15, 25, 40, 50, 60, 75];

fn delay_name(ms: u32) -> String {
    match ms {
        0 => "At once".into(),
        1000 => "1 second".into(),
        ms => format!("{} seconds", f64::from(ms) / 1000.0),
    }
}

/// `values` with `value` in its place, for one that isn't on offer.
fn with<T: Copy + PartialOrd>(values: &[T], value: T) -> Vec<T> {
    let mut values = values.to_vec();
    if !values.contains(&value) {
        let at = values.iter().position(|v| *v > value);
        values.insert(at.unwrap_or(values.len()), value);
    }
    values
}

#[derive(Default)]
pub(crate) struct OledRows {
    pub(crate) oled: Oled,
    /// The dropdowns that are open, by their ids.
    open: BTreeMap<String, bool>,
    /// There are changes that no job has saved.
    changed: bool,
    job: Option<Receiver<Result<(), String>>>,
}

impl OledRows {
    /// Takes over what the file holds, unless changes here are newer.
    pub(crate) fn read(&mut self, oled: Oled) {
        if !self.changed && self.job.is_none() {
            self.oled = oled;
        }
    }

    /// Finishes a job. Returns what went wrong.
    pub(crate) fn poll(&mut self, work: &Work) -> Option<String> {
        let failed = self.job.poll().and_then(Result::err);
        self.flush(work);
        failed
    }

    /// Saves what changed, one job at a time so the last change wins.
    pub(crate) fn flush(&mut self, work: &Work) {
        if self.changed && self.job.is_none() {
            self.changed = false;
            if let Some(home) = work.home.clone() {
                let oled = self.oled.clone();
                self.job = Some(work.spawn(move || save(home, oled)));
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn menu_open(&self) -> bool {
        self.open.values().any(|open| *open)
    }

    fn choice<T: Copy + PartialEq>(
        &mut self,
        id: String,
        values: &[T],
        name: impl Fn(T) -> String,
        value: &mut T,
    ) -> Element {
        let names: Vec<String> = values.iter().map(|v| name(*v)).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut chosen = values.iter().position(|v| v == value).unwrap_or(0);
        let open = self.open.entry(id.clone()).or_default();
        let list = select_scrolling(&id, &names, &mut chosen, open, crate::view::MENU_ROWS);
        let list = list.width(200.0);
        if list.changed() {
            *value = values[chosen];
        }
        list
    }

    /// The section of `monitor`, whose place on the page is `i`.
    pub(crate) fn section(&mut self, monitor: &str, i: usize) -> Element {
        let before = self.oled.of(monitor);
        let mut new = before;
        let id = |name: &str| format!("oled-{i}-{name}");
        let mode = |mode: PanelMode| mode.label().to_owned();
        let mut rows = vec![
            settings_row(
                "Bar",
                "Windows use the place of a bar that hides.",
                self.choice(id("bar"), &PanelMode::ALL, mode, &mut new.bar),
            ),
            settings_row(
                "Taskbar or dock",
                "",
                self.choice(id("dock"), &PanelMode::ALL, mode, &mut new.dock),
            ),
        ];
        let modes = [new.bar, new.dock];
        if modes.iter().any(|mode| mode.hides()) {
            let delays = with(&REVEAL, new.reveal_delay);
            rows.push(settings_row(
                "Show after",
                "With the mouse at the edge of the screen.",
                self.choice(id("reveal"), &delays, delay_name, &mut new.reveal_delay),
            ));
        }
        if modes.iter().any(|mode| *mode != PanelMode::Always) {
            let delays = with(&HIDE, new.hide_delay);
            rows.push(settings_row(
                "Hide or dim after",
                "With the mouse away. An open menu holds it off.",
                self.choice(id("hide"), &delays, delay_name, &mut new.hide_delay),
            ));
        }
        if modes.contains(&PanelMode::Dim) {
            let levels = with(&LEVELS, new.dim_level);
            let percent = |level: u8| format!("{level}%");
            rows.push(settings_row(
                "Dimmed brightness",
                "",
                self.choice(id("level"), &levels, percent, &mut new.dim_level),
            ));
        }
        rows.push(settings_row(
            "Move icons and text",
            "By a few pixels every three minutes, within the bar.",
            switch(&id("shift"), &mut new.shift),
        ));
        if new != before {
            self.set(monitor, new);
        }
        settings_section(
            &format!("OLED protection · {monitor}"),
            "Bright things that never move can burn into an OLED display.",
            rows,
        )
    }

    fn set(&mut self, monitor: &str, protection: Protection) {
        if tess_ui::oled::is_connector(monitor) {
            self.oled.monitors.insert(monitor.to_owned(), protection);
            self.changed = true;
        }
    }
}

fn save(home: PathBuf, oled: Oled) -> Result<(), String> {
    oled.save(&home)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_of_the_owners_own_are_on_offer() {
        assert_eq!(with(&LEVELS, 40), LEVELS);
        assert_eq!(with(&LEVELS, 30), [15, 25, 30, 40, 50, 60, 75]);
        assert_eq!(with(&HIDE, 20_000).last(), Some(&20_000));
        assert_eq!(delay_name(150), "0.15 seconds");
        assert_eq!(delay_name(3000), "3 seconds");
    }

    #[test]
    fn a_change_is_for_one_monitor() {
        let mut rows = OledRows::default();
        let dim = Protection {
            bar: PanelMode::Dim,
            ..Protection::default()
        };
        rows.set("DP-1", dim);
        rows.set("no monitor\n", dim);
        rows.read(Oled::default());
        assert_eq!(rows.oled.of("DP-1"), dim);
        assert_eq!(rows.oled.of("HDMI-A-1"), Protection::default());
        assert_eq!(rows.oled.monitors.len(), 1);
    }
}
