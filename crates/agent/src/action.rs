//! Each action owns the values shown for approval. Only fixed system operations use sudo.

use crate::{Error, translate};
use g1::llm::{Cancel, Client};
use g1::proc::{self, Access, Linux, Options};
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

pub const MAX_BYTES: usize = 16384;
const SUDO_PROMPT: &str = "tess-agent-sudo-prompt";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Install(String),
    Remove(String),
    /// Reads TessOS's documentation on a topic.
    Guide(String),
    /// A command that may change the owner's files and desktop.
    Run(String),
    Shell(String),
    Read(String),
    Write(String, String),
    /// Creates or updates a TessOS translation catalog using the configured model.
    Translate {
        language: String,
        activate: bool,
    },
}

impl Action {
    fn root_args(&self) -> Option<Vec<&str>> {
        match self {
            Self::Install(package) => {
                Some(vec!["/usr/bin/pacman", "-S", "--needed", "--", package])
            }
            Self::Remove(package) => Some(vec!["/usr/bin/pacman", "-Rs", "--", package]),
            Self::Guide(_)
            | Self::Run(_)
            | Self::Shell(_)
            | Self::Read(_)
            | Self::Write(..)
            | Self::Translate { .. } => None,
        }
    }

    /// True when this action requires root privileges via `sudo`.
    pub fn needs_sudo(&self) -> bool {
        self.root_args().is_some()
    }

    pub fn preview(&self) -> String {
        match self {
            Self::Install(_) | Self::Remove(_) => format!(
                "Run as root: {}",
                self.root_args().expect("system action").join(" ")
            ),
            Self::Guide(topic) => format!("Read TessOS's documentation on {topic:?}"),
            Self::Run(command) => format!("Run as you, may change your settings: {command:?}"),
            Self::Shell(command) => format!("Run as owner and send output to model: {command:?}"),
            Self::Read(path) => format!("Send file to model: {path:?}"),
            Self::Write(path, text) => format!(
                "Create or replace entire file {path:?} with {} bytes:\n{text:?}",
                text.len()
            ),
            Self::Translate { language, activate } => {
                if *activate {
                    format!(
                        "Translate TessOS into {language:?}, write ~/.config/tessos/translations/{language}.json and set language = {language}"
                    )
                } else {
                    format!(
                        "Translate TessOS into {language:?} and write ~/.config/tessos/translations/{language}.json"
                    )
                }
            }
        }
    }

    /// Performs the action for the CLI, prompting for sudo on `/dev/tty`.
    pub fn perform(
        self,
        base: &Path,
        simulate: bool,
        approve: impl FnOnce(&str) -> Result<(), Error>,
    ) -> Result<String, Error> {
        self.perform_with_client(None, None, base, simulate, approve)
    }

    /// Performs the action for the CLI with access to the active model client for translation.
    pub fn perform_with_client(
        self,
        client: Option<&Client>,
        cancel: Option<&Cancel>,
        base: &Path,
        simulate: bool,
        approve: impl FnOnce(&str) -> Result<(), Error>,
    ) -> Result<String, Error> {
        let preview = self.preview();
        if simulate {
            #[allow(clippy::print_stderr)]
            {
                eprintln!("Simulation: {preview}");
            }
            return Ok("Simulated only. No changes made or data read.".into());
        }
        if matches!(self, Self::Guide(_)) {
            return self.perform_user_action(base, client, cancel);
        }
        if self.needs_sudo() {
            approve(&preview)?;
        } else {
            approve(&format!("Working directory {base:?}\n{preview}"))?;
        }
        if let Some(args) = self.root_args() {
            let status = Command::new("/usr/bin/sudo")
                .args(["-k", "--"])
                .args(&args)
                .stdin(fs::File::open("/dev/tty")?)
                .status()?;
            if !status.success() {
                return Err(Error::Failed {
                    program: args[0].into(),
                });
            }
            return Ok("Command succeeded.".into());
        }
        self.perform_user_action(base, client, cancel)
    }

    /// Performs the action for a GUI interface, receiving an optional sudo password from a masked
    /// field and piping it to `sudo -k -S` once.
    pub fn perform_with_password(
        self,
        base: &Path,
        simulate: bool,
        approve: impl FnOnce(&str, bool) -> Result<Option<String>, Error>,
    ) -> Result<String, Error> {
        self.perform_with_password_and_client(None, None, base, simulate, approve)
    }

    /// Performs the action for a GUI interface with access to the active model client.
    pub fn perform_with_password_and_client(
        self,
        client: Option<&Client>,
        cancel: Option<&Cancel>,
        base: &Path,
        simulate: bool,
        approve: impl FnOnce(&str, bool) -> Result<Option<String>, Error>,
    ) -> Result<String, Error> {
        let preview = self.preview();
        if simulate {
            return Ok(format!("Simulated only: {preview}"));
        }
        if matches!(self, Self::Guide(_)) {
            return self.perform_user_action(base, client, cancel);
        }
        let needs_sudo = self.needs_sudo();
        let shown = if needs_sudo {
            preview
        } else {
            format!("Working directory {base:?}\n{preview}")
        };
        let password = approve(&shown, needs_sudo)?;
        if let Some(mut args) = self.root_args() {
            // The approval was the confirmation, and pacman has no terminal to ask on.
            args.insert(1, "--noconfirm");
            let password = password.unwrap_or_default();
            run_sudo_piped(&args, &password)?;
            return Ok("Command succeeded.".into());
        }
        self.perform_user_action(base, client, cancel)
    }

    fn perform_user_action(
        self,
        base: &Path,
        client: Option<&Client>,
        cancel: Option<&Cancel>,
    ) -> Result<String, Error> {
        let result = match self {
            Self::Guide(topic) => guide(Path::new(crate::session::DOCS), &topic),
            Self::Run(command) => run(base, &command),
            Self::Shell(command) => shell(base, &command),
            Self::Read(path) => read_file(base, &path),
            Self::Write(path, text) => write_file(base, &path, &text),
            Self::Translate { language, activate } => {
                run_translate(base, client, cancel, &language, activate)
            }
            Self::Install(_) | Self::Remove(_) => unreachable!("handled as system actions"),
        };
        Ok(result.unwrap_or_else(|error| format!("Tool failed: {error}")))
    }
}

fn run_translate(
    base: &Path,
    client: Option<&Client>,
    cancel: Option<&Cancel>,
    language: &str,
    activate: bool,
) -> Result<String, Error> {
    let client = client.ok_or(Error::Invalid)?;
    let source = translate::default_english_catalog().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "English translation catalog not found in /usr/share/tessos/translations/en.json",
        )
    })?;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| base.to_owned());
    translate::translate_catalog(client, cancel, &home, &source, language, activate)
}

/// Feeds `password` to a single sudo prompt and closes stdin immediately so sudo never retries
/// or passes the password to the child program.
fn feed_sudo_once(mut stderr: impl BufRead, stdin: impl Write, password: &str) -> io::Result<bool> {
    let mut pipe = Some(stdin);
    let mut line = Vec::new();
    let mut retry = false;
    while stderr.read_until(b'\n', &mut line)? != 0 {
        if line.strip_suffix(b"\n") == Some(SUDO_PROMPT.as_bytes()) {
            if let Some(mut writer) = pipe.take() {
                writer.write_all(password.as_bytes())?;
                writer.write_all(b"\n")?;
            } else {
                retry = true;
            }
        }
        line.clear();
    }
    Ok(retry)
}

fn run_sudo_piped(args: &[&str], password: &str) -> Result<(), Error> {
    if password.is_empty() || password.contains(['\n', '\r', '\0']) {
        return Err(Error::AuthFailed);
    }
    let mut child = Command::new("/usr/bin/sudo")
        .args(["-k", "-S", "-p", &format!("\n{SUDO_PROMPT}\n"), "--"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let stderr = BufReader::new(child.stderr.take().expect("piped stderr"));
    let stdin = child.stdin.take().expect("piped stdin");
    let (retry, status) = std::thread::scope(|scope| {
        let prompt = scope.spawn(move || feed_sudo_once(stderr, stdin, password));
        let status = child.wait();
        (prompt.join(), status)
    });
    if retry.map_err(|_| Error::AuthFailed)?? {
        return Err(Error::AuthFailed);
    }
    if !status?.success() {
        return Err(Error::Failed {
            program: args[0].into(),
        });
    }
    Ok(())
}

fn file_path(base: &Path, name: &str) -> Result<PathBuf, Error> {
    let path = Path::new(name);
    if name.is_empty()
        || !path
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        || path.file_name().is_none()
    {
        return Err(Error::Invalid);
    }
    let mut target = base.to_owned();
    for part in path.components() {
        target.push(part);
        match target.symlink_metadata() {
            Ok(meta) if meta.is_symlink() || !(meta.is_dir() || meta.is_file()) => {
                return Err(Error::Invalid);
            }
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    }
    Ok(target)
}

fn read_file(base: &Path, name: &str) -> Result<String, Error> {
    let mut text = String::new();
    fs::File::open(file_path(base, name)?)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)?;
    if text.len() > MAX_BYTES {
        return Err(Error::Invalid);
    }
    Ok(format!("File contents:\n{text}"))
}

fn write_file(base: &Path, name: &str, text: &str) -> Result<String, Error> {
    let path = file_path(base, name)?;
    g1::fs::write_atomic(path, text.as_bytes())?;
    Ok(format!("Wrote {} bytes.", text.len()))
}

fn guide(docs: &Path, topic: &str) -> Result<String, Error> {
    if topic.is_empty() || !topic.bytes().all(|b| b.is_ascii_lowercase() || b == b'-') {
        return Err(Error::Invalid);
    }
    let mut text = fs::read_to_string(docs.join(topic).join("index.md"))?;
    let mut end = text.len().min(2 * MAX_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    Ok(text)
}

/// Bash for looking around: it can change nothing and sees none of the session.
fn shell(base: &Path, script: &str) -> Result<String, Error> {
    let mut command = bash(base, script);
    command.env_clear().env("PATH", "/usr/bin");
    if let Some(home) = std::env::var_os("HOME") {
        command.env("HOME", home);
    }
    capture(
        command,
        Access::ReadExecute("/".into()),
        Duration::from_secs(30),
    )
}

/// Bash in the owner's session, for a command they approved. The policy grants every file they can
/// reach and only keeps it from gaining privileges, as through `sudo`.
fn run(base: &Path, script: &str) -> Result<String, Error> {
    capture(
        bash(base, script),
        Access::ReadWriteExecute("/".into()),
        Duration::from_secs(60),
    )
}

fn bash(base: &Path, script: &str) -> Command {
    let mut command = Command::new("/usr/bin/bash");
    command
        .current_dir(base)
        .args(["--noprofile", "--norc", "-c", "--", script])
        .stdin(Stdio::null());
    command
}

/// What a command printed, up to one byte more than is passed on.
#[derive(Default)]
struct Printed {
    bytes: Mutex<Vec<u8>>,
    /// The command ended, so what still prints was left in the background.
    ended: AtomicBool,
}

impl Printed {
    /// A command that prints too much has its pipe closed, which ends it. What it left in the
    /// background is read on and dropped, so that printing doesn't end it.
    fn read(&self, mut from: impl Read) -> io::Result<()> {
        let mut chunk = [0; 4096];
        loop {
            let n = match from.read(&mut chunk) {
                Ok(0) => return Ok(()),
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            let mut bytes = self.bytes.lock().unwrap_or_else(PoisonError::into_inner);
            let room = MAX_BYTES + 1 - bytes.len();
            bytes.extend_from_slice(&chunk[..n.min(room)]);
            if bytes.len() > MAX_BYTES && !self.ended.load(Ordering::Relaxed) {
                return Ok(());
            }
        }
    }
}

fn capture(mut command: Command, access: Access, limit: Duration) -> Result<String, Error> {
    let (reader, writer) = io::pipe()?;
    command.stdout(writer.try_clone()?).stderr(writer);
    let mut child = proc::spawn(
        command,
        Options {
            timeout: Some(limit),
            linux: Some(Linux {
                filesystem: Some(vec![access]),
                ..Default::default()
            }),
            ..Default::default()
        },
    )?;
    let printed = Arc::new(Printed::default());
    let (send, receive) = std::sync::mpsc::channel();
    let into = Arc::clone(&printed);
    std::thread::Builder::new().spawn(move || {
        let _ = send.send(into.read(reader));
    })?;
    let status = child.wait()?;
    printed.ended.store(true, Ordering::Relaxed);
    // What the command started in the background may hold the pipe open for as long as it runs.
    let open = match receive.recv_timeout(Duration::from_secs(1)) {
        Ok(read) => {
            read?;
            false
        }
        Err(_) => true,
    };
    let bytes = printed.bytes.lock().unwrap_or_else(PoisonError::into_inner);
    let end = bytes.len().min(MAX_BYTES);
    let mut suffix = String::new();
    if bytes.len() > end {
        suffix.push_str("\n[output truncated]");
    }
    if open {
        suffix.push_str("\n[something it started still runs; what that prints later is not shown]");
    }
    Ok(format!(
        "{status}\n{}{suffix}",
        String::from_utf8_lossy(&bytes[..end])
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "tess-agent-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            fs::create_dir(&path).expect("scratch directory");
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).expect("remove scratch directory");
        }
    }

    #[test]
    fn only_system_actions_reach_sudo() {
        assert_eq!(
            Action::Remove("htop".into()).root_args(),
            Some(vec!["/usr/bin/pacman", "-Rs", "--", "htop"])
        );
        assert_eq!(
            Action::Install("htop".into()).root_args(),
            Some(vec!["/usr/bin/pacman", "-S", "--needed", "--", "htop"])
        );
        let dir = Scratch::new();
        for action in [
            Action::Run("sudo id".into()),
            Action::Shell("sudo id".into()),
            Action::Read("notes".into()),
            Action::Write("notes".into(), "data".into()),
        ] {
            assert!(!action.needs_sudo());
            assert!(matches!(
                action.perform(&dir.0, false, |_| Err(Error::Declined)),
                Err(Error::Declined)
            ));
        }
        assert!(!dir.0.join("notes").exists());
    }

    #[test]
    fn sudo_prompt_receives_password_only_once() {
        let prompt = format!("\n{SUDO_PROMPT}\n");
        let mut written = Vec::new();
        let retry = feed_sudo_once(prompt.as_bytes(), &mut written, "secret").expect("feed");
        assert_eq!(written, b"secret\n");
        assert!(!retry);

        let double = format!("{prompt}try again{prompt}");
        let mut written = Vec::new();
        let retry = feed_sudo_once(double.as_bytes(), &mut written, "wrong").expect("feed");
        assert_eq!(written, b"wrong\n");
        assert!(retry);
    }

    #[test]
    fn simulation_skips_approval_and_io() {
        let dir = Scratch::new();
        for action in [
            Action::Write("notes".into(), "data".into()),
            Action::Read("notes".into()),
            Action::Shell("exit 7".into()),
        ] {
            let result = action
                .perform(&dir.0, true, |_| panic!("unexpected approval"))
                .expect("simulation");
            assert!(result.starts_with("Simulated"));
        }
        assert!(!dir.0.join("notes").exists());
    }

    #[test]
    fn reads_and_replaces_exactly_the_approved_text() {
        let dir = Scratch::new();
        let name = "config/notes";
        for text in ["original", "updated\n\x1b[2J"] {
            let result = Action::Write(name.into(), text.into())
                .perform(&dir.0, false, |preview| {
                    assert!(preview.contains(name));
                    assert!(preview.ends_with(&format!("{text:?}")));
                    assert!(!preview.contains('\x1b'));
                    Ok(())
                })
                .expect("write");
            assert!(result.starts_with("Wrote"));
            let read = Action::Read(name.into())
                .perform(&dir.0, false, |_| Ok(()))
                .expect("read");
            assert_eq!(read, format!("File contents:\n{text}"));
        }
    }

    #[test]
    fn rejects_escape_paths_links_and_oversized_reads() {
        let dir = Scratch::new();
        symlink(&dir.0, dir.0.join("link")).expect("link");
        for name in [
            "",
            ".",
            "/etc/passwd",
            "../notes",
            "a/../b",
            "link",
            "link/file",
        ] {
            assert!(file_path(&dir.0, name).is_err());
        }
        fs::write(dir.0.join("big"), vec![b'x'; MAX_BYTES + 1]).expect("test data");
        assert!(read_file(&dir.0, "big").is_err());
    }

    #[test]
    fn shell_reports_status_stderr_and_enforces_landlock() {
        let dir = Scratch::new();
        let status = shell(
            &dir.0,
            "grep NoNewPrivs /proc/self/status; printf diagnostic >&2; exit 7",
        )
        .expect("shell");
        assert!(status.contains("exit status: 7"), "{status}");
        assert!(status.contains("NoNewPrivs:\t1"));
        assert!(status.contains("diagnostic"));
        let denied = shell(&dir.0, "echo blocked > notes").expect("shell");
        assert!(!denied.starts_with("exit status: 0"));
        assert!(!dir.0.join("notes").exists());
        let long = shell(&dir.0, "printf '%20000s' x").expect("long output");
        assert!(long.ends_with("[output truncated]"));
    }

    #[test]
    fn an_approved_command_changes_files_and_cannot_gain_privileges() {
        let dir = Scratch::new();
        let done = run(
            &dir.0,
            "echo done > notes; grep NoNewPrivs /proc/self/status",
        )
        .expect("run");
        assert!(done.contains("NoNewPrivs:\t1"), "{done}");
        assert_eq!(
            fs::read_to_string(dir.0.join("notes")).expect("notes"),
            "done\n"
        );
    }

    #[test]
    fn a_command_that_leaves_something_running_has_succeeded() {
        let dir = Scratch::new();
        let started = std::time::Instant::now();
        let done = run(
            &dir.0,
            "echo started; (sleep 2; printf '%100000s' x; echo > alive) &",
        )
        .expect("run");
        assert!(done.starts_with("exit status: 0\nstarted\n"), "{done}");
        assert!(done.ends_with("is not shown]"), "{done}");
        assert!(started.elapsed() < Duration::from_secs(2), "{done}");
        // It printed more than is kept and went on.
        while !dir.0.join("alive").exists() {
            assert!(started.elapsed() < Duration::from_secs(20), "it was ended");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn a_guide_is_one_of_the_documented_topics() {
        let dir = Scratch::new();
        fs::create_dir(dir.0.join("bar")).expect("topic");
        fs::write(dir.0.join("bar/index.md"), "# Bar").expect("doc");
        assert_eq!(guide(&dir.0, "bar").expect("guide"), "# Bar");
        for topic in ["", "..", "bar/..", "none"] {
            assert!(guide(&dir.0, topic).is_err(), "{topic}");
        }
    }

    #[test]
    fn tool_results_include_shell_output_and_file_contents() {
        use g1::llm::{Client, FakeReply, FakeServer, JsonValue};

        let dir = Scratch::new();
        let server = FakeServer::start(vec![
            FakeReply::tool_call("shell", r#"{"command":"printf hello"}"#),
            FakeReply::tool_call("write_file", r#"{"path":"demo","content":"hello"}"#),
            FakeReply::tool_call("read_file", r#"{"path":"demo"}"#),
            FakeReply::text("Verified."),
        ])
        .expect("server");
        let mut approvals = Vec::new();
        let answer = crate::session::ask(
            &Client::new(server.options()),
            "create a greeting".into(),
            |action| {
                action.perform(&dir.0, false, |preview| {
                    approvals.push(preview.to_owned());
                    Ok(())
                })
            },
        )
        .expect("tool loop");
        assert_eq!(answer, "Verified.");
        assert_eq!(approvals.len(), 3);
        let requests = server.requests();
        let Some(JsonValue::Array(messages)) = requests[3].get("messages") else {
            panic!("missing history")
        };
        let results: Vec<_> = messages
            .iter()
            .filter(|m| m.get("role").and_then(JsonValue::as_str) == Some("tool"))
            .map(|m| m.get("content").and_then(JsonValue::as_str))
            .collect();
        assert_eq!(
            results,
            [
                Some("exit status: 0\nhello"),
                Some("Wrote 5 bytes."),
                Some("File contents:\nhello")
            ]
        );
    }
}
