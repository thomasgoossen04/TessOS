//! Partial encryption's live disk prompt. The following mkinitcpio encrypt hook handles text fallback.
//! On a signed start the TPM opens the disk without a prompt, or with a PIN, when it holds a key.

use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

use g1::boot::{self, BootOptions, Keymap, Outcome};
use g1::ui::{Align, Cx, Element, Justify, TextField, View, column, row};
use g1::uic::{
    Tone, UiIcon, UicTheme, apply_theme, btn_outline, btn_primary, callout, card, card_header,
    field, muted, ornate, text_field, theme_backdrop, ui_icon,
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

/// The type of the key `systemd-cryptenroll` puts in the TPM.
const TOKEN: &str = "systemd-tpm2";
/// The signatures of the measurements the TPM accepts, which only a signed start has.
const SIGNATURES: &str = "/run/systemd/tpm2-pcr-signature.json";
/// Read by `tess-boot renew` on the started system.
const PASSPHRASE: &str = "/run/tess-boot/passphrase";
/// Tells the hook that the disk has a key in the TPM. The config in the initramfs can be older than
/// that key, in an image of a snapshot.
const TPM_USED: &str = "/run/tess-boot/tpm";

/// What opens the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Passphrase,
    /// The TPM's key, which it gives for the PIN.
    Pin,
}

/// Whether the volume has a key in the TPM, and whether that takes a PIN.
fn token(header: &str) -> Option<bool> {
    let text: String = header.split_whitespace().collect();
    let (before, after) = text.split_once(&format!("\"type\":\"{TOKEN}\""))?;
    let start = before.rfind("{").unwrap_or(0);
    let end = after.find("}").unwrap_or(after.len());
    let pin = "\"tpm2-pin\":true";
    Some(before[start..].contains(pin) || after[..end].contains(pin))
}

fn tpm_token(device: &str) -> Option<bool> {
    if !Path::new(SIGNATURES).exists() {
        return None;
    }
    let out = Command::new("/usr/bin/cryptsetup")
        .args(["luksDump", "--dump-json-metadata", device])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    token(&String::from_utf8_lossy(&out.stdout))
}

/// The TPM should have opened the disk by itself, so it gets a key again once the system runs.
/// `/run` is memory, and only root reads the file. `tess-boot` checks the owner's choice again.
fn leave_for_renewal(token: Option<bool>, secret: &[u8]) {
    let config = std::fs::read_to_string("/etc/tessos/boot.conf").unwrap_or_default();
    let wanted = match token {
        Some(pin) => !pin,
        None => config.lines().any(|line| line == "tpm=on"),
    };
    if !Path::new(SIGNATURES).exists() || !wanted {
        return;
    }
    let folder = Path::new(PASSPHRASE).parent().expect("a folder");
    drop(std::fs::DirBuilder::new().mode(0o700).create(folder));
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(PASSPHRASE);
    if file.and_then(|mut file| file.write_all(secret)).is_err() {
        drop(std::fs::remove_file(PASSPHRASE));
    }
}

fn unlock(device: &str, ask: Ask, secret: &[u8]) -> io::Result<bool> {
    let token = format!("--token-type={TOKEN}");
    let how: &[&str] = match ask {
        Ask::Passphrase => &["--key-file=-"],
        Ask::Pin => &["--token-only", &token],
    };
    let mut child = Command::new("/usr/bin/cryptsetup")
        .args(["open", "--type=luks"])
        .args(how)
        .args([device, "root"])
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
        // Such as a TPM that takes no more guesses. The passphrase still works.
        _ if ask == Ask::Pin => Ok(false),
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
    ask: Ask,
    /// Whether the TPM kept its key although it needs no PIN.
    refused: bool,
    check: F,
}

impl<F: FnMut(Ask, &[u8]) -> io::Result<bool>> Prompt<F> {
    fn new(look: Appearance, map: &Keymap, ask: Ask, check: F) -> Self {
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
            ask,
            refused: false,
            check,
        }
    }

    fn submit(&mut self, cx: &mut Cx) {
        if self.password.text.is_empty() {
            return;
        }
        let mut bytes = std::mem::take(&mut self.password.text).into_bytes();
        self.password.set_text("");
        let result = (self.check)(self.ask, &bytes);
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

impl<F: FnMut(Ask, &[u8]) -> io::Result<bool>> View for Prompt<F> {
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
            let (name, wrong, again) = match self.ask {
                Ask::Passphrase => ("Disk passphrase", "Incorrect passphrase", "Try again."),
                Ask::Pin => (
                    "PIN",
                    "The PIN did not unlock the disk",
                    "Try again, or use your passphrase.",
                ),
            };
            let mut panel = card()
                .width(400.)
                .gap(14.)
                .child(card_header("Unlock TessOS", ""));
            if self.refused {
                panel = panel.child(callout(
                    "The TPM did not unlock the disk",
                    "This is normal the first time and after the firmware changed. If you \
                     changed nothing, check the computer before you type your passphrase.",
                    Tone::Warning,
                ));
            }
            panel = panel.child(field(name, "", input));
            if self.retry {
                panel = panel.child(callout(wrong, again, Tone::Danger));
            }
            if self.ask == Ask::Pin {
                let switch = btn_outline("Use the disk passphrase");
                if switch.clicked() {
                    self.ask = Ask::Passphrase;
                    self.retry = false;
                    self.focus = true;
                    self.password.set_text("");
                    cx.request_redraw();
                }
                panel = panel.child(switch);
            }
            let controls = row()
                .align(Align::Center)
                .gap(8.)
                .child(ui_icon(UiIcon::Keyboard, 18.))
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
    let token = tpm_token(&device);
    if token.is_some() {
        let folder = Path::new(TPM_USED).parent().expect("a folder");
        drop(std::fs::DirBuilder::new().mode(0o700).create(folder));
        drop(std::fs::write(TPM_USED, ""));
    }
    if token == Some(false) && matches!(unlock(&device, Ask::Pin, b""), Ok(true)) {
        return ExitCode::SUCCESS;
    }
    let console = std::fs::read_to_string("/etc/vconsole.conf").unwrap_or_default();
    let Some(keymap) = keymap(&console) else {
        return ExitCode::FAILURE;
    };
    let config = std::fs::read_to_string("/etc/tessos/boot-theme.conf").unwrap_or_default();
    let ask = if token == Some(true) {
        Ask::Pin
    } else {
        Ask::Passphrase
    };
    let mut prompt = Prompt::new(Appearance::parse(&config), &keymap, ask, |ask, secret| {
        let opened = unlock(&device, ask, secret)?;
        if opened && ask == Ask::Passphrase {
            leave_for_renewal(token, secret);
        }
        Ok(opened)
    });
    prompt.refused = token == Some(false);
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
            let mut prompt = Prompt::new(
                look,
                &Keymap::new("de", ""),
                Ask::Passphrase,
                |_, secret| Ok(secret == b"second"),
            );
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
        let mut prompt = Prompt::new(
            Appearance::default(),
            &Keymap::default(),
            Ask::Passphrase,
            |_, _| Err(io::Error::other("failure")),
        );
        frame(&mut ui, &mut prompt);
        frame(&mut ui, &mut prompt);
        enter(&mut ui, &mut prompt, "example");
        assert!(ui.close_requested() && !prompt.opened && prompt.password.text.is_empty());
    }

    #[test]
    fn a_key_in_the_tpm_is_found_with_or_without_a_pin() {
        let header = |pin: &str| {
            format!(
                "{{\"tokens\": {{\"0\": {{\"type\": \"systemd-tpm2\", \"keyslots\": [\"1\"], \
                 \"tpm2-pcrs\": [7]{pin}}}}}, \"digests\": {{}}}}"
            )
        };
        assert_eq!(token(&header("")), Some(false));
        assert_eq!(token(&header(", \"tpm2-pin\": true")), Some(true));
        assert_eq!(token("{\"tokens\": {}}"), None);
    }

    #[test]
    fn a_pin_is_checked_as_one_and_masked() {
        let mut ui = Ui::new(Default::default());
        let mut asked = Vec::new();
        let mut prompt = Prompt::new(
            Appearance::default(),
            &Keymap::default(),
            Ask::Pin,
            |ask, secret| {
                asked.push(ask);
                Ok(secret == b"1234")
            },
        );
        assert!(prompt.password.secret);
        frame(&mut ui, &mut prompt);
        frame(&mut ui, &mut prompt);
        enter(&mut ui, &mut prompt, "1111");
        assert!(prompt.retry && !prompt.opened);
        enter(&mut ui, &mut prompt, "1234");
        assert!(prompt.opened);
        assert_eq!(asked, [Ask::Pin, Ask::Pin]);
    }
}
