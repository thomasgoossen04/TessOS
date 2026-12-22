//! An idle OLED monitor: `tess-shell dim` darkens it, `standby` turns it off, and `undim` and `wake`
//! undo that. Hypridle runs them, so programs that hold off idling hold these off too.

use g1::fs::{FileLock, write_atomic};
use g1::gpu::{Anchor, KeyboardInteractivity, Layer, Margin};
use g1::ui::{Color, Cx, Element, View, div};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;
use tess_ui::oled::is_connector;

/// How much black lies over the monitor.
const DARK: f32 = 0.75;

struct Shade;

impl View for Shade {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let dark = cx.appear("shade") * DARK;
        div()
            .full_size()
            .background(Color::BLACK.with_alpha(dark.clamp(0.0, DARK)))
    }
}

fn check(monitor: &str) -> Result<(), String> {
    is_connector(monitor)
        .then_some(())
        .ok_or_else(|| format!("`{monitor}` is no monitor"))
}

fn state(monitor: &str) -> Result<PathBuf, String> {
    crate::lock::runtime(&format!("dim-{monitor}"))
}

pub(crate) fn dim(monitor: &str) -> Result<(), String> {
    check(monitor)?;
    let path = state(monitor)?;
    let Some(_guard) =
        FileLock::try_exclusive(path.with_added_extension("lock")).map_err(|e| e.to_string())?
    else {
        return Ok(());
    };
    write_atomic(&path, std::process::id().to_string().as_bytes()).map_err(|e| e.to_string())?;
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

/// Whether a process with this `/proc/<pid>/cmdline` darkens `monitor`.
fn darkens(cmdline: &[u8], monitor: &str) -> bool {
    let mut args = cmdline.split(|b| *b == 0).skip(1);
    args.next() == Some(b"dim") && args.next() == Some(monitor.as_bytes())
}

pub(crate) fn undim(monitor: &str) -> Result<(), String> {
    check(monitor)?;
    let path = state(monitor)?;
    // One that was started a moment ago may not have said which process it is.
    for _ in 0..10 {
        if let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(pid) = text.trim().parse::<u32>()
            && std::fs::read(format!("/proc/{pid}/cmdline"))
                .is_ok_and(|cmdline| darkens(&cmdline, monitor))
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
    fn only_the_shade_of_the_monitor_is_ended() {
        assert!(darkens(b"/usr/bin/tess-shell\0dim\0DP-1\0", "DP-1"));
        assert!(!darkens(b"/usr/bin/tess-shell\0dim\0DP-10\0", "DP-1"));
        assert!(!darkens(b"/usr/bin/tess-shell\0", "DP-1"));
        assert!(!darkens(b"vim\0dim\0", "DP-1"));
    }

    #[test]
    fn monitor_names_cannot_break_out_of_the_lua() {
        assert!(dim("DP-1\" })").is_err() && switch("", true).is_err());
        assert_eq!(
            power("DP-1", "disable"),
            r#"hl.dsp.dpms({ action = "disable", monitor = "DP-1" })"#
        );
    }
}
