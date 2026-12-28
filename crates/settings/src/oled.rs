//! The OLED protection of each monitor on the Displays page (`tess_ui::oled`). A change is saved at
//! once, and the bars follow the file.

use g1::uic::tr;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use g1::ui::Element;
use g1::uic::{segmented, select_scrolling, settings_row, settings_section};
use tess_ui::oled::{Backdrop, Oled, PanelMode, Preset, Protection};

use crate::power::wait_name;
use crate::view::switch;
use crate::work::{Job, Work};

const REVEAL: [u32; 6] = [0, 150, 300, 500, 1000, 2000];
const HIDE: [u32; 6] = [300, 800, 1500, 3000, 5000, 10_000];
const IDLE: [u32; 8] = [0, 60, 120, 180, 300, 600, 900, 1800];
const LEVELS: [u8; 6] = [15, 25, 40, 50, 60, 75];

fn delay_name(ms: u32) -> String {
    match ms {
        0 => tr!("At once"),
        1000 => tr!("1 second"),
        ms => tr!("{ms} seconds", ms = f64::from(ms) / 1000.0),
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

/// What the screen saver is, or why one with this wait is never seen.
fn saver_hint(protection: &Protection, displays_off: u32) -> String {
    let Protection { saver, standby, .. } = *protection;
    let off = [
        (standby, tr!("this monitor turns")),
        (displays_off, tr!("the Power page turns it")),
    ]
    .into_iter()
    .filter(|(seconds, _)| *seconds > 0)
    .min_by_key(|(seconds, _)| *seconds);
    match off {
        Some((seconds, what)) if saver >= seconds => tr!(
            "Never shows: {what} off after {to_lowercase}. Choose a shorter time here.",
            what = what,
            to_lowercase = wait_name(seconds).to_lowercase()
        ),
        _ => tr!("Lines in your theme's colors that keep moving over black."),
    }
}

#[derive(Default)]
pub(crate) struct OledRows {
    pub(crate) oled: Oled,
    /// When the Power page turns every display off, in seconds; 0 is never.
    pub(crate) displays_off: u32,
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
        let mode = |mode: PanelMode| mode.translated_label();
        let presets = Preset::ALL.map(Preset::translated_label);
        let active = Preset::of(&new);
        // Settings of the owner's own are no preset, so none is lit.
        let at = active.map_or(presets.len(), |preset| preset as usize);
        let picker = segmented(&id("preset"), &presets.each_ref().map(String::as_str), at);
        if let Some(preset) = picker.selected().and_then(|i| Preset::ALL.get(i)) {
            new = preset.protection();
        }
        let summary =
            active.map_or_else(|| tr!("Settings of your own."), Preset::translated_summary);
        let mut rows = vec![
            settings_row(&tr!("Preset"), &summary, picker),
            settings_row(
                &tr!("Bar"),
                &tr!("Windows use the place of a bar that hides."),
                self.choice(id("bar"), &PanelMode::ALL, mode, &mut new.bar),
            ),
            settings_row(
                &tr!("Taskbar or dock"),
                "",
                self.choice(id("dock"), &PanelMode::ALL, mode, &mut new.dock),
            ),
        ];
        let modes = [new.bar, new.dock];
        if modes.iter().any(|mode| mode.hides()) {
            let delays = with(&REVEAL, new.reveal_delay);
            rows.push(settings_row(
                &tr!("Show after"),
                &tr!("With the mouse at the edge of the screen."),
                self.choice(id("reveal"), &delays, delay_name, &mut new.reveal_delay),
            ));
        }
        if modes.iter().any(|mode| *mode != PanelMode::Always) {
            let delays = with(&HIDE, new.hide_delay);
            rows.push(settings_row(
                &tr!("Hide or dim after"),
                &tr!("With the mouse away. An open menu holds it off."),
                self.choice(id("hide"), &delays, delay_name, &mut new.hide_delay),
            ));
        }
        if modes.contains(&PanelMode::Dim) {
            let levels = with(&LEVELS, new.dim_level);
            let percent = |level: u8| format!("{level}%");
            rows.push(settings_row(
                &tr!("Dimmed brightness"),
                "",
                self.choice(id("level"), &levels, percent, &mut new.dim_level),
            ));
        }
        rows.push(settings_row(
            &tr!("Move icons and text"),
            &tr!("By a few pixels every three minutes, within the bar."),
            switch(&id("shift"), &mut new.shift),
        ));
        let backdrop = |backdrop: Backdrop| backdrop.translated_label();
        let wait = |seconds: u32| wait_name(seconds);
        let [dim, saver, standby] =
            [new.idle_dim, new.saver, new.standby].map(|value| with(&IDLE, value));
        rows.extend([
            settings_row(
                &tr!("Black panels"),
                &tr!("With light text, in a light theme too."),
                switch(&id("dark"), &mut new.dark_panels),
            ),
            settings_row(
                &tr!("Softer text and highlights"),
                &tr!("In the bar and dock."),
                switch(&id("soft"), &mut new.soft_text),
            ),
            settings_row(
                &tr!("Darker inactive windows"),
                &tr!("Borders and title bars of windows without focus."),
                switch(&id("windows"), &mut new.dim_windows),
            ),
            settings_row(
                &tr!("Wallpaper"),
                "",
                self.choice(id("wallpaper"), &Backdrop::ALL, backdrop, &mut new.backdrop),
            ),
            settings_row(
                &tr!("Darken when idle"),
                &tr!("Playing video holds it off."),
                self.choice(id("idle"), &dim, wait, &mut new.idle_dim),
            ),
            settings_row(
                &tr!("Screen saver when idle"),
                &saver_hint(&new, self.displays_off),
                self.choice(id("saver"), &saver, wait, &mut new.saver),
            ),
            settings_row(
                &tr!("Turn off when idle"),
                &tr!("The time on the Power page also counts."),
                self.choice(id("standby"), &standby, wait, &mut new.standby),
            ),
        ]);
        if new != before {
            self.set(monitor, new);
        }
        settings_section(
            &tr!("OLED protection · {monitor}", monitor = monitor),
            &tr!("Bright things that never move can burn into an OLED display."),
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
    let changed = {
        let _writing = crate::hypr::writing();
        tess_bar::oled::save(&home, &oled)?
    };
    for [command, argument] in changed.requests() {
        crate::hypr::request(format!("{command} {argument}").trim_end())?;
    }
    Ok(())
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
    fn a_preset_is_picked_for_the_monitor_of_its_section() {
        use g1::ui::{
            Cx, ElementId, InputEvent, MouseButton, Point, Size, Theme, Ui, View, column,
        };
        struct Page(OledRows);
        impl View for Page {
            fn render(&mut self, _: &mut Cx) -> Element {
                let first = self.0.section("DP-1", 0);
                column().child(first).child(self.0.section("DP-2", 1))
            }
        }
        let mut page = Page(OledRows::default());
        let mut ui = Ui::new(Theme::dark());
        let size = Size::new(800.0, 2400.0);
        for _ in 0..3 {
            ui.frame(&mut page, size, 1.0, 0.016);
        }
        // The buttons count from one.
        let id = ElementId::new("oled-1-preset").child(Preset::Maximum as u64 + 1);
        let r = ui.rect_of(id).expect("the preset");
        ui.push_event(InputEvent::MouseMoved(Point::new(
            r.x + r.width / 2.0,
            r.y + r.height / 2.0,
        )));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        ui.frame(&mut page, size, 1.0, 0.016);
        assert_eq!(page.0.oled.of("DP-2"), Preset::Maximum.protection());
        assert_eq!(page.0.oled.of("DP-1"), Protection::default());
        assert!(page.0.changed);
    }

    #[test]
    fn a_screen_saver_that_never_shows_says_why() {
        let hint = |saver, standby, displays_off| {
            let protection = Protection {
                saver,
                standby,
                ..Protection::default()
            };
            saver_hint(&protection, displays_off)
        };
        assert!(hint(600, 0, 600).starts_with("Never shows: the Power page turns it off after 10"));
        assert!(hint(600, 300, 600).starts_with("Never shows: this monitor turns off after 5"));
        for (saver, standby, displays_off) in [(0, 300, 600), (300, 0, 600), (600, 900, 0)] {
            assert!(hint(saver, standby, displays_off).starts_with("Lines"));
        }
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
