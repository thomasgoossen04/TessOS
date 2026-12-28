//! The Keyboard & mouse page: the keyboard layout and key repeat, the mouse and the touchpad. A
//! change reaches the running session at once and is kept in the input block of `desktop.lua`. The
//! layout of the login screen, the console and the disk unlock screen is changed when asked.

use g1::uic::tr;
use std::sync::mpsc::Receiver;

use g1::ui::{Cx, Element, column, label, row};
use g1::uic::{
    Size, Tone, Variant, btn, callout, current_theme, muted, select_scrolling, settings_row,
    settings_section, slider,
};
use tess_bar::Block;
use tess_ui::keyboard::{KEYBOARDS, Keyboard};

use crate::admin::{Admin, Outcome, Sudo};
use crate::view::switch;
use crate::work::{Job, Work};

const SESSION: &str = "/etc/xdg/hypr/hyprland.lua";
const GREETER: &str = "/etc/tessos/greeter.lua";
const CONSOLE: &str = "/etc/vconsole.conf";
const HOOKS: &str = "/etc/mkinitcpio.conf.d/tessos.conf";

/// Hyprland's `input` options that the page changes.
#[derive(Debug, Clone, PartialEq)]
struct Input {
    /// The XKB layout and variant.
    layout: String,
    variant: String,
    /// Milliseconds a key is held before it repeats.
    repeat_delay: u32,
    /// Repeats per second.
    repeat_rate: u32,
    /// -1 to 1.
    speed: f32,
    acceleration: bool,
    natural_scroll: bool,
    left_handed: bool,
    tap: bool,
    pad_natural_scroll: bool,
    pad_off_while_typing: bool,
    pad_scroll: f32,
}

impl Default for Input {
    /// Hyprland's own defaults.
    fn default() -> Input {
        Input {
            layout: "us".into(),
            variant: String::new(),
            repeat_delay: 600,
            repeat_rate: 25,
            speed: 0.0,
            acceleration: true,
            natural_scroll: false,
            left_handed: false,
            tap: true,
            pad_natural_scroll: false,
            pad_off_while_typing: true,
            pad_scroll: 1.0,
        }
    }
}

/// Only characters an XKB name or a list of them has, so it can't break out of its Lua string.
fn xkb(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric() || "-_,".contains(*c))
        .collect()
}

impl Input {
    fn lua(&self) -> String {
        format!(
            "hl.config({{ input = {{ kb_layout = \"{}\", kb_variant = \"{}\", repeat_delay = {}, \
             repeat_rate = {}, sensitivity = {:.2}, accel_profile = \"{}\", natural_scroll = {}, \
             left_handed = {}, touchpad = {{ tap_to_click = {}, natural_scroll = {}, \
             disable_while_typing = {}, scroll_factor = {:.2} }} }} }})",
            xkb(&self.layout),
            xkb(&self.variant),
            self.repeat_delay,
            self.repeat_rate,
            self.speed,
            if self.acceleration {
                "adaptive"
            } else {
                "flat"
            },
            self.natural_scroll,
            self.left_handed,
            self.tap,
            self.pad_natural_scroll,
            self.pad_off_while_typing,
            self.pad_scroll,
        )
    }

    /// Reads what [`Input::lua`] wrote; what is missing keeps its value in `self`.
    fn read(mut self, lua: &str) -> Input {
        fn get<'a>(part: &'a str, key: &str) -> Option<&'a str> {
            let rest = &part[part.find(&format!(" {key} = "))? + key.len() + 4..];
            let end = rest.find([',', '}']).unwrap_or(rest.len());
            Some(rest[..end].trim().trim_matches('"'))
        }
        fn put<T: std::str::FromStr>(part: &str, key: &str, to: &mut T) {
            if let Some(value) = get(part, key).and_then(|v| v.parse().ok()) {
                *to = value;
            }
        }
        let (all, pad) = lua.split_once("touchpad = {").unwrap_or((lua, ""));
        put(all, "kb_layout", &mut self.layout);
        put(all, "kb_variant", &mut self.variant);
        put(all, "repeat_delay", &mut self.repeat_delay);
        put(all, "repeat_rate", &mut self.repeat_rate);
        put(all, "sensitivity", &mut self.speed);
        if let Some(profile) = get(all, "accel_profile") {
            self.acceleration = profile != "flat";
        }
        put(all, "natural_scroll", &mut self.natural_scroll);
        put(all, "left_handed", &mut self.left_handed);
        put(pad, "tap_to_click", &mut self.tap);
        put(pad, "natural_scroll", &mut self.pad_natural_scroll);
        put(pad, "disable_while_typing", &mut self.pad_off_while_typing);
        put(pad, "scroll_factor", &mut self.pad_scroll);
        self
    }

    fn keyboard(&self) -> Option<&'static Keyboard> {
        Keyboard::find(&self.layout, &self.variant)
    }
}

/// What the login screen and the console type with.
#[derive(Debug, Clone, Default, PartialEq)]
struct Computer {
    keymap: String,
    /// The XKB layout and variant of the login screen.
    greeter: (String, String),
    /// Whether the start of the computer uses the layout: not with full encryption, where GRUB
    /// takes the passphrase in the US layout.
    at_start: bool,
}

impl Computer {
    fn read() -> Computer {
        let file = |path| std::fs::read_to_string(path).unwrap_or_default();
        Computer {
            keymap: keymap(&file(CONSOLE)).to_owned(),
            greeter: Keyboard::read_from(&file(GREETER))
                .unwrap_or_else(|| ("us".into(), String::new())),
            at_start: uses_keymap(&file(HOOKS)),
        }
    }

    fn has(&self, keyboard: &Keyboard) -> bool {
        self.keymap == keyboard.keymap
            && self.greeter.0 == keyboard.layout
            && self.greeter.1 == keyboard.variant
    }
}

fn keymap(console: &str) -> &str {
    console
        .lines()
        .find_map(|line| line.strip_prefix("KEYMAP="))
        .unwrap_or("us")
}

fn uses_keymap(hooks: &str) -> bool {
    hooks
        .lines()
        .filter(|line| line.starts_with("HOOKS="))
        .any(|line| line.split([' ', '(', ')']).any(|hook| hook == "keymap"))
}

/// `/etc/vconsole.conf` with this layout. The XKB lines are for the disk unlock screen, and stay
/// as they are when it doesn't use the layout.
fn console(text: &str, keyboard: &Keyboard, at_start: bool) -> String {
    let mut out = format!("KEYMAP={}\n", keyboard.keymap);
    if at_start {
        out += &format!(
            "XKBLAYOUT={}\nXKBVARIANT={}\n",
            keyboard.layout, keyboard.variant
        );
    }
    for line in text.lines() {
        let old = line.starts_with("KEYMAP=")
            || at_start && (line.starts_with("XKBLAYOUT=") || line.starts_with("XKBVARIANT="));
        if !old {
            out += line;
            out.push('\n');
        }
    }
    out
}

/// Gives the whole computer the layout.
fn set_computer(sudo: &Sudo, keyboard: &Keyboard) -> Outcome {
    let read = |path: &str| {
        std::fs::read_to_string(path).map_err(|e| tr!("can't read {path}: {e}", path = path, e = e))
    };
    let (vconsole, greeter, session) = (read(CONSOLE)?, read(GREETER)?, read(SESSION)?);
    let at_start = uses_keymap(&read(HOOKS)?);
    sudo.write_file(GREETER, &keyboard.set_in(&greeter))?;
    sudo.write_file(SESSION, &keyboard.set_in(&session))?;
    sudo.write_file(CONSOLE, &console(&vconsole, keyboard, at_start))?;
    if at_start {
        sudo.run("/usr/bin/mkinitcpio", &["-P"])?;
    }
    Ok(tr!(
        "The whole computer types with {name} from the next start.",
        name = keyboard.name
    ))
}

fn read(home: &std::path::Path) -> Result<Input, String> {
    let mut input = Input::default();
    let session = std::fs::read_to_string(SESSION).unwrap_or_default();
    if let Some((layout, variant)) = Keyboard::read_from(&session) {
        (input.layout, input.variant) = (layout, variant);
    }
    Ok(input.read(Block::Input.lua(&crate::hypr::desktop_lua(home)?)))
}

pub(crate) struct InputPage {
    input: Option<Input>,
    computer: Computer,
    reading: Option<Receiver<(Result<Input, String>, Computer)>>,
    /// The session doesn't have the latest change.
    unapplied: bool,
    /// `desktop.lua` doesn't have it.
    unsaved: bool,
    applying: Option<Receiver<Result<(), String>>>,
    saving: Option<Receiver<Result<(), String>>>,
    admin_job: Option<Receiver<Outcome>>,
    notice: Option<(Tone, String)>,
    error: String,
    layout_open: bool,
}

impl InputPage {
    pub(crate) fn new() -> InputPage {
        InputPage {
            input: None,
            computer: Computer::default(),
            reading: None,
            unapplied: false,
            unsaved: false,
            applying: None,
            saving: None,
            admin_job: None,
            notice: None,
            error: String::new(),
            layout_open: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn natural_scroll(&self) -> Option<bool> {
        self.input.as_ref().map(|input| input.natural_scroll)
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        let Some(home) = work.home.clone() else {
            self.input.get_or_insert_default();
            self.computer = Computer {
                keymap: "us".into(),
                greeter: ("us".into(), String::new()),
                at_start: true,
            };
            return;
        };
        if self.reading.is_none() && !self.unsaved && self.saving.is_none() {
            self.reading = Some(work.spawn(move || (read(&home), Computer::read())));
        }
    }

    pub(crate) fn poll(&mut self, cx: &mut Cx, work: &Work) {
        if let Some((input, computer)) = self.reading.poll() {
            self.computer = computer;
            match input {
                // A change made since the reading started wins.
                Ok(input) if !self.unsaved => self.input = Some(input),
                Ok(_) => {}
                Err(e) => self.error = e,
            }
        }
        for job in [&mut self.applying, &mut self.saving] {
            if let Some(Err(e)) = job.poll() {
                self.error = e;
            }
        }
        if self.admin_job.is_some() {
            if let Some(outcome) = self.admin_job.poll() {
                self.notice = Some(match outcome {
                    Ok(text) => (Tone::Success, text),
                    Err(e) => (Tone::Danger, e),
                });
            }
            if self.admin_job.is_none() {
                self.refresh(work);
            }
        }
        let Some(input) = &self.input else {
            return;
        };
        // One job of each kind at a time, so the last change is the one that stays.
        if self.unapplied && self.applying.is_none() {
            self.unapplied = false;
            if !work.simulated() {
                let lua = input.lua();
                self.applying = Some(work.spawn(move || crate::hypr::eval(&lua)));
            }
        }
        // A slider is saved once it is let go.
        if self.unsaved && self.saving.is_none() && !cx.mouse_down() {
            self.unsaved = false;
            if let Some(home) = work.home.clone() {
                let lua = input.lua();
                self.saving =
                    Some(work.spawn(move || crate::hypr::save_block(&home, Block::Input, &lua)));
            }
        }
    }

    pub(crate) fn render(&mut self, cx: &mut Cx, admin: &mut Admin) -> Element {
        let mut page = column().gap(24.0);
        if !self.error.is_empty() {
            page = page.child(callout(&tr!("Keyboard & mouse"), &self.error, Tone::Danger));
        }
        let Some(mut input) = self.input.clone() else {
            return page.child(muted(&tr!("Reading the settings…")));
        };
        page = page
            .child(self.keyboard(&mut input))
            .child(self.computer(&input, admin))
            .child(mouse(&mut input))
            .child(touchpad(&mut input));
        if self.input.as_ref() != Some(&input) {
            self.input = Some(input);
            self.error.clear();
            (self.unapplied, self.unsaved) = (true, true);
            cx.request_redraw();
        }
        page
    }

    fn keyboard(&mut self, input: &mut Input) -> Element {
        let mut names: Vec<&str> = KEYBOARDS.iter().map(|k| k.name).collect();
        let current = KEYBOARDS
            .iter()
            .position(|k| Some(k) == input.keyboard())
            .unwrap_or(KEYBOARDS.len());
        let other = format!("{} {}", input.layout, input.variant);
        if current == KEYBOARDS.len() {
            names.push(other.trim());
        }
        let mut chosen = current;
        let layouts = select_scrolling(
            "input-layout",
            &names,
            &mut chosen,
            &mut self.layout_open,
            crate::view::MENU_ROWS,
        )
        .width(240.0);
        if layouts.changed()
            && let Some(keyboard) = KEYBOARDS.get(chosen)
        {
            input.layout = keyboard.layout.into();
            input.variant = keyboard.variant.into();
        }
        let mut delay = input.repeat_delay as f32;
        let mut rate = input.repeat_rate as f32;
        let delays = slide("input-delay", &mut delay, (150.0, 1000.0), |v| {
            tr!("{v} ms", v = format!("{:.0}", v))
        });
        let rates = slide("input-rate", &mut rate, (5.0, 60.0), |v| {
            format!("{v:.0} / s")
        });
        if delays.changed() {
            input.repeat_delay = (delay / 10.0).round() as u32 * 10;
        }
        if rates.changed() {
            input.repeat_rate = rate.round() as u32;
        }
        settings_section(
            &tr!("Keyboard"),
            "",
            vec![
                settings_row(
                    &tr!("Layout"),
                    &tr!("What the keys type in your session."),
                    layouts,
                ),
                settings_row(
                    &tr!("Repeat delay"),
                    &tr!("How long a key is held first."),
                    delays,
                ),
                settings_row(&tr!("Repeat speed"), "", rates),
            ],
        )
    }

    fn computer(&mut self, input: &Input, admin: &mut Admin) -> Element {
        let hint = if self.computer.at_start {
            tr!("The login screen, the text console and the disk unlock screen.")
        } else {
            tr!(
                "The login screen and the text console. The disk's passphrase is typed in the US layout."
            )
        };
        let control = match input.keyboard() {
            _ if self.admin_job.is_some() && !admin.asking() => muted(&tr!("Changing the layout…")),
            Some(keyboard) if !self.computer.has(keyboard) => {
                let button =
                    btn(&tr!("Use this layout"), Variant::Secondary, Size::Sm).id("input-computer");
                if button.clicked() && self.admin_job.is_none() {
                    self.notice = None;
                    let what = if self.computer.at_start {
                        tr!(
                            "Use {name} on the login screen, the console and the disk unlock screen. \
                             A disk passphrase is then typed with that layout. Rebuilding the \
                             boot image takes a minute or two.",
                            name = keyboard.name
                        )
                    } else {
                        tr!(
                            "Use {name} on the login screen and the console.",
                            name = keyboard.name
                        )
                    };
                    self.admin_job = Some(admin.ask(what, |sudo| set_computer(sudo, keyboard)));
                }
                button
            }
            Some(_) => muted(&tr!("Matches your session")),
            None => muted(&tr!("Not for this layout")),
        };
        let mut rows = vec![settings_row(&tr!("Before you log in"), &hint, control)];
        if let Some((tone, text)) = &self.notice {
            let title = if *tone == Tone::Danger {
                tr!("Could not change the layout")
            } else {
                tr!("Done")
            };
            rows.push(callout(&title, text, *tone));
        }
        settings_section(
            &tr!("The whole computer"),
            &tr!("This belongs to the whole computer, so it asks for your password."),
            rows,
        )
    }
}

/// A slider with its value beside it. Reports changes through [`Element::changed`].
fn slide(id: &str, value: &mut f32, range: (f32, f32), show: impl Fn(f32) -> String) -> Element {
    let bar = slider(id, value, range.0, range.1).width(180.0);
    let changed = bar.changed();
    let text = label(show(*value))
        .text_size(13.0)
        .text_color(current_theme().palette.muted)
        .width(56.0);
    row()
        .gap(10.0)
        .align_center()
        .child(bar)
        .child(text)
        .mark_changed(changed)
}

fn mouse(input: &mut Input) -> Element {
    let mut speed = input.speed;
    let speeds = slide("input-speed", &mut speed, (-1.0, 1.0), |v| {
        format!("{:+.0}%", v * 100.0)
    });
    if speeds.changed() {
        // Steps of 5%, so the middle is easy to find.
        input.speed = (speed * 20.0).round() / 20.0;
    }
    settings_section(
        &tr!("Mouse and pointer"),
        &tr!("The speed and acceleration are the touchpad's too."),
        vec![
            settings_row(&tr!("Pointer speed"), "", speeds),
            settings_row(
                &tr!("Acceleration"),
                &tr!("Quick movements take the pointer further."),
                switch("input-acceleration", &mut input.acceleration),
            ),
            settings_row(
                &tr!("Natural scrolling"),
                &tr!("The page follows the wheel's direction."),
                switch("input-natural", &mut input.natural_scroll),
            ),
            settings_row(
                &tr!("Left-handed"),
                &tr!("Swaps the left and right button."),
                switch("input-left", &mut input.left_handed),
            ),
        ],
    )
}

fn touchpad(input: &mut Input) -> Element {
    let mut scroll = input.pad_scroll;
    let scrolls = slide("input-pad-scroll", &mut scroll, (0.1, 3.0), |v| {
        format!("{:.0}%", v * 100.0)
    });
    if scrolls.changed() {
        input.pad_scroll = (scroll * 20.0).round() / 20.0;
    }
    settings_section(
        &tr!("Touchpad"),
        "",
        vec![
            settings_row(
                &tr!("Tap to click"),
                "",
                switch("input-tap", &mut input.tap),
            ),
            settings_row(
                &tr!("Natural scrolling"),
                &tr!("The page follows your fingers."),
                switch("input-pad-natural", &mut input.pad_natural_scroll),
            ),
            settings_row(
                &tr!("Off while typing"),
                &tr!("Ignores a palm on the touchpad."),
                switch("input-pad-typing", &mut input.pad_off_while_typing),
            ),
            settings_row(&tr!("Scrolling speed"), "", scrolls),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lua_reads_back() {
        let input = Input {
            layout: "ch".into(),
            variant: "fr".into(),
            repeat_delay: 250,
            repeat_rate: 40,
            speed: -0.35,
            acceleration: false,
            natural_scroll: false,
            left_handed: true,
            tap: false,
            pad_natural_scroll: true,
            pad_off_while_typing: false,
            pad_scroll: 0.5,
        };
        let lua = input.lua();
        assert!(!lua.contains('\n'), "eval takes one line");
        assert_eq!(Input::default().read(&lua), input);
        assert_eq!(
            Input::default().read(&Input::default().lua()),
            Input::default()
        );
        assert_eq!(input.clone().read(""), input);
        let bad = Input {
            layout: "us\" }) os.execute(\"x".into(),
            ..input
        };
        assert_eq!(bad.lua().matches('"').count(), 6);
    }

    #[test]
    fn the_console_gets_the_layout_and_keeps_the_rest() {
        let french = Keyboard::find("fr", "").expect("French");
        let text = "KEYMAP=us\nXKBLAYOUT=us\nXKBVARIANT=\nFONT=ter-116n\n";
        assert_eq!(
            console(text, french, true),
            "KEYMAP=fr-latin1\nXKBLAYOUT=fr\nXKBVARIANT=\nFONT=ter-116n\n"
        );
        // Full encryption: the passphrase stays in the US layout.
        assert_eq!(
            console("KEYMAP=us\nXKBLAYOUT=us\n", french, false),
            "KEYMAP=fr-latin1\nXKBLAYOUT=us\n"
        );
        assert_eq!(keymap(text), "us");
        assert!(uses_keymap("HOOKS=(base keyboard keymap consolefont)\n"));
        assert!(!uses_keymap("HOOKS=(base keyboard consolefont)\n"));
    }
}
