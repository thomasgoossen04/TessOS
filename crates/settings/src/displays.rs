//! The Displays page: how the monitors are arranged (`crate::arrange`), and each one's resolution
//! and refresh rate, scale and rotation. A change applies to the running session and reverts unless
//! the owner keeps it within [`CONFIRM`]; kept settings go into the displays block of
//! `desktop.lua`. Under each monitor is its OLED protection (`crate::oled`).

use g1::uic::tr;
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use g1::llm::DeJson;
use g1::ui::{Cx, Element, Justify, column, row};
use g1::uic::{
    Tone, banner, btn_primary, btn_secondary, callout, muted, select_scrolling, settings_row,
    settings_section,
};
use tess_bar::Block;
use tess_ui::oled::Oled;

use crate::arrange::{self, Area};
use crate::oled::OledRows;
use crate::work::{Job, Work};

/// How long a change waits to be kept before it reverts.
const CONFIRM: Duration = Duration::from_secs(15);

/// The scales on offer, each as the nearest one that fits the resolution.
const SCALES: [f32; 6] = [1.0, 1.25, 1.5, 1.75, 2.0, 3.0];
const ROTATIONS: [&str; 4] = ["Normal", "90°", "180°", "270°"];

#[derive(DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct RawMonitor {
    #[nserde(default)]
    name: String,
    #[nserde(default)]
    description: String,
    #[nserde(default)]
    width: i32,
    #[nserde(default)]
    height: i32,
    #[nserde(default)]
    x: i32,
    #[nserde(default)]
    y: i32,
    #[nserde(default, rename = "refreshRate")]
    refresh_rate: f32,
    #[nserde(default)]
    scale: f32,
    #[nserde(default)]
    transform: i32,
    #[nserde(default, rename = "availableModes")]
    available_modes: Vec<String>,
    #[nserde(default)]
    disabled: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Display {
    /// The connector, such as `DP-1`.
    pub(crate) name: String,
    pub(crate) description: String,
    /// `<width>x<height>@<rate>`, as Hyprland's `availableModes` lists it without `Hz`.
    pub(crate) mode: String,
    pub(crate) modes: Vec<String>,
    pub(crate) scale: f32,
    /// 0 to 3: the rotation in quarter turns.
    pub(crate) transform: u8,
    /// The top left corner in the desktop, in logical pixels.
    pub(crate) position: (i32, i32),
}

impl Display {
    /// The place in the desktop: its size is the mode's, scaled and rotated.
    fn area(&self) -> Area {
        let (width, height) = mode_size(&self.mode).unwrap_or((1920.0, 1080.0));
        let logical = |pixels: f64| (pixels / f64::from(self.scale)).round() as i32;
        let (mut width, mut height) = (logical(width), logical(height));
        if self.transform % 2 == 1 {
            std::mem::swap(&mut width, &mut height);
        }
        Area {
            x: self.position.0,
            y: self.position.1,
            width,
            height,
        }
    }
}

/// The pixels of `<width>x<height>@<rate>`.
fn mode_size(mode: &str) -> Option<(f64, f64)> {
    let (width, height) = mode.split('@').next()?.split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?))
}

fn areas(displays: &[Display]) -> Vec<Area> {
    displays.iter().map(Display::area).collect()
}

fn place(displays: &mut [Display], areas: &[Area]) {
    for (display, area) in displays.iter_mut().zip(areas) {
        display.position = (area.x, area.y);
    }
}

/// The enabled monitors of `j/monitors all`.
fn parse_monitors(json: &str) -> Result<Vec<Display>, String> {
    let raw: Vec<RawMonitor> = DeJson::deserialize_json(json)
        .map_err(|e| tr!("can't read Hyprland's monitors: {e}", e = e))?;
    Ok(raw
        .into_iter()
        .filter(|m| !m.disabled && !m.name.is_empty())
        .map(|m| {
            let mut modes: Vec<String> = Vec::new();
            for mode in &m.available_modes {
                let mode = mode.trim().trim_end_matches("Hz").to_owned();
                if !modes.contains(&mode) {
                    modes.push(mode);
                }
            }
            let current = format!("{}x{}@{:.2}", m.width, m.height, m.refresh_rate);
            if !modes.contains(&current) {
                modes.insert(0, current.clone());
            }
            Display {
                name: m.name,
                description: m.description,
                // Hyprland reports two decimals, too few to give back.
                scale: fitting_scale(&current, if m.scale > 0.0 { m.scale } else { 1.0 }),
                mode: current,
                modes,
                transform: (m.transform & 3) as u8,
                position: (m.x, m.y),
            }
        })
        .collect())
}

/// The scale nearest to `wanted` that Hyprland accepts for `mode`: a multiple of 1/120 that divides
/// the resolution into whole logical pixels. Hyprland reports any other as an error.
fn fitting_scale(mode: &str, wanted: f32) -> f32 {
    let Some((width, height)) = mode_size(mode) else {
        return wanted;
    };
    (60..=480)
        .map(|steps| f64::from(steps) / 120.0)
        .filter(|scale| (width / scale).fract() == 0.0 && (height / scale).fract() == 0.0)
        .map(|scale| scale as f32)
        .min_by(|a, b| (a - wanted).abs().total_cmp(&(b - wanted).abs()))
        .unwrap_or(1.0)
}

/// The scales to choose from in `mode`, smallest first.
fn scales(mode: &str) -> Vec<f32> {
    let mut scales = SCALES.map(|scale| fitting_scale(mode, scale)).to_vec();
    scales.sort_by(f32::total_cmp);
    scales.dedup();
    scales
}

/// Only characters a connector name has, so a name can't break out of its Lua string.
fn connector(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c))
        .collect()
}

/// What the rule for `display` matches: the monitor itself by its description, since its connector
/// can have another name after a restart. The connector when the description doesn't tell it apart
/// from the others in `all`.
fn output(display: &Display, all: &[Display]) -> String {
    // Hyprland takes the start of a description for a match.
    let description = display.description.trim();
    let matches = all
        .iter()
        .filter(|d| d.description.trim().starts_with(description))
        .count();
    if description.is_empty() || description.contains(char::is_control) || matches > 1 {
        return connector(&display.name);
    }
    let escaped = description.replace('\\', "\\\\").replace('"', "\\\"");
    format!("desc:{escaped}")
}

/// The `hl.monitor` call that gives `display`, one of `all`, its settings.
fn monitor_lua(display: &Display, all: &[Display]) -> String {
    let mode: String = display
        .mode
        .chars()
        .filter(|c| c.is_ascii_digit() || "x@.".contains(*c))
        .collect();
    format!(
        "hl.monitor({{ output = \"{}\", mode = \"{mode}\", position = \"{}x{}\", scale = {}, transform = {} }})",
        output(display, all),
        display.position.0,
        display.position.1,
        display.scale,
        display.transform.min(3),
    )
}

fn displays_lua(displays: &[Display]) -> String {
    displays
        .iter()
        .map(|d| monitor_lua(d, displays) + "\n")
        .collect()
}

fn read() -> Result<Vec<Display>, String> {
    parse_monitors(&crate::hypr::request("j/monitors all")?)
}

fn apply(displays: &[Display]) -> Result<(), String> {
    // In one go, so that no monitor lies over one that has yet to move.
    let lua: Vec<String> = displays.iter().map(|d| monitor_lua(d, displays)).collect();
    crate::hypr::eval(&lua.join("; "))
}

fn save(home: &Path, displays: &[Display]) -> Result<(), String> {
    crate::hypr::save_block(home, Block::Displays, &displays_lua(displays))
}

fn sample() -> Vec<Display> {
    let modes = |list: &[&str]| list.iter().map(|m| (*m).to_owned()).collect::<Vec<_>>();
    vec![
        Display {
            name: "DP-1".into(),
            description: tr!("Dell Inc. DELL U2720Q"),
            mode: "3840x2160@60.00".into(),
            modes: modes(&["3840x2160@60.00", "2560x1440@59.95", "1920x1080@60.00"]),
            scale: 1.5,
            transform: 0,
            position: (0, 0),
        },
        Display {
            name: "HDMI-A-1".into(),
            description: tr!("Samsung Electric Company S24"),
            mode: "1920x1080@60.00".into(),
            modes: modes(&["1920x1080@60.00", "1920x1080@50.00", "1280x720@60.00"]),
            scale: 1.0,
            transform: 0,
            position: (2560, 0),
        },
    ]
}

/// The displays, their protection, and when the Power page turns them all off.
type Found = (Vec<Display>, Oled, u32);

enum Stage {
    Idle,
    /// Changed in the session; reverts to `previous` at `until` unless kept.
    Confirming {
        previous: Vec<Display>,
        until: Instant,
    },
}

pub(crate) struct DisplaysPage {
    /// As the system has them.
    displays: Vec<Display>,
    /// As the page shows them.
    edits: Vec<Display>,
    open: Vec<[bool; 3]>,
    stage: Stage,
    reading: Option<Receiver<Result<Found, String>>>,
    oled: OledRows,
    job: Option<Receiver<Result<(), String>>>,
    error: String,
    read_once: bool,
}

impl DisplaysPage {
    pub(crate) fn new() -> DisplaysPage {
        DisplaysPage {
            displays: Vec::new(),
            edits: Vec::new(),
            open: Vec::new(),
            stage: Stage::Idle,
            reading: None,
            oled: OledRows::default(),
            job: None,
            error: String::new(),
            read_once: false,
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        if self.reading.is_some() || matches!(self.stage, Stage::Confirming { .. }) {
            return;
        }
        if work.simulated() {
            if !self.read_once {
                self.set(sample());
            }
            return;
        }
        let home = work.home.clone().unwrap_or_default();
        self.reading = Some(work.spawn(move || {
            let idle = tess_shell::idle::read(&home).unwrap_or_default();
            let off = tess_shell::idle::Times::parse(&idle).displays;
            Ok((read()?, Oled::load(&home), off))
        }));
    }

    fn set(&mut self, displays: Vec<Display>) {
        self.open = vec![[false; 3]; displays.len()];
        self.edits = displays.clone();
        self.displays = displays;
        self.read_once = true;
    }

    pub(crate) fn poll(&mut self, cx: &mut Cx, work: &Work) {
        match self.reading.poll() {
            Some(Ok((displays, oled, displays_off))) => {
                self.set(displays);
                self.oled.read(oled);
                self.oled.displays_off = displays_off;
            }
            Some(Err(e)) => {
                self.error = e;
                self.read_once = true;
            }
            None => {}
        }
        if let Some(Err(e)) = self.job.poll() {
            self.error = e;
        }
        if let Some(e) = self.oled.poll(work) {
            self.error = e;
        }
        if let Stage::Confirming { until, .. } = self.stage {
            if Instant::now() >= until {
                self.revert(work);
            } else {
                cx.request_redraw_after(Duration::from_millis(250));
            }
        }
    }

    fn try_out(&mut self, work: &Work) {
        let previous = std::mem::replace(&mut self.displays, self.edits.clone());
        self.stage = Stage::Confirming {
            previous,
            until: Instant::now() + CONFIRM,
        };
        self.error.clear();
        if !work.simulated() {
            let edits = self.edits.clone();
            self.job = Some(work.spawn(move || apply(&edits)));
        }
    }

    fn keep(&mut self, work: &Work) {
        self.stage = Stage::Idle;
        if let Some(home) = work.home.clone() {
            let displays = self.displays.clone();
            self.job = Some(work.spawn(move || save(&home, &displays)));
        }
    }

    fn revert(&mut self, work: &Work) {
        let Stage::Confirming { previous, .. } = std::mem::replace(&mut self.stage, Stage::Idle)
        else {
            return;
        };
        self.edits = previous.clone();
        self.displays = previous.clone();
        if !work.simulated() {
            self.job = Some(work.spawn(move || apply(&previous)));
        }
    }

    /// Puts back what wasn't kept before the window closes, as nobody is left to do it after.
    pub(crate) fn leave(&mut self, work: &Work) {
        if matches!(self.stage, Stage::Confirming { .. }) {
            self.finish_job();
            self.revert(work);
        }
        // Also one that reverts or saves already.
        self.finish_job();
    }

    fn finish_job(&mut self) {
        if let Some(job) = self.job.take() {
            drop(job.recv_timeout(Duration::from_secs(5)));
        }
    }

    #[cfg(test)]
    pub(crate) fn menu_open(&self) -> bool {
        self.open.iter().flatten().any(|open| *open) || self.oled.menu_open()
    }

    pub(crate) fn render(&mut self, cx: &mut Cx, work: &Work) -> Element {
        let mut page = column().gap(24.0);
        if !self.error.is_empty() {
            page = page.child(callout(&tr!("Displays"), &self.error, Tone::Danger));
        }
        if let Stage::Confirming { until, .. } = self.stage {
            let left = until.saturating_duration_since(Instant::now()).as_secs() + 1;
            let keep = btn_primary(&tr!("Keep changes"));
            let undo = btn_secondary(&tr!("Revert"));
            if keep.clicked() {
                self.keep(work);
            } else if undo.clicked() {
                self.revert(work);
            }
            page = page.child(banner(
                &tr!(
                    "Keep these display settings? They revert in {left} s.",
                    left = left
                ),
                Tone::Warning,
                Some(row().gap(8.0).child(undo).child(keep)),
            ));
        }
        if self.edits.is_empty() {
            let text = if self.read_once {
                tr!("Hyprland reports no displays.")
            } else {
                tr!("Reading the displays…")
            };
            return page.child(muted(&text));
        }
        let confirming = matches!(self.stage, Stage::Confirming { .. });
        if self.edits.len() > 1 {
            page = page.child(self.arrangement(cx, confirming));
        }
        for i in 0..self.edits.len() {
            let mut all = areas(&self.edits);
            page = page.child(display_section(
                &mut self.edits[i],
                &mut self.open[i],
                i,
                confirming,
            ));
            let new = self.edits[i].area();
            if new != all[i] {
                arrange::resize(&mut all, i, new.width, new.height);
                place(&mut self.edits, &all);
            }
        }
        let changed = self.edits != self.displays;
        let apply = btn_primary(&tr!("Apply")).disabled(!changed || confirming);
        if apply.clicked() && changed && !confirming {
            self.try_out(work);
        }
        page = page.child(row().justify(Justify::End).child(apply));
        for (i, display) in self.displays.iter().enumerate() {
            page = page.child(self.oled.section(&display.name, i));
        }
        self.oled.flush(work);
        page
    }

    fn arrangement(&mut self, cx: &mut Cx, locked: bool) -> Element {
        let before = areas(&self.edits);
        let mut after = before.clone();
        let names: Vec<(&str, &str)> = self
            .edits
            .iter()
            .map(|d| (d.name.as_str(), d.description.as_str()))
            .collect();
        let map = arrange::map(cx, &names, &mut after, locked);
        if after != before {
            place(&mut self.edits, &after);
        }
        map
    }

    #[cfg(test)]
    pub(crate) fn positions(&self) -> Vec<(i32, i32)> {
        self.edits.iter().map(|d| d.position).collect()
    }
}

fn display_section(display: &mut Display, open: &mut [bool; 3], i: usize, locked: bool) -> Element {
    let modes: Vec<String> = display.modes.iter().map(|m| pretty_mode(m)).collect();
    let names: Vec<&str> = modes.iter().map(String::as_str).collect();
    let mut mode = display
        .modes
        .iter()
        .position(|m| *m == display.mode)
        .unwrap_or(0);
    let mode_list = select_scrolling(
        &format!("display-{i}-mode"),
        &names,
        &mut mode,
        &mut open[0],
        crate::view::MENU_ROWS,
    )
    .width(240.0)
    .disabled(locked);
    if mode_list.changed() {
        display.mode = display.modes[mode].clone();
        display.scale = fitting_scale(&display.mode, display.scale);
    }

    let mut scales = scales(&display.mode);
    if !scales.iter().any(|s| (s - display.scale).abs() < 0.001) {
        scales.push(display.scale);
        scales.sort_by(f32::total_cmp);
    }
    let labels: Vec<String> = scales
        .iter()
        .map(|s| format!("{:.0}%", s * 100.0))
        .collect();
    let names: Vec<&str> = labels.iter().map(String::as_str).collect();
    let mut scale = scales
        .iter()
        .position(|s| (s - display.scale).abs() < 0.001)
        .unwrap_or(0);
    let scale_list = select_scrolling(
        &format!("display-{i}-scale"),
        &names,
        &mut scale,
        &mut open[1],
        crate::view::MENU_ROWS,
    )
    .width(120.0)
    .disabled(locked);
    if scale_list.changed() {
        display.scale = scales[scale];
    }

    let mut rotation = usize::from(display.transform.min(3));
    let rotation_list = select_scrolling(
        &format!("display-{i}-rotation"),
        &ROTATIONS,
        &mut rotation,
        &mut open[2],
        crate::view::MENU_ROWS,
    )
    .width(120.0)
    .disabled(locked);
    if rotation_list.changed() {
        display.transform = rotation as u8;
    }

    let title = if display.description.is_empty() {
        display.name.clone()
    } else {
        format!("{} · {}", display.name, display.description)
    };
    settings_section(
        &title,
        "",
        vec![
            settings_row(&tr!("Resolution"), &tr!("And refresh rate."), mode_list),
            settings_row(
                &tr!("Scale"),
                &tr!("Larger makes everything bigger."),
                scale_list,
            ),
            settings_row(&tr!("Rotation"), "", rotation_list),
        ],
    )
}

/// `1920x1080@60.00` as `1920 × 1080 · 60 Hz`.
fn pretty_mode(mode: &str) -> String {
    let Some((size, rate)) = mode.split_once('@') else {
        return mode.to_owned();
    };
    let size = size.replace('x', " × ");
    let rate = rate.parse::<f32>().map_or(rate.to_owned(), |r| {
        if (r - r.round()).abs() < 0.01 {
            format!("{r:.0}")
        } else {
            format!("{r:.2}")
        }
    });
    tr!("{size} · {rate} Hz", size = size, rate = rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITORS: &str = r#"[{
        "id": 0, "name": "DP-1", "description": "Dell Inc. DELL U2720Q",
        "width": 3840, "height": 2160, "refreshRate": 59.99700, "x": -1920, "y": 40,
        "scale": 1.50, "transform": 0, "disabled": false,
        "availableModes": ["3840x2160@60.00Hz", "3840x2160@60.00Hz", "1920x1080@60.00Hz"]
    }, {
        "id": 1, "name": "HDMI-A-1", "description": "", "width": 1920, "height": 1080,
        "refreshRate": 60.0, "scale": 1.0, "transform": 1, "disabled": true,
        "availableModes": []
    }]"#;

    #[test]
    fn enabled_monitors_and_their_modes_are_read() {
        let displays = parse_monitors(MONITORS).expect("monitors");
        assert_eq!(displays.len(), 1);
        let d = &displays[0];
        assert_eq!(d.name, "DP-1");
        assert_eq!(d.mode, "3840x2160@60.00");
        assert_eq!(d.modes, ["3840x2160@60.00", "1920x1080@60.00"]);
        assert_eq!((d.scale, d.transform), (1.5, 0));
        assert_eq!(d.position, (-1920, 40));
    }

    #[test]
    fn closing_puts_back_what_was_not_kept() {
        let work = Work {
            home: None,
            waker: Default::default(),
        };
        let mut page = DisplaysPage::new();
        page.set(sample());
        let before = page.displays.clone();
        page.edits[0].scale = 2.0;
        page.try_out(&work);
        assert!(page.displays != before);
        // The change may still be on its way, and must not come last.
        let (send, job) = std::sync::mpsc::channel();
        page.job = Some(job);
        let slow = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            send.send(Ok(())).is_ok()
        });
        page.leave(&work);
        assert!(slow.join().expect("applied"), "it was waited for");
        assert!(page.displays == before && matches!(page.stage, Stage::Idle));
        // What was kept stays.
        page.edits[0].scale = 2.0;
        page.try_out(&work);
        page.keep(&work);
        page.leave(&work);
        assert_eq!(page.displays[0].scale, 2.0);
    }

    #[test]
    fn the_lua_names_the_monitor_and_cannot_be_broken_out_of() {
        let mut d = sample().remove(0);
        assert_eq!(
            monitor_lua(&d, &sample()),
            "hl.monitor({ output = \"desc:Dell Inc. DELL U2720Q\", mode = \"3840x2160@60.00\", position = \"0x0\", scale = 1.5, transform = 0 })"
        );
        d.description = "a\" }) os.execute(\"x\\".into();
        assert_eq!(output(&d, &[]), r#"desc:a\" }) os.execute(\"x\\"#);
        d.description.clear();
        d.name = "DP-1\" }) os.execute(\"x".into();
        d.mode = "1x1\"); bad".into();
        let lua = monitor_lua(&d, &[]);
        assert_eq!(lua.matches('"').count(), 6, "{lua}");
    }

    #[test]
    fn a_rule_names_the_monitor_and_not_its_connector() {
        let mut all = sample();
        let saved = displays_lua(&all);
        all[0].name = "DP-4".into();
        assert_eq!(displays_lua(&all), saved);

        // Two of the same model without serial numbers.
        all[1].description = all[0].description.clone();
        assert_eq!(output(&all[0], &all), "DP-4");
        assert_eq!(output(&all[1], &all), "HDMI-A-1");

        // One description that starts with the other, which would match both.
        all[1].description += " 42";
        assert_eq!(output(&all[0], &all), "DP-4");
        assert_eq!(output(&all[1], &all), "desc:Dell Inc. DELL U2720Q 42");

        all[0].description = "bad\nname".into();
        assert_eq!(output(&all[0], &all), "DP-4");
    }

    #[test]
    fn a_display_takes_its_scaled_and_rotated_size() {
        let mut d = sample().remove(0);
        assert_eq!((d.area().width, d.area().height), (2560, 1440));
        d.transform = 3;
        assert_eq!((d.area().width, d.area().height), (1440, 2560));
    }

    #[test]
    fn scales_on_offer_give_whole_logical_pixels() {
        let percent = |mode| {
            scales(mode)
                .iter()
                .map(|s| (s * 100.0).round() as i32)
                .collect::<Vec<_>>()
        };
        assert_eq!(percent("3840x2160@60.00"), [100, 125, 150, 167, 200, 300]);
        assert_eq!(percent("2560x1440@59.95"), [100, 125, 160, 167, 200, 320]);
        assert_eq!(percent("1366x768@60.00"), [100, 200]);
        for (w, h) in [
            (1280, 800),
            (1920, 1080),
            (1920, 1200),
            (2256, 1504),
            (2560, 1440),
            (2560, 1600),
            (2880, 1800),
            (3440, 1440),
            (3840, 1600),
            (3840, 2160),
            (5120, 1440),
        ] {
            for scale in scales(&format!("{w}x{h}@60.00")) {
                // As Hyprland reads it back from the config: a float, in steps of 1/120.
                let written: f32 = scale.to_string().parse().expect("scale");
                let read = f64::from((written * 120.0).round()) / 120.0;
                assert_eq!((f64::from(w) / read).fract(), 0.0, "{w}x{h} at {scale}");
                assert_eq!((f64::from(h) / read).fract(), 0.0, "{w}x{h} at {scale}");
            }
        }
        // 1.67 is what Hyprland reports for 5/3.
        assert_eq!(fitting_scale("2560x1440@59.95", 1.67), 5.0 / 3.0);
    }

    #[test]
    fn modes_read_well() {
        assert_eq!(pretty_mode("1920x1080@60.00"), "1920 × 1080 · 60 Hz");
        assert_eq!(pretty_mode("2560x1440@59.95"), "2560 × 1440 · 59.95 Hz");
    }
}
