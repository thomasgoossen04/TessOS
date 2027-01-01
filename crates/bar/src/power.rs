//! Centered, themed power menu overlay with 1-7 keyboard shortcuts (Lock, Log out, Suspend,
//! Restart, Shut down, Screen saver, and Windows where the boot loader offers it).

use g1::gpu::{Anchor, KeyboardInteractivity, Layer, LayerOptions, LinuxOptions, WindowOptions};
use g1::ui::{
    Align, AppOptions, Cx, Edges, Element, ElementId, Justify, Key, KeyPress, Shadows, View,
    Visual, column, label, row, spacer,
};
use g1::uic::{
    Size as ButtonSize, Tone, UiIcon, Variant, btn, card, current_theme, kbd, ornate, tone_border,
    tone_surface, tone_text, tr, ui_icon_styled,
};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver};
use tess_ui::Appearance;

const HEIGHT: u32 = 176;
/// The width of the menu for one action, of which it has as many as there are actions.
const TILE: u32 = 117;
/// The entries of the boot loader's menu, which systemd-boot leaves for the system it starts.
const ENTRIES: &str =
    "/sys/firmware/efi/efivars/LoaderEntries-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f";
/// What systemd-boot calls the Windows it finds.
const WINDOWS: &str = "auto-windows";

pub(crate) struct PowerAction {
    /// What `tess-bar power <id>` calls it.
    id: &'static str,
    /// It ends the apps that are open, so the owner is asked first.
    asks: bool,
    key: Key,
    shortcut: &'static str,
    pub(crate) label: &'static str,
    pub(crate) icon: UiIcon,
    pub(crate) command: &'static str,
    danger: bool,
}

impl PowerAction {
    pub(crate) fn translated_label(&self) -> String {
        match self.label {
            "Lock" => tr!("Lock"),
            "Log out" => tr!("Log out"),
            "Suspend" => tr!("Suspend"),
            "Restart" => tr!("Restart"),
            "Shut down" => tr!("Shut down"),
            "Screen saver" => tr!("Screen saver"),
            "Boot Windows" => tr!("Boot Windows"),
            other => other.to_owned(),
        }
    }

    /// What a popup or a shortcut runs for it: the question first, where there is one.
    pub(crate) fn launcher(&self) -> String {
        if self.asks {
            format!("tess-bar power {}", self.id)
        } else {
            self.command.to_owned()
        }
    }

    fn question(&self) -> String {
        match self.id {
            "logout" => tr!("Log out?"),
            "restart" => tr!("Restart?"),
            "shutdown" => tr!("Shut down?"),
            "windows" => tr!("Restart into Windows?"),
            _ => self.translated_label(),
        }
    }
}

/// The last one is only for a computer with Windows; see [`actions`].
const ACTIONS: [PowerAction; 7] = [
    PowerAction {
        id: "lock",
        asks: false,
        key: Key::Num1,
        shortcut: "1",
        label: "Lock",
        icon: UiIcon::Lock,
        command: "tess-shell lock",
        danger: false,
    },
    PowerAction {
        id: "logout",
        asks: true,
        key: Key::Num2,
        shortcut: "2",
        label: "Log out",
        icon: UiIcon::LogOut,
        command: "hyprctl dispatch 'hl.dsp.exit()'",
        danger: false,
    },
    PowerAction {
        id: "suspend",
        asks: false,
        key: Key::Num3,
        shortcut: "3",
        label: "Suspend",
        icon: UiIcon::Moon,
        command: "tess-shell suspend",
        danger: false,
    },
    PowerAction {
        id: "restart",
        asks: true,
        key: Key::Num4,
        shortcut: "4",
        label: "Restart",
        icon: UiIcon::RotateCw,
        command: "systemctl reboot",
        danger: false,
    },
    PowerAction {
        id: "shutdown",
        asks: true,
        key: Key::Num5,
        shortcut: "5",
        label: "Shut down",
        icon: UiIcon::Power,
        command: "systemctl poweroff",
        danger: true,
    },
    PowerAction {
        id: "saver",
        asks: false,
        key: Key::Num6,
        shortcut: "6",
        label: "Screen saver",
        icon: UiIcon::Monitor,
        // It runs until there is input, and the menu waits for its action to end.
        command: "setsid --fork tess-shell saver >/dev/null 2>&1",
        danger: false,
    },
    PowerAction {
        id: "windows",
        asks: true,
        key: Key::Num7,
        shortcut: "7",
        label: "Boot Windows",
        icon: UiIcon::Grid,
        // For one start, so the restart after it leads back to TessOS.
        command: "systemctl reboot --boot-loader-entry=auto-windows",
        danger: false,
    },
];

/// The actions this computer has.
pub(crate) fn actions() -> &'static [PowerAction] {
    static HAS_WINDOWS: OnceLock<bool> = OnceLock::new();
    let windows = *HAS_WINDOWS
        .get_or_init(|| std::fs::read(ENTRIES).is_ok_and(|variable| offers_windows(&variable)));
    &ACTIONS[..ACTIONS.len() - usize::from(!windows)]
}

/// Whether Windows is in [`ENTRIES`]: four bytes of attributes, then names in UTF-16, each with a
/// zero behind it.
fn offers_windows(variable: &[u8]) -> bool {
    let (units, _) = variable.get(4..).unwrap_or_default().as_chunks::<2>();
    let units: Vec<u16> = units.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
    units
        .split(|unit| *unit == 0)
        .any(|name| String::from_utf16_lossy(name) == WINDOWS)
}

struct PowerMenuView {
    look: Appearance,
    actions: &'static [PowerAction],
    selected: usize,
    /// The action the question is about, while it is asked.
    asking: Option<usize>,
    /// Whether the keyboard is on the button that goes on, not on Cancel.
    on_confirm: bool,
    /// Opened for this question alone, so that Cancel closes it.
    only_asks: bool,
    simulate: bool,
    status: Option<String>,
    /// The outcome of the action that is running.
    running: Option<Receiver<Result<(), String>>>,
}

/// Runs a power action and says why it failed, so the menu can show it instead of closing.
fn run_action(command: &str) -> Result<(), String> {
    let out = Command::new("sh")
        .args(["-c", command])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    let first = |bytes: &[u8]| {
        let text = String::from_utf8_lossy(bytes);
        let line = text.lines().map(str::trim).find(|l| !l.is_empty());
        line.unwrap_or_default().to_owned()
    };
    // `hyprctl` says what went wrong on its output, and may still succeed.
    let said = first(&out.stdout);
    if out.status.success() && !said.starts_with("error") {
        return Ok(());
    }
    let mut err = first(&out.stderr);
    if err.is_empty() {
        err = said;
    }
    Err(if err.is_empty() {
        format!("`{command}` failed ({})", out.status)
    } else {
        err
    })
}

impl PowerMenuView {
    fn new(simulate: bool) -> PowerMenuView {
        PowerMenuView {
            look: Appearance::load(),
            actions: if simulate { &ACTIONS } else { actions() },
            // Lock: Enter pressed without looking loses nothing.
            selected: 0,
            asking: None,
            on_confirm: false,
            only_asks: false,
            simulate,
            status: None,
            running: None,
        }
    }

    /// Does the action, after the question if it ends the open apps.
    fn trigger(&mut self, index: usize, cx: &mut Cx) {
        let Some(action) = self.actions.get(index) else {
            return;
        };
        if action.asks && self.asking != Some(index) {
            self.asking = Some(index);
            self.on_confirm = false;
            self.status = None;
            cx.request_redraw();
            return;
        }
        if self.simulate {
            self.status = Some(tr!(
                "Simulated: {label} ({command})",
                label = action.translated_label(),
                command = action.command
            ));
            return;
        }
        if self.running.is_some() {
            return;
        }
        self.status = Some(tr!("{label}…", label = action.translated_label()));
        let (tx, rx) = mpsc::channel();
        let waker = cx.waker();
        let command = action.command;
        std::thread::spawn(move || {
            let _ = tx.send(run_action(command));
            waker.wake();
        });
        self.running = Some(rx);
    }

    /// Leaves the question without doing anything.
    fn cancel(&mut self, cx: &mut Cx) {
        if self.only_asks {
            cx.close();
        } else {
            self.asking = None;
            self.status = None;
            cx.request_redraw();
        }
    }

    /// The keys while the question is asked.
    fn answer(&mut self, press: KeyPress, cx: &mut Cx) {
        match press.key {
            Key::Escape => self.cancel(cx),
            Key::Left | Key::Right | Key::H | Key::L | Key::Tab => {
                self.on_confirm = !self.on_confirm;
            }
            // A key held down from the menu answers nothing.
            Key::Enter if !press.repeat => {
                if !self.on_confirm {
                    self.cancel(cx);
                } else if let Some(index) = self.asking {
                    self.trigger(index, cx);
                }
            }
            _ => {}
        }
    }

    fn question(&mut self, index: usize, cx: &mut Cx) -> Element {
        let action = &self.actions[index];
        let (title, verb) = (action.question(), action.translated_label());
        let (cancel_style, confirm_style) = if self.on_confirm {
            (Variant::Outline, Variant::Danger)
        } else {
            (Variant::Primary, Variant::Outline)
        };
        let mut cancelled = false;
        let mut confirmed = false;
        let ui = ornate(|| {
            let t = current_theme();
            let no = btn(&tr!("Cancel"), cancel_style, ButtonSize::Md).id("power-cancel");
            let yes = btn(&verb, confirm_style, ButtonSize::Md).id("power-confirm");
            cancelled = no.clicked();
            confirmed = yes.clicked();
            let mut content = column()
                .grow(1.0)
                .align(Align::Center)
                .justify(Justify::Center)
                .gap(12.0)
                .child(label(title).text_size(18.0).medium())
                .child(
                    label(tr!("Open apps close, and what they haven't saved is lost."))
                        .text_size(12.5)
                        .text_color(t.palette.muted),
                )
                .child(row().gap(12.0).child(no).child(yes));
            if let Some(status) = &self.status {
                let text = label(status.clone()).text_size(11.5);
                content = content.child(text.text_color(tone_text(&t, Tone::Accent)));
            }
            card()
                .full_size()
                .background(self.look.panel_fill())
                .shadows(Shadows::default())
                .child(content)
        });
        if cancelled {
            self.cancel(cx);
        } else if confirmed {
            self.trigger(index, cx);
        }
        ui
    }

    /// Closes the menu once its action went through, or shows why it didn't.
    fn poll(&mut self, cx: &mut Cx) {
        let Some(result) = self.running.as_ref().and_then(|rx| rx.try_recv().ok()) else {
            return;
        };
        self.running = None;
        match result {
            Ok(()) => cx.close(),
            Err(e) => self.status = Some(e),
        }
    }
}

impl View for PowerMenuView {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.poll(cx);
        let actions = self.actions;
        let theme = self.look.theme();
        tess_ui::use_theme(cx, theme);

        let mut triggered: Option<usize> = None;
        for press in cx.key_presses() {
            if self.asking.is_some() {
                self.answer(press, cx);
                continue;
            }
            match press.key {
                Key::Escape => {
                    cx.close();
                    break;
                }
                Key::Left | Key::H => {
                    self.selected = self.selected.checked_sub(1).unwrap_or(actions.len() - 1);
                }
                Key::Right | Key::L | Key::Tab => {
                    self.selected = (self.selected + 1) % actions.len();
                }
                Key::Enter => {
                    triggered = Some(self.selected);
                }
                other => {
                    if let Some(idx) = actions.iter().position(|a| a.key == other) {
                        self.selected = idx;
                        triggered = Some(idx);
                    }
                }
            }
        }

        if let Some(index) = triggered {
            self.selected = index;
            self.trigger(index, cx);
        }
        if let Some(index) = self.asking {
            return self.question(index, cx);
        }

        let mut clicked: Option<usize> = None;

        let ui = ornate(|| {
            let t = current_theme();
            let p = &t.palette;
            let box_r = t.style.radius;
            let overlay_fill = self.look.panel_fill();

            let mut tiles = row().grow(1.0).align(Align::Stretch).gap(10.0);
            for (idx, action) in actions.iter().enumerate() {
                let selected = idx == self.selected;
                let (bg, border_col, fg, icon_col) = if selected && action.danger {
                    (p.danger, p.danger, p.on_danger, p.on_danger)
                } else if selected {
                    (p.accent, p.accent, p.on_accent, p.on_accent)
                } else if action.danger {
                    (
                        tone_surface(&t, Tone::Danger),
                        tone_border(&t, Tone::Danger),
                        tone_text(&t, Tone::Danger),
                        tone_text(&t, Tone::Danger),
                    )
                } else {
                    (
                        t.control_fill(),
                        p.border,
                        p.text,
                        tone_text(&t, Tone::Accent),
                    )
                };

                let tile = column()
                    .id(ElementId::new("tess-power-tile").child(idx as u64 + 1))
                    .grow(1.0)
                    .min_width(0.0)
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .gap(8.0)
                    .padding_edges(Edges::xy(8.0, 12.0))
                    .rounded(box_r)
                    .background(bg)
                    .border(1.0, border_col)
                    .hover(Visual::background(if action.danger {
                        p.danger.lerp(p.surface, 0.2)
                    } else {
                        p.accent.lerp(p.surface, 0.25)
                    }))
                    .child(ui_icon_styled(action.icon, 24.0, icon_col))
                    .child(
                        label(action.translated_label())
                            .text_size(12.5)
                            .medium()
                            .text_color(fg)
                            .nowrap(),
                    )
                    .child(kbd(action.shortcut));

                if tile.clicked() {
                    clicked = Some(idx);
                }
                tiles = tiles.child(tile);
            }

            let mut footer = row()
                .shrink(0.0)
                .align(Align::Center)
                .gap(8.0)
                .child(kbd(&format!("1–{}", actions.len())))
                .child(
                    label(tr!("Select"))
                        .text_size(11.0)
                        .text_color(p.muted)
                        .nowrap(),
                )
                .child(kbd("Esc"))
                .child(
                    label(tr!("Cancel"))
                        .text_size(11.0)
                        .text_color(p.muted)
                        .nowrap(),
                )
                .child(spacer());

            if let Some(status) = &self.status {
                footer = footer.child(
                    label(status.clone())
                        .text_size(11.0)
                        .text_color(tone_text(&t, Tone::Accent))
                        .truncate(),
                );
            }

            card()
                .full_size()
                .background(overlay_fill)
                .shadows(Shadows::default())
                .gap(10.0)
                .child(tiles)
                .child(footer)
        });

        if let Some(idx) = clicked {
            self.selected = idx;
            self.trigger(idx, cx);
        }

        ui
    }
}

/// `tess-bar power <action>`: the question before an action that ends the open apps.
pub(crate) fn ask(id: &str) -> Result<(), String> {
    tess_ui::i18n::init();
    let index = actions()
        .iter()
        .position(|action| action.id == id && action.asks)
        .ok_or_else(|| format!("no power action `{id}` that asks"))?;
    let mut view = PowerMenuView::new(false);
    view.asking = Some(index);
    view.selected = index;
    view.only_asks = true;
    show(view)
}

/// Opens the centered power menu layer-shell overlay (or a regular window in `simulate` mode).
pub(crate) fn run(simulate: bool) -> Result<(), String> {
    tess_ui::i18n::init();
    show(PowerMenuView::new(simulate))
}

fn show(mut view: PowerMenuView) -> Result<(), String> {
    let simulate = view.simulate;
    let size = (TILE * view.actions.len() as u32, HEIGHT);
    let window = if simulate {
        WindowOptions {
            title: tr!("Power menu (simulated)"),
            size,
            transparent: true,
            ..WindowOptions::default()
        }
    } else {
        WindowOptions {
            title: "tess-power".into(),
            size,
            transparent: true,
            linux: LinuxOptions {
                layer: Some(LayerOptions {
                    layer: Layer::Overlay,
                    anchor: Anchor::default(),
                    exclusive_zone: 0,
                    keyboard: KeyboardInteractivity::Exclusive,
                    namespace: "tess-power".into(),
                    ..LayerOptions::default()
                }),
                ..LinuxOptions::default()
            },
            ..WindowOptions::default()
        }
    };
    let options = AppOptions {
        window,
        ..AppOptions::default()
    };
    g1::ui::run(&mut view, options).map_err(|e| format!("can't show power menu: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{InputEvent, Size, Theme, Ui};

    fn key_down(key: Key) -> InputEvent {
        InputEvent::KeyDown { key, repeat: false }
    }

    #[test]
    fn number_keys_select_and_trigger_actions() {
        let mut view = PowerMenuView::new(true);
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(700.0, 176.0);

        ui.frame(&mut view, size, 1.0, 0.0);
        ui.push_event(key_down(Key::Num3));
        ui.frame(&mut view, size, 1.0, 0.016);
        assert_eq!(view.selected, 2);
        assert_eq!(
            view.status.as_deref(),
            Some("Simulated: Suspend (tess-shell suspend)")
        );

        assert_eq!(run_action("true"), Ok(()));
        assert_eq!(
            run_action("echo 'Access denied' >&2; exit 1"),
            Err("Access denied".into())
        );

        ui.push_event(key_down(Key::Num7));
        ui.frame(&mut view, size, 1.0, 0.016);
        assert_eq!((view.selected, view.asking), (6, Some(6)));

        // Out of the question, then out of the menu.
        ui.push_event(key_down(Key::Escape));
        ui.frame(&mut view, size, 1.0, 0.016);
        assert!(view.asking.is_none() && !ui.close_requested());
        ui.push_event(InputEvent::KeyUp(Key::Escape));
        ui.push_event(key_down(Key::Escape));
        ui.frame(&mut view, size, 1.0, 0.016);
        assert!(ui.close_requested());
    }

    #[test]
    fn enter_on_a_new_menu_only_locks() {
        let mut view = PowerMenuView::new(true);
        let mut ui = Ui::new(Theme::default());
        let size = Size::new(700.0, 176.0);
        ui.frame(&mut view, size, 1.0, 0.0);
        ui.push_event(key_down(Key::Enter));
        ui.frame(&mut view, size, 1.0, 0.016);
        assert_eq!(
            view.status.as_deref(),
            Some("Simulated: Lock (tess-shell lock)")
        );
    }

    fn press(view: &mut PowerMenuView, ui: &mut Ui, key: Key) {
        ui.push_event(key_down(key));
        ui.frame(view, Size::new(700.0, 176.0), 1.0, 0.016);
        ui.push_event(InputEvent::KeyUp(key));
        ui.frame(view, Size::new(700.0, 176.0), 1.0, 0.016);
    }

    #[test]
    fn what_ends_the_open_apps_asks_and_starts_on_cancel() {
        for (key, index) in [(Key::Num2, 1), (Key::Num4, 3), (Key::Num5, 4)] {
            let mut view = PowerMenuView::new(true);
            let mut ui = Ui::new(Theme::default());
            press(&mut view, &mut ui, key);
            assert_eq!((view.asking, view.status.as_ref()), (Some(index), None));
            // Enter alone is Cancel.
            press(&mut view, &mut ui, Key::Enter);
            assert_eq!((view.asking, view.status.as_ref()), (None, None));
            assert!(!ui.close_requested());
            press(&mut view, &mut ui, key);
            press(&mut view, &mut ui, Key::Right);
            press(&mut view, &mut ui, Key::Enter);
            let done = view.status.expect("done");
            assert!(done.starts_with("Simulated: "), "{done}");
        }
    }

    #[test]
    fn a_question_on_its_own_closes_on_cancel() {
        let mut view = PowerMenuView::new(true);
        view.asking = Some(4);
        view.only_asks = true;
        let mut ui = Ui::new(Theme::default());
        press(&mut view, &mut ui, Key::Escape);
        assert!(ui.close_requested() && view.status.is_none());
    }

    #[test]
    fn only_what_ends_the_open_apps_goes_through_the_question() {
        let launchers: Vec<String> = ACTIONS.iter().map(PowerAction::launcher).collect();
        assert_eq!(
            launchers,
            [
                "tess-shell lock",
                "tess-bar power logout",
                "tess-shell suspend",
                "tess-bar power restart",
                "tess-bar power shutdown",
                ACTIONS[5].command,
                "tess-bar power windows",
            ]
        );
    }

    #[test]
    fn an_error_on_the_output_is_a_failure() {
        let error = "error: no such dispatcher";
        assert_eq!(
            run_action(&format!("echo '{error}'")),
            Err(error.to_owned())
        );
        assert_eq!(run_action("echo ok"), Ok(()));
    }

    #[test]
    fn windows_is_offered_when_the_boot_loader_has_it() {
        let variable = |names: &str| {
            let text = names.encode_utf16().flat_map(u16::to_le_bytes);
            [7, 0, 0, 0].into_iter().chain(text).collect::<Vec<u8>>()
        };
        assert!(offers_windows(&variable("tessos.efi\0auto-windows\0")));
        assert!(!offers_windows(&variable("tessos.efi\0")));
        assert!(!offers_windows(&[]));
    }
}
