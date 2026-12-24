//! Child processes with tree termination, timed waits, pseudoterminals and Linux isolation.
//! See docs/proc/index.md for policy scope and privilege requirements.

mod pty;
mod sys;

pub use pty::{Pty, PtyReader, PtySize, PtyWriter, spawn_pty};

use std::io::{self, Read};
use std::path::PathBuf;
use std::process::{self, Command, ExitStatus, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

g1_core::error! {
    pub enum Error {
        Io { source: io::Error } => "child process failure: {source}",
        Timeout => "child process timed out",
    }
}

#[derive(Default)]
pub struct Options {
    /// Measured from spawn, enforced by wait and capture.
    pub timeout: Option<Duration>,
    /// Unix credentials. Clears supplementary groups.
    pub user: Option<User>,
    pub linux: Option<Linux>,
}

pub struct User {
    pub uid: u32,
    pub gid: u32,
}

#[derive(Default)]
pub struct Linux {
    pub cgroup: Option<Cgroup>,
    pub namespaces: Vec<Namespace>,
    /// Native syscall numbers permitted by seccomp. Include write, execve, exit_group and runtime calls.
    pub allowed_syscalls: Option<Vec<u32>>,
    /// Landlock directory grants. An empty list denies even execution.
    pub filesystem: Option<Vec<Access>>,
}

pub struct Cgroup {
    /// Delegated cgroup v2 directory under which to create a private group.
    pub parent: PathBuf,
    pub memory_bytes: Option<u64>,
    /// 1000 equals one CPU.
    pub cpu_millis: Option<u32>,
}

pub enum Namespace {
    Network,
    Mount,
    Ipc,
    Hostname,
    Cgroup,
}

pub enum Access {
    ReadExecute(PathBuf),
    ReadWriteExecute(PathBuf),
}

/// Owns the child and its process group. Dropping before wait kills and reaps it.
pub struct Child {
    inner: process::Child,
    tree: sys::Tree,
    started: Instant,
    timeout: Option<Duration>,
    finished: bool,
}

/// Set streams on the command with Stdio::piped() for interactive use.
pub fn spawn(mut command: Command, options: Options) -> Result<Child, Error> {
    let (inner, tree) = sys::start(&mut command, options.user, options.linux)?;
    Ok(Child {
        inner,
        tree,
        started: Instant::now(),
        timeout: options.timeout,
        finished: false,
    })
}

impl Child {
    pub fn id(&self) -> u32 {
        self.inner.id()
    }

    pub fn take_stdin(&mut self) -> Option<process::ChildStdin> {
        self.inner.stdin.take()
    }

    pub fn take_stdout(&mut self) -> Option<process::ChildStdout> {
        self.inner.stdout.take()
    }

    pub fn take_stderr(&mut self) -> Option<process::ChildStderr> {
        self.inner.stderr.take()
    }

    pub fn kill_tree(&mut self) -> Result<(), Error> {
        if !self.finished {
            self.tree.kill(self.id())?;
        }
        Ok(())
    }

    fn pause(&mut self) -> Result<(), Error> {
        let remaining = self
            .timeout
            .expect("timed wait")
            .saturating_sub(self.started.elapsed());
        if remaining.is_zero() {
            self.kill_tree()?;
            self.inner.wait()?;
            self.finished = true;
            return Err(Error::Timeout);
        }
        thread::sleep(remaining.min(Duration::from_millis(5)));
        Ok(())
    }

    /// The exit status, or `None` while the child runs. It doesn't look at the timeout.
    pub fn try_wait(&mut self) -> Result<Option<ExitStatus>, Error> {
        let status = self.inner.try_wait()?;
        self.finished |= status.is_some();
        Ok(status)
    }

    /// Closes untaken stdin. Drain piped streams concurrently to avoid blocking.
    pub fn wait(&mut self) -> Result<ExitStatus, Error> {
        self.take_stdin();
        if self.timeout.is_some() {
            loop {
                if let Some(status) = self.inner.try_wait()? {
                    self.finished = true;
                    return Ok(status);
                }
                self.pause()?;
            }
        }
        let status = self.inner.wait()?;
        self.finished = true;
        Ok(status)
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        if !self.finished {
            if self.kill_tree().is_err() {
                let _ = self.inner.kill();
            }
            let _ = self.inner.wait();
        }
    }
}

fn drain(
    mut pipe: impl Read + Send + 'static,
) -> io::Result<thread::JoinHandle<io::Result<Vec<u8>>>> {
    thread::Builder::new().spawn(move || {
        let mut bytes = Vec::new();
        pipe.read_to_end(&mut bytes)?;
        Ok(bytes)
    })
}

/// Closes stdin and collects both streams in memory. Nonzero exits retain their output.
pub fn capture(mut command: Command, options: Options) -> Result<Output, Error> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = spawn(command, options)?;
    let out = drain(child.take_stdout().expect("piped stdout"))?;
    let err = drain(child.take_stderr().expect("piped stderr"))?;
    if child.timeout.is_some() {
        while !out.is_finished() || !err.is_finished() {
            child.pause()?;
        }
    }
    let status = child.wait()?;
    Ok(Output {
        status,
        stdout: out.join().expect("stdout reader panicked")?,
        stderr: err.join().expect("stderr reader panicked")?,
    })
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/proc/index.md")]
struct Docs;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn fixture(mode: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().expect("test binary"));
        command
            .args(["--exact", "tests::worker", "--nocapture"])
            .env("G1_PROC_TEST", mode);
        command
    }

    #[test]
    fn worker() {
        match std::env::var("G1_PROC_TEST").as_deref() {
            Ok("copy") => {
                io::copy(&mut io::stdin(), &mut io::stdout()).expect("copy");
            }
            Ok("bulk") => {
                io::stderr()
                    .write_all(&vec![b'e'; 512 * 1024])
                    .expect("stderr");
                io::stdout()
                    .write_all(&vec![b'o'; 512 * 1024])
                    .expect("stdout");
                process::exit(7);
            }
            Ok("sleep") => thread::sleep(Duration::from_secs(10)),
            Ok("tree") => {
                let mut leaf = fixture("sleep").spawn().expect("leaf");
                io::stdout().write_all(b"\nready\n").expect("signal");
                leaf.wait().expect("wait");
            }
            _ => {}
        }
    }

    #[test]
    fn capture_drains_large_streams_and_preserves_exit_code() {
        let output = capture(fixture("bulk"), Options::default()).expect("capture");
        assert_eq!(output.status.code(), Some(7));
        assert!(output.stdout.ends_with(&vec![b'o'; 512 * 1024]));
        assert!(output.stderr.ends_with(&vec![b'e'; 512 * 1024]));
    }

    #[test]
    fn pipes_round_trip() {
        let mut command = fixture("copy");
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = spawn(command, Options::default()).expect("spawn");
        assert!(child.try_wait().expect("try").is_none());
        child
            .take_stdin()
            .expect("stdin")
            .write_all(b"request")
            .expect("send");
        let mut result = String::new();
        child
            .take_stdout()
            .expect("stdout")
            .read_to_string(&mut result)
            .expect("reply");
        assert!(child.wait().expect("wait").success());
        assert!(child.try_wait().expect("try").is_some());
        assert!(result.contains("request"));
    }

    #[test]
    fn kill_tree_closes_descendant_pipe() {
        use io::{BufRead, BufReader};
        let mut command = fixture("tree");
        command.stdout(Stdio::piped());
        let mut child = spawn(command, Options::default()).expect("spawn");
        let mut lines = BufReader::new(child.take_stdout().expect("stdout")).lines();
        assert!(lines.any(|line| line.expect("line") == "ready"));
        let start = Instant::now();
        child.kill_tree().expect("kill");
        assert!(!child.wait().expect("wait").success());
        assert!(lines.all(|line| line.is_ok()));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn timed_wait_reaps_the_child() {
        let options = Options {
            timeout: Some(Duration::from_millis(100)),
            ..Default::default()
        };
        let mut command = fixture("sleep");
        command.stdout(Stdio::null());
        let mut child = spawn(command, options).expect("spawn");
        assert!(matches!(child.wait(), Err(Error::Timeout)));
        assert!(!child.wait().expect("reaped status").success());
        child.kill_tree().expect("already reaped");
    }

    #[test]
    #[cfg(unix)]
    fn a_pty_child_has_a_terminal_that_resizes_and_echoes() {
        let mut command = Command::new("sh");
        command.args([
            "-c",
            "stty size; read line; stty size; echo got=$line; exit 3",
        ]);
        let mut size = PtySize {
            cols: 40,
            rows: 7,
            ..Default::default()
        };
        let mut pty = spawn_pty(command, size).expect("spawn");
        let mut reader = pty.take_reader().expect("reader");
        let mut seen = Vec::new();
        let mut buf = [0; 256];
        while !String::from_utf8_lossy(&seen).contains("7 40") {
            let n = reader.read(&mut buf).expect("read");
            assert!(n > 0, "the child left early");
            seen.extend_from_slice(&buf[..n]);
        }
        size.cols = 90;
        pty.resize(size).expect("resize");
        let mut writer = pty.take_writer().expect("writer");
        writer.write_all(b"hello\r").expect("write");
        reader.read_to_end(&mut seen).expect("drain");
        let seen = String::from_utf8_lossy(&seen);
        assert!(
            seen.contains("7 90") && seen.contains("got=hello"),
            "{seen}"
        );
        assert_eq!(pty.wait().expect("wait").code(), Some(3));
    }

    #[test]
    #[cfg(unix)]
    fn dropping_a_pty_kills_the_child() {
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 60"]);
        let mut pty = spawn_pty(command, PtySize::default()).expect("spawn");
        let mut reader = pty.take_reader().expect("reader");
        let start = Instant::now();
        drop(pty);
        reader.read_to_end(&mut Vec::new()).expect("drain");
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn timeout_interrupts_capture() {
        let options = Options {
            timeout: Some(Duration::from_millis(100)),
            ..Default::default()
        };
        assert!(matches!(
            capture(fixture("sleep"), options),
            Err(Error::Timeout)
        ));
    }
}
