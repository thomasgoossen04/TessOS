//! Hyprlock uses the owner's palette. A menu suspend waits for Hypridle's lock event.

use g1::dbus::{Connection, Kind, Value};
use g1::fs::{FileLock, write_atomic};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::time::{Duration, Instant};
use tess_plugins::Owner;
use tess_ui::Appearance;

const FALLBACK: &str = "/usr/share/tessos/hyprlock.conf";
const TEMPLATE: &str = include_str!("../files/hyprlock.conf");
/// The name of the locker's messages in the journal.
const JOURNAL: &str = "tess-lock";
/// `systemd-cat` becomes the command after it, with its output in the journal: a shortcut and
/// Hypridle throw it away.
const SYSTEMD_CAT: &[&str] = &["/usr/bin/systemd-cat"];
const ENV: &[&str] = &["/usr/bin/env"];
const LOCK_ARGS: &[&str] = &[
    "--block-signal=USR1",
    "/usr/bin/hyprlock",
    "--grace",
    "0",
    "--config",
];

/// What the plugins that are on add to the lock screen: the `hyprlock.conf` in their folders.
fn added(owner: &Owner) -> String {
    owner
        .enabled()
        .iter()
        .filter_map(|id| std::fs::read_to_string(owner.plugins.join(id).join("hyprlock.conf")).ok())
        .map(|part| format!("\n{part}"))
        .collect()
}

fn config(look: Appearance) -> String {
    let c = look.theme().colors();
    let mut text = String::new();
    for (name, color) in [
        ("canvas", c.canvas),
        ("text", c.text),
        ("accent", c.accent),
        ("field", c.field),
        ("danger", c.danger),
    ] {
        let hex = color.with_alpha(1.).to_hex();
        text.push_str(&format!("${name} = rgb({})\n", &hex[1..]));
    }
    text.push_str(TEMPLATE.split_once("\n\n").expect("palette").1);
    text
}

pub(crate) fn runtime(name: &str) -> Result<PathBuf, String> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    Ok(Path::new(&dir).join(format!("tess-{name}-{display}")))
}

pub(crate) fn lock() -> Result<(), String> {
    let Some(_guard) = FileLock::try_exclusive(runtime("lock")?).map_err(|e| e.to_string())? else {
        return Ok(());
    };
    // Plugins such as the one for passwords lock along. They don't hold up the lock screen.
    drop(Command::new("/usr/bin/tess-plugins").arg("lock").spawn());
    let path = runtime("hyprlock")?;
    let mut text = config(Appearance::load());
    if let Some(home) = std::env::var_os("HOME") {
        text.push_str(&added(&Owner::new(Path::new(&home))));
    }
    let file = if write_atomic(&path, text.as_bytes()).is_ok() {
        path
    } else {
        PathBuf::from(FALLBACK)
    };
    let status = hyprlock(SYSTEMD_CAT, ENV, &file)
        .map_err(|e| report(format!("can't start Hyprlock: {e}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(report(format!("Hyprlock failed: {status}")))
    }
}

fn command(words: &[&str]) -> Command {
    let mut command = Command::new(words[0]);
    command.args(&words[1..]);
    command
}

/// Runs Hyprlock until it ends, with its output in the journal, and without that when the journal
/// is what fails: locking must not depend on it. A Hyprlock that failed with a working journal is
/// not run again, as it may have unlocked first, and the owner would be locked out once more.
fn hyprlock(journal: &[&str], env: &[&str], config: &Path) -> io::Result<ExitStatus> {
    let logged = || {
        let mut logged = command(journal);
        logged.args(["--identifier", JOURNAL]);
        logged
    };
    let status = logged().args(env).args(LOCK_ARGS).arg(config).status();
    if status.as_ref().is_ok_and(ExitStatus::success)
        || logged().arg("true").status().is_ok_and(|s| s.success())
    {
        return status;
    }
    command(env).args(LOCK_ARGS).arg(config).status()
}

/// Puts a failure to lock in the journal, and gives it back.
fn report(problem: String) -> String {
    let child = Command::new("/usr/bin/systemd-cat")
        .args(["--identifier", JOURNAL, "--priority", "err", "echo"])
        .arg(&problem)
        .status();
    // There is nowhere else to say it.
    drop(child);
    problem
}

fn run(program: &str, action: &str) -> Result<(), String> {
    let status = Command::new(program)
        .arg(action)
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} {action} failed: {status}"))
    }
}

const SCREENSAVER: &str = "org.freedesktop.ScreenSaver";
const PATH: &str = "/org/freedesktop/ScreenSaver";

fn active(bus: &mut Connection) -> Result<bool, String> {
    let reply = bus
        .call(SCREENSAVER, PATH, SCREENSAVER, "GetActive", &[])
        .map_err(|e| format!("Cannot verify the lock: {e}"))?;
    match reply.as_slice() {
        [Value::Bool(locked)] => Ok(*locked),
        _ => Err("Invalid lock status".into()),
    }
}

fn lock_before_suspend(
    bus: &mut Connection,
    timeout: Duration,
    request: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    bus.call_timeout = Duration::from_secs(2);
    bus.add_match(&format!("type='signal',sender='{SCREENSAVER}',path='{PATH}',interface='{SCREENSAVER}',member='ActiveChanged'"))
        .map_err(|e| e.to_string())?;
    request()?;
    let end = Instant::now() + timeout;
    if active(bus)? {
        return Ok(());
    }
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        let Ok(msg) = bus.receive_timeout(left) else {
            break;
        };
        if msg.kind == Kind::Signal
            && msg.interface == SCREENSAVER
            && msg.member == "ActiveChanged"
            && msg.body == [Value::Bool(true)]
            && active(bus)?
        {
            return Ok(());
        }
    }
    Err("No lock confirmation. Suspend cancelled.".into())
}

pub(crate) fn suspend() -> Result<(), String> {
    let mut bus = Connection::session().map_err(|e| e.to_string())?;
    lock_before_suspend(&mut bus, Duration::from_secs(8), || {
        run("loginctl", "lock-session")
    })?;
    run("systemctl", "suspend")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_palettes_require_the_account_password() {
        let themed = config(Appearance::default());
        for text in [TEMPLATE, &themed] {
            assert!(text.contains("pam:enabled = true"));
            assert!(text.contains("pam:module = tess-lock"));
            assert!(text.contains("fingerprint:enabled = false"));
            assert!(text.contains("ignore_empty_input = true"));
            assert!(text.contains("input-field {"));
            assert_eq!(text.matches(" = rgb(").count(), 5);
        }
        let pam = include_str!("../files/tess-lock.pam");
        assert!(pam.lines().any(|line| line == "auth required pam_unix.so"));
        assert!(!pam.contains("nullok"));
        assert!(LOCK_ARGS.contains(&"--block-signal=USR1"));
        assert!(LOCK_ARGS.windows(2).any(|a| a == ["--grace", "0"]));
    }

    #[test]
    fn the_journal_is_not_needed_to_lock() {
        let runs = std::env::temp_dir().join(format!("tess-locker-{}", std::process::id()));
        let path = runs.to_str().expect("path");
        let working = ["sh", "-c", r#"shift 2; exec "$@""#, "sh"];
        let down = ["sh", "-c", "exit 1", "sh"];
        let missing = ["/nonexistent/systemd-cat"];
        // Stands for `env` and Hyprlock: notes that it ran, and ends with `code`.
        let run = |journal: &[&str], code: i32| {
            std::fs::write(&runs, "").expect("scratch");
            let script = format!(r#"echo run >> "$0"; exit {code}"#);
            let locker = ["sh", "-c", &script, path];
            let status = hyprlock(journal, &locker, Path::new("config")).expect("run");
            let count = std::fs::read_to_string(&runs)
                .expect("runs")
                .lines()
                .count();
            (status.code(), count)
        };
        assert_eq!(run(&working, 0), (Some(0), 1));
        assert_eq!(run(&working, 3), (Some(3), 1));
        assert_eq!(run(&down, 0), (Some(0), 1));
        assert_eq!(run(&down, 3), (Some(3), 1));
        assert_eq!(run(&missing, 0), (Some(0), 1));
        std::fs::remove_file(runs).expect("remove scratch");
    }

    #[test]
    fn plugins_that_are_on_add_to_the_lock_screen() {
        let dir = std::env::temp_dir().join(format!("tess-lock-{}", std::process::id()));
        let owner = Owner {
            home: dir.join("home"),
            plugins: dir.join("plugins"),
        };
        for id in ["music", "other"] {
            let plugin = owner.plugins.join(id);
            std::fs::create_dir_all(&plugin).expect("scratch");
            let text = format!("label {{ text = {id} }}\n");
            std::fs::write(plugin.join("hyprlock.conf"), text).expect("part");
        }
        let list = owner.home.join(".config/tessos/plugins.conf");
        std::fs::create_dir_all(list.parent().expect("folder")).expect("scratch");
        std::fs::write(list, "gone\nmusic\n").expect("list");
        assert_eq!(added(&owner), "\nlabel { text = music }\n");
        std::fs::remove_dir_all(dir).expect("remove scratch");
    }

    #[test]
    fn idle_locks_before_powering_down_the_displays() {
        let idle = include_str!("../files/hypridle.conf");
        assert!(idle.contains("inhibit_sleep = 3"));
        assert!(idle.contains("before_sleep_cmd = tess-shell lock"));
        assert!(idle.contains("lock_cmd = tess-shell lock"));
        assert!(!idle.contains("unlock_cmd"));
        let listeners: Vec<_> = idle.split("listener {").skip(1).collect();
        assert_eq!(listeners.len(), 3);
        assert!(listeners[0].contains("timeout = 300"));
        assert!(listeners[0].contains("on-timeout = tess-shell lock"));
        assert!(listeners[1].contains("timeout = 600"));
        assert!(listeners[1].contains("on-timeout = tess-shell displays-off"));
        assert!(
            listeners[1]
                .contains(r#"on-resume = hyprctl dispatch 'hl.dsp.dpms({ action = "enable" })'"#)
        );
        assert!(listeners[2].contains("timeout = 900"));
        assert!(listeners[2].contains("on-timeout = tess-shell suspend-on-battery"));
    }

    #[test]
    #[ignore = "requires dbus-run-session"]
    fn suspend_requires_confirmation_on_a_private_bus() {
        if std::env::var_os("TESS_LOCK_TEST_BUS").is_none() {
            let status = Command::new("dbus-run-session")
                .arg("--")
                .arg(std::env::current_exe().expect("test binary"))
                .args([
                    "--ignored",
                    "--exact",
                    "lock::tests::suspend_requires_confirmation_on_a_private_bus",
                ])
                .env("TESS_LOCK_TEST_BUS", "1")
                .status()
                .expect("private session");
            assert!(status.success());
            return;
        }

        let mut service = Connection::session().expect("service");
        service.request_name(SCREENSAVER).expect("own name");
        let server = std::thread::spawn(move || {
            for (locked, signal) in [(false, false), (false, true), (true, false)] {
                loop {
                    let msg = service
                        .receive_timeout(Duration::from_secs(3))
                        .expect("query");
                    if msg.kind != Kind::Call {
                        continue;
                    }
                    assert_eq!(msg.path, PATH);
                    assert_eq!(msg.member, "GetActive");
                    service.reply(&msg, &[Value::Bool(locked)]).expect("reply");
                    if signal {
                        service
                            .signal(PATH, SCREENSAVER, "ActiveChanged", &[Value::Bool(true)])
                            .expect("signal");
                    }
                    break;
                }
            }
        });
        let mut bus = Connection::session().expect("client");
        assert!(lock_before_suspend(&mut bus, Duration::ZERO, || Ok(())).is_err());
        assert!(lock_before_suspend(&mut bus, Duration::from_secs(2), || Ok(())).is_ok());
        server.join().expect("server");
    }
}
