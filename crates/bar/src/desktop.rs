//! What a popup starts and has to outlive it: giving the desktop a look and starting the AI. Opening
//! another popup ends the one before it at once, so both run as a `tess-bar` of their own.

use crate::system;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tess_bar::theme;
use tess_ui::Appearance;

fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is unset".into())
}

fn spawn(args: &[&str]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Command::new(exe)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

fn notify(summary: &str, body: &str) {
    let _ = Command::new("notify-send")
        .args(["--app-name", "TessOS", "--", summary, body])
        .status();
}

/// Keeps `look` as the owner's choice and has the desktop follow it.
pub(crate) fn choose_look(look: Appearance) {
    let done = home()
        .and_then(|home| theme::save(&home, look))
        .and_then(|()| spawn(&["apply-look"]));
    if let Err(e) = done {
        std::thread::spawn(move || notify("The theme wasn't changed", &e));
    }
}

/// `tess-bar apply-look`: gives the desktop the look in `theme.conf`. One runs at a time and reads
/// the file once it is its turn, so the last of several quick choices is the one that stays.
pub(crate) fn apply_look() -> Result<(), String> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is unset")?;
    let _turn = g1::fs::FileLock::exclusive(PathBuf::from(runtime).join("tess-bar-look.lock"))
        .map_err(|e| e.to_string())?;
    let done = theme::apply(&home()?, Appearance::load(), || {
        crate::hypr::request("reload").map(drop)
    });
    if let Err(e) = &done {
        notify("The theme was only partly applied", e);
    }
    done
}

/// How the AI popup starts the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartAi {
    Now,
    /// Now and each time the computer starts.
    Always,
    /// Again, after a failure.
    Again,
}

impl StartAi {
    fn name(self) -> &'static str {
        match self {
            StartAi::Now => "now",
            StartAi::Always => "always",
            StartAi::Again => "again",
        }
    }

    /// Polkit asks for the password. Enabling a unit takes three permissions, which `pkexec` turns
    /// into one question.
    fn command(self, unit: &str) -> Vec<&str> {
        match self {
            StartAi::Now => vec!["systemctl", "start", unit],
            StartAi::Always => vec!["pkexec", "/usr/bin/systemctl", "enable", "--now", unit],
            StartAi::Again => vec!["systemctl", "restart", unit],
        }
    }

    pub(crate) fn spawn(self) {
        if let Err(e) = spawn(&["start-ai", self.name()]) {
            std::thread::spawn(move || notify("The AI wasn't started", &e));
        }
    }
}

/// `tess-bar start-ai now|always|again`.
pub(crate) fn start_ai(how: &str) -> Result<(), String> {
    let how = [StartAi::Now, StartAi::Always, StartAi::Again]
        .into_iter()
        .find(|start| start.name() == how)
        .ok_or("start-ai takes now, always or again")?;
    let unit = system::strata_unit().ok_or("USER is unset")?;
    let argv = how.command(&unit);
    let output = Command::new(argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("can't run {}: {e}", argv[0]))?;
    let _ = crate::ipc::broadcast_refresh("strata");
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    notify("The AI wasn't started", &said);
    Err(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starting_with_the_computer_asks_once() {
        let unit = "tess-strata@ada.service";
        assert_eq!(
            StartAi::Now.command(unit),
            ["systemctl", "start", "tess-strata@ada.service"]
        );
        let always = StartAi::Always.command(unit);
        assert_eq!(always[0], "pkexec");
        assert!(always.ends_with(&["enable", "--now", unit]));
    }
}
