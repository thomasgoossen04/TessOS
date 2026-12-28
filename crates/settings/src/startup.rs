//! The Startup page: Secure Boot and what unlocks the disk. `tess-boot` of `tess-setup` reads the
//! state, without a password, and makes the changes.

use g1::uic::tr;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError};

use g1::ui::{Element, TextField, column, row};
use g1::uic::{
    Tone, btn_outline, btn_primary, callout, field, muted, segmented, settings_row,
    settings_section, text_field,
};

use crate::admin::{Admin, Outcome};
use crate::work::{Job, Work};

const HELPER: &str = "/usr/bin/tess-boot";
/// What opens the disk, as `tess-boot tpm` names it.
const MODES: [&str; 3] = ["off", "on", "pin"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct State {
    /// Started by systemd-boot, whose files are signed.
    signed: bool,
    secure_boot: bool,
    setup_mode: bool,
    encrypted: bool,
    /// An index of [`MODES`].
    unlock: usize,
    sealed: bool,
    /// Why the TPM can't unlock the disk now, empty if it can.
    problem: String,
}

impl State {
    fn parse(text: &str) -> State {
        let get = |key: &str| {
            text.lines()
                .filter_map(|line| line.split_once('\t'))
                .find(|(name, _)| *name == key)
                .map_or("", |(_, value)| value)
        };
        let yes = |key| get(key) == "yes";
        State {
            signed: get("loader") == "systemd-boot",
            secure_boot: yes("secure-boot"),
            setup_mode: yes("setup-mode"),
            encrypted: yes("encrypted"),
            unlock: MODES
                .iter()
                .position(|mode| *mode == get("unlock"))
                .unwrap_or(0),
            sealed: yes("sealed"),
            problem: get("problem").into(),
        }
    }

    fn sample() -> State {
        State {
            signed: true,
            secure_boot: true,
            encrypted: true,
            unlock: 1,
            sealed: true,
            ..State::default()
        }
    }
}

fn read() -> Result<State, String> {
    let out = Command::new(HELPER)
        .arg("report")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| tr!("can't run {HELPER}: {e}", HELPER = HELPER, e = e))?;
    if out.status.success() {
        Ok(State::parse(&String::from_utf8_lossy(&out.stdout)))
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

pub(crate) struct StartupPage {
    state: Option<Result<State, String>>,
    reading: Option<Receiver<Result<State, String>>>,
    applying: Option<Receiver<Outcome>>,
    outcome: Option<Outcome>,
    /// The mode being set up, which needs the passphrase first.
    wanted: Option<usize>,
    passphrase: TextField,
    pin: TextField,
    pin_again: TextField,
}

impl StartupPage {
    pub(crate) fn new() -> StartupPage {
        let secret = |hint: &str| TextField::default().with_placeholder(hint).with_secret();
        StartupPage {
            state: None,
            reading: None,
            applying: None,
            outcome: None,
            wanted: None,
            passphrase: secret(&tr!("Disk passphrase")),
            pin: secret("PIN"),
            pin_again: secret(&tr!("PIN again")),
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        if work.simulated() {
            self.state.get_or_insert_with(|| Ok(State::sample()));
        } else {
            self.reading = Some(work.spawn(read));
        }
    }

    pub(crate) fn poll(&mut self, work: &Work) {
        if let Some(state) = self.reading.poll() {
            self.state = Some(state);
        }
        match self.applying.as_ref().map(Receiver::try_recv) {
            Some(Ok(outcome)) => {
                self.applying = None;
                if outcome.is_ok() {
                    self.close();
                }
                self.outcome = Some(outcome);
                self.refresh(work);
            }
            // The dialog was cancelled.
            Some(Err(TryRecvError::Disconnected)) => self.applying = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
    }

    fn close(&mut self) {
        self.wanted = None;
        for field in [&mut self.passphrase, &mut self.pin, &mut self.pin_again] {
            field.set_text("");
        }
    }

    pub(crate) fn render(&mut self, admin: &mut Admin) -> Element {
        let mut page = column().gap(24.0);
        match &self.outcome {
            Some(Ok(done)) => page = page.child(callout(&tr!("Startup"), done, Tone::Success)),
            Some(Err(e)) => page = page.child(callout(&tr!("Startup"), e, Tone::Danger)),
            None => {}
        }
        let state = match &self.state {
            None => return page.child(muted(&tr!("Reading how this computer starts…"))),
            Some(Err(e)) => return page.child(callout(&tr!("Startup"), e, Tone::Danger)),
            Some(Ok(state)) => state.clone(),
        };
        if !state.signed {
            return page.child(callout(
                &tr!("This TessOS starts with GRUB"),
                &tr!(
                    "Secure Boot and unlocking the disk with the TPM need systemd-boot, which is \
                 chosen when TessOS is installed."
                ),
                Tone::Accent,
            ));
        }
        page = page.child(self.secure_boot(admin, &state));
        if state.encrypted {
            page = page.child(self.unlocking(admin, &state));
        }
        page
    }

    fn secure_boot(&mut self, admin: &mut Admin, state: &State) -> Element {
        let (hint, control) = if state.secure_boot {
            (
                tr!("The firmware only starts files signed by this computer or Microsoft."),
                muted(&tr!("On")),
            )
        } else if state.setup_mode {
            let enroll = btn_primary(&tr!("Add keys")).disabled(self.applying.is_some());
            if enroll.clicked() {
                self.outcome = None;
                self.applying = Some(admin.ask(
                    tr!("Add the Secure Boot keys of this computer and Microsoft to the firmware."),
                    |sudo| {
                        sudo.run(HELPER, &["enroll"])?;
                        Ok(tr!(
                            "The keys are in the firmware. Restart, and turn Secure Boot on in \
                            the firmware settings if it is still off."
                        ))
                    },
                ));
            }
            (
                tr!("The firmware is ready for the keys of this computer."),
                enroll,
            )
        } else {
            (
                tr!(
                    "Restart into the firmware settings and clear the Secure Boot keys, also called \
                 Setup Mode. Then come back here."
                ),
                muted(&tr!("Off")),
            )
        };
        settings_section(
            &tr!("Secure Boot"),
            "",
            vec![settings_row(&tr!("Secure Boot"), &hint, control)],
        )
    }

    fn unlocking(&mut self, admin: &mut Admin, state: &State) -> Element {
        let busy = self.applying.is_some();
        let shown = self.wanted.unwrap_or(state.unlock);
        let choice = segmented(
            "startup-unlock",
            &[&tr!("Passphrase"), "TPM", &tr!("TPM and PIN")],
            shown,
        )
        .disabled(busy);
        if let Some(picked) = choice.selected()
            && picked != shown
            && !busy
        {
            self.outcome = None;
            self.close();
            if picked == 0 && state.unlock != 0 {
                self.applying = Some(admin.ask(
                    tr!("Take the key of the disk out of the TPM. Every start asks for the passphrase."),
                    |sudo| {
                        sudo.run(HELPER, &["tpm", "off"])?;
                        Ok(tr!("The passphrase unlocks the disk from now on."))
                    },
                ));
            } else if picked != state.unlock {
                self.wanted = Some(picked);
            }
        }
        let hint = match shown {
            0 => tr!("You type the disk passphrase at every start."),
            1 => {
                tr!("The disk unlocks by itself, only in this computer and only for signed files.")
            }
            _ => tr!("The TPM unlocks the disk when you type the PIN."),
        };
        let mut section = column().gap(12.0).child(settings_section(
            &tr!("Unlocking the disk"),
            &tr!("The passphrase always works too. Keep it: a firmware update can make the TPM hold back."),
            vec![settings_row(&tr!("Unlock with"), &hint, choice)],
        ));
        if let Some(wanted) = self.wanted {
            if state.problem.is_empty() {
                section = section.child(self.form(admin, wanted));
            } else {
                let why = tr!("Not possible now: {problem}.", problem = state.problem);
                section = section.child(callout(&tr!("TPM"), &why, Tone::Warning));
            }
        } else if state.unlock != 0 && !state.sealed {
            let why = if state.problem.is_empty() {
                tr!("The TPM gets the key the next time you type the passphrase at startup.")
            } else {
                tr!("The TPM has no key: {problem}.", problem = state.problem)
            };
            section = section.child(callout(&tr!("TPM"), &why, Tone::Warning));
        }
        section
    }

    fn form(&mut self, admin: &mut Admin, wanted: usize) -> Element {
        let with_pin = MODES[wanted] == "pin";
        let problem = if self.passphrase.text.is_empty() {
            Some(tr!("Enter the disk passphrase."))
        } else if with_pin && self.pin.text.chars().count() < 6 {
            Some(tr!("Use at least 6 characters for the PIN."))
        } else if with_pin && self.pin.text != self.pin_again.text {
            Some(tr!("The two PINs do not match."))
        } else {
            None
        };
        let mut form = column().gap(12.0).child(field(
            &tr!("Disk passphrase"),
            "",
            text_field(&mut self.passphrase),
        ));
        if with_pin {
            form = form
                .child(field(
                    &tr!("PIN"),
                    &tr!("Letters work too. It is typed with the keyboard layout of the computer."),
                    text_field(&mut self.pin),
                ))
                .child(field(
                    &tr!("PIN again"),
                    "",
                    text_field(&mut self.pin_again),
                ));
        }
        let cancel = btn_outline(&tr!("Cancel"));
        let apply =
            btn_primary(&tr!("Set up")).disabled(problem.is_some() || self.applying.is_some());
        if cancel.clicked() {
            self.close();
        } else if apply.clicked() {
            let mut input = format!("{}\n", self.passphrase.text);
            if with_pin {
                input += &format!("{}\n", self.pin.text);
            }
            self.outcome = None;
            self.applying = Some(admin.ask(
                tr!("Give the TPM a key of the disk and rebuild the boot files."),
                move |sudo| {
                    sudo.feed(HELPER, &["tpm", MODES[wanted]], &input)?;
                    Ok(tr!("The TPM unlocks the disk from the next start on."))
                },
            ));
        }
        form.child(
            row()
                .gap(8.0)
                .align_center()
                .child(cancel)
                .child(apply)
                .children(problem.map(|problem| muted(&problem))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_of_tess_boot_is_read() {
        let state = State::parse(
            "loader\tsystemd-boot\nsecure-boot\tno\nsetup-mode\tyes\ntpm\tyes\nencrypted\tyes\n\
             unlock\tpin\nsealed\tno\nproblem\tSecure Boot is off\n",
        );
        assert!(state.signed && state.setup_mode && state.encrypted);
        assert!(!state.secure_boot && !state.sealed);
        assert_eq!(
            (state.unlock, state.problem.as_str()),
            (2, "Secure Boot is off")
        );
        assert!(!State::parse("loader\tgrub\nsecure-boot\tyes\n").signed);
    }
}
