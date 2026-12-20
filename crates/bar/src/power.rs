//! Centered, themed power menu overlay with 1-5 keyboard shortcuts (Lock, Log out, Suspend,
//! Restart, Shut down).

use g1::gpu::{Anchor, KeyboardInteractivity, Layer, LayerOptions, LinuxOptions, WindowOptions};
use g1::ui::{
    Align, AppOptions, Cx, Edges, Element, ElementId, Justify, Key, Shadows, View, Visual, column,
    label, row, spacer,
};
use g1::uic::{
    LucideIcon, Tone, apply_theme, card, current_theme, icon_styled, kbd, ornate, tone_border,
    tone_surface, tone_text,
};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use tess_ui::Appearance;

const SIZE: (u32, u32) = (600, 176);

pub(crate) struct PowerAction {
    key: Key,
    shortcut: &'static str,
    pub(crate) label: &'static str,
    pub(crate) icon: LucideIcon,
    pub(crate) command: &'static str,
    danger: bool,
}

pub(crate) const ACTIONS: [PowerAction; 5] = [
    PowerAction {
        key: Key::Num1,
        shortcut: "1",
        label: "Lock",
        icon: LucideIcon::Lock,
        command: "loginctl lock-session",
        danger: false,
    },
    PowerAction {
        key: Key::Num2,
        shortcut: "2",
        label: "Log out",
        icon: LucideIcon::LogOut,
        command: "hyprctl dispatch 'hl.dsp.exit()'",
        danger: false,
    },
    PowerAction {
        key: Key::Num3,
        shortcut: "3",
        label: "Suspend",
        icon: LucideIcon::Moon,
        command: "systemctl suspend",
        danger: false,
    },
    PowerAction {
        key: Key::Num4,
        shortcut: "4",
        label: "Restart",
        icon: LucideIcon::RotateCw,
        command: "systemctl reboot",
        danger: false,
    },
    PowerAction {
        key: Key::Num5,
        shortcut: "5",
        label: "Shut down",
        icon: LucideIcon::Power,
        command: "systemctl poweroff",
        danger: true,
    },
];

struct PowerMenuView {
    look: Appearance,
    selected: usize,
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
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let err = err
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    Err(if err.is_empty() {
        format!("`{command}` failed ({})", out.status)
    } else {
        err.to_owned()
    })
}

impl PowerMenuView {
    fn new(simulate: bool) -> PowerMenuView {
        PowerMenuView {
            look: Appearance::load(),
            selected: 4,
            simulate,
            status: None,
            running: None,
        }
    }

    fn trigger(&mut self, index: usize, cx: &mut Cx) {
        let Some(action) = ACTIONS.get(index) else {
            return;
        };
        if self.simulate {
            self.status = Some(format!("Simulated: {} ({})", action.label, action.command));
            return;
        }
        if self.running.is_some() {
            return;
        }
        self.status = Some(format!("{}…", action.label));
        let (tx, rx) = mpsc::channel();
        let waker = cx.waker();
        let command = action.command;
        std::thread::spawn(move || {
            let _ = tx.send(run_action(command));
            waker.wake();
        });
        self.running = Some(rx);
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
        let theme = self.look.theme();
        if cx.theme() != theme.to_ui_theme() {
            apply_theme(cx, theme);
        }

        let mut triggered: Option<usize> = None;
        for press in cx.key_presses() {
            match press.key {
                Key::Escape => {
                    cx.close();
                    break;
                }
                Key::Left | Key::H => {
                    self.selected = self.selected.checked_sub(1).unwrap_or(ACTIONS.len() - 1);
                }
                Key::Right | Key::L | Key::Tab => {
                    self.selected = (self.selected + 1) % ACTIONS.len();
                }
                Key::Enter => {
                    triggered = Some(self.selected);
                }
                other => {
                    if let Some(idx) = ACTIONS.iter().position(|a| a.key == other) {
                        self.selected = idx;
                        triggered = Some(idx);
                    }
                }
            }
        }

        let mut clicked: Option<usize> = None;

        let ui = ornate(|| {
            let t = current_theme();
            let p = &t.palette;
            let box_r = t.style.radius;
            let fill = t.surface_fill();
            let overlay_fill = if fill.a < 0.86 {
                fill.with_alpha(0.86)
            } else {
                fill
            };

            let mut tiles = row().grow(1.0).align(Align::Stretch).gap(10.0);
            for (idx, action) in ACTIONS.iter().enumerate() {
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
                    .child(icon_styled(action.icon, 24.0, icon_col, 2.0))
                    .child(
                        label(action.label)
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
                .child(kbd("1–5"))
                .child(label("Select").text_size(11.0).text_color(p.muted).nowrap())
                .child(kbd("Esc"))
                .child(label("Cancel").text_size(11.0).text_color(p.muted).nowrap())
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

        if let Some(idx) = clicked.or(triggered) {
            self.selected = idx;
            self.trigger(idx, cx);
        }

        ui
    }
}

/// Opens the centered power menu layer-shell overlay (or a regular window in `simulate` mode).
pub(crate) fn run(simulate: bool) -> Result<(), String> {
    tess_ui::avoid_broken_vulkan()?;
    let mut view = PowerMenuView::new(simulate);
    let window = if simulate {
        WindowOptions {
            title: "Power menu (simulated)".into(),
            size: SIZE,
            transparent: true,
            ..WindowOptions::default()
        }
    } else {
        WindowOptions {
            title: "tess-power".into(),
            size: SIZE,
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
        let size = Size::new(600.0, 176.0);

        ui.frame(&mut view, size, 1.0, 0.0);
        ui.push_event(key_down(Key::Num3));
        ui.frame(&mut view, size, 1.0, 0.016);
        assert_eq!(view.selected, 2);
        assert_eq!(
            view.status.as_deref(),
            Some("Simulated: Suspend (systemctl suspend)")
        );

        assert_eq!(run_action("true"), Ok(()));
        assert_eq!(
            run_action("echo 'Access denied' >&2; exit 1"),
            Err("Access denied".into())
        );

        ui.push_event(key_down(Key::Escape));
        ui.frame(&mut view, size, 1.0, 0.016);
        assert!(ui.close_requested());
    }
}
