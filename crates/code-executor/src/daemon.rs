//! What runs in the owner's session on the device: it answers the app and keeps the programs.
//!
//! Under `~/.tess-code`, `bin/` has the program, `run/` the socket and `work/CLIENT/PROJECT/` the
//! work: `repos/FOLDER.git`, `runs/AGENT/FOLDER` for commands and `agents/AGENT/FOLDER` for agents.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use g1::ipc::{Call, Conn, Listener, Message, Peer};
use g1::proc::{Options, capture, spawn};

use crate::AGENT;
use crate::git::git;
use crate::protocol::{Ask, CHUNK, Event, File, Info, Output, PROTOCOL, Program, Request, Tree};
use crate::session::{Owner, Session};
use crate::transfer::{self, is_id, is_name};

/// The name of the folder in the owner's home.
pub const FOLDER: &str = ".tess-code";

/// The folder everything is in.
pub fn root() -> Result<PathBuf, String> {
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let home = std::env::var_os(home).ok_or_else(|| format!("{home} is unset"))?;
    Ok(PathBuf::from(home).join(FOLDER))
}

pub fn socket(root: &Path) -> PathBuf {
    root.join("run").join("socket")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The `PATH` of the owner's shell. A program that the session starts doesn't have what the shell's
/// files add to it, such as the folders of Homebrew and cargo.
fn search_path() -> OsString {
    let own = std::env::var_os("PATH").unwrap_or_default();
    if cfg!(windows) {
        return own;
    }
    const MARK: &str = "=tess-code=";
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
    let ask = |flags: &str| {
        let mut command = Command::new(&shell);
        command.args([flags, &format!("printf '%s' \"{MARK}$PATH{MARK}\"")]);
        let options = Options {
            timeout: Some(Duration::from_secs(10)),
            ..Options::default()
        };
        let output = capture(command, options).ok()?;
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        let found = text.split(MARK).nth(1).filter(|path| path.contains('/'))?;
        Some(found.to_owned())
    };
    let found = ask("-lic").or_else(|| ask("-lc"));
    let mut folders: Vec<PathBuf> = found
        .iter()
        .flat_map(|path| std::env::split_paths(path).collect::<Vec<_>>())
        .collect();
    folders.extend(std::env::split_paths(&own));
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        folders.extend(
            [".local/bin", ".cargo/bin", ".opencode/bin", ".bun/bin"].map(|d| home.join(d)),
        );
    }
    let mut unique: Vec<PathBuf> = Vec::new();
    for folder in folders {
        if !unique.contains(&folder) {
            unique.push(folder);
        }
    }
    std::env::join_paths(unique).unwrap_or(own)
}

fn find(program: &str, path: &OsString) -> Option<PathBuf> {
    let endings: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    let given = Path::new(program);
    if given.is_absolute() {
        return given.is_file().then(|| given.to_owned());
    }
    if !is_name(program) {
        return None;
    }
    std::env::split_paths(path)
        .flat_map(|dir| {
            endings
                .iter()
                .map(move |end| dir.join(format!("{program}{end}")))
        })
        .find(|path| path.is_file())
}

/// The variables of the graphical session on Linux, which it gives to the service manager after this
/// program started.
fn session_variables() -> Vec<(String, String)> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    let mut command = Command::new("systemctl");
    command.args(["--user", "show-environment"]);
    let options = Options {
        timeout: Some(Duration::from_secs(3)),
        ..Options::default()
    };
    let Ok(output) = capture(command, options) else {
        return Vec::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(name, value)| {
            let wanted = [
                "DISPLAY",
                "WAYLAND_DISPLAY",
                "XAUTHORITY",
                "XDG_CURRENT_DESKTOP",
            ];
            wanted.contains(name) && !value.starts_with('$')
        })
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

struct Daemon {
    root: PathBuf,
    path: Mutex<OsString>,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    /// The connections that answer the questions of agents, by client, with a number of their own.
    clients: Mutex<HashMap<String, (u64, Conn)>>,
    /// One change to a folder of the work at a time.
    busy: Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>,
    count: AtomicU64,
}

type Answer<T> = Result<T, String>;

/// A repository, where a worktree of it goes, and the commit to have there.
type Checkout = (PathBuf, PathBuf, String);

/// Whether both are the same user, as the operating system says.
fn is_same(a: &Peer, b: &Peer) -> bool {
    (a.uid.is_some() || a.sid.is_some()) && a.uid == b.uid && a.sid == b.sid
}

/// Answers on the socket under `root` until the program is stopped.
pub fn serve(root: &Path) -> Result<(), String> {
    let run = root.join("run");
    std::fs::create_dir_all(&run).map_err(|e| format!("can't make {}: {e}", run.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("can't protect {}: {e}", root.display()))?;
    }
    let listener =
        Listener::bind(socket(root)).map_err(|e| format!("can't open the socket: {e}"))?;
    let (own, _other) = g1::ipc::pair().map_err(|e| e.to_string())?;
    let own = Conn::from_fd(own)
        .map_err(|e| e.to_string())?
        .peer()
        .clone();
    let daemon = Arc::new(Daemon {
        root: root.into(),
        path: Mutex::new(search_path()),
        sessions: Mutex::default(),
        clients: Mutex::default(),
        busy: Mutex::default(),
        count: AtomicU64::new(1),
    });
    loop {
        match listener.accept() {
            Ok(conn) if is_same(conn.peer(), &own) => {
                let daemon = Arc::clone(&daemon);
                std::thread::spawn(move || daemon.answer(&conn));
            }
            Ok(conn) => conn.close(),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

impl Daemon {
    fn answer(self: &Arc<Self>, conn: &Conn) {
        let number = self.count.fetch_add(1, Ordering::Relaxed);
        let mut client = None;
        while let Some(call) = conn.next_call() {
            let Ok(Some(request)) = call.recv::<Request>() else {
                continue;
            };
            match request {
                Request::Hello {
                    protocol,
                    client: name,
                    answers,
                    programs,
                } => {
                    let info = self.hello(protocol, &name, &programs);
                    if info.is_ok() {
                        if answers {
                            lock(&self.clients).insert(name.clone(), (number, conn.clone()));
                        }
                        client = Some(name);
                    }
                    drop(call.reply(&info));
                }
                request => {
                    let (daemon, client) = (Arc::clone(self), client.clone());
                    std::thread::spawn(move || daemon.handle(client, request, call));
                }
            }
        }
        if let Some(client) = client {
            let mut clients = lock(&self.clients);
            if clients.get(&client).is_some_and(|(of, _)| *of == number) {
                clients.remove(&client);
            }
        }
    }

    fn hello(&self, protocol: u32, client: &str, programs: &[String]) -> Answer<Info> {
        if protocol != PROTOCOL {
            return Err(format!(
                "The executor on this device is version {}, which doesn't fit this app. Update it \
                 under Settings, Devices.",
                env!("CARGO_PKG_VERSION")
            ));
        }
        if !is_name(client) {
            return Err("That is no name for a client.".into());
        }
        if programs.is_empty() {
            return Ok(Info::default());
        }
        // Programs may have been installed since.
        *lock(&self.path) = search_path();
        let path = lock(&self.path).clone();
        let processors = std::thread::available_parallelism().map_or(1, |count| count.get() as u64);
        let executor = std::env::current_exe().map_err(|e| e.to_string())?;
        Ok(Info {
            version: env!("CARGO_PKG_VERSION").into(),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            processors,
            executor: executor.to_string_lossy().into_owned(),
            programs: programs
                .iter()
                .filter(|program| find(program, &path).is_some())
                .cloned()
                .collect(),
        })
    }

    fn handle(self: &Arc<Self>, client: Option<String>, request: Request, call: Call) {
        fn reply<T: Message>(call: &Call, answer: Answer<T>) {
            drop(call.reply(&answer));
        }
        // Agents on the device ask without a greeting; their token says who they are.
        if let Request::Ask(ask) = request {
            return reply(&call, self.ask(ask));
        }
        let Some(client) = client else {
            return call.cancel();
        };
        match request {
            Request::Hello { .. } | Request::Ask(_) => {}
            Request::Haves { project, folder } => {
                let repository = self.repository(&client, &project, &folder);
                reply(&call, repository.and_then(|dir| transfer::haves(&dir)));
            }
            Request::Give {
                project,
                folder,
                refs,
            } => {
                let given = self.repository(&client, &project, &folder).and_then(|dir| {
                    transfer::receive(&dir, &call)?;
                    for (name, commit) in &refs {
                        transfer::set(&dir, name, commit)?;
                    }
                    Ok(())
                });
                reply(&call, given);
            }
            Request::Take {
                project,
                agent,
                folder,
                known,
                have,
            } => self.take(&client, (&project, &agent, &folder), &known, &have, &call),
            Request::Run {
                project,
                agent,
                trees,
                folder,
                command,
                seconds,
            } => {
                let place = self.runs(&client, &project, &agent, &trees, &folder);
                match place {
                    Ok(place) => {
                        let lock_of = self.lock_of(&place.0);
                        let _one = lock(&lock_of);
                        let ready = checkout_all(&place.1);
                        match ready {
                            Ok(()) => self.run(&place.0, &command, seconds, call),
                            Err(error) => drop(call.reply(&Event::Ended(None, error))),
                        }
                    }
                    Err(error) => drop(call.reply(&Event::Ended(None, error))),
                }
            }
            Request::Open {
                project,
                agent,
                branch,
                trees,
                files,
            } => {
                let opened = self.open(&client, (&project, &agent, &branch), &trees, &files);
                reply(&call, opened);
            }
            Request::Start {
                session,
                project,
                agent,
                folder,
                conversation,
                token,
                program,
            } => {
                let owner = Owner {
                    client: client.clone(),
                    project,
                    agent,
                    conversation,
                    token,
                };
                let id = format!("{client}/{session}");
                reply(&call, self.start(&id, owner, &folder, &program));
            }
            Request::Attach {
                session,
                columns,
                rows,
            } => {
                let found = lock(&self.sessions)
                    .get(&format!("{client}/{session}"))
                    .cloned();
                match found {
                    Some(session) => session.attach(&Arc::new(call), columns, rows),
                    None => drop(call.reply(&Output::Missing)),
                }
            }
            Request::End { session } => {
                let ended = lock(&self.sessions).remove(&format!("{client}/{session}"));
                if let Some(session) = ended {
                    session.end();
                }
                reply(&call, Ok(()));
            }
            Request::Close {
                project,
                agent,
                seen,
            } => reply(&call, self.close(&client, &project, &agent, &seen)),
            Request::Forget => reply(&call, self.forget(&client)),
        }
    }

    /// Passes the question of an agent on to the app that started it.
    fn ask(&self, ask: Ask) -> Answer<String> {
        let sessions = lock(&self.sessions);
        let session = sessions.values().find(|session| session.token == ask.token);
        let client = session.map(|session| session.client.clone());
        drop(sessions);
        let client = client.ok_or("This agent isn't one of the Code app.")?;
        let conn = lock(&self.clients)
            .get(&client)
            .map(|(_, conn)| conn.clone());
        let conn = conn.ok_or("The Code app isn't connected now. Try again later.")?;
        conn.request::<Ask, Answer<String>>(&ask)
            .map_err(|e| format!("The Code app doesn't answer: {e}"))?
    }

    fn work(&self, client: &str, project: &str) -> Answer<PathBuf> {
        if !is_name(client) || !is_name(project) {
            return Err(format!("{project} can't be a folder here."));
        }
        Ok(self.root.join("work").join(client).join(project))
    }

    /// `kind` is `runs` or `agents`.
    fn place(
        &self,
        client: &str,
        project: &str,
        kind: &str,
        agent: &str,
        folder: &str,
    ) -> Answer<PathBuf> {
        if !is_name(agent) || !is_name(folder) {
            return Err(format!("{agent}/{folder} can't be a folder here."));
        }
        Ok(self
            .work(client, project)?
            .join(kind)
            .join(agent)
            .join(folder))
    }

    fn lock_of(&self, dir: &Path) -> Arc<Mutex<()>> {
        Arc::clone(lock(&self.busy).entry(dir.into()).or_default())
    }

    /// The repository of a folder, which is made the first time.
    fn repository(&self, client: &str, project: &str, folder: &str) -> Answer<PathBuf> {
        if !is_name(folder) {
            return Err(format!("{folder} can't be a folder here."));
        }
        let dir = self.work(client, project)?;
        let dir = dir.join("repos").join(format!("{folder}.git"));
        let lock_of = self.lock_of(&dir);
        let _one = lock(&lock_of);
        if !dir.join("HEAD").exists() {
            std::fs::create_dir_all(&dir)
                .map_err(|e| format!("can't make {}: {e}", dir.display()))?;
            git(&dir, &["init", "--quiet", "--bare"])?;
            for (name, value) in [
                // Files are the same on every system.
                ("core.autocrlf", "false"),
                ("core.longpaths", "true"),
                ("gc.auto", "0"),
            ] {
                git(&dir, &["config", name, value])?;
            }
        }
        Ok(dir)
    }

    /// Where a command runs, and what has to be checked out for it: the repository, the place and
    /// the commit of each folder.
    fn runs(
        &self,
        client: &str,
        project: &str,
        agent: &str,
        trees: &[Tree],
        folder: &str,
    ) -> Answer<(PathBuf, Vec<Checkout>)> {
        let mut places = Vec::new();
        for tree in trees {
            if !is_id(&tree.snapshot) {
                return Err("That is no commit.".into());
            }
            places.push((
                self.repository(client, project, &tree.folder)?,
                self.place(client, project, "runs", agent, &tree.folder)?,
                tree.snapshot.clone(),
            ));
        }
        let place = self.place(client, project, "runs", agent, folder)?;
        if !places.iter().any(|(_, at, _)| *at == place) {
            return Err(format!("{folder} wasn't sent."));
        }
        Ok((place, places))
    }

    /// The variables a program gets beside those of this one.
    fn prepare(&self, command: &mut Command) {
        command
            .env("PATH", lock(&self.path).clone())
            .envs(session_variables())
            .env_remove("CLAUDECODE");
        if cfg!(target_os = "macos") && std::env::var_os("LANG").is_none() {
            command.env("LANG", "en_US.UTF-8");
        }
    }

    fn run(&self, dir: &Path, text: &str, seconds: u64, call: Call) {
        let failed = |call: &Call, error: String| drop(call.reply(&Event::Ended(None, error)));
        let mut command = shell_command(text);
        command.current_dir(dir).stdin(Stdio::null());
        self.prepare(&mut command);
        // One pipe for both, so that what is written stays in order.
        let piped = std::io::pipe().and_then(|(reader, writer)| {
            command.stdout(writer.try_clone()?).stderr(writer);
            Ok(reader)
        });
        let mut reader = match piped {
            Ok(reader) => reader,
            Err(e) => return failed(&call, format!("can't make a pipe: {e}")),
        };
        let mut child = match spawn(command, Options::default()) {
            Ok(child) => child,
            Err(e) => return failed(&call, format!("It doesn't start: {e}")),
        };
        let call = Arc::new(call);
        let sending = Arc::clone(&call);
        let output = std::thread::spawn(move || {
            let mut bytes = vec![0; CHUNK];
            while let Ok(read @ 1..) = reader.read(&mut bytes) {
                if sending
                    .send(&Event::Output(bytes[..read].to_vec()))
                    .is_err()
                {
                    return;
                }
            }
        });
        let started = Instant::now();
        let ended = loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    break Event::Ended(Some(status.code().unwrap_or(-1)), String::new());
                }
                Ok(None) => {}
                Err(e) => break Event::Ended(None, e.to_string()),
            }
            if call.is_cancelled() {
                break Event::Ended(None, "It was cancelled.".into());
            }
            if started.elapsed() > Duration::from_secs(seconds) {
                break Event::Ended(None, format!("It was stopped after {seconds} seconds."));
            }
            std::thread::sleep(Duration::from_millis(30));
        };
        drop(child.kill_tree());
        drop(child);
        // A program it left behind can hold the pipe open.
        let patience = Instant::now();
        while !output.is_finished() && patience.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(call.reply(&ended));
    }

    fn take(
        &self,
        client: &str,
        (project, agent, folder): (&str, &str, &str),
        known: &Tree,
        have: &[String],
        call: &Call,
    ) {
        let taken = self
            .place(client, project, "agents", agent, folder)
            .and_then(|dir| {
                if !dir.join(".git").exists() {
                    return Err(format!("{agent} has no {folder} on this device."));
                }
                let (head, snapshot) = transfer::snapshot(&dir)?;
                let tree = Tree {
                    folder: folder.into(),
                    head,
                    snapshot,
                };
                Ok((dir, tree))
            });
        match taken {
            Err(error) => drop(call.reply(&Answer::<Tree>::Err(error))),
            Ok((_, tree)) if tree == *known => drop(call.reply(&Answer::Ok(tree))),
            Ok((dir, tree)) => {
                let commits = [tree.head.clone(), tree.snapshot.clone()];
                if call.send(&Answer::Ok(tree)).is_ok()
                    && transfer::send(&dir, &commits, have, call).is_err()
                {
                    call.cancel();
                }
            }
        }
    }

    fn open(
        &self,
        client: &str,
        (project, agent, branch): (&str, &str, &str),
        trees: &[Tree],
        files: &[File],
    ) -> Answer<Vec<String>> {
        let mut paths = Vec::new();
        for tree in trees {
            let repository = self.repository(client, project, &tree.folder)?;
            let dir = self.place(client, project, "agents", agent, &tree.folder)?;
            if !dir.join(".git").exists() {
                let branch_name = format!("refs/heads/{branch}");
                drop(git(&repository, &["worktree", "prune"]));
                transfer::set(&repository, &branch_name, &tree.head)?;
                let parent = dir.parent().unwrap_or(&dir);
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("can't make {}: {e}", parent.display()))?;
                let at = dir.to_string_lossy();
                git(&repository, &["worktree", "add", "--quiet", &at, branch])?;
                if tree.snapshot != tree.head {
                    git(&dir, &["read-tree", "-u", "--reset", &tree.snapshot])?;
                    git(&dir, &["read-tree", &tree.head])?;
                }
            }
            let own = files.iter().filter(|file| file.folder == tree.folder);
            place_files(&dir, &own.collect::<Vec<_>>())?;
            paths.push(dir.to_string_lossy().into_owned());
        }
        Ok(paths)
    }

    fn start(&self, id: &str, owner: Owner, folder: &str, program: &Program) -> Answer<String> {
        let dir = self.place(
            &owner.client,
            &owner.project,
            "agents",
            &owner.agent,
            folder,
        )?;
        let mut sessions = lock(&self.sessions);
        if let Some(old) = sessions.get(id) {
            if !old.has_ended() && old.conversation == owner.conversation {
                return Ok(old.token.clone());
            }
            old.end();
            sessions.remove(id);
        }
        let mut command = if program.name.is_empty() {
            owners_shell()
        } else {
            let path = lock(&self.path).clone();
            let found = find(&program.name, &path);
            let found = found.ok_or_else(|| format!("{} isn't installed here.", program.name))?;
            Command::new(found)
        };
        self.prepare(&mut command);
        // Its commands for agents are found as `tess-code`.
        let mut path = vec![self.root.join("bin")];
        path.extend(std::env::split_paths(&*lock(&self.path)));
        if let Ok(path) = std::env::join_paths(path) {
            command.env("PATH", path);
        }
        command
            .args(&program.arguments)
            .envs(
                program
                    .environment
                    .iter()
                    .map(|(name, value)| (name, value)),
            )
            .env(AGENT, &owner.token)
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .env("TERM_PROGRAM", "g1")
            .current_dir(dir);
        let token = owner.token.clone();
        sessions.insert(id.into(), Session::start(command, owner)?);
        Ok(token)
    }

    fn close(&self, client: &str, project: &str, agent: &str, seen: &[Tree]) -> Answer<()> {
        lock(&self.sessions).retain(|_, session| {
            let own =
                session.client == client && session.project == project && session.agent == agent;
            if own {
                session.end();
            }
            !own
        });
        let mut left = Vec::new();
        for tree in seen {
            let dir = self.place(client, project, "agents", agent, &tree.folder)?;
            if !dir.join(".git").exists() {
                continue;
            }
            let (head, snapshot) = transfer::snapshot(&dir)?;
            if (&head, &snapshot) != (&tree.head, &tree.snapshot) {
                left.push(format!(
                    "{} has work that isn't on your computer",
                    dir.display()
                ));
                continue;
            }
            let repository = self.repository(client, project, &tree.folder)?;
            git(
                &repository,
                &["worktree", "remove", "--force", &dir.to_string_lossy()],
            )?;
        }
        if !left.is_empty() {
            return Err(left.join(". "));
        }
        for kind in ["agents", "runs"] {
            let dir = self.work(client, project)?.join(kind).join(agent);
            if dir.exists() {
                std::fs::remove_dir_all(&dir)
                    .map_err(|e| format!("can't remove {}: {e}", dir.display()))?;
            }
        }
        Ok(())
    }

    fn forget(&self, client: &str) -> Answer<()> {
        if !is_name(client) {
            return Err("That is no name for a client.".into());
        }
        let work = self.root.join("work").join(client);
        let open = std::fs::read_dir(&work)
            .into_iter()
            .flatten()
            .flatten()
            .any(|project| {
                std::fs::read_dir(project.path().join("agents"))
                    .is_ok_and(|mut agents| agents.next().is_some())
            });
        if open {
            return Err("Agents still have work on this device. Close them first.".into());
        }
        if work.exists() {
            std::fs::remove_dir_all(&work)
                .map_err(|e| format!("can't remove {}: {e}", work.display()))?;
        }
        Ok(())
    }
}

/// `text` as the system's shell runs it.
fn shell_command(text: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new("cmd.exe");
        // `cmd` takes everything between the outer quotes as it is.
        command.raw_arg(format!("/D /S /C \"{text}\""));
        command
    }
    #[cfg(not(windows))]
    {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", text]);
        command
    }
}

fn owners_shell() -> Command {
    if cfg!(windows) {
        return Command::new("powershell.exe");
    }
    let mut command = Command::new(std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into()));
    command.arg("-l");
    command
}

/// Makes each place have exactly its commit. What git ignores stays, so that builds go on from the
/// last one.
fn checkout_all(places: &[Checkout]) -> Answer<()> {
    for (repository, dir, commit) in places {
        if dir.join(".git").exists() {
            git(dir, &["checkout", "--quiet", "--force", "--detach", commit])?;
            git(dir, &["clean", "-fdq"])?;
        } else {
            let parent = dir.parent().unwrap_or(dir);
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("can't make {}: {e}", parent.display()))?;
            drop(git(repository, &["worktree", "prune"]));
            let at = dir.to_string_lossy();
            git(
                repository,
                &["worktree", "add", "--quiet", "--detach", &at, commit],
            )?;
        }
    }
    Ok(())
}

/// Puts files for agents into a checkout, where git doesn't see them. One that git tracks stays.
fn place_files(dir: &Path, files: &[&File]) -> Answer<()> {
    if files.is_empty() {
        return Ok(());
    }
    let mut hidden = Vec::new();
    for file in files {
        let parts: Vec<&str> = file.path.split('/').collect();
        // Names of files may start with a dot here, but `.git` is git's.
        let is_safe = |part: &&str| {
            !part.eq_ignore_ascii_case(".git") && is_name(part.strip_prefix('.').unwrap_or(part))
        };
        if !parts.iter().all(is_safe) {
            return Err(format!("{} can't be a file here.", file.path));
        }
        if git(dir, &["ls-files", "--error-unmatch", "--", &file.path]).is_ok() {
            continue;
        }
        let to = parts.iter().fold(dir.to_owned(), |at, part| at.join(part));
        let mut at = dir.to_owned();
        for part in &parts {
            at.push(part);
            if at.symlink_metadata().is_ok_and(|found| found.is_symlink()) {
                return Err(format!("{} is a link.", at.display()));
            }
        }
        std::fs::create_dir_all(to.parent().unwrap_or(dir))
            .and_then(|()| std::fs::write(&to, &file.bytes))
            .map_err(|e| format!("can't write {}: {e}", to.display()))?;
        #[cfg(unix)]
        if file.executable {
            use std::os::unix::fs::PermissionsExt;
            drop(std::fs::set_permissions(
                &to,
                std::fs::Permissions::from_mode(0o755),
            ));
        }
        hidden.push(format!("/{}", file.path));
    }
    let exclude = dir.join(git(dir, &["rev-parse", "--git-path", "info/exclude"])?);
    let old = std::fs::read_to_string(&exclude).unwrap_or_default();
    let mut new = old.clone();
    for line in hidden {
        if !new.lines().any(|known| known == line) {
            if !new.is_empty() && !new.ends_with('\n') {
                new.push('\n');
            }
            new += &line;
            new.push('\n');
        }
    }
    if new != old {
        if let Some(parent) = exclude.parent() {
            drop(std::fs::create_dir_all(parent));
        }
        std::fs::write(&exclude, new).map_err(|e| format!("can't hide files from git: {e}"))?;
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::protocol::{Input, Question};
    use crate::transfer::tests::{Scratch, commit};
    use crate::transfer::{haves, mirror, mirrored_tree, receive, send, snapshot};

    /// An executor with its work in a folder of its own, and a connection to it.
    fn device(scratch: &Scratch) -> (PathBuf, Conn) {
        let root = scratch.0.join("device");
        let serving = root.clone();
        std::thread::spawn(move || serve(&serving));
        let started = Instant::now();
        let conn = loop {
            match Conn::connect(socket(&root)) {
                Ok(conn) => break conn,
                Err(e) => assert!(started.elapsed().as_secs() < 30, "{e}"),
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let info = conn.request::<Request, Answer<Info>>(&hello(PROTOCOL));
        let info = info.expect("hello").expect("info");
        assert_eq!(info.programs, ["sh"]);
        (root, conn)
    }

    fn hello(protocol: u32) -> Request {
        Request::Hello {
            protocol,
            client: "pc".into(),
            answers: true,
            programs: vec!["sh".into(), "no-such-program".into()],
        }
    }

    fn ask<T: Message>(conn: &Conn, request: Request) -> Answer<T> {
        conn.request(&request).expect("connection")
    }

    /// Brings the checkout in `dir` to the device.
    fn give(conn: &Conn, dir: &Path) -> Tree {
        let (head, id) = snapshot(dir).expect("snapshot");
        let (project, folder) = ("p".to_owned(), "app".to_owned());
        let have = ask::<Vec<String>>(
            conn,
            Request::Haves {
                project: project.clone(),
                folder: folder.clone(),
            },
        );
        let call = conn.open();
        let refs = vec![("refs/tess-code/two".to_owned(), id.clone())];
        call.send(&Request::Give {
            project,
            folder: folder.clone(),
            refs,
        })
        .expect("give");
        send(
            dir,
            &[head.clone(), id.clone()],
            &have.expect("haves"),
            &call,
        )
        .expect("send");
        let given: Answer<()> = call.recv().expect("answer").expect("answer");
        given.expect("given");
        Tree {
            folder,
            head,
            snapshot: id,
        }
    }

    fn run(conn: &Conn, tree: &Tree, command: &str, seconds: u64) -> (String, Event) {
        let call = conn.open();
        call.send(&Request::Run {
            project: "p".into(),
            agent: "two".into(),
            trees: vec![tree.clone()],
            folder: "app".into(),
            command: command.into(),
            seconds,
        })
        .expect("run");
        call.finish().expect("run");
        let mut written = Vec::new();
        loop {
            match call.recv::<Event>().expect("event").expect("event") {
                Event::Output(bytes) => written.extend(bytes),
                ended => return (String::from_utf8_lossy(&written).into_owned(), ended),
            }
        }
    }

    #[test]
    fn a_command_runs_on_the_files_as_they_are_and_keeps_what_it_built() {
        let scratch = Scratch::new("run");
        let app = scratch.repository("app");
        let (_, conn) = device(&scratch);
        std::fs::write(app.join("draft"), "one\n").expect("write");
        let tree = give(&conn, &app);
        let ok = |code| Event::Ended(Some(code), String::new());
        let command = "cat draft readme; mkdir target; echo x > target/x; echo y > y; exit 3";
        assert_eq!(
            run(&conn, &tree, command, 60),
            ("one\nhello\n".into(), ok(3))
        );
        std::fs::remove_file(app.join("draft")).expect("remove");
        std::fs::write(app.join("readme"), "two\n").expect("write");
        commit(&app);
        let tree = give(&conn, &app);
        let (written, _) = run(&conn, &tree, "ls; cat readme target/x", 60);
        assert_eq!(written, "readme\ntarget\ntwo\nx\n");

        let before = Instant::now();
        let (written, ended) = run(&conn, &tree, "echo first; sleep 60 & sleep 60", 1);
        assert_eq!(written, "first\n");
        assert!(matches!(ended, Event::Ended(None, _)));
        assert!(before.elapsed() < Duration::from_secs(20));
        let missing = Tree {
            folder: "../x".into(),
            ..tree
        };
        assert!(matches!(
            run(&conn, &missing, "ls", 9).1,
            Event::Ended(None, _)
        ));
    }

    #[test]
    fn a_cancelled_command_is_ended() {
        let scratch = Scratch::new("cancel");
        let app = scratch.repository("app");
        let (root, conn) = device(&scratch);
        let tree = give(&conn, &app);
        let call = conn.open();
        call.send(&Request::Run {
            project: "p".into(),
            agent: "two".into(),
            trees: vec![tree.clone()],
            folder: "app".into(),
            command: "echo go; sleep 2; echo late > ../../../../late".into(),
            seconds: 60,
        })
        .expect("run");
        call.finish().expect("run");
        assert!(matches!(call.recv(), Ok(Some(Event::Output(_)))));
        drop(call);
        // The same place is free again as soon as the command is gone.
        assert_eq!(run(&conn, &tree, "echo next", 60).0, "next\n");
        std::thread::sleep(Duration::from_millis(2500));
        assert!(!root.join("work/pc/late").exists());
    }

    #[test]
    fn an_agent_works_on_the_device_and_its_work_comes_back() {
        let scratch = Scratch::new("agent");
        let app = scratch.repository("app");
        let (_, conn) = device(&scratch);
        std::fs::write(app.join("draft"), "one\n").expect("write");
        let tree = give(&conn, &app);
        let rules = |path: &str| File {
            folder: "app".into(),
            path: path.into(),
            bytes: b"rules".to_vec(),
            executable: false,
        };
        let open = |files| Request::Open {
            project: "p".into(),
            agent: "two".into(),
            branch: "code/two".into(),
            trees: vec![tree.clone()],
            files,
        };
        for bad in ["../x", ".git/config", "/x", "a//b", "..", ".GIT/x"] {
            assert!(
                ask::<Vec<String>>(&conn, open(vec![rules(bad)])).is_err(),
                "{bad}"
            );
        }
        let files = vec![rules("AGENTS.md"), rules(".claude/x.json"), rules("readme")];
        let paths: Vec<String> = ask(&conn, open(files)).expect("open");
        let there = PathBuf::from(&paths[0]);
        let status = || git(&there, &["status", "--porcelain"]).expect("status");
        assert_eq!(status(), "?? draft");
        assert_eq!(
            std::fs::read(there.join("readme")).expect("read"),
            b"hello\n"
        );

        let start = |conversation: &str, token: &str| Request::Start {
            session: "p/two".into(),
            project: "p".into(),
            agent: "two".into(),
            folder: "app".into(),
            conversation: conversation.into(),
            token: token.into(),
            program: Program {
                name: "sh".into(),
                arguments: vec![
                    "-c".into(),
                    "echo ready; read x; echo got $x; read y; exit 4".into(),
                ],
                environment: Vec::new(),
            },
        };
        assert_eq!(ask(&conn, start("a", "secret")), Ok("secret".to_owned()));
        assert_eq!(ask(&conn, start("a", "other")), Ok("secret".to_owned()));
        let attach = || {
            let call = conn.open();
            call.send(&Request::Attach {
                session: "p/two".into(),
                columns: 90,
                rows: 30,
            })
            .expect("attach");
            call
        };
        let shows = |call: &Call, text: &str| {
            let mut shown = String::new();
            while !shown.contains(text) {
                match call.recv::<Output>().expect("output").expect("output") {
                    Output::Shown(bytes) => shown += &String::from_utf8_lossy(&bytes),
                    Output::Live => {}
                    ended => panic!("{ended:?} after {shown}"),
                }
            }
        };
        let first = attach();
        shows(&first, "ready");
        drop(first);
        let second = attach();
        shows(&second, "ready");
        second
            .send(&Input::Typed(b"this\r".to_vec()))
            .expect("type");
        shows(&second, "got this");

        // Its questions come to the app, with nobody else's token.
        let device = conn.clone();
        let asking = std::thread::spawn(move || {
            let of = |token: &str| {
                let question = Question::Agents;
                let token = token.into();
                ask::<String>(&device, Request::Ask(Ask { token, question }))
            };
            (of("secret"), of("wrong"))
        });
        let call = conn.next_call().expect("question");
        assert_eq!(
            call.recv::<Ask>().expect("ask").expect("ask").token,
            "secret"
        );
        call.reply(&Answer::Ok("you".to_owned())).expect("reply");
        let (right, wrong) = asking.join().expect("asked");
        assert!(right == Ok("you".into()) && wrong.is_err());

        // What it does comes back.
        git(&there, &["config", "user.name", "Alex"]).expect("config");
        git(&there, &["config", "user.email", "alex@example.org"]).expect("config");
        commit(&there);
        std::fs::write(there.join("more"), "2\n").expect("write");
        let at = app.to_string_lossy();
        let copy = scratch.0.join("copy");
        let to = copy.to_string_lossy();
        git(&app, &["worktree", "add", "-q", "-b", "code/two", &to]).expect(&at);
        let take = |known: Tree| {
            let call = conn.open();
            call.send(&Request::Take {
                project: "p".into(),
                agent: "two".into(),
                folder: "app".into(),
                known,
                have: haves(&copy).expect("haves"),
            })
            .expect("take");
            call.finish().expect("take");
            let tree: Answer<Tree> = call.recv().expect("tree").expect("tree");
            let tree = tree.expect("tree");
            receive(&copy, &call).expect("receive");
            tree
        };
        let now = take(Tree::default());
        mirror(&copy, "two", "code/two", &now).expect("mirror");
        assert_eq!(git(&copy, &["status", "--porcelain"]), Ok("?? more".into()));
        assert_eq!(git(&copy, &["show", "HEAD:draft"]), Ok("one".into()));
        assert_eq!(take(mirrored_tree(&copy, "two", "app")), now);

        let close = |seen: Tree| Request::Close {
            project: "p".into(),
            agent: "two".into(),
            seen: vec![seen],
        };
        assert!(ask::<()>(&conn, Request::Forget).is_err());
        assert!(ask::<()>(&conn, close(tree.clone())).is_err());
        assert!(there.exists(), "it has more than was seen");
        assert_eq!(ask::<()>(&conn, close(now)), Ok(()));
        assert!(!there.exists());
        assert_eq!(ask::<()>(&conn, Request::Forget), Ok(()));
    }

    #[test]
    fn a_stranger_gets_nothing() {
        let scratch = Scratch::new("stranger");
        let (root, _conn) = device(&scratch);
        let conn = Conn::connect(socket(&root)).expect("connect");
        let refused = conn.request::<Request, Answer<Info>>(&hello(PROTOCOL + 1));
        assert!(refused.expect("answer").is_err());
        let without = conn.request::<Request, Answer<()>>(&Request::Forget);
        assert!(without.is_err(), "no greeting came before");
    }
}
