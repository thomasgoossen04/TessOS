//! Hands a secret to another program: typed into its window, or through the clipboard for a short
//! while. Secrets go through pipes only, as other programs can read a command's arguments.

use std::io::Write;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use g1::app::DeJson;

/// How long a copied secret can be pasted.
pub(crate) const PASTE: Duration = Duration::from_secs(45);

/// The window the owner was in.
#[derive(Debug, Clone, Default, PartialEq, DeJson)]
#[nserde(crate = "g1::app::nanoserde")]
#[expect(unreachable_pub, reason = "DeJson does not take pub(crate)")]
pub struct Window {
    #[nserde(default)]
    pub address: String,
    #[nserde(default)]
    pub title: String,
    #[nserde(default)]
    pub class: String,
}

impl Window {
    /// The window that has the keyboard, if any.
    pub(crate) fn active() -> Option<Window> {
        let output = Command::new("hyprctl")
            .args(["-j", "activewindow"])
            .output()
            .ok()?;
        let window: Window =
            DeJson::deserialize_json(&String::from_utf8_lossy(&output.stdout)).ok()?;
        let hex = window.address.strip_prefix("0x")?;
        (!hex.is_empty() && hex.bytes().all(|c| c.is_ascii_hexdigit())).then_some(window)
    }

    /// Whether typing works there. g1 reads where a key is on the keyboard, and `wtype` types with
    /// a keyboard of its own.
    pub(crate) fn takes_typing(&self) -> bool {
        self.class != "g1" && !self.class.starts_with("tess-")
    }

    fn focus(&self) {
        let lua = format!("hl.dsp.focus({{ window = \"address:{}\" }})", self.address);
        drop(Command::new("hyprctl").args(["dispatch", &lua]).output());
    }

    /// Goes back to this window and types `text` there. Types nothing if another one is in front.
    pub(crate) fn type_text(&self, text: &str) -> Result<(), String> {
        self.focus();
        let end = Instant::now() + Duration::from_secs(2);
        while Window::active().is_none_or(|now| now.address != self.address) {
            if Instant::now() > end {
                return Err("The window to type in is gone.".into());
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        // The window gets its keyboard focus a moment after Hyprland reports it.
        std::thread::sleep(Duration::from_millis(120));
        for run in runs(typable(text)?) {
            if Window::active().is_none_or(|now| now.address != self.address) {
                return Err("Another window came in front, so the rest wasn't typed.".into());
            }
            // Letting go of a key that does nothing gives it the first code, which is Escape.
            feed(Command::new("wtype").args(["-p", "VoidSymbol", "-"]), &run)?;
        }
        Ok(())
    }
}

/// The codes from 2 on that belong to keys with a digit or a sign: the row above the letters.
const CODES: usize = 12;

/// `text` in runs of at most [`CODES`] different characters. `wtype` gives each new character the
/// next key code, and browsers go by the code for signs: on 14 they delete, on 28 they press Enter.
fn runs(text: &str) -> Vec<String> {
    let mut runs = vec![String::new()];
    let mut used = Vec::new();
    for c in text.chars() {
        if !used.contains(&c) {
            if used.len() == CODES {
                used.clear();
                runs.push(String::new());
            }
            used.push(c);
        }
        if let Some(run) = runs.last_mut() {
            run.push(c);
        }
    }
    runs
}

/// `text` if typing it presses no keys such as Enter or Escape. Tab goes from the user name to the
/// password.
fn typable(text: &str) -> Result<&str, String> {
    if text.chars().filter(|c| c.is_control()).any(|c| c != '\t') || text.matches('\t').count() > 1
    {
        return Err("This has more than one line. Copy it instead.".into());
    }
    Ok(text)
}

/// Runs `command` with `text` as its input.
fn feed(command: &mut Command, text: &str) -> Result<(), String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let mut run = || {
        let mut child = command.stdin(Stdio::piped()).spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(text.as_bytes())?;
        }
        child.wait()
    };
    match run() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{name} failed: {status}")),
        Err(e) => Err(format!("can't run {name}: {e}")),
    }
}

/// Puts `text` on the clipboard for [`PASTE`]. The clipboard is empty again once the program that
/// offers its content is gone, so this doesn't have to wait.
pub(crate) fn copy(text: &str) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("can't copy: {e}");
    let mut child = Command::new("timeout")
        .arg(PASTE.as_secs().to_string())
        // The mark for passwords keeps it out of clipboard histories.
        .args(["wl-copy", "--foreground", "--sensitive"])
        .args(["--type", "text/plain;charset=utf-8"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(failed)?;
    let mut stdin = child.stdin.take().ok_or("can't copy")?;
    stdin.write_all(text.as_bytes()).map_err(failed)
}

pub(crate) fn notify(title: &str, text: &str) {
    drop(
        Command::new("notify-send")
            .args(["--app-name=Passwords", "--", title, text])
            .status(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_of_tessos_get_no_typing() {
        let window = |class: &str| Window {
            class: class.into(),
            ..Default::default()
        };
        assert!(window("firefox").takes_typing());
        assert!(!window("g1").takes_typing() && !window("tess-files").takes_typing());
    }

    #[test]
    fn typing_uses_only_the_harmless_codes() {
        let text = "alex@example.com\tp@ss \"w\\örd $1";
        let runs = runs(text);
        assert_eq!(runs.concat(), text);
        assert_eq!(runs, ["alex@example.com\tp@ss", " \"w\\örd $1"]);
        for run in runs {
            let different: std::collections::BTreeSet<char> = run.chars().collect();
            assert!(different.len() <= CODES);
        }
    }

    #[test]
    fn typing_presses_no_other_keys() {
        assert!(typable("alex\tp@ss wörd").is_ok());
        for text in ["pass\n", "a\u{1b}b", "a\tb\tc"] {
            assert!(typable(text).is_err());
        }
    }
}
