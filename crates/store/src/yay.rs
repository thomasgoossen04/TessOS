//! yay as the owner, in a program without a terminal.
//!
//! sudo keeps a ticket for a terminal or, without one, for the process that ran it. yay runs sudo
//! itself, so it never finds the ticket of this program and has to be given the password.

use std::fs::File;
use std::io::{self, Write};
use std::process::{ChildStdin, Command, ExitStatus, Stdio};
use std::time::Duration;

use g1::uic::tr;

use crate::pacman::{read_from, unnamed_file};

const PROMPT: &str = "tess-yay-sudo:";
/// A build asks once for each time sudo's ticket ran out.
const MAX_PROMPTS: usize = 16;
/// The lines of errors that are kept to explain a failure.
const ERRORS: usize = 12;

/// How a run of yay ended.
pub struct Ran {
    pub status: ExitStatus,
    /// The last lines it printed to its error output.
    pub errors: String,
}

pub enum Error {
    /// sudo did not take the password.
    Password,
    Run(io::Error),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Error {
        Error::Run(error)
    }
}

/// Runs `program` (yay) with `args`, answering sudo's prompts with `password`, which goes to
/// nothing but their standard input. Each line it prints goes to `on_line`; its output also stays
/// in `output`, which has to be readable.
///
/// The output goes to files, so that yay is not stopped by a broken pipe when this program ends.
/// Only a sudo prompt that comes after that goes unanswered and fails.
pub fn run(
    program: &str,
    args: &[&str],
    password: &str,
    output: File,
    on_line: &mut dyn FnMut(&str),
) -> Result<Ran, Error> {
    if password.is_empty() || password.contains(['\n', '\r', '\0']) {
        return Err(Error::Password);
    }
    check(password)?;
    drive(command(program, args), password, output, on_line)
}

/// Whether sudo takes `password`, asked once so that a wrong one is not tried again and again.
fn check(password: &str) -> Result<(), Error> {
    let mut child = Command::new("/usr/bin/sudo")
        .args(["-k", "-S", "-p", "", "-v"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        drop(writeln!(stdin, "{password}"));
    }
    if child.wait()?.success() {
        Ok(())
    } else {
        Err(Error::Password)
    }
}

fn command(program: &str, args: &[&str]) -> Command {
    let flags = format!("-S -p {PROMPT}");
    let mut command = Command::new(program);
    command
        .args(["--sudo", "/usr/bin/sudo", "--sudoflags", &flags])
        .args(args);
    command
}

/// What was read of the error output, and the answers to the prompts in it.
struct Prompts {
    stdin: Option<ChildStdin>,
    rest: Vec<u8>,
    answered: usize,
    refused: bool,
    errors: Vec<String>,
}

impl Prompts {
    fn read(&mut self, password: &str, on_line: &mut dyn FnMut(&str)) {
        loop {
            let newline = self.rest.iter().position(|byte| *byte == b'\n');
            let prompt = self
                .rest
                .windows(PROMPT.len())
                .position(|window| window == PROMPT.as_bytes());
            match (newline, prompt) {
                (end, Some(at)) if end.is_none_or(|end| at < end) => {
                    let before: Vec<u8> = self.rest.drain(..at + PROMPT.len()).collect();
                    self.line(&before[..at], on_line);
                    self.answer(password);
                }
                (Some(end), _) => {
                    let line: Vec<u8> = self.rest.drain(..=end).collect();
                    self.line(&line, on_line);
                }
                _ => return,
            }
        }
    }

    fn line(&mut self, line: &[u8], on_line: &mut dyn FnMut(&str)) {
        let text = String::from_utf8_lossy(line);
        let text = text.trim_end();
        if text.is_empty() {
            return;
        }
        if text.contains("Sorry, try again") || text.contains("incorrect password attempt") {
            self.refused = true;
            self.stdin = None;
        }
        on_line(text);
        self.errors.push(text.to_owned());
        if self.errors.len() > ERRORS {
            self.errors.remove(0);
        }
    }

    /// Closing the input ends a sudo that asks again, rather than leaving it waiting.
    fn answer(&mut self, password: &str) {
        if self.refused || self.answered == MAX_PROMPTS {
            self.stdin = None;
        }
        if let Some(stdin) = &mut self.stdin {
            // A program that ended meanwhile shows in its status.
            drop(writeln!(stdin, "{password}").and_then(|()| stdin.flush()));
            self.answered += 1;
        }
    }
}

fn drive(
    mut command: Command,
    password: &str,
    output: File,
    on_line: &mut dyn FnMut(&str),
) -> Result<Ran, Error> {
    let errors = unnamed_file()?;
    let mut at = output.metadata()?.len();
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(output.try_clone()?)
        .stderr(errors.try_clone()?)
        .spawn()?;
    let mut prompts = Prompts {
        stdin: child.stdin.take(),
        rest: Vec::new(),
        answered: 0,
        refused: false,
        errors: Vec::new(),
    };
    let (mut errors_at, mut rest) = (0, Vec::new());
    loop {
        let status = child.try_wait()?;
        at += read_from(&output, at, &mut rest)?;
        while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = rest.drain(..=end).collect();
            on_line(String::from_utf8_lossy(&line).trim_end());
        }
        errors_at += read_from(&errors, errors_at, &mut prompts.rest)?;
        prompts.read(password, on_line);
        if let Some(status) = status {
            if !prompts.rest.is_empty() {
                let last = std::mem::take(&mut prompts.rest);
                prompts.line(&last, on_line);
            }
            return if prompts.refused && !status.success() {
                Err(Error::Password)
            } else {
                Ok(Ran {
                    status,
                    errors: prompts.errors.join("\n"),
                })
            };
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// What to say when `run` could not run.
pub fn explain(error: Error) -> String {
    match error {
        Error::Password => tr!("That password is wrong."),
        Error::Run(error) => tr!("can't run yay: {error}", error = error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `script` in place of yay, giving it the password `right`.
    fn script(script: &str) -> (Result<Ran, Error>, Vec<String>) {
        let mut lines = Vec::new();
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        let output = unnamed_file().expect("output");
        let ran = drive(command, "right", output, &mut |line| {
            lines.push(line.to_owned());
        });
        (ran, lines)
    }

    /// sudo as yay runs it: a prompt without a newline, then a line of input.
    const ASK: &str = "ask() { printf tess-yay-sudo: >&2; read word && [ \"$word\" = right ]; }";

    #[test]
    fn every_prompt_of_sudo_is_answered() {
        let (ran, lines) = script(&format!(
            "{ASK}; echo building; sleep 0.3; ask || exit 1; sleep 0.3; echo built; \
             ask || exit 1; echo installed"
        ));
        assert!(ran.is_ok_and(|ran| ran.status.success()));
        assert_eq!(lines, ["building", "built", "installed"]);
    }

    #[test]
    fn a_refused_password_is_not_sent_again() {
        // Like sudo, asks again after a refusal and counts what it gets.
        let (ran, lines) = script(
            "printf tess-yay-sudo: >&2; read one; echo 'Sorry, try again.' >&2; \
             printf tess-yay-sudo: >&2; read two && echo again; exit 1",
        );
        assert!(matches!(ran, Err(Error::Password)));
        assert_eq!(lines, ["Sorry, try again."]);
    }

    #[test]
    fn a_failure_is_explained_by_what_was_printed() {
        let (ran, _) = script("echo 'no such package' >&2; exit 1");
        let ran = ran.ok().expect("ran");
        assert!(!ran.status.success());
        assert_eq!(ran.errors, "no such package");
    }

    #[test]
    fn the_password_is_not_an_argument_or_a_variable() {
        let command = command("yay", &["-Sua"]);
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(
            args,
            [
                "--sudo",
                "/usr/bin/sudo",
                "--sudoflags",
                "-S -p tess-yay-sudo:",
                "-Sua"
            ]
        );
        assert_eq!(command.get_envs().count(), 0);
    }
}
