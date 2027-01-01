//! When the computer locks, turns its displays off and sleeps while nobody uses it. Hypridle does
//! it; its config is the owner's file, or the one the package ships when there is none.

use std::ffi::OsStr;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use tess_ui::oled::{Oled, is_connector};

/// The config the package ships.
pub const SYSTEM: &str = "/etc/tessos/hypridle.conf";

const DISPLAYS_OFF: &str = "tess-shell displays-off";
/// What configs of older versions run instead, which also ends a screen saver the owner started.
const OLD_DISPLAYS_OFF: &str = "hyprctl dispatch 'hl.dsp.dpms({ action = \"disable\" })'";
const DISPLAYS_ON: &str = "hyprctl dispatch 'hl.dsp.dpms({ action = \"enable\" })'";

/// Seconds without input before each happens; 0 is never.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Times {
    pub lock: u32,
    pub displays: u32,
    /// Suspends only while the computer runs on its battery.
    pub battery: u32,
    pub suspend: u32,
}

impl Default for Times {
    fn default() -> Times {
        Times {
            lock: 300,
            displays: 600,
            battery: 900,
            suspend: 0,
        }
    }
}

/// The owner's own config.
pub fn user_file(home: &Path) -> PathBuf {
    home.join(".config/tessos/hypridle.conf")
}

/// The value of `key` in a listener.
fn value<'a>(listener: &'a str, key: &str) -> Option<&'a str> {
    listener
        .lines()
        .filter_map(|line| line.split_once('='))
        .find(|(k, _)| k.trim() == key)
        .map(|(_, value)| value.trim())
}

/// The text outside the listeners, and each listener.
fn split(text: &str) -> (String, Vec<String>) {
    let (mut rest, mut listeners) = (String::new(), Vec::new());
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if !line.trim_start().starts_with("listener") {
            rest += line;
            rest.push('\n');
            continue;
        }
        let mut listener = format!("{line}\n");
        for line in lines.by_ref() {
            listener += line;
            listener.push('\n');
            if line.trim() == "}" {
                break;
            }
        }
        listeners.push(listener);
    }
    (rest, listeners)
}

impl Times {
    fn slot(&mut self, listener: &str) -> Option<&mut u32> {
        match value(listener, "on-timeout")? {
            "tess-shell lock" => Some(&mut self.lock),
            "tess-shell suspend-on-battery" => Some(&mut self.battery),
            "tess-shell suspend" => Some(&mut self.suspend),
            DISPLAYS_OFF | OLD_DISPLAYS_OFF => Some(&mut self.displays),
            _ => None,
        }
    }

    /// The times a Hypridle config sets.
    pub fn parse(text: &str) -> Times {
        let mut times = Times {
            lock: 0,
            displays: 0,
            battery: 0,
            suspend: 0,
        };
        for listener in split(text).1 {
            let seconds = value(&listener, "timeout").and_then(|v| v.parse().ok());
            if let (Some(slot), Some(seconds)) = (times.slot(&listener), seconds) {
                *slot = seconds;
            }
        }
        times
    }

    /// The Hypridle config `text` with these times. Listeners that do something else stay.
    pub fn set_in(mut self, text: &str) -> String {
        let (rest, listeners) = split(text);
        let mut parts = vec![rest.trim_end().to_owned()];
        for (seconds, command, resume) in [
            (self.lock, "tess-shell lock", None),
            (self.displays, DISPLAYS_OFF, Some(DISPLAYS_ON)),
            (self.battery, "tess-shell suspend-on-battery", None),
            (self.suspend, "tess-shell suspend", None),
        ] {
            if seconds == 0 {
                continue;
            }
            let resume = resume.map_or(String::new(), |r| format!("    on-resume = {r}\n"));
            parts.push(format!(
                "listener {{\n    timeout = {seconds}\n    on-timeout = {command}\n{resume}}}"
            ));
        }
        for listener in listeners {
            if self.slot(&listener).is_none() {
                parts.push(listener.trim_end().to_owned());
            }
        }
        parts.join("\n\n") + "\n"
    }
}

const DIM: &str = "tess-shell dim ";
const SAVER: &str = "tess-shell saver ";
const STANDBY: &str = "tess-shell standby ";

/// The config in use: the owner's, or the one the package ships.
pub fn read(home: &Path) -> Result<String, String> {
    let own = user_file(home);
    let path = if own.is_file() { own } else { SYSTEM.into() };
    std::fs::read_to_string(&path).map_err(|e| format!("can't read {}: {e}", path.display()))
}

/// The Hypridle config `text` with the idle times of the OLED monitors. The other listeners stay.
pub fn set_monitors(text: &str, oled: &Oled) -> String {
    let (rest, listeners) = split(text);
    let mut parts = vec![rest.trim_end().to_owned()];
    parts.extend(listeners.iter().filter_map(|listener| {
        let command = value(listener, "on-timeout").unwrap_or_default();
        let ours = [DIM, SAVER, STANDBY].iter().any(|c| command.starts_with(c));
        (!ours).then(|| listener.trim_end().to_owned())
    }));
    for (monitor, protection) in &oled.monitors {
        let standby = protection.standby;
        // A monitor that is off by then has nothing to show.
        let seen = standby == 0 || protection.saver < standby;
        let saver = if seen { protection.saver } else { 0 };
        for (seconds, command, resume) in [
            (protection.idle_dim, DIM, "undim"),
            (saver, SAVER, "unsaver"),
            (standby, STANDBY, "wake"),
        ] {
            if seconds > 0 && is_connector(monitor) {
                parts.push(format!(
                    "listener {{\n    timeout = {seconds}\n    on-timeout = {command}{monitor}\n    \
                     on-resume = tess-shell {resume} {monitor}\n}}"
                ));
            }
        }
    }
    parts.join("\n\n") + "\n"
}

/// Has the owner's config run [`DISPLAYS_OFF`].
fn renew(own: &Path) -> io::Result<()> {
    let text = std::fs::read_to_string(own)?;
    let new = text.replace(OLD_DISPLAYS_OFF, DISPLAYS_OFF);
    if new == text {
        return Ok(());
    }
    g1::fs::write_atomic(own, new.as_bytes()).map_err(io::Error::other)
}

/// What tells one session's programs from another's.
const SESSION: [&str; 2] = ["XDG_RUNTIME_DIR", "WAYLAND_DISPLAY"];

/// Whether a process with this `/proc/<pid>/environ` is in the session with these [`SESSION`] values.
fn in_session(environ: &[u8], session: &[Option<&OsStr>; 2]) -> bool {
    SESSION.iter().zip(session).all(|(name, want)| {
        let value = environ.split(|b| *b == 0).find_map(|entry| {
            let value = entry.strip_prefix(name.as_bytes())?;
            value.strip_prefix(b"=")
        });
        value == want.map(OsStrExt::as_bytes)
    })
}

/// The processes called `name` in that session. Those of other users can't be read.
fn running(name: &str, session: &[Option<&OsStr>; 2]) -> io::Result<Vec<u32>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir("/proc")? {
        let entry = entry?;
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse().ok()) else {
            continue;
        };
        let read = |file| std::fs::read(entry.path().join(file)).unwrap_or_default();
        if read("comm").strip_suffix(b"\n") == Some(name.as_bytes())
            && in_session(&read("environ"), session)
        {
            found.push(pid);
        }
    }
    Ok(found)
}

/// Becomes Hypridle, in place of one that runs already in this session. Returns only if that fails.
/// A compositor inside the session, as one under test, starts its own and leaves the session's alone.
pub fn start(home: &Path) -> io::Error {
    let own = user_file(home);
    // The old command works too, so a file that can't be written is no reason to stay without.
    drop(renew(&own));
    let config = if own.is_file() { own } else { SYSTEM.into() };
    let values = SESSION.map(std::env::var_os);
    let session = [values[0].as_deref(), values[1].as_deref()];
    // Two of them would both answer the lock and idle events.
    for _ in 0..40 {
        let found = match running("hypridle", &session) {
            Ok(found) if !found.is_empty() => found,
            Ok(_) => break,
            Err(e) => return e,
        };
        let pids = found.iter().map(u32::to_string);
        // Fails for one that has ended since it was found.
        drop(Command::new("kill").args(pids).status());
        std::thread::sleep(Duration::from_millis(50));
    }
    Command::new("hypridle").arg("-c").arg(config).exec()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIPPED: &str = include_str!("../files/hypridle.conf");

    #[test]
    fn only_processes_of_this_session_are_replaced() {
        let runtime = std::env::temp_dir().join(format!("tess-session-{}", std::process::id()));
        let spawn = |runtime: &Path, display: &str| {
            Command::new("sleep")
                .arg("60")
                .env("XDG_RUNTIME_DIR", runtime)
                .env("WAYLAND_DISPLAY", display)
                .spawn()
                .expect("sleep")
        };
        // A compositor under test has a runtime folder of its own, a nested one another display.
        let mut children = [
            spawn(&runtime, "wayland-1"),
            spawn(&runtime, "wayland-2"),
            spawn(&runtime.join("nested"), "wayland-1"),
        ];
        let session = [Some(runtime.as_os_str()), Some(OsStr::new("wayland-1"))];
        let found = running("sleep", &session);
        for child in &mut children {
            child.kill().expect("end");
            child.wait().expect("ended");
        }
        assert_eq!(found.expect("processes"), [children[0].id()]);
        assert!(!in_session(b"WAYLAND_DISPLAY=wayland-1\0", &session));
        assert!(in_session(b"A=1\0", &[None, None]));
    }

    #[test]
    fn the_shipped_config_has_the_default_times() {
        assert_eq!(Times::parse(SHIPPED), Times::default());
        assert_eq!(Times::default().set_in(SHIPPED), SHIPPED);
    }

    #[test]
    fn an_older_config_gets_the_command_that_spares_the_screen_saver() {
        let old = SHIPPED.replace(DISPLAYS_OFF, OLD_DISPLAYS_OFF);
        assert_ne!(old, SHIPPED);
        assert_eq!(Times::parse(&old), Times::default());
        assert_eq!(Times::default().set_in(&old), SHIPPED);
        let own = std::env::temp_dir().join(format!("tess-idle-{}", std::process::id()));
        std::fs::write(&own, &old).expect("write");
        renew(&own).expect("renew");
        assert_eq!(std::fs::read_to_string(&own).expect("read"), SHIPPED);
        std::fs::remove_file(&own).expect("remove");
        assert!(renew(&own).is_err());
    }

    #[test]
    fn oled_monitors_have_times_of_their_own() {
        use tess_ui::oled::Preset;
        let mut oled = Oled::default();
        oled.monitors
            .insert("DP-1".into(), Preset::Protective.protection());
        oled.monitors
            .insert("DP-2".into(), Preset::Off.protection());
        let set = set_monitors(SHIPPED, &oled);
        assert!(set.contains(
            "    timeout = 120\n    on-timeout = tess-shell dim DP-1\n    on-resume = tess-shell undim DP-1\n"
        ));
        assert!(set.contains("on-timeout = tess-shell standby DP-1\n"));
        assert!(!set.contains("DP-2"));
        assert_eq!(set_monitors(&set, &oled), set);
        // The Power page keeps them, and they keep its times.
        assert_eq!(Times::parse(&set), Times::default());
        let later = Times {
            lock: 900,
            ..Times::default()
        };
        assert!(later.set_in(&set).contains("tess-shell dim DP-1"));
        assert_eq!(set_monitors(&set, &Oled::default()), SHIPPED);
    }

    #[test]
    fn the_screen_saver_starts_only_before_the_monitor_turns_off() {
        let config = |saver, standby| {
            let mut oled = Oled::default();
            let protection = tess_ui::oled::Protection {
                saver,
                standby,
                ..Default::default()
            };
            oled.monitors.insert("DP-1".into(), protection);
            set_monitors(SHIPPED, &oled)
        };
        let listener = "    timeout = 240\n    on-timeout = tess-shell saver DP-1\n    on-resume = tess-shell unsaver DP-1\n";
        assert!(config(240, 0).contains(listener));
        assert!(config(240, 600).contains(listener));
        assert!(!config(600, 600).contains("saver"));
        assert_eq!(set_monitors(&config(240, 0), &Oled::default()), SHIPPED);
    }

    #[test]
    fn times_change_and_the_rest_of_the_config_stays() {
        let own = "listener {\n    timeout = 60\n    on-timeout = dim\n}\n";
        let text = format!("{SHIPPED}\n{own}");
        let times = Times {
            lock: 0,
            displays: 120,
            battery: 600,
            suspend: 1800,
        };
        let set = times.set_in(&text);
        assert_eq!(Times::parse(&set), times);
        assert!(set.contains("before_sleep_cmd = tess-shell lock"));
        assert!(set.contains(own));
        assert!(!set.contains("on-timeout = tess-shell lock"));
        assert_eq!(times.set_in(&set), set);
        let back = Times::default().set_in(&set);
        assert_eq!(Times::parse(&back), Times::default());
    }
}
