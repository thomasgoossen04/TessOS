//! Partial encryption's live disk prompt. The following mkinitcpio encrypt hook handles text fallback.

use std::io::{self, Write};
use std::process::{Command, ExitCode, Stdio};

use g1::boot::{self, BootOptions, Keymap, Outcome};
use g1::ui::{Align, Cx, Element, Justify, TextField, View, column, row};
use g1::uic::{
    LucideIcon, Tone, UicTheme, apply_theme, btn_primary, callout, card, card_header, field, icon,
    muted, ornate, text_field, theme_backdrop,
};
use tess_ui::Appearance;

fn keymap(console: &str) -> Option<Keymap> {
    let value = |name| console.lines().find_map(|line| line.strip_prefix(name));
    let layout = value("XKBLAYOUT=")?;
    if layout.is_empty() {
        return None;
    }
    Some(Keymap::new(
        layout,
        value("XKBVARIANT=").unwrap_or_default(),
    ))
}

fn unlock(device: &str, secret: &[u8]) -> io::Result<bool> {
    let mut child = Command::new("/usr/bin/cryptsetup")
        .args(["open", "--type=luks", "--key-file=-", device, "root"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let sent = child.stdin.take().expect("piped stdin").write_all(secret);
    let status = child.wait()?;
    sent?;
    match status.code() {
        Some(0) => Ok(true),
        Some(2) => Ok(false),
        _ => Err(io::Error::other("Cannot open the root volume")),
    }
}

struct Prompt<F> {
    theme: UicTheme,
    layout: String,
    password: TextField,
    focus: bool,
    retry: bool,
    opened: bool,
    check: F,
}

impl<F: FnMut(&[u8]) -> io::Result<bool>> Prompt<F> {
    fn new(look: Appearance, map: &Keymap, check: F) -> Self {
        let layout = if map.variant.is_empty() {
            map.layout.clone()
        } else {
            format!("{} ({})", map.layout, map.variant)
        };
        Self {
            theme: look.theme(),
            layout,
            password: TextField::default().with_secret(),
            focus: true,
            retry: false,
            opened: false,
            check,
        }
    }

    fn submit(&mut self, cx: &mut Cx) {
        if self.password.text.is_empty() {
            return;
        }
        let mut bytes = std::mem::take(&mut self.password.text).into_bytes();
        self.password.set_text("");
        let result = (self.check)(&bytes);
        bytes.fill(0);
        std::hint::black_box(bytes);
        match result {
            Ok(false) => {
                self.retry = true;
                self.focus = true;
                cx.request_redraw();
            }
            _ => {
                self.opened = matches!(result, Ok(true));
                cx.close();
            }
        }
    }
}

impl<F: FnMut(&[u8]) -> io::Result<bool>> View for Prompt<F> {
    fn render(&mut self, cx: &mut Cx) -> Element {
        apply_theme(cx, self.theme);
        if self.focus {
            cx.focus(self.password.id());
            self.focus = false;
        }
        ornate(|| {
            let input = text_field(&mut self.password);
            let button = btn_primary("Unlock");
            if input.submitted() || button.clicked() {
                self.submit(cx);
            }
            let mut panel = card()
                .width(400.)
                .gap(14.)
                .child(card_header("Unlock TessOS", ""))
                .child(field("Disk passphrase", "", input));
            if self.retry {
                panel = panel.child(callout("Incorrect passphrase", "Try again.", Tone::Danger));
            }
            let controls = row()
                .align(Align::Center)
                .gap(8.)
                .child(icon(LucideIcon::Keyboard, 18.))
                .child(muted(&self.layout).grow(1.))
                .child(button);
            let mut root = column().full_size().background(self.theme.palette.canvas);
            if let Some(backdrop) = theme_backdrop(&self.theme) {
                root = root.child(backdrop);
            }
            root.child(
                column()
                    .full_size()
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .child(
                        panel
                            .child(controls)
                            .child(muted("Esc for the text prompt")),
                    ),
            )
        })
    }
}

fn main() -> ExitCode {
    let Some(device) = std::env::args().nth(1).filter(|s| s.starts_with("/dev/")) else {
        return ExitCode::FAILURE;
    };
    let console = std::fs::read_to_string("/etc/vconsole.conf").unwrap_or_default();
    let Some(keymap) = keymap(&console) else {
        return ExitCode::FAILURE;
    };
    let config = std::fs::read_to_string("/etc/tessos/boot-theme.conf").unwrap_or_default();
    let mut prompt = Prompt::new(Appearance::parse(&config), &keymap, |secret| {
        unlock(&device, secret)
    });
    let options = BootOptions {
        keymap,
        ..Default::default()
    };
    if matches!(boot::run(&mut prompt, options), Ok(Outcome::Closed)) && prompt.opened {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{InputEvent, Key, Size, Ui};
    use g1::uic::ThemePreset;

    #[test]
    fn only_a_known_xkb_layout_enables_the_graphical_prompt() {
        assert_eq!(keymap("KEYMAP=uk\n"), None);
        assert_eq!(keymap("XKBLAYOUT=\n"), None);
        assert_eq!(
            keymap("KEYMAP=fr_CH-latin1\nXKBLAYOUT=ch\nXKBVARIANT=fr\n"),
            Some(Keymap::new("ch", "fr"))
        );
    }

    fn frame(ui: &mut Ui, view: &mut impl View) {
        ui.frame(view, Size::new(1024., 768.), 1., 1. / 60.);
    }

    fn enter(ui: &mut Ui, view: &mut impl View, text: &str) {
        ui.push_event(InputEvent::Text(text.into()));
        ui.push_event(InputEvent::KeyDown {
            key: Key::Enter,
            repeat: false,
        });
        frame(ui, view);
        ui.push_event(InputEvent::KeyUp(Key::Enter));
        frame(ui, view);
    }

    #[test]
    fn every_theme_masks_input_and_accepts_a_retry() {
        for preset in ThemePreset::ALL {
            let look = Appearance {
                preset,
                ..Default::default()
            };
            let mut ui = Ui::new(look.theme().to_ui_theme());
            let mut prompt = Prompt::new(look, &Keymap::new("de", ""), |secret| {
                Ok(secret == b"second")
            });
            assert!(prompt.password.secret);
            frame(&mut ui, &mut prompt);
            frame(&mut ui, &mut prompt);
            enter(&mut ui, &mut prompt, "");
            assert!(!prompt.retry && !ui.close_requested());
            enter(&mut ui, &mut prompt, "first");
            assert!(
                prompt.retry && !prompt.opened && !ui.close_requested(),
                "{preset:?}"
            );
            assert!(prompt.password.text.is_empty());
            enter(&mut ui, &mut prompt, "second");
            assert!(prompt.opened && ui.close_requested(), "{preset:?}");
            assert!(prompt.password.text.is_empty());
        }
    }

    #[test]
    fn command_failure_returns_to_the_console() {
        let mut ui = Ui::new(Default::default());
        let mut prompt = Prompt::new(Appearance::default(), &Keymap::default(), |_| {
            Err(io::Error::other("failure"))
        });
        frame(&mut ui, &mut prompt);
        frame(&mut ui, &mut prompt);
        enter(&mut ui, &mut prompt, "example");
        assert!(ui.close_requested() && !prompt.opened && prompt.password.text.is_empty());
    }
}
