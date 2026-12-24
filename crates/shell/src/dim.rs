//! An idle OLED monitor: `tess-shell dim` darkens it, `saver` shows the screen saver, `standby` turns
//! it off, and `undim`, `unsaver` and `wake` undo that. Hypridle runs them, so programs that
//! hold off idling hold these off too.

use g1::fs::{FileLock, write_atomic};
use g1::gpu::{Anchor, KeyboardInteractivity, Layer, Margin};
use g1::ui::{Color, Cursor, Cx, Element, View, div};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;
use tess_ui::oled::is_connector;

/// How much black lies over the monitor.
const DARK: f32 = 0.75;

/// The commands that cover a monitor until [`end`].
pub(crate) const DIM: &str = "dim";
pub(crate) const SAVER: &str = "saver";

struct Shade;

impl View for Shade {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let dark = cx.appear("shade") * DARK;
        div()
            .id("shade")
            .full_size()
            .cursor(Cursor::Hidden)
            .background(Color::BLACK.with_alpha(dark.clamp(0.0, DARK)))
    }
}

fn check(monitor: &str) -> Result<(), String> {
    is_connector(monitor)
        .then_some(())
        .ok_or_else(|| format!("`{monitor}` is no monitor"))
}

fn state(command: &str, monitor: &str) -> Result<PathBuf, String> {
    crate::lock::runtime(&format!("{command}-{monitor}"))
}

/// Makes this the process that does `command` to `monitor`, unless another does.
fn begin(command: &str, monitor: &str) -> Result<Option<FileLock>, String> {
    check(monitor)?;
    let path = state(command, monitor)?;
    let guard =
        FileLock::try_exclusive(path.with_added_extension("lock")).map_err(|e| e.to_string())?;
    if guard.is_some() {
        write_atomic(&path, std::process::id().to_string().as_bytes())
            .map_err(|e| e.to_string())?;
    }
    Ok(guard)
}

/// Shows the screen saver, which `tess-wallpaper` draws and which ends with this process's end of
/// its input.
pub(crate) fn saver(monitor: &str) -> Result<(), String> {
    let Some(_guard) = begin(SAVER, monitor)? else {
        return Ok(());
    };
    let mut command = Command::new("tess-wallpaper");
    command.args(["--saver", "--monitor", monitor]);
    let mut child = command
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't run tess-wallpaper: {e}"))?;
    // `wait` would close it.
    let _input = child.stdin.take();
    let status = child.wait().map_err(|e| e.to_string())?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| format!("tess-wallpaper failed: {status}"))
}

pub(crate) fn dim(monitor: &str) -> Result<(), String> {
    let Some(_guard) = begin(DIM, monitor)? else {
        return Ok(());
    };
    let name = monitor.to_owned();
    tess_shell::run_with(&mut Shade, "tess-dim", (0, 0), move |window| {
        window.transparent = true;
        if let Some(layer) = &mut window.linux.layer {
            layer.monitor = Some(name);
            layer.layer = Layer::Overlay;
            layer.exclusive_zone = -1;
            layer.margin = Margin::default();
            layer.keyboard = KeyboardInteractivity::None;
            layer.anchor = Anchor {
                top: true,
                bottom: true,
                left: true,
                right: true,
            };
        }
    })
}

/// Whether a process with this `/proc/<pid>/cmdline` does `command` to `monitor`.
fn does(cmdline: &[u8], command: &str, monitor: &str) -> bool {
    let mut args = cmdline.split(|b| *b == 0).skip(1);
    args.next() == Some(command.as_bytes()) && args.next() == Some(monitor.as_bytes())
}

/// Ends the process that does `command` to `monitor`, if there is one.
pub(crate) fn end(command: &str, monitor: &str) -> Result<(), String> {
    check(monitor)?;
    let path = state(command, monitor)?;
    // One that was started a moment ago may not have said which process it is.
    for _ in 0..10 {
        if let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(pid) = text.trim().parse::<u32>()
            && std::fs::read(format!("/proc/{pid}/cmdline"))
                .is_ok_and(|cmdline| does(&cmdline, command, monitor))
        {
            let _ = std::fs::remove_file(&path);
            return finish(Command::new("kill").arg(pid.to_string()));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

fn power(monitor: &str, action: &str) -> String {
    format!("hl.dsp.dpms({{ action = \"{action}\", monitor = \"{monitor}\" }})")
}

/// Turns one monitor on or off.
pub(crate) fn switch(monitor: &str, on: bool) -> Result<(), String> {
    check(monitor)?;
    let action = if on { "enable" } else { "disable" };
    finish(Command::new("hyprctl").args(["dispatch", &power(monitor, action)]))
}

fn finish(command: &mut Command) -> Result<(), String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let status = command
        .stdout(Stdio::null())
        .status()
        .map_err(|e| format!("can't run {program}: {e}"))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| format!("{program} failed: {status}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_covers_the_monitor_is_ended() {
        let shade = b"/usr/bin/tess-shell\0dim\0DP-1\0";
        assert!(does(shade, DIM, "DP-1") && !does(shade, SAVER, "DP-1"));
        assert!(does(b"tess-shell\0saver\0DP-1\0", SAVER, "DP-1"));
        assert!(!does(b"/usr/bin/tess-shell\0dim\0DP-10\0", DIM, "DP-1"));
        assert!(!does(b"/usr/bin/tess-shell\0", DIM, "DP-1"));
        assert!(!does(b"vim\0dim\0", DIM, "DP-1"));
    }

    #[test]
    fn monitor_names_cannot_break_out_of_the_lua() {
        assert!(dim("DP-1\" })").is_err() && saver("DP-1; ls").is_err());
        assert!(end(SAVER, "../x").is_err() && switch("", true).is_err());
        assert_eq!(
            power("DP-1", "disable"),
            r#"hl.dsp.dpms({ action = "disable", monitor = "DP-1" })"#
        );
    }
}
