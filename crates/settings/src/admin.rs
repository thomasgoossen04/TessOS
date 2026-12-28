//! The administrator password dialog every page shares. A page hands it a job with what the job
//! does; the dialog floats over the window, checks the password with `sudo` and runs the job off
//! the UI thread with it. A wrong password keeps the dialog open.

use g1::uic::tr;
use std::io::Write;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};

use g1::ui::{Cx, Element, Key, TextField, column, label, row};
use g1::uic::{Size, Variant, btn, current_theme, dialog_card, modal_backdrop, muted, text_field};

use crate::work::{Job, Work};

/// What a job reports: a sentence for the page either way.
pub(crate) type Outcome = Result<String, String>;

type Privileged = Box<dyn FnOnce(&Sudo) -> Outcome + Send>;

/// Runs commands as root with the password the dialog checked.
pub(crate) struct Sudo {
    password: String,
}

impl Sudo {
    /// For a program that runs `sudo` itself, as yay does. It goes on its input only.
    pub(crate) fn password(&self) -> &str {
        &self.password
    }

    pub(crate) fn run(&self, program: &str, args: &[&str]) -> Result<(), String> {
        sudo(&self.password, program, args, None)
    }

    /// Runs a program and passes on each line it prints. It keeps running if the window is closed.
    pub(crate) fn follow(
        &self,
        program: &str,
        args: &[&str],
        on_line: impl FnMut(&str),
    ) -> Result<(), String> {
        let mut command = command(&self.password, program, args)?;
        let input = format!("{}\n", self.password);
        let (status, said) = tess_store::pacman::follow(&mut command, Some(&input), on_line)
            .map_err(|e| tr!("can't run sudo: {e}", e = e))?;
        outcome(program, status, &said)
    }

    /// Runs a program with `input` on its standard input, for what no command line may show.
    pub(crate) fn feed(&self, program: &str, args: &[&str], input: &str) -> Result<(), String> {
        let args = [&["-c", SKIP, "sh", MARK, program], args].concat();
        sudo(&self.password, "/usr/bin/sh", &args, Some(input))
    }

    /// Writes `content` to `dest`, readable by everyone.
    pub(crate) fn write_file(&self, dest: &str, content: &str) -> Result<(), String> {
        let tmp = std::env::temp_dir().join(format!(
            "tess-settings-{}-{}.tmp",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::write(&tmp, content)
            .map_err(|e| tr!("can't prepare {dest}: {e}", dest = dest, e = e))?;
        let from = tmp.to_string_lossy().into_owned();
        let result = self.run("/usr/bin/install", &["-D", "-m", "644", &from, dest]);
        drop(std::fs::remove_file(&tmp));
        result
    }
}

/// The line between the password and a program's input. `sudo` reads the password only when it
/// needs one, so [`SKIP`] drops whatever is left of it before the program starts.
const MARK: &str = "tess-settings-input";
const SKIP: &str =
    r#"while IFS= read -r line; do [ "$line" = "$1" ] && shift && exec "$@"; done; exit 1"#;

/// `sudo` with the password on its input, then `input` for [`SKIP`]; with no program it only checks
/// the password.
fn sudo(password: &str, program: &str, args: &[&str], input: Option<&str>) -> Result<(), String> {
    let mut child = command(password, program, args)?
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tr!("can't run sudo: {e}", e = e))?;
    if let Some(mut stdin) = child.stdin.take() {
        let input = input.map_or_else(String::new, |input| format!("{MARK}\n{input}"));
        drop(write!(stdin, "{password}\n{input}"));
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("sudo failed: {e}"))?;
    outcome(
        program,
        out.status,
        String::from_utf8_lossy(&out.stderr).trim(),
    )
}

fn command(password: &str, program: &str, args: &[&str]) -> Result<Command, String> {
    if password.is_empty() || password.contains(['\n', '\r', '\0']) {
        return Err(tr!("Enter your account password."));
    }
    let mut command = Command::new("/usr/bin/sudo");
    command.args(["-k", "-S", "-p", ""]);
    if program.is_empty() {
        command.arg("-v");
    } else {
        command.arg("--").arg(program).args(args);
    }
    Ok(command)
}

fn outcome(program: &str, status: ExitStatus, said: &str) -> Result<(), String> {
    if status.success() {
        return Ok(());
    }
    let lower = said.to_lowercase();
    if lower.contains("incorrect password") || lower.contains("try again") {
        Err(tr!("That password is wrong."))
    } else if said.is_empty() {
        Err(tr!("{program} failed.", program = program))
    } else {
        Err(said.to_owned())
    }
}

struct Request {
    what: String,
    job: Privileged,
    answer: Sender<Outcome>,
}

pub(crate) struct Admin {
    request: Option<Request>,
    secret: TextField,
    shown: bool,
    /// Cleared by Escape or a click beside the dialog.
    open: bool,
    /// The password being checked, with the result.
    checking: Option<Receiver<Result<String, String>>>,
    error: Option<String>,
    focus: bool,
}

impl Admin {
    pub(crate) fn new() -> Admin {
        Admin {
            request: None,
            secret: TextField::default().with_secret(),
            shown: false,
            open: false,
            checking: None,
            error: None,
            focus: false,
        }
    }

    /// Asks for the password to run `job`, which `what` describes in a sentence. The result
    /// arrives through the receiver; cancelling closes it without one. A request still open is
    /// cancelled.
    pub(crate) fn ask(
        &mut self,
        what: impl Into<String>,
        job: impl FnOnce(&Sudo) -> Outcome + Send + 'static,
    ) -> Receiver<Outcome> {
        let (answer, receive) = channel();
        self.request = Some(Request {
            what: what.into(),
            job: Box::new(job),
            answer,
        });
        self.secret.set_text("");
        self.shown = false;
        self.open = true;
        self.checking = None;
        self.error = None;
        self.focus = true;
        receive
    }

    /// The password input, for tests.
    #[cfg(test)]
    pub(crate) fn field(&self) -> g1::ui::ElementId {
        self.secret.id()
    }

    pub(crate) fn asking(&self) -> bool {
        self.request.is_some()
    }

    fn close(&mut self) {
        self.request = None;
        self.checking = None;
        self.secret.set_text("");
    }

    /// The dialog, over the whole window, while a page waits for it. In simulation the job is
    /// never run.
    pub(crate) fn render(&mut self, cx: &mut Cx, work: &Work) -> Option<Element> {
        if let Some(checked) = self.checking.poll() {
            match checked {
                Ok(password) => {
                    if let Some(request) = self.request.take() {
                        let sudo = Sudo { password };
                        let simulated = work.simulated();
                        drop(work.spawn(move || {
                            let outcome = if simulated {
                                Ok(tr!("Simulated: {what}", what = request.what))
                            } else {
                                (request.job)(&sudo)
                            };
                            drop(request.answer.send(outcome));
                        }));
                    }
                    self.close();
                }
                Err(e) => {
                    self.error = Some(e);
                    self.secret.set_text("");
                    self.focus = true;
                }
            }
        }
        let request = self.request.as_ref()?;
        if self.focus {
            cx.focus(self.secret.id());
            self.focus = false;
        }
        let checking = self.checking.is_some();
        let mut submit = cx.key_presses().iter().any(|press| press.key == Key::Enter);
        let toggle = btn(
            &if self.shown { tr!("Hide") } else { tr!("Show") },
            Variant::Ghost,
            Size::Sm,
        );
        if toggle.clicked() {
            self.shown = !self.shown;
        }
        let cancel = btn(&tr!("Cancel"), Variant::Outline, Size::Md);
        let confirm = btn(
            &if checking {
                tr!("Checking…")
            } else {
                tr!("Confirm")
            },
            Variant::Primary,
            Size::Md,
        );
        submit |= confirm.clicked();
        if cancel.clicked() {
            self.open = false;
        }
        self.secret.secret = !self.shown;
        self.secret.placeholder = tr!("Account password");
        let input = text_field(&mut self.secret).grow(1.0);
        let mut body = column()
            .gap(8.0)
            .child(row().gap(8.0).align_center().child(input).child(toggle));
        if let Some(error) = &self.error {
            body = body.child(
                label(error.clone())
                    .text_size(13.0)
                    .text_color(current_theme().palette.danger),
            );
        } else {
            body = body.child(muted(&tr!("Your account's password, for sudo.")));
        }
        let card = dialog_card(
            &tr!("Administrator password"),
            &request.what,
            body,
            row().gap(8.0).child(cancel).child(confirm),
        );
        let dialog = modal_backdrop(card, &mut self.open);
        if !self.open {
            self.close();
            return None;
        }
        if submit && !checking {
            let password = self.secret.text.clone();
            self.error = None;
            let simulated = work.simulated();
            self.checking = Some(work.spawn(move || {
                if simulated {
                    Ok(password)
                } else {
                    sudo(&password, "", &[], None).map(|()| password)
                }
            }));
        }
        Some(dialog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_that_could_end_the_line_is_refused() {
        assert!(sudo("", "/usr/bin/true", &[], None).is_err());
        assert!(sudo("a\nb", "/usr/bin/true", &[], None).is_err());
    }

    #[test]
    fn a_program_gets_its_input_without_the_password() {
        // What sudo leaves on the input: nothing of the password, or all of it.
        for left in ["", "secret\n"] {
            let mut child = Command::new("sh")
                .args(["-c", SKIP, "sh", MARK, "cat", "-u"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .expect("sh");
            let mut stdin = child.stdin.take().expect("stdin");
            write!(stdin, "{left}{MARK}\nalex:a \\ b\n").expect("written");
            drop(stdin);
            let out = child.wait_with_output().expect("cat");
            assert_eq!(out.stdout, b"alex:a \\ b\n");
        }
    }

    #[test]
    fn a_new_request_cancels_the_open_one() {
        let mut admin = Admin::new();
        let first = admin.ask("First", |_| Ok("one".into()));
        let _second = admin.ask("Second", |_| Ok("two".into()));
        assert!(admin.asking());
        assert!(first.recv().is_err());
    }
}
