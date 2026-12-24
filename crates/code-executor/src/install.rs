//! Setting the executor up on its device: the program, its start with the owner's session, and the key
//! that may use it, and nothing else, over SSH.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use g1::ipc::Conn;

use crate::daemon::{FOLDER, root, socket};

const NAME: &str = "tess-code-executor";
/// The end of the lines for the app in `authorized_keys`, before the client's name.
const COMMENT: &str = "tess-code:";

fn binary(root: &Path, name: &str) -> PathBuf {
    root.join("bin")
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

fn run(program: &str, arguments: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(arguments)
        .output()
        .map_err(|e| format!("can't run {program}: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        let error = String::from_utf8_lossy(&output.stderr);
        Err(format!(
            "{program} {}: {}",
            arguments.join(" "),
            error.trim()
        ))
    }
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    path.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(path, text))
        .map_err(|e| format!("can't write {}: {e}", path.display()))
}

fn home() -> Result<PathBuf, String> {
    let root = root()?;
    root.parent()
        .map(Path::to_owned)
        .ok_or_else(|| "There is no home.".into())
}

/// Copies this program to where it stays, also over the one that runs.
fn copy_program(root: &Path) -> Result<(), String> {
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    // Agents use the second one for their commands.
    for name in [NAME, "tess-code"] {
        let to = binary(root, name);
        if to.canonicalize().ok() == own.canonicalize().ok() {
            continue;
        }
        let dir = to.parent().unwrap_or(root);
        std::fs::create_dir_all(dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
        let new = to.with_extension("new");
        std::fs::copy(&own, &new).map_err(|e| format!("can't copy the program: {e}"))?;
        // Windows doesn't write over a program that runs, but lets it have another name.
        let old = to.with_extension("old");
        drop(std::fs::remove_file(&old));
        if cfg!(windows) && to.exists() {
            std::fs::rename(&to, &old).map_err(|e| format!("can't replace the program: {e}"))?;
        }
        std::fs::rename(&new, &to).map_err(|e| format!("can't replace the program: {e}"))?;
    }
    Ok(())
}

fn plist(program: &str) -> String {
    let program = program.replace('&', "&amp;").replace('<', "&lt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>{LABEL}</string>
    <key>ProgramArguments</key><array><string>{program}</string><string>serve</string></array>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><true/>
    <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
"#
    )
}

const LABEL: &str = "org.tessos.tess-code-executor";

fn unit(program: &str) -> String {
    format!(
        "[Unit]\nDescription=Runs commands and agents of the Code app\n\n[Service]\nExecStart=\"{}\" \
         serve\nRestart=on-failure\n\n[Install]\nWantedBy=default.target\n",
        program.replace('%', "%%")
    )
}

/// The user's part of launchd: the graphical session, or without one what runs in the background.
fn launchd() -> Result<Vec<String>, String> {
    let user = run("id", &["-u"])?;
    Ok(vec![format!("gui/{user}"), format!("user/{user}")])
}

fn launchd_file() -> Result<PathBuf, String> {
    Ok(home()?.join(format!("Library/LaunchAgents/{LABEL}.plist")))
}

fn unit_file() -> Result<PathBuf, String> {
    Ok(home()?.join(format!(".config/systemd/user/{NAME}.service")))
}

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// Has the system start the executor now and with each session of the owner.
fn register(program: &Path) -> Result<(), String> {
    let program = program.to_string_lossy();
    if cfg!(target_os = "macos") {
        let file = launchd_file()?;
        write(&file, &plist(&program))?;
        let file = file.to_string_lossy();
        let mut last = String::new();
        for domain in launchd()? {
            drop(run("launchctl", &["bootout", &format!("{domain}/{LABEL}")]));
            // The one before takes a moment to go.
            for _ in 0..20 {
                match run("launchctl", &["bootstrap", &domain, &file]) {
                    Ok(_) => return Ok(()),
                    Err(error) => last = error,
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        }
        Err(last)
    } else if cfg!(windows) {
        // Minimized, since a program for the console gets a window.
        let start = format!("cmd /c start \"{NAME}\" /min \"{program}\" serve");
        run(
            "reg",
            &[
                "add", RUN_KEY, "/v", NAME, "/t", "REG_SZ", "/d", &start, "/f",
            ],
        )?;
        drop(run(
            "taskkill",
            &["/f", "/im", &format!("{NAME}.exe"), "/fi", "SESSION ne 0"],
        ));
        // A task is the way from a service, such as the SSH server, into the owner's session.
        run(
            "schtasks",
            &[
                "/create", "/f", "/it", "/sc", "once", "/st", "00:00", "/tn", NAME, "/tr", &start,
            ],
        )?;
        let started = run("schtasks", &["/run", "/tn", NAME]).map(drop);
        std::thread::sleep(Duration::from_secs(1));
        drop(run("schtasks", &["/delete", "/f", "/tn", NAME]));
        started
    } else {
        write(&unit_file()?, &unit(&program))?;
        run("systemctl", &["--user", "daemon-reload"])?;
        run(
            "systemctl",
            &["--user", "enable", &format!("{NAME}.service")],
        )?;
        run(
            "systemctl",
            &["--user", "restart", &format!("{NAME}.service")],
        )
        .map(drop)
    }
}

fn unregister() {
    if cfg!(target_os = "macos") {
        if let Ok(file) = launchd_file() {
            drop(std::fs::remove_file(file));
        }
        for domain in launchd().unwrap_or_default() {
            drop(run("launchctl", &["bootout", &format!("{domain}/{LABEL}")]));
        }
    } else if cfg!(windows) {
        drop(run("reg", &["delete", RUN_KEY, "/v", NAME, "/f"]));
        drop(run(
            "taskkill",
            &["/f", "/im", &format!("{NAME}.exe"), "/fi", "SESSION ne 0"],
        ));
    } else {
        drop(run(
            "systemctl",
            &["--user", "disable", "--now", &format!("{NAME}.service")],
        ));
        if let Ok(file) = unit_file() {
            drop(std::fs::remove_file(file));
        }
    }
}

/// The files that say which keys may log in. Windows has one for all administrators.
fn key_file() -> Result<PathBuf, String> {
    if cfg!(windows) && run("net", &["session"]).is_ok() {
        let data = std::env::var_os("ProgramData").ok_or("ProgramData is unset")?;
        return Ok(PathBuf::from(data).join(r"ssh\administrators_authorized_keys"));
    }
    Ok(home()?.join(".ssh").join("authorized_keys"))
}

/// The command that starts `program connect`, for the shell of the owner. On Windows that is cmd or
/// PowerShell, which agree on nothing but a call of cmd without quotes in it.
fn connect_command(program: &Path) -> Result<String, String> {
    if cfg!(windows) {
        return Ok(format!(
            r#"cmd /d /c "cd /d %USERPROFILE% && {FOLDER}\bin\{NAME}.exe connect""#
        ));
    }
    let program = program.to_string_lossy();
    if program.contains(['"', '\n']) {
        return Err(format!("{program} can't be written into the file of keys."));
    }
    Ok(format!("\"{program}\" connect"))
}

/// The line that lets the ed25519 key `key`, given without its type, start `command` and nothing else.
fn key_line(command: &str, client: &str, key: &str) -> Result<String, String> {
    let is_key = |b: u8| b.is_ascii_alphanumeric() || b"+/=".contains(&b);
    if !key.starts_with("AAAAC3NzaC1lZDI1NTE5") || !key.bytes().all(is_key) {
        return Err("That is no ed25519 key.".into());
    }
    let command = command.replace('"', "\\\"");
    Ok(format!(
        "restrict,command=\"{command}\" ssh-ed25519 {key} {COMMENT}{client}"
    ))
}

/// `old` with `line` as the only one of `client`.
fn with_key(old: &str, client: &str, line: Option<&str>) -> String {
    let own = format!(" {COMMENT}{client}");
    let others = old.lines().filter(|line| !line.trim_end().ends_with(&own));
    let mut text = String::new();
    for line in others.chain(line) {
        text += line;
        text.push('\n');
    }
    text
}

fn change_keys(client: &str, line: Option<&str>) -> Result<(), String> {
    let path = key_file()?;
    let old = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("can't read {}: {e}", path.display())),
    };
    let new = with_key(&old, client, line);
    if new == old {
        return Ok(());
    }
    let is_new = !path.exists();
    let beside = path.with_extension("tess-code");
    write(&beside, &new)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let private = |path: &Path, mode| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
                .map_err(|e| format!("can't protect {}: {e}", path.display()))
        };
        private(&beside, 0o600)?;
        if is_new && let Some(dir) = path.parent() {
            private(dir, 0o700)?;
        }
    }
    if cfg!(windows) {
        // Writing into the file that is there keeps who may read it, which the SSH server checks.
        write(&path, &new)?;
        drop(std::fs::remove_file(&beside));
        if is_new && path.ends_with("administrators_authorized_keys") {
            let path = path.to_string_lossy();
            // SYSTEM and the administrators by their numbers, whose names differ by language.
            let who = ["*S-1-5-18:F", "*S-1-5-32-544:F"];
            run(
                "icacls",
                &[&path, "/inheritance:r", "/grant", who[0], "/grant", who[1]],
            )?;
        }
        return Ok(());
    }
    // A link stays one.
    let to = path.canonicalize().unwrap_or(path);
    std::fs::rename(&beside, &to).map_err(|e| format!("can't write {}: {e}", to.display()))
}

/// Starts the executor of `root` for a device whose system doesn't, such as a server without a user
/// session.
fn start(root: &Path) -> Result<(), String> {
    use std::process::Stdio;
    let mut command = Command::new(binary(root, NAME));
    command
        .arg("serve")
        .current_dir(home()?)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command
        .spawn()
        .map(drop)
        .map_err(|e| format!("can't start the executor: {e}"))
}

fn is_running(root: &Path) -> bool {
    Conn::connect(socket(root)).is_ok()
}

fn wait(root: &Path) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(10) {
        if is_running(root) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Installs or updates the executor and lets `key` use it for `client`.
pub fn install(client: &str, key: &str) -> Result<(), String> {
    if !crate::transfer::is_name(client) {
        return Err("That is no name for a client.".into());
    }
    let root = root()?;
    let program = binary(&root, NAME);
    let line = key_line(&connect_command(&program)?, client, key)?;
    run("git", &["--version"]).map_err(|_| "This device needs git.")?;
    copy_program(&root)?;
    let registered = register(&program);
    if !wait(&root) {
        // Windows would start it where it has no screen, so it needs the owner's session.
        if cfg!(windows) {
            let why = registered.err().unwrap_or_default();
            return Err(format!(
                "Log in on the device first, so that it can start. {why}"
            ));
        }
        start(&root)?;
        if !wait(&root) {
            return Err("The executor doesn't answer.".into());
        }
    }
    change_keys(client, Some(&line))
}

/// Takes the key of `client` back, and removes the executor when no other key uses it. The work stays.
pub fn uninstall(client: &str) -> Result<(), String> {
    change_keys(client, None)?;
    let keys = std::fs::read_to_string(key_file()?).unwrap_or_default();
    if keys.contains(&format!(" {COMMENT}")) {
        return Ok(());
    }
    unregister();
    let root = root()?;
    // Its own program is still in use on Windows and stays there.
    drop(std::fs::remove_dir_all(root.join("bin")));
    drop(std::fs::remove_dir_all(root.join("source")));
    drop(std::fs::remove_dir(root.join("work")));
    drop(std::fs::remove_dir_all(root.join("run")));
    drop(std::fs::remove_dir(&root));
    Ok(())
}

/// Connects the standard streams to the executor, for the app on the other side of them.
pub fn connect() -> Result<(), String> {
    let root = root()?;
    if !is_running(&root) {
        if cfg!(windows) {
            return Err("The executor isn't running. Log in on the device to start it.".into());
        }
        start(&root)?;
        if !wait(&root) {
            return Err("The executor doesn't start.".into());
        }
    }
    g1::ipc::relay(socket(&root), std::io::stdin(), std::io::stdout()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_may_only_start_the_executor() {
        let key = "AAAAC3NzaC1lZDI1NTE5AAAA+/=";
        let line = key_line("\"/Users/a b/x\" connect", "pc-1", key).expect("line");
        assert_eq!(
            line,
            format!(
                r#"restrict,command="\"/Users/a b/x\" connect" ssh-ed25519 {key} tess-code:pc-1"#
            )
        );
        for bad in [
            "AAAAB3NzaC1yc2EAAAA",
            "AAAAC3NzaC1lZDI1NTE5\"A",
            "ssh-ed25519",
            "",
        ] {
            assert!(key_line("x", "pc", bad).is_err(), "{bad}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_program_is_quoted_in_its_command() {
        let command = connect_command(Path::new("/Users/a b/x"));
        assert_eq!(command.as_deref(), Ok("\"/Users/a b/x\" connect"));
        assert!(connect_command(Path::new("/x\"")).is_err());
    }

    #[test]
    fn other_keys_stay_as_they_are() {
        let old = "ssh-rsa AAAA alex@pc\nrestrict x tess-code:pc-1\nrestrict y tess-code:pc-12";
        let new = with_key(old, "pc-1", Some("restrict z tess-code:pc-1"));
        assert_eq!(
            new,
            "ssh-rsa AAAA alex@pc\nrestrict y tess-code:pc-12\nrestrict z tess-code:pc-1\n"
        );
        assert_eq!(
            with_key(&new, "pc-1", None),
            "ssh-rsa AAAA alex@pc\nrestrict y tess-code:pc-12\n"
        );
    }
}
