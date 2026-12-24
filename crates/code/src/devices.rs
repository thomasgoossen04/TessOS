//! The owner's other devices: reaching `tess-code-executor` on them through ssh, moving work there and
//! back, and running commands.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use g1::ipc::{Conn, Message, pair};
use g1::ui::Waker;
use tess_code_executor::mcp::MINUTES;
use tess_code_executor::protocol::{Ask, Event, Info, PROTOCOL, Request, Tree};
use tess_code_executor::transfer::{self, is_name};

use crate::git::git;

/// What ssh runs on the device. The device's key ignores it and always starts the same.
pub(crate) const CONNECT: &str = ".tess-code/bin/tess-code-executor connect";
/// How much of a command's output an agent gets from its start and its end.
const HEAD: usize = 8 << 10;
const TAIL: usize = 24 << 10;
/// How much of it is kept in a file.
const LOG: usize = 64 << 20;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) enum State {
    #[default]
    Idle,
    Connecting,
    Ready(Info),
    Failed(String),
}

pub(crate) struct Device {
    pub name: String,
    /// What the owner gives to ssh.
    pub address: String,
    state: Mutex<State>,
    /// Locked while it connects, so that only one does.
    conn: Mutex<Option<Conn>>,
}

/// A command that runs on a device.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Running {
    pub project: String,
    pub agent: String,
    pub device: String,
    pub command: String,
}

/// What a command needs to run on a device.
pub(crate) struct Job {
    pub running: Running,
    /// The repositories of the project where the agent works, by name.
    pub folders: Vec<(String, PathBuf)>,
    pub folder: String,
    pub minutes: u64,
}

/// Answers an agent on the device that is named.
type Answer = Box<dyn Fn(&str, Ask) -> Result<String, String> + Send + Sync>;

#[derive(Default)]
struct Inner {
    root: OnceLock<PathBuf>,
    known: Mutex<Vec<Arc<Device>>>,
    answer: OnceLock<Answer>,
    /// The programs to look for on a device.
    programs: Mutex<Vec<String>>,
    running: Mutex<Vec<Running>>,
    waker: Mutex<Waker>,
}

#[derive(Clone, Default)]
pub(crate) struct Devices(Arc<Inner>);

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn lost(e: g1::ipc::Error) -> String {
    format!("The connection was lost: {e}")
}

/// One question to the executor.
pub(crate) fn ask<T: Message>(conn: &Conn, request: &Request) -> Result<T, String> {
    conn.request::<Request, Result<T, String>>(request)
        .map_err(lost)?
}

/// A name for this computer on devices, made the first time.
pub(crate) fn client(root: &Path) -> Result<String, String> {
    let path = root.join("client");
    if let Ok(name) = std::fs::read_to_string(&path)
        && is_name(name.trim())
    {
        return Ok(name.trim().to_owned());
    }
    let name = crate::kind::token();
    std::fs::create_dir_all(root)
        .and_then(|()| std::fs::write(&path, &name))
        .map_err(|e| format!("can't write {}: {e}", path.display()))?;
    Ok(name)
}

/// Whether ssh takes `address` as a destination, and as nothing else.
pub(crate) fn is_address(address: &str) -> bool {
    let odd = |c: char| c.is_whitespace() || c.is_control() || "'\"\\`$;&|<>()".contains(c);
    !address.is_empty() && !address.starts_with('-') && !address.contains(odd)
}

/// ssh with only the key made for a device, and nothing of the owner's connection setup that would ask
/// something or open more than this connection.
pub(crate) fn ssh(key: &Path, address: &str, words: &str) -> Command {
    let mut command = Command::new("ssh");
    for option in [
        "BatchMode=yes",
        "IdentitiesOnly=yes",
        "IdentityAgent=none",
        "StrictHostKeyChecking=yes",
        "ConnectTimeout=10",
        "ServerAliveInterval=15",
        "ServerAliveCountMax=3",
        "ClearAllForwardings=yes",
        "ForwardAgent=no",
        "ForwardX11=no",
        "PermitLocalCommand=no",
        "ControlMaster=no",
        "ControlPath=none",
        "RemoteCommand=none",
        "LogLevel=ERROR",
    ] {
        command.args(["-o", option]);
    }
    command.arg("-T").arg("-i").arg(key);
    command.args(["--", address, words]);
    command
}

/// Reaches the executor with `command`, whose standard streams become the connection.
pub(crate) fn dial(mut command: Command, hello: &Request) -> Result<(Conn, Info), String> {
    let (near, far) = pair().map_err(|e| format!("can't make a connection: {e}"))?;
    let far = File::from(far);
    let input = far.try_clone().map_err(|e| e.to_string())?;
    command.stdin(input).stdout(far).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| format!("can't run ssh: {e}"))?;
    // It holds the far end, and the connection only ends when nothing else does.
    drop(command);
    let errors = child.stderr.take();
    let errors = std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(mut errors) = errors {
            drop(errors.by_ref().take(16 << 10).read_to_end(&mut text));
            drop(std::io::copy(&mut errors, &mut std::io::sink()));
        }
        String::from_utf8_lossy(&text).trim().to_owned()
    });
    let conn = Conn::from_fd(near).map_err(|e| e.to_string())?;
    match conn.request::<Request, Result<Info, String>>(hello) {
        Ok(Ok(info)) => {
            std::thread::spawn(move || child.wait());
            Ok((conn, info))
        }
        Ok(Err(error)) => {
            conn.close();
            std::thread::spawn(move || child.wait());
            Err(error)
        }
        Err(error) => {
            conn.close();
            drop(child.kill());
            drop(child.wait());
            let said = errors.join().unwrap_or_default();
            Err(if said.is_empty() {
                format!("The executor doesn't answer: {error}")
            } else {
                said
            })
        }
    }
}

pub(crate) fn hello(client: String, answers: bool, programs: Vec<String>) -> Request {
    Request::Hello {
        protocol: PROTOCOL,
        client,
        answers,
        programs,
    }
}

impl Devices {
    /// Uses the devices in the folder `root`, and has `answer` answer the agents on them.
    pub(crate) fn open(
        &self,
        root: PathBuf,
        answer: impl Fn(&str, Ask) -> Result<String, String> + Send + Sync + 'static,
    ) {
        drop(self.0.root.set(root));
        drop(self.0.answer.set(Box::new(answer)));
        self.reload();
    }

    pub(crate) fn root(&self) -> Option<&Path> {
        self.0.root.get().map(PathBuf::as_path)
    }

    /// Reads which devices there are: each has a folder with its address and key.
    pub(crate) fn reload(&self) {
        let Some(root) = self.0.root.get() else {
            return;
        };
        let mut found: Vec<(String, String)> = std::fs::read_dir(root)
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let address = std::fs::read_to_string(entry.path().join("address")).ok()?;
                Some((entry.file_name().into_string().ok()?, address.trim().into()))
            })
            .collect();
        found.sort();
        let mut known = lock(&self.0.known);
        let old = std::mem::take(&mut *known);
        *known = found
            .into_iter()
            .map(|(name, address)| {
                let same = |device: &&Arc<Device>| device.name == name && device.address == address;
                old.iter().find(same).cloned().unwrap_or_else(|| {
                    Arc::new(Device {
                        name,
                        address,
                        state: Mutex::default(),
                        conn: Mutex::default(),
                    })
                })
            })
            .collect();
        for device in old {
            if !known.iter().any(|kept| Arc::ptr_eq(kept, &device))
                && let Some(conn) = lock(&device.conn).take()
            {
                conn.close();
            }
        }
    }

    pub(crate) fn sample() -> Devices {
        let devices = Devices::default();
        let device = |name: &str, state| {
            Arc::new(Device {
                name: name.into(),
                address: format!("alex@{name}"),
                state: Mutex::new(state),
                conn: Mutex::default(),
            })
        };
        let mac = Info {
            version: "0.1.0".into(),
            os: "macos".into(),
            arch: "aarch64".into(),
            processors: 8,
            programs: vec!["claude".into()],
            ..Info::default()
        };
        *lock(&devices.0.known) = vec![
            device("mac", State::Ready(mac)),
            device(
                "windows-pc",
                State::Failed("ssh: connect to host windows-pc: No route to host".into()),
            ),
        ];
        devices
    }

    pub(crate) fn set_waker(&self, waker: Waker) {
        *lock(&self.0.waker) = waker;
    }

    fn wake(&self) {
        lock(&self.0.waker).wake();
    }

    pub(crate) fn look_for(&self, programs: Vec<String>) {
        *lock(&self.0.programs) = programs;
    }

    pub(crate) fn all(&self) -> Vec<Arc<Device>> {
        lock(&self.0.known).clone()
    }

    fn find(&self, name: &str) -> Result<Arc<Device>, String> {
        let known = lock(&self.0.known);
        let found = known.iter().find(|device| device.name == name).cloned();
        found.ok_or_else(|| format!("There is no device {name}. Add it under Settings."))
    }

    pub(crate) fn state(&self, name: &str) -> State {
        self.find(name)
            .map_or_else(State::Failed, |device| device.state())
    }

    pub(crate) fn is_ready(&self, name: &str) -> bool {
        matches!(self.state(name), State::Ready(_))
    }

    /// The commands that run on devices now.
    pub(crate) fn running(&self) -> Vec<Running> {
        lock(&self.0.running).clone()
    }

    /// The connection to a device, which is made when there is none.
    pub(crate) fn connect(&self, name: &str) -> Result<(Conn, Info), String> {
        let device = self.find(name)?;
        let mut open = lock(&device.conn);
        if let (Some(conn), State::Ready(info)) = (&*open, device.state())
            && !conn.is_closed()
        {
            return Ok((conn.clone(), info));
        }
        *open = None;
        self.enter(&device, State::Connecting);
        match self.reach(&device) {
            Ok((conn, info)) => {
                *open = Some(conn.clone());
                self.enter(&device, State::Ready(info.clone()));
                let (devices, answering) = (self.clone(), conn.clone());
                let device = Arc::clone(&device);
                std::thread::spawn(move || devices.answer(&device, &answering));
                Ok((conn, info))
            }
            Err(error) => {
                self.enter(&device, State::Failed(error.clone()));
                Err(format!("{name} can't be reached: {error}"))
            }
        }
    }

    fn enter(&self, device: &Device, state: State) {
        *lock(&device.state) = state;
        self.wake();
    }

    fn reach(&self, device: &Device) -> Result<(Conn, Info), String> {
        let root = self.root().ok_or("This is a sample.")?;
        let programs = lock(&self.0.programs).clone();
        let hello = hello(client(root)?, true, programs);
        // An executor on this computer, which only tests have.
        #[cfg(test)]
        if device.address.starts_with('/') {
            let conn = Conn::connect(&device.address).map_err(|e| e.to_string())?;
            let info = ask::<Info>(&conn, &hello)?;
            return Ok((conn, info));
        }
        let key = root.join(&device.name).join("key");
        dial(ssh(&key, &device.address, CONNECT), &hello)
    }

    /// Answers what agents on the device ask, until the connection ends.
    fn answer(&self, device: &Device, conn: &Conn) {
        while let Some(call) = conn.next_call() {
            let (devices, name) = (self.clone(), device.name.clone());
            std::thread::spawn(move || {
                if let (Ok(Some(ask)), Some(answer)) = (call.recv::<Ask>(), devices.0.answer.get())
                {
                    drop(call.reply(&answer(&name, ask)));
                }
            });
        }
        let is_current = lock(&device.conn).as_ref().is_some_and(Conn::is_closed);
        if is_current {
            self.enter(device, State::Failed("The connection was lost.".into()));
        }
    }

    /// Runs a command on a copy of the agent's folders as they are now. Returns what it wrote and how
    /// it ended.
    pub(crate) fn run(
        &self,
        job: &Job,
        is_cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<String, String> {
        let folder = match job.folder.as_str() {
            "" => job.folders.first().map(|(name, _)| name.as_str()),
            name => job
                .folders
                .iter()
                .map(|(n, _)| n.as_str())
                .find(|n| *n == name),
        };
        let folder = folder.ok_or("The project has no git repository of that name.")?;
        if !MINUTES.contains(&job.minutes) {
            return Err(format!(
                "A command can take {} to {} minutes.",
                MINUTES.start(),
                MINUTES.end()
            ));
        }
        lock(&self.0.running).push(job.running.clone());
        self.wake();
        let ran = self.run_in(job, folder, is_cancelled);
        let mut running = lock(&self.0.running);
        if let Some(at) = running.iter().position(|other| *other == job.running) {
            running.remove(at);
        }
        drop(running);
        self.wake();
        ran
    }

    fn run_in(
        &self,
        job: &Job,
        folder: &str,
        is_cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<String, String> {
        let Running {
            project,
            agent,
            device,
            command,
        } = &job.running;
        let (conn, _) = self.connect(device)?;
        let trees = give(&conn, project, agent, &job.folders)?;
        let started = Instant::now();
        let call = conn.open();
        call.send(&Request::Run {
            project: project.clone(),
            agent: agent.clone(),
            trees,
            folder: folder.into(),
            command: command.clone(),
            seconds: job.minutes * 60,
        })
        .and_then(|()| call.finish())
        .map_err(lost)?;
        let mut log = Log::new(self.log_file(device, project, agent)?);
        let done = AtomicBool::new(false);
        let ended = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    if is_cancelled() {
                        return call.cancel();
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            });
            let ended = loop {
                match call.recv::<Event>() {
                    Ok(Some(Event::Output(bytes))) => log.add(&bytes),
                    Ok(Some(Event::Ended(code, why))) => break Ok((code, why)),
                    Ok(None) => break Err("The device stopped answering.".to_owned()),
                    Err(e) => break Err(lost(e)),
                }
            };
            done.store(true, Ordering::Relaxed);
            ended
        });
        let seconds = started.elapsed().as_secs();
        let how = match ended {
            Ok((Some(code), _)) => format!("Exit code {code} after {seconds} s on {device}."),
            Ok((None, why)) => format!("{why} It ran {seconds} s on {device}."),
            Err(why) => why,
        };
        Ok(format!("{how}\n\n{}", log.text()))
    }

    fn log_file(&self, device: &str, project: &str, agent: &str) -> Result<PathBuf, String> {
        let root = self.root().ok_or("This is a sample.")?;
        let dir = root.join(device).join("logs");
        std::fs::create_dir_all(&dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
        Ok(dir.join(format!("{project}-{agent}.log")))
    }
}

impl Device {
    pub(crate) fn state(&self) -> State {
        lock(&self.state).clone()
    }
}

/// The output of a command: all of it in a file, and its start and end for the agent.
struct Log {
    path: PathBuf,
    file: Option<File>,
    head: Vec<u8>,
    tail: VecDeque<u8>,
    length: usize,
}

impl Log {
    fn new(path: PathBuf) -> Log {
        Log {
            file: File::create(&path).ok(),
            path,
            head: Vec::new(),
            tail: VecDeque::new(),
            length: 0,
        }
    }

    fn add(&mut self, bytes: &[u8]) {
        if self.length < LOG
            && let Some(file) = &mut self.file
        {
            drop(file.write_all(bytes));
        }
        self.length += bytes.len();
        let (first, rest) = bytes.split_at(bytes.len().min(HEAD - self.head.len()));
        self.head.extend_from_slice(first);
        self.tail.extend(rest);
        let over = self.tail.len().saturating_sub(TAIL);
        self.tail.drain(..over);
    }

    fn text(mut self) -> String {
        let left_out = self.length - self.head.len() - self.tail.len();
        let head = String::from_utf8_lossy(&self.head).into_owned();
        let tail = String::from_utf8_lossy(self.tail.make_contiguous()).into_owned();
        match (self.length, left_out) {
            (0, _) => "It wrote nothing.".into(),
            (_, 0) => head + &tail,
            (_, left_out) => format!(
                "{head}\n\n[{left_out} bytes left out; all of it is in {}]\n\n{tail}",
                self.path.display()
            ),
        }
    }
}

/// Sends commits of the repository in `dir`, which the device then has under the names in `refs`.
pub(crate) fn send(
    conn: &Conn,
    project: &str,
    folder: &str,
    dir: &Path,
    refs: Vec<(String, String)>,
) -> Result<(), String> {
    let have: Vec<String> = ask(
        conn,
        &Request::Haves {
            project: project.into(),
            folder: folder.into(),
        },
    )?;
    let commits: Vec<String> = refs.iter().map(|(_, commit)| commit.clone()).collect();
    let call = conn.open();
    call.send(&Request::Give {
        project: project.into(),
        folder: folder.into(),
        refs,
    })
    .map_err(lost)?;
    transfer::send(dir, &commits, &have, &call)?;
    let given: Option<Result<(), String>> = call.recv().map_err(lost)?;
    given.unwrap_or_else(|| Err("The device stopped answering.".into()))
}

/// Sends `folders` as they are now, committed or not.
pub(crate) fn give(
    conn: &Conn,
    project: &str,
    agent: &str,
    folders: &[(String, PathBuf)],
) -> Result<Vec<Tree>, String> {
    let mut trees = Vec::new();
    for (folder, dir) in folders {
        let (head, snapshot) = transfer::snapshot(dir).map_err(|e| format!("{folder}: {e}"))?;
        let name = format!("refs/tess-code/from/{agent}");
        send(conn, project, folder, dir, vec![(name, snapshot.clone())])
            .map_err(|e| format!("{folder} can't be sent: {e}"))?;
        trees.push(Tree {
            folder: folder.clone(),
            head,
            snapshot,
        });
    }
    Ok(trees)
}

/// Gets the commits of an agent on a device into the repository in `dir`. Returns how its folder is
/// there, for [`transfer::mirror`], or `None` when nothing changed.
pub(crate) fn take(
    conn: &Conn,
    project: &str,
    (agent, there): (&str, &str),
    folder: &str,
    dir: &Path,
) -> Result<Option<Tree>, String> {
    let known = transfer::mirrored_tree(dir, agent, folder);
    let call = conn.open();
    call.send(&Request::Take {
        project: project.into(),
        agent: there.into(),
        folder: folder.into(),
        known: known.clone(),
        have: transfer::haves(dir)?,
    })
    .and_then(|()| call.finish())
    .map_err(lost)?;
    let tree: Option<Result<Tree, String>> = call.recv().map_err(lost)?;
    let tree = tree.ok_or("The device stopped answering.")??;
    if tree == known {
        return Ok(None);
    }
    transfer::receive(dir, &call)?;
    Ok(Some(tree))
}

/// Sends the branch the project's own folder is on, so that an agent on the device can merge it.
/// Returns the commit it is at.
pub(crate) fn send_branch(
    conn: &Conn,
    project: &str,
    folder: &str,
    dir: &Path,
    last: &str,
) -> Result<String, String> {
    let head = git(dir, &["rev-parse", "HEAD"])?;
    let branch = git(dir, &["symbolic-ref", "--quiet", "HEAD"]);
    if let Ok(branch) = branch
        && head != last
    {
        send(conn, project, folder, dir, vec![(branch, head.clone())])?;
    }
    Ok(head)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::git::tests::{Scratch, commit};

    /// Devices with one that is an executor in a folder of this computer.
    pub(crate) fn local(scratch: &Scratch) -> (Devices, PathBuf) {
        let (root, there) = (scratch.0.join("devices"), scratch.0.join("there"));
        let serving = there.clone();
        std::thread::spawn(move || tess_code_executor::daemon::serve(&serving));
        let socket = tess_code_executor::daemon::socket(&there);
        let started = Instant::now();
        while Conn::connect(&socket).is_err() {
            assert!(started.elapsed().as_secs() < 30, "no executor");
            std::thread::sleep(Duration::from_millis(20));
        }
        std::fs::create_dir_all(root.join("box")).expect("device");
        let address = socket.to_string_lossy();
        std::fs::write(root.join("box/address"), &*address).expect("address");
        let devices = Devices::default();
        devices.look_for(vec!["sh".into()]);
        drop(devices.0.root.set(root));
        devices.reload();
        (devices, there)
    }

    fn job(app: &Path, command: &str) -> Job {
        Job {
            running: Running {
                project: "p".into(),
                agent: "two".into(),
                device: "box".into(),
                command: command.into(),
            },
            folders: vec![("app".into(), app.into())],
            folder: String::new(),
            minutes: 1,
        }
    }

    #[test]
    fn a_command_gets_the_files_as_they_are_and_gives_its_output() {
        let scratch = Scratch::new("run-on");
        let app = scratch.repository("app");
        commit(&app, "a", "1");
        std::fs::write(app.join("draft"), "mine\n").expect("write");
        let (devices, _) = local(&scratch);
        let never = || false;
        let ran = devices.run(&job(&app, "cat draft; exit 2"), &never);
        let ran = ran.expect("ran");
        assert!(
            ran.starts_with("Exit code 2 after") && ran.ends_with("\n\nmine\n"),
            "{ran}"
        );
        assert!(devices.running().is_empty());

        let long = "i=0; while [ $i -lt 9000 ]; do echo line $i; i=$((i+1)); done";
        let ran = devices.run(&job(&app, long), &never).expect("ran");
        assert!(ran.contains("line 0\n") && ran.ends_with("line 8999\n") && ran.len() < 40_000);
        let log = devices.log_file("box", "p", "two").expect("log");
        assert!(ran.contains(&log.to_string_lossy().into_owned()));
        assert_eq!(
            std::fs::read_to_string(log).expect("log").lines().count(),
            9000
        );

        let started = Instant::now();
        let cancelled = || started.elapsed() > Duration::from_millis(500);
        drop(devices.run(&job(&app, "sleep 30"), &cancelled));
        assert!(started.elapsed() < Duration::from_secs(15));

        let mut other = job(&app, "true");
        other.folder = "nothing".into();
        assert!(devices.run(&other, &never).is_err());
        other = job(&app, "true");
        other.running.device = "gone".into();
        assert!(devices.run(&other, &never).is_err());
    }

    /// Runs `TESS_CODE_TRY` on the device in the folder `TESS_CODE_DEVICE`, with this repository.
    #[test]
    #[ignore = "needs a device"]
    fn a_real_device() {
        let device = PathBuf::from(std::env::var_os("TESS_CODE_DEVICE").expect("a device"));
        let command = std::env::var("TESS_CODE_TRY").expect("a command");
        let name = device.file_name().and_then(|n| n.to_str()).expect("a name");
        let devices = Devices::default();
        drop(
            devices
                .0
                .root
                .set(device.parent().expect("a folder").into()),
        );
        devices.reload();
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut job = job(&repository, &command);
        job.running.device = name.into();
        job.running.project = "try".into();
        job.minutes = 30;
        for _ in 0..2 {
            let started = Instant::now();
            let ran = devices.run(&job, &|| false).expect("ran");
            drop(writeln!(
                std::io::stdout(),
                "{ran}\n== {:?} in all",
                started.elapsed()
            ));
        }
    }

    #[test]
    fn an_address_is_nothing_but_an_address() {
        for good in ["mac", "me@10.0.0.2", "ssh://me@host:2222"] {
            assert!(is_address(good), "{good}");
        }
        for bad in ["", "-oProxyCommand=x", "a b", "a;b", "a\nb", "$(x)"] {
            assert!(!is_address(bad), "{bad}");
        }
    }
}
