//! `tess-greeter session [id]`, what a desktop session runs in. It starts the compositor of the
//! session, and another one when Settings asked for that, without a new login. A compositor of
//! TessOS that fails ends the session, and the login screen has Hyprland chosen then.
//!
//! One that hangs or shows nothing can't say so. The choice that is stored is therefore Hyprland
//! until the owner kept Tess Compositor in a window it shows, and at each later start until it has
//! run for a while and answers. A computer that is switched off before then starts Hyprland.

use std::fs::{File, Permissions};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::accounts::{self, Session};

pub(crate) const HYPRLAND: &str = "hyprland";
const TESS: &str = "tess-compositor";
/// The start of a file that tells the login screen, which is another user, which session failed.
/// The user's number follows.
const FAILED: &str = "tess-session-failed-";
/// How long Tess Compositor has to be kept, or to run if it was kept before.
const TRIAL: Duration = Duration::from_secs(60);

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

/// A file of this login. Settings writes the session to go on with in `tess-session-next`, and
/// `tess-session-keep` when the owner keeps Tess Compositor.
fn runtime(name: &str) -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join(name))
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
    // On the disk at once: the owner may cut the power next.
    let new = path.with_extension("new");
    let write = || {
        let mut file = File::create(&new)?;
        writeln!(file, "{id}")?;
        file.sync_all()?;
        std::fs::rename(&new, path)?;
        path.parent()
            .map_or(Ok(()), |folder| File::open(folder)?.sync_all())
    };
    if let Err(e) = write() {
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

/// What a compositor is told to start the apps that were open in the one before it. `apps` is
/// what Settings wrote: on each line a workspace, a tab and a shell command.
fn orders(apps: &str) -> Vec<String> {
    let text = |text: &str| {
        let mut quoted = String::from("\"");
        for c in text.chars() {
            match c {
                '"' | '\\' => quoted.extend(['\\', c]),
                c if c.is_control() => {}
                c => quoted.push(c),
            }
        }
        quoted + "\""
    };
    let order = |line: &str| {
        let (workspace, command) = line.split_once('\t')?;
        let workspace = text(&format!("{workspace} silent"));
        let command = text(command);
        Some(format!(
            "dispatch hl.dsp.exec_cmd({command}, {{ workspace = {workspace} }})"
        ))
    };
    apps.lines().filter_map(order).collect()
}

/// The folders of the compositors that run, each with the sockets of one.
fn instances() -> Vec<PathBuf> {
    let all = runtime("hypr").and_then(|folder| std::fs::read_dir(folder).ok());
    all.into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect()
}

fn ask(instance: &Path, request: &str) -> Option<String> {
    let mut stream = UnixStream::connect(instance.join(".socket.sock")).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    stream.write_all(request.as_bytes()).ok()?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).ok()?;
    Some(reply)
}

/// Gives `orders` to the compositor that starts now, once it answers. `before` are the ones that
/// were there already.
fn reopen(orders: Vec<String>, before: Vec<PathBuf>) {
    let wait = || std::thread::sleep(Duration::from_millis(250));
    let began = Instant::now();
    let new = loop {
        let new = instances().into_iter().find(|i| !before.contains(i));
        match new {
            Some(new) if ask(&new, "version").is_some() => break new,
            _ if began.elapsed() > Duration::from_secs(60) => return,
            _ => wait(),
        }
    };
    // After what the session starts by itself, which the apps look for.
    std::thread::sleep(Duration::from_secs(2));
    for order in orders {
        let _ = ask(&new, &order);
    }
}

pub(crate) fn run(id: Option<&str>) -> ExitCode {
    let (choice, next) = (choice(), runtime("tess-session-next"));
    let apps = runtime("tess-session-apps");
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
            write(choice, HYPRLAND);
        }
        if let Some(next) = &next {
            let _ = std::fs::remove_file(next);
        }
        if let Some(apps) = &apps
            && let Ok(open) = std::fs::read_to_string(apps)
        {
            let _ = std::fs::remove_file(apps);
            let (orders, before) = (orders(&open), instances());
            std::thread::spawn(move || reopen(orders, before));
        }
        let (ended_well, asked) = match start(&session, choice.as_deref()) {
            Ended::Itself(well) => (well, next.as_deref().and_then(read)),
            Ended::NotKept => (false, Some(HYPRLAND.to_owned())),
        };
        let (then, failed) = after(&id, ended_well, asked);
        if failed {
            if let Some(choice) = &choice {
                write(choice, HYPRLAND);
            }
            report(&std::env::temp_dir(), &id);
            // Helpers that outlive it would keep those of the next login from starting.
            clear();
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

enum Ended {
    /// By itself, and whether that went well.
    Itself(bool),
    /// Nobody kept it, so it was ended.
    NotKept,
}

/// Runs the compositor of a session until it ends.
fn start(session: &Session, choice: Option<&Path>) -> Ended {
    let mut words = session.command.split_whitespace();
    let Some(program) = words.next() else {
        return Ended::Itself(false);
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
    let kept_file = choice.map(|path| path.with_file_name("tess-compositor-kept"));
    let version = if session.id == TESS {
        version(program)
    } else {
        String::new()
    };
    let kept = kept_file
        .as_ref()
        .and_then(|file| std::fs::read_to_string(file).ok())
        .is_some_and(|kept| !version.is_empty() && kept.trim() == version);
    let keep = runtime("tess-session-keep");
    if let Some(keep) = &keep {
        let _ = std::fs::remove_file(keep);
    }
    command.env_remove("TESS_TRIAL");
    if session.id == TESS && !kept {
        let end = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            + TRIAL;
        command.env("TESS_TRIAL", end.as_secs().to_string());
    }
    if session.id == TESS
        && let Some(log) = choice.map(|path| path.with_file_name("tess-compositor.log"))
        && let Ok(log) = File::create(log)
        && let Ok(both) = log.try_clone()
    {
        command.stdout(log).stderr(both);
    }
    let mut child = match command.stdin(Stdio::null()).spawn() {
        Ok(child) => child,
        Err(e) => {
            eprintln!("tess-greeter: can't start {program}: {e}");
            return Ended::Itself(false);
        }
    };
    if session.id == TESS {
        let began = Instant::now();
        loop {
            if let Ok(Some(status)) = child.try_wait() {
                return Ended::Itself(status.success());
            }
            let said_yes = || keep.as_deref().and_then(read).is_some();
            match step(kept, said_yes(), began.elapsed(), || answers(child.id())) {
                Step::Wait => std::thread::sleep(Duration::from_millis(250)),
                Step::Store => {
                    if let Some(file) = kept_file.as_ref().filter(|_| !kept) {
                        write(file, &version);
                    }
                    if let Some(choice) = choice {
                        write(choice, TESS);
                    }
                    break;
                }
                Step::GoBack => {
                    end(&mut child);
                    return Ended::NotKept;
                }
            }
        }
    }
    Ended::Itself(child.wait().is_ok_and(|status| status.success()))
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Wait,
    /// The next automatic login starts Tess Compositor.
    Store,
    GoBack,
}

/// What to do with a Tess Compositor that runs for `time`. `kept` is whether the owner kept this
/// version before, `said_yes` whether they do so now.
fn step(kept: bool, said_yes: bool, time: Duration, answers: impl Fn() -> bool) -> Step {
    match (kept, time >= TRIAL) {
        (false, _) if said_yes => Step::Store,
        (false, true) => Step::GoBack,
        (true, true) if answers() => Step::Store,
        _ => Step::Wait,
    }
}

/// The version of a compositor, which the owner's answer is about.
fn version(program: &str) -> String {
    let said = Command::new(program).arg("--version").output();
    said.map(|said| String::from_utf8_lossy(&said.stdout).trim().to_owned())
        .unwrap_or_default()
}

/// Whether the compositor with this process still does its work.
fn answers(pid: u32) -> bool {
    let end = format!("_{pid}");
    let ask = || -> Option<bool> {
        let mut all = std::fs::read_dir(runtime("hypr")?).ok()?.flatten();
        let own = all.find(|entry| entry.file_name().to_string_lossy().ends_with(&end))?;
        let mut stream = UnixStream::connect(own.path().join(".socket.sock")).ok()?;
        stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        stream.write_all(b"version").ok()?;
        let mut first = [0; 1];
        Some(stream.read(&mut first).ok()? > 0)
    };
    ask().unwrap_or(false)
}

/// Ends a compositor, also one that hangs.
fn end(child: &mut Child) {
    let asked = Command::new("kill").arg(child.id().to_string()).status();
    for _ in 0..30 {
        if asked.is_err() || matches!(child.try_wait(), Ok(Some(_))) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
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

/// Says that a session of this user failed. Everyone can write to `folder`, so nothing that is
/// there already is written to.
fn report(folder: &Path, id: &str) {
    let write = || {
        let uid = std::fs::metadata("/proc/self")?.uid();
        let path = folder.join(format!("{FAILED}{uid}"));
        let _ = std::fs::remove_file(&path);
        let mut file = File::create_new(&path)?;
        file.set_permissions(Permissions::from_mode(0o644))?;
        writeln!(file, "{id}")
    };
    if let Err(e) = write() {
        eprintln!("tess-greeter: can't report the failure: {e}");
    }
}

/// The session that failed since the last login, if one did.
pub(crate) fn failed(last_login: &Path) -> Option<String> {
    let last = std::fs::metadata(last_login)
        .and_then(|m| m.modified())
        .ok();
    newest(&std::env::temp_dir(), last)
}

/// The newest report in `folder` after `last` that is from the user whose number it has.
fn newest(folder: &Path, last: Option<SystemTime>) -> Option<String> {
    let reports = std::fs::read_dir(folder).ok()?.flatten();
    let known = reports.filter_map(|entry| {
        let uid: u32 = entry
            .file_name()
            .to_str()?
            .strip_prefix(FAILED)?
            .parse()
            .ok()?;
        // Not of what a link points to.
        let about = std::fs::symlink_metadata(entry.path()).ok()?;
        let when = about.modified().ok()?;
        let theirs = about.is_file() && about.uid() == uid && about.len() < 64;
        (theirs && last.is_none_or(|last| last < when)).then(|| (when, entry.path()))
    });
    read(&known.max()?.1)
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
    fn open_apps_become_orders_that_lua_reads() {
        let apps = "2\tcd '/home/me' && exec 'say' '\"hi\" \\ there'\nspecial:notes\tnotes\nodd\n";
        assert_eq!(
            orders(apps),
            [
                r#"dispatch hl.dsp.exec_cmd("cd '/home/me' && exec 'say' '\"hi\" \\ there'", { workspace = "2 silent" })"#,
                r#"dispatch hl.dsp.exec_cmd("notes", { workspace = "special:notes silent" })"#,
            ]
        );
    }

    #[test]
    fn only_what_the_owner_saw_is_started_again() {
        let (soon, late) = (Duration::from_secs(5), TRIAL);
        let (yes, no) = (|| true, || false);
        assert_eq!(step(false, false, soon, yes), Step::Wait);
        assert_eq!(step(false, true, soon, yes), Step::Store);
        // Answering isn't enough, since the screen may be black.
        assert_eq!(step(false, false, late, yes), Step::GoBack);
        assert_eq!(step(true, false, soon, yes), Step::Wait);
        assert_eq!(step(true, false, late, yes), Step::Store);
        assert_eq!(step(true, false, late, no), Step::Wait);
    }

    #[test]
    fn a_failure_is_believed_only_from_its_user() {
        let folder = std::env::temp_dir().join(format!("tess-greeter-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("folder");
        let uid = std::fs::metadata("/proc/self").expect("process").uid();
        report(&folder, TESS);
        report(&folder, TESS);
        assert_eq!(newest(&folder, None), Some(TESS.into()));
        assert_eq!(newest(&folder, Some(SystemTime::now() + TRIAL)), None);
        let own = folder.join(format!("{FAILED}{uid}"));
        // In the name of another user, and as a link.
        std::fs::rename(&own, folder.join(format!("{FAILED}{}", uid + 1))).expect("rename");
        assert_eq!(newest(&folder, None), None);
        std::fs::write(folder.join("other"), "tess-compositor\n").expect("file");
        std::os::unix::fs::symlink(folder.join("other"), &own).expect("link");
        assert_eq!(newest(&folder, None), None);
        std::fs::remove_dir_all(&folder).expect("remove");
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
