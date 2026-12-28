//! `tess-greeter session [id]`, what a desktop session runs in. It starts the compositor of the
//! session, and another one when Settings asked for that, without a new login. A compositor of
//! TessOS that fails ends the session, and the login screen has Hyprland chosen then.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use crate::accounts::{self, Session};

pub(crate) const HYPRLAND: &str = "hyprland";
const TESS: &str = "tess-compositor";
/// Tells the login screen which session failed. The two are different users.
const FAILED: &str = "/tmp/tess-session-failed";

/// Whether this program starts the session, so that its compositor can be changed.
pub(crate) fn is_ours(id: &str) -> bool {
    [HYPRLAND, TESS].contains(&id)
}

/// What the owner used last, for a login without a login screen.
fn choice() -> Option<PathBuf> {
    let var = |name| std::env::var_os(name).filter(|value| !value.is_empty());
    let state = var("XDG_STATE_HOME").map(PathBuf::from);
    let state = state.or_else(|| Some(PathBuf::from(var("HOME")?).join(".local/state")))?;
    Some(state.join("tessos/session"))
}

/// Where Settings writes the session to go on with.
fn next() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("tess-session-next"))
}

fn read(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let id = text.trim();
    is_ours(id).then(|| id.to_owned())
}

fn write(path: &Path, id: &str) {
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    if let Err(e) = std::fs::write(path, format!("{id}\n")) {
        eprintln!("tess-greeter: can't write {}: {e}", path.display());
    }
}

/// Which session comes after `id` ended, and whether `id` failed.
fn after(id: &str, ended_well: bool, asked: Option<String>) -> (Option<String>, bool) {
    match asked {
        // It was asked to end, however it did that.
        Some(asked) => (Some(asked), false),
        None => (None, id == TESS && !ended_well),
    }
}

pub(crate) fn run(id: Option<&str>) -> ExitCode {
    let (choice, next) = (choice(), next());
    let mut id = id
        .filter(|id| is_ours(id))
        .map(str::to_owned)
        .or_else(|| read(choice.as_deref()?))
        .unwrap_or_else(|| HYPRLAND.into());
    loop {
        let sessions = accounts::sessions();
        let session = accounts::pick(&sessions, &id);
        id.clone_from(&session.id);
        if let Some(choice) = &choice {
            write(choice, &id);
        }
        if let Some(next) = &next {
            let _ = std::fs::remove_file(next);
        }
        let ended_well = start(&session);
        let asked = next.as_deref().and_then(read);
        let (then, failed) = after(&id, ended_well, asked);
        if failed {
            if let Some(choice) = &choice {
                write(choice, HYPRLAND);
            }
            write(Path::new(FAILED), &id);
        }
        let Some(then) = then else {
            return if ended_well {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        };
        clear();
        id = then;
    }
}

/// Runs the compositor of a session until it ends. Whether it ended well.
fn start(session: &Session) -> bool {
    let mut words = session.command.split_whitespace();
    let Some(program) = words.next() else {
        return false;
    };
    let mut command = Command::new(program);
    command.args(words).env("TESS_SESSION", "1");
    for (name, value) in session
        .environment()
        .iter()
        .filter_map(|e| e.split_once('='))
    {
        command.env(name, value);
    }
    // Of the compositor before this one.
    for name in ["WAYLAND_DISPLAY", "DISPLAY", "HYPRLAND_INSTANCE_SIGNATURE"] {
        command.env_remove(name);
    }
    if session.id == TESS
        && let Some(log) = choice().map(|path| path.with_file_name("tess-compositor.log"))
        && let Ok(log) = File::create(log)
        && let Ok(both) = log.try_clone()
    {
        command.stdout(log).stderr(both);
    }
    match command.stdin(Stdio::null()).status() {
        Ok(status) => status.success(),
        Err(e) => {
            eprintln!("tess-greeter: can't start {program}: {e}");
            false
        }
    }
}

/// Ends what is left of a session, since the next one starts everything itself.
fn clear() {
    let run = |program: &str, args: &[&str]| {
        let done = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .status();
        drop(done);
    };
    run(
        "systemctl",
        &[
            "--user",
            "stop",
            "graphical-session.target",
            "xdg-desktop-portal*",
        ],
    );
    let own = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    let Some(scope) = own.lines().find_map(|line| line.strip_prefix("0::")) else {
        return;
    };
    // Only a login of its own, never a whole system that has no scopes.
    if !scope.ends_with(".scope") {
        return;
    }
    let list = format!("/sys/fs/cgroup{scope}/cgroup.procs");
    let left = |signal: &str| {
        let all = std::fs::read_to_string(&list).unwrap_or_default();
        let above = ancestors(std::process::id(), parent);
        let left: Vec<&str> = all
            .lines()
            .filter(|pid| pid.parse().is_ok_and(|pid| !above.contains(&pid)))
            .collect();
        if !left.is_empty() {
            let mut args = vec![signal, "--"];
            args.extend(&left);
            run("kill", &args);
        }
        left.is_empty()
    };
    for _ in 0..20 {
        if left("-TERM") {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    left("-KILL");
}

fn parent(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name before it may hold anything, a `)` too.
    let (_, rest) = stat.rsplit_once(") ")?;
    rest.split_whitespace().nth(1)?.parse().ok()
}

/// A process and those that started it.
fn ancestors(pid: u32, parent: impl Fn(u32) -> Option<u32>) -> Vec<u32> {
    std::iter::successors(Some(pid), |pid| parent(*pid).filter(|pid| *pid > 1)).collect()
}

/// The session that failed since the last login, if one did.
pub(crate) fn failed(last_login: &Path) -> Option<String> {
    let time = |path: &Path| std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let failed = time(Path::new(FAILED))?;
    let since = time(last_login).is_none_or(|login| login < failed);
    read(Path::new(FAILED)).filter(|_| since)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_ends_the_session_and_a_switch_goes_on() {
        let to = |id: &str| Some(id.to_owned());
        assert_eq!(after(TESS, false, None), (None, true));
        assert_eq!(after(TESS, true, None), (None, false));
        assert_eq!(after(TESS, false, to(HYPRLAND)), (to(HYPRLAND), false));
        assert_eq!(after(HYPRLAND, true, to(TESS)), (to(TESS), false));
        // Hyprland's own starter handles its crashes.
        assert_eq!(after(HYPRLAND, false, None), (None, false));
    }

    #[test]
    fn those_that_started_the_session_are_left_alone() {
        let parent = |pid| {
            [(9, 7), (7, 4), (4, 1)]
                .iter()
                .find(|(p, _)| *p == pid)
                .map(|(_, p)| *p)
        };
        assert_eq!(ancestors(9, parent), [9, 7, 4]);
        assert!(!is_ours("gnome") && is_ours(HYPRLAND));
    }
}
