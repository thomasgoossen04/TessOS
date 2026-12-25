//! An idle OLED monitor: `tess-shell dim` darkens it, `saver` shows the screen saver, `standby` turns
//! it off, and `undim`, `unsaver` and `wake` undo that. Hypridle runs them, so programs that
//! hold off idling hold these off too. `saver` without a monitor shows it on all of them at once.

use g1::fs::{FileLock, write_atomic};
use g1::gpu::{Anchor, KeyboardInteractivity, Layer, Margin, Monitors};
use g1::ui::{Color, Cursor, Cx, Element, View, div};
use std::path::{Path, PathBuf};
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

/// The config of a Hypridle that ends the screen saver on every monitor with the first input after
/// a second without any, on the lock screen too. Programs that hold off idling don't matter to it,
/// as the owner asked for the screen saver.
const UNTIL_INPUT: &str = "general {
    inhibit_sleep = 0
}

listener {
    timeout = 1
    on-timeout = true
    on-resume = tess-shell unsaver
    ignore_inhibit = true
}
";

fn everywhere() -> Result<PathBuf, String> {
    crate::lock::runtime("saver-everywhere")
}

/// Shows the screen saver on every monitor until there is input.
pub(crate) fn saver_everywhere() -> Result<(), String> {
    let path = everywhere()?;
    let guard =
        FileLock::try_exclusive(path.with_added_extension("lock")).map_err(|e| e.to_string())?;
    let Some(_guard) = guard else {
        return Ok(());
    };
    let monitors = Monitors::open().map_err(|e| format!("can't list the monitors: {e}"))?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let config = path.with_added_extension("conf");
    write_atomic(&config, UNTIL_INPUT.as_bytes()).map_err(|e| e.to_string())?;
    let mut watch = Command::new("hypridle")
        .arg("--quiet")
        .arg("-c")
        .arg(&config)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("can't run hypridle: {e}"))?;
    let mut savers = Vec::new();
    let mut result =
        write_atomic(&path, watch.id().to_string().as_bytes()).map_err(|e| e.to_string());
    if result.is_ok() {
        for monitor in monitors.list() {
            match Command::new(&exe).args([SAVER, &monitor.name]).spawn() {
                Ok(saver) => savers.push(saver),
                Err(e) => result = Err(format!("can't start the screen saver: {e}")),
            }
        }
    }
    if savers.is_empty() {
        let _ = watch.kill();
    }
    // Whatever ends it, no screen saver may stay without something that notices input.
    let _ = watch.wait();
    for mut saver in savers {
        let _ = saver.kill();
        let _ = saver.wait();
    }
    let _ = std::fs::remove_file(&path);
    result
}

/// Whether this `/proc/<pid>/cmdline` is the Hypridle that watches for input with `config`.
fn watches(cmdline: &[u8], config: &Path) -> bool {
    let config = config.as_os_str().as_encoded_bytes();
    cmdline.starts_with(b"hypridle\0") && cmdline.split(|b| *b == 0).any(|arg| arg == config)
}

/// The Hypridle that waits for input while [`saver_everywhere`] shows the screen saver.
fn watch_of_everywhere() -> Result<Option<u32>, String> {
    let path = everywhere()?;
    let config = path.with_added_extension("conf");
    let pid = std::fs::read_to_string(&path).unwrap_or_default();
    Ok(pid.trim().parse().ok().filter(|pid: &u32| {
        std::fs::read(format!("/proc/{pid}/cmdline"))
            .is_ok_and(|cmdline| watches(&cmdline, &config))
    }))
}

/// Ends the screen saver that [`saver_everywhere`] shows, if it does.
pub(crate) fn end_everywhere() -> Result<(), String> {
    match watch_of_everywhere()? {
        Some(pid) => finish(Command::new("kill").arg(pid.to_string())),
        None => Ok(()),
    }
}

/// Whether the owner had the screen saver shown on every monitor. It then stays until there is
/// input: nothing that idling does may cover it or turn a monitor off.
pub(crate) fn kept_on() -> bool {
    watch_of_everywhere().is_ok_and(|watch| watch.is_some())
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

/// Turns all monitors off.
pub(crate) fn displays_off() -> Result<(), String> {
    let off = "hl.dsp.dpms({ action = \"disable\" })";
    finish(Command::new("hyprctl").args(["dispatch", off]))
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
    fn only_the_watch_of_the_screen_saver_is_ended() {
        let config = Path::new("/run/user/1000/tess-saver-everywhere-wayland-1.conf");
        let own = b"hypridle\0--quiet\0-c\0/run/user/1000/tess-saver-everywhere-wayland-1.conf\0";
        assert!(watches(own, config));
        assert!(!watches(
            b"hypridle\0-c\0/etc/tessos/hypridle.conf\0",
            config
        ));
        assert!(!watches(
            b"vim\0/run/user/1000/tess-saver-everywhere-wayland-1.conf\0",
            config
        ));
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
