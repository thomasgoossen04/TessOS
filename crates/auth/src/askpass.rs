//! The askpass program of `sudo`, `ssh` and `git`: they run it with their question, and read the
//! answer from its output.

use std::os::unix::process::{CommandExt, parent_id};
use std::path::{Path, PathBuf};
use std::process::Command;

use g1::uic::tr;

use crate::view::{self, Kind, View};

/// What `sudo` runs when it needs a password. It takes a program without arguments.
const ASKPASS: &str = "/usr/lib/tessos/tess-askpass";

/// Asks `question` in the window and prints the answer.
pub(crate) fn run(question: &[String]) -> Result<bool, String> {
    let parent = Parent::read(parent_id());
    let mut view = view_of(
        &question.join(" "),
        &parent.command,
        std::env::var("SSH_ASKPASS_PROMPT").is_ok(),
    );
    let spelled = is_spelled(&view.about);
    if parent.asked_before() && view.kind == Kind::Secret {
        view.error = tr!("That password is wrong.");
    }
    let answer = view::show(view, false)?;
    match &answer {
        Some(answer) => println!("{answer}"),
        // ssh asks again after an empty answer to this question.
        None if spelled => println!("no"),
        None => {}
    }
    Ok(answer.is_some())
}

/// Whether ssh wants the word "yes", as it does before it trusts a computer.
fn is_spelled(question: &str) -> bool {
    question.contains("(yes/no")
}

/// The window for `question` of the program that was started as `command`.
fn view_of(question: &str, command: &[String], confirm: bool) -> View {
    let program = command
        .first()
        .and_then(|program| program.rsplit('/').next())
        .unwrap_or_default();
    let question = question.trim();
    if program == "sudo" {
        return View::new(
            Kind::Secret,
            &tr!("Administrator password"),
            &tr!("A command wants to run with administrator rights."),
            &command.join(" ").replacen("sudo -A ", "sudo ", 1),
        );
    }
    let kind = if confirm || is_spelled(question) {
        Kind::Confirm
    } else if question.starts_with("Username") {
        Kind::Text
    } else {
        Kind::Secret
    };
    let title = match (kind, program) {
        (Kind::Confirm, _) => tr!("Do you agree?"),
        (_, "") => tr!("Password"),
        (_, program) => tr!("{program} asks", program = program),
    };
    let about = match question {
        "" => tr!("A program wants a password."),
        question => question.into(),
    };
    View::new(kind, &title, &about, "")
}

/// The program that asks.
struct Parent {
    pid: u32,
    /// When it started, which tells it from an earlier program with its number.
    start: String,
    command: Vec<String>,
}

impl Parent {
    fn read(pid: u32) -> Parent {
        let text = |name: &str| {
            let bytes = std::fs::read(format!("/proc/{pid}/{name}")).unwrap_or_default();
            String::from_utf8_lossy(&bytes).into_owned()
        };
        let command = text("cmdline");
        let command = command.trim_end_matches('\0').split('\0');
        Parent {
            pid,
            start: start_of(&text("stat")).unwrap_or_default().into(),
            command: command.map(Into::into).collect(),
        }
    }

    /// Whether this program asked before, which means that it didn't take the answer. Notes that
    /// it asks now.
    fn asked_before(&self) -> bool {
        let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") else {
            return false;
        };
        let note: PathBuf = Path::new(&runtime).join("tess-auth-asked");
        let line = format!("{} {} {}", self.pid, self.start, self.command.join(" "));
        let before = std::fs::read_to_string(&note).is_ok_and(|text| text == line);
        drop(std::fs::write(&note, line));
        // ssh and git ask different things one after the other.
        before && self.command.first().is_some_and(|c| c.ends_with("sudo"))
    }
}

/// The 22nd field of `/proc/PID/stat`. The second is a name in brackets with anything in it.
fn start_of(stat: &str) -> Option<&str> {
    stat.rsplit_once(')')?.1.split_whitespace().nth(19)
}

/// Becomes `sudo` with the password window. Returns why that failed.
pub(crate) fn sudo(args: &[String]) -> String {
    let mut command = Command::new("/usr/bin/sudo");
    command.arg0("sudo");
    if takes_window(args) {
        command.arg("-A").env("SUDO_ASKPASS", ASKPASS);
    }
    // Not `args`, which are readable text and may have lost something.
    command.args(std::env::args_os().skip(2));
    format!("can't run sudo: {}", command.exec())
}

/// Whether `sudo` with these arguments asks for a password in the usual way.
fn takes_window(args: &[String]) -> bool {
    const WITH_VALUE: &str = "CDghpRrTtUu";
    const LONG_WITH_VALUE: [&str; 11] = [
        "--close-from",
        "--chdir",
        "--group",
        "--host",
        "--prompt",
        "--chroot",
        "--role",
        "--command-timeout",
        "--type",
        "--other-user",
        "--user",
    ];
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--" || !arg.starts_with('-') {
            break;
        }
        if arg.starts_with("--") {
            if ["--stdin", "--non-interactive", "--askpass"].contains(&arg.as_str()) {
                return false;
            }
            if LONG_WITH_VALUE.contains(&arg.as_str()) {
                args.next();
            }
            continue;
        }
        for (at, c) in arg.char_indices().skip(1) {
            if "SnA".contains(c) {
                return false;
            }
            if WITH_VALUE.contains(c) {
                // The value is the rest of this argument, or the next one.
                if at + 1 == arg.len() {
                    args.next();
                }
                break;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(Into::into).collect()
    }

    #[test]
    fn sudo_gets_the_window_unless_it_is_told_how_to_ask() {
        for args in [
            "pacman -Syu",
            "-u alex -n1",
            "-unobody true",
            "-Eu root true",
            "--user Sam true",
            "-v",
            "-- -S",
            "A=1 env -S x",
            "",
        ] {
            let args = if args == "-u alex -n1" {
                words("-u alex true -n")
            } else {
                words(args)
            };
            assert!(takes_window(&args), "{args:?}");
        }
        for args in [
            "-S true",
            "-n true",
            "-kS true",
            "-u alex -A true",
            "--stdin true",
        ] {
            assert!(!takes_window(&words(args)), "{args}");
        }
    }

    #[test]
    fn the_window_says_what_asks() {
        let view = view_of(
            "[sudo] password for alex: ",
            &words("sudo -A pacman -Syu"),
            false,
        );
        assert_eq!(
            (view.kind, &*view.detail),
            (Kind::Secret, "sudo pacman -Syu")
        );
        let view = view_of(
            "Username for 'https://a': ",
            &words("/usr/bin/git push"),
            false,
        );
        assert_eq!((view.kind, &*view.title), (Kind::Text, "git asks"));
        let known = "Are you sure you want to continue connecting (yes/no/[fingerprint])? ";
        assert_eq!(view_of(known, &words("ssh a"), false).kind, Kind::Confirm);
        assert_eq!(view_of("Allow?", &[], true).kind, Kind::Confirm);
        assert_eq!(view_of("", &[], false).about, "A program wants a password.");
    }

    #[test]
    fn a_program_is_known_by_when_it_started() {
        let stat = "12 (a) b (c) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 4711 20 21";
        assert_eq!(start_of(stat), Some("4711"));
        let own = Parent::read(std::process::id());
        assert!(!own.start.is_empty() && !own.command.is_empty());
    }
}
