//! Puts an entry on the clipboard and pastes it in the window the owner was in.

use g1::llm::DeJson;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::history::{Entry, Kind};

#[derive(DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Active {
    #[nserde(default)]
    address: String,
    #[nserde(default)]
    class: String,
}

/// Copies `entry`, and pastes it too when `paste` is set and a window is in front.
pub(crate) fn hand_over(entry: &Entry, paste: bool) -> Result<(), String> {
    copy(entry)?;
    if !paste {
        return Ok(());
    }
    // Hyprland gives the window its keyboard back a moment after the history closes.
    std::thread::sleep(Duration::from_millis(120));
    let active = hyprctl(&["-j", "activewindow"])?;
    let Ok(window) = Active::deserialize_json(&active) else {
        return Ok(());
    };
    match shortcut(&window, &entry.kind) {
        Some(lua) => hyprctl(&["dispatch", &lua]).map(drop),
        None => Ok(()),
    }
}

/// The dispatcher that presses the paste shortcut in `window`. In terminals Ctrl+V is a key of the
/// program inside, which only pastes pictures with it.
fn shortcut(window: &Active, kind: &Kind) -> Option<String> {
    let hex = window.address.strip_prefix("0x")?;
    if hex.is_empty() || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let terminal = is_terminal(&window.class) && !matches!(kind, Kind::Picture(..));
    let mods = if terminal { "CTRL + SHIFT" } else { "CTRL" };
    Some(format!(
        "hl.dsp.send_shortcut({{ mods = \"{mods}\", key = \"V\", window = \"address:0x{hex}\" }})"
    ))
}

fn is_terminal(class: &str) -> bool {
    let class = class.to_lowercase();
    let name = class.rsplit('.').next().unwrap_or(&class);
    [
        "ghostty",
        "kitty",
        "alacritty",
        "konsole",
        "xterm",
        "ptyxis",
    ]
    .contains(&name)
        || name.starts_with("foot")
        || name.contains("terminal")
        || class.contains("wezterm")
}

fn copy(entry: &Entry) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("can't run wl-copy: {e}");
    let mut copy = Command::new("wl-copy")
        .args(["--type", &entry.mime])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(failed)?;
    if let Some(mut stdin) = copy.stdin.take() {
        stdin.write_all(&entry.bytes).map_err(failed)?;
    }
    if copy.wait().map_err(failed)?.success() {
        Ok(())
    } else {
        Err("wl-copy failed".into())
    }
}

fn hyprctl(args: &[&str]) -> Result<String, String> {
    let out = Command::new("hyprctl")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("can't run hyprctl: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminals_paste_with_shift() {
        let window = |class: &str| Active {
            address: "0x5ab".into(),
            class: class.into(),
        };
        let picture = Kind::Picture(None, None);
        for (class, kind, shift) in [
            ("com.mitchellh.ghostty", &Kind::Text, true),
            ("com.mitchellh.ghostty", &picture, false),
            ("org.wezfurlong.wezterm", &Kind::Text, true),
            ("footclient", &Kind::Text, true),
            ("firefox", &Kind::Text, false),
        ] {
            let lua = shortcut(&window(class), kind).expect("a shortcut");
            assert_eq!(lua.contains("SHIFT"), shift, "{class}");
            assert!(lua.contains("address:0x5ab"));
        }
        let odd = Active {
            address: "0x5\"".into(),
            class: String::new(),
        };
        assert_eq!(shortcut(&odd, &Kind::Text), None);
    }
}
