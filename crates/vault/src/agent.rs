//! The process that holds the open vault. It starts with the session key once the owner has entered
//! the master password, and it ends to lock the vault, so nothing that is secret outlives it.
//! Without it the vault is locked.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use g1::app::SerJson;
use g1::ipc::{Conn, Listener, Message};

use crate::bw::{Client, Entry, Item, NewLogin, Part, Stop};
use crate::conf::{Conf, NEVER};
use crate::ctap::Refusal;
use crate::hand;
use crate::hid::{self, Progress};
use crate::passkey::{self, Desk, Login, Passkey, Question};

/// How often it looks whether it is time to lock.
const TICK: Duration = Duration::from_secs(5);
/// How often changes from other devices are fetched.
const SYNC: Duration = Duration::from_secs(3600);
/// Where `tess-vault-key` adds a virtual security key to the computer, for as long as the
/// connection lasts.
const KEY: &str = "/run/tess-vault-key.sock";
/// How long a question about a passkey stays on the screen. Browsers give up sooner.
const QUESTION: Duration = Duration::from_secs(180);

#[derive(Debug, Message)]
enum Ask {
    List,
    Get { id: String, part: Part },
    Add(NewLogin),
    Sync,
    LockAfter(u64),
    Ssh(bool),
    Passkeys(bool),
    Lock,
}

#[derive(Debug, Message)]
enum Answer {
    Done,
    Items(Vec<Item>),
    Text(String),
}

type Reply = Result<Answer, String>;

/// The folder of the sockets, which only the owner can enter.
fn folder() -> Result<PathBuf, String> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is unset")?;
    Ok(Path::new(&runtime).join("tess-vault"))
}

fn socket() -> Result<PathBuf, String> {
    Ok(folder()?.join("agent.sock"))
}

fn ask(question: &Ask) -> Result<Answer, Stop> {
    let conn = Conn::connect(socket()?).map_err(|_| Stop::Locked)?;
    let reply: Reply = conn.request(question).map_err(|_| Stop::Locked)?;
    Ok(reply?)
}

/// What is in the vault, if it is open.
pub(crate) fn list() -> Result<Vec<Item>, Stop> {
    match ask(&Ask::List)? {
        Answer::Items(items) => Ok(items),
        _ => Err(Stop::Locked),
    }
}

pub(crate) fn get(item: &Item, part: Part) -> Result<String, Stop> {
    let id = item.id.clone();
    match ask(&Ask::Get { id, part })? {
        Answer::Text(text) => Ok(text),
        _ => Err(Stop::Locked),
    }
}

pub(crate) fn add(new: NewLogin) -> Result<(), Stop> {
    ask(&Ask::Add(new)).map(drop)
}

pub(crate) fn sync() -> Result<(), Stop> {
    ask(&Ask::Sync).map(drop)
}

/// Opens the vault without the password, if the owner wants that and it was open before.
pub(crate) fn resume(home: &Path) -> Result<(), Stop> {
    let kept = Client::new(home).kept_key();
    let kept = kept.filter(|_| Conf::load(home).lock_after == NEVER);
    start(&kept.ok_or(Stop::Locked)?)
}

/// Locks the vault so that only the password opens it.
pub(crate) fn lock_up(home: &Path) -> Result<(), Stop> {
    // Both have to be tried, whatever happens to the other.
    let forgotten = Client::new(home).forget_key();
    lock()?;
    Ok(forgotten?)
}

/// Ends the agent, if the vault is open.
pub(crate) fn lock() -> Result<(), Stop> {
    unless_locked(ask(&Ask::Lock))
}

pub(crate) fn set_lock_after(seconds: u64) -> Result<(), Stop> {
    unless_locked(ask(&Ask::LockAfter(seconds)))
}

pub(crate) fn set_ssh(on: bool) -> Result<(), Stop> {
    unless_locked(ask(&Ask::Ssh(on)))
}

pub(crate) fn set_passkeys(on: bool) -> Result<(), Stop> {
    unless_locked(ask(&Ask::Passkeys(on)))
}

fn unless_locked(answer: Result<Answer, Stop>) -> Result<(), Stop> {
    match answer {
        Ok(_) | Err(Stop::Locked) => Ok(()),
        Err(stop) => Err(stop),
    }
}

/// Starts the agent with the key and waits until the vault is open.
pub(crate) fn start(session: &str) -> Result<(), Stop> {
    let failed = |e: std::io::Error| Stop::Failed(format!("can't keep the vault open: {e}"));
    let program = std::env::current_exe().map_err(failed)?;
    let mut child = Command::new(program)
        .arg("agent")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(failed)?;
    if let Some(mut stdin) = child.stdin.take() {
        writeln!(stdin, "{session}").map_err(failed)?;
    }
    let mut said = String::new();
    if let Some(stdout) = child.stdout.take() {
        BufReader::new(stdout)
            .read_line(&mut said)
            .map_err(failed)?;
    }
    match said.trim() {
        "open" => Ok(()),
        "" => Err(Stop::Failed("The vault didn't stay open.".into())),
        error => Err(Stop::Failed(error.into())),
    }
}

/// OpenSSH's own agent with the keys of the vault.
struct Ssh {
    socket: PathBuf,
    child: Child,
}

/// Ends the agent it runs in as soon as its input ends, which is also when we are killed.
const KEEPER: &str = r#"cat >/dev/null
kill "$SSH_AGENT_PID"
while kill -0 "$SSH_AGENT_PID" 2>/dev/null; do sleep 0.02; done"#;

impl Ssh {
    fn start(folder: &Path) -> Result<Ssh, String> {
        let socket = folder.join("ssh.sock");
        drop(std::fs::remove_file(&socket));
        let child = Command::new("ssh-agent")
            .arg("-a")
            .arg(&socket)
            .args(["sh", "-c", KEEPER])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("can't run ssh-agent: {e}"))?;
        let ssh = Ssh { socket, child };
        let end = Instant::now() + Duration::from_secs(5);
        while UnixStream::connect(&ssh.socket).is_err() {
            if Instant::now() > end {
                return Err("ssh-agent doesn't start".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(ssh)
    }

    /// A key that OpenSSH doesn't take is left out, so that the others still work.
    fn add(&self, key: &str) {
        let child = Command::new("ssh-add")
            .args(["-q", "-"])
            .env("SSH_AUTH_SOCK", &self.socket)
            // It would ask for the passphrase of a key that has one.
            .env("SSH_ASKPASS", "/usr/bin/false")
            .env("SSH_ASKPASS_REQUIRE", "force")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if let Ok(mut child) = child {
            if let Some(mut stdin) = child.stdin.take() {
                drop(writeln!(stdin, "{}", key.trim_end()));
            }
            drop(child.wait());
        }
    }
}

impl Drop for Ssh {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        drop(self.child.wait());
    }
}

/// When something was last done with the vault, on both clocks: one stands still while the computer
/// sleeps, and the other can be set back.
#[derive(Clone, Copy)]
struct Used(Instant, SystemTime);

impl Used {
    fn now() -> Used {
        Used(Instant::now(), SystemTime::now())
    }

    fn longer_ago_than(self, time: Duration) -> bool {
        self.0.elapsed() >= time || self.1.elapsed().is_ok_and(|elapsed| elapsed >= time)
    }
}

struct State {
    entries: Vec<Entry>,
    used: Used,
    lock_after: Duration,
    ssh: Option<Ssh>,
    passkeys: bool,
    /// The connection of the virtual security key, while there is one.
    key: Option<UnixStream>,
}

impl State {
    fn keys(&self) -> Vec<String> {
        let keys = self.entries.iter().filter_map(Entry::private_key);
        keys.map(Into::into).collect()
    }

    fn set_ssh(&mut self, on: bool) -> Result<(), String> {
        // One agent at a time has the socket.
        self.ssh = None;
        if on {
            let ssh = Ssh::start(&folder()?)?;
            self.keys().iter().for_each(|key| ssh.add(key));
            self.ssh = Some(ssh);
        }
        Ok(())
    }
}

struct Agent {
    client: Client,
    session: String,
    state: Mutex<State>,
    /// Held while the client changes its copy of the vault and it is read again.
    changing: Mutex<()>,
}

fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn text(stop: Stop) -> String {
    match stop {
        Stop::Failed(error) => error,
        Stop::Locked | Stop::Code => "The vault is locked.".into(),
        Stop::LoggedOut => "The server has logged this computer out. Log in again.".into(),
    }
}

impl Agent {
    fn state(&self) -> MutexGuard<'_, State> {
        guard(&self.state)
    }

    /// Lets the client change its copy, and reads that.
    fn change(&self, change: impl FnOnce() -> Result<(), Stop>) -> Result<(), Stop> {
        let _changing = guard(&self.changing);
        change()?;
        let entries = self.client.list(&self.session)?;
        let mut state = self.state();
        let before = state.keys();
        state.entries = entries;
        if state.ssh.is_some() && state.keys() != before {
            state.set_ssh(true)?;
        }
        Ok(())
    }

    fn sync(&self) -> Result<(), Stop> {
        self.change(|| self.client.sync(&self.session))
    }

    fn answer(&self, question: Ask) -> Result<Answer, Stop> {
        self.state().used = Used::now();
        match question {
            Ask::List => {
                let state = self.state();
                let mut items: Vec<Item> = state.entries.iter().map(Entry::item).collect();
                items.sort_by_key(|item| item.name.to_lowercase());
                return Ok(Answer::Items(items));
            }
            Ask::Get { id, part } => {
                let text = {
                    let state = self.state();
                    let entry = state.entries.iter().find(|entry| entry.id == id);
                    entry
                        .ok_or_else(|| "This item is gone.".to_owned())?
                        .part(part)?
                };
                return Ok(Answer::Text(match part {
                    Part::Code => self.client.code(&self.session, &id)?,
                    _ => text,
                }));
            }
            Ask::Add(new) => self.change(|| self.client.add(&self.session, &new))?,
            Ask::Sync => self.sync()?,
            Ask::LockAfter(seconds) => {
                self.client.keep_or_forget(&self.session, seconds)?;
                self.state().lock_after = Duration::from_secs(seconds);
            }
            Ask::Ssh(on) => self.state().set_ssh(on)?,
            Ask::Passkeys(on) => {
                let mut state = self.state();
                state.passkeys = on;
                if let Some(key) = state.key.take_if(|_| !on) {
                    drop(key.shutdown(Shutdown::Both));
                }
            }
            // `serve` ends the process for it.
            Ask::Lock => {}
        }
        Ok(Answer::Done)
    }

    fn serve(&self, conn: &Conn) {
        while let Some(call) = conn.next_call() {
            let Ok(Some(question)) = call.recv::<Ask>() else {
                continue;
            };
            if matches!(question, Ask::Lock) {
                self.lock(|| drop(call.reply(&Reply::Ok(Answer::Done))));
            }
            let reply: Reply = self.answer(question).map_err(text);
            drop(call.reply(&reply));
        }
    }

    /// Ends this process, and with it the only place that has the key.
    fn lock(&self, last: impl FnOnce()) -> ! {
        // Never given back, so that nothing reads the vault from here on.
        let mut state = self.state();
        state.ssh = None;
        drop(socket().map(std::fs::remove_file));
        last();
        std::process::exit(0)
    }

    /// Locks the vault on time, or when the desktop is gone, and fetches changes.
    fn watch(&self) {
        let desktop = desktop();
        // The copy can be from an earlier session.
        let mut synced: Option<Instant> = None;
        loop {
            if synced.is_none_or(|at| at.elapsed() >= SYNC) {
                synced = Some(Instant::now());
                // Without the server the vault still works.
                drop(self.sync());
            }
            std::thread::sleep(TICK);
            let (used, after) = {
                let state = self.state();
                (state.used, state.lock_after)
            };
            let gone = desktop
                .as_ref()
                .is_some_and(|desktop| UnixStream::connect(desktop).is_err());
            if gone || used.longer_ago_than(after) {
                self.lock(|| ());
            }
        }
    }
}

/// Keeps a virtual security key in the computer while the vault is open and the owner wants it.
fn offer_key(agent: &Arc<Agent>) {
    loop {
        if agent.state().passkeys
            && let Ok(stream) = UnixStream::connect(KEY)
        {
            {
                let mut state = agent.state();
                // It may have been turned off since.
                state.key = stream.try_clone().ok().filter(|_| state.passkeys);
                if state.key.is_none() {
                    continue;
                }
            }
            let desk = Arc::clone(agent);
            drop(hid::serve(stream, move |message, progress| {
                passkey::answer(&*desk, message, progress)
            }));
            agent.state().key = None;
        }
        std::thread::sleep(TICK);
    }
}

impl Desk for Agent {
    fn passkeys(&self, site: &str) -> Vec<(String, Passkey)> {
        let state = self.state();
        let all = state.entries.iter().flat_map(|entry| {
            let name = entry.item().name;
            entry.passkeys().iter().map(move |p| (name.clone(), p))
        });
        all.filter(|(_, passkey)| passkey.site == site && passkey.usable())
            .map(|(name, passkey)| (name, passkey.clone()))
            .collect()
    }

    fn logins(&self, site: &str) -> Vec<Login> {
        let state = self.state();
        let free = state.entries.iter().filter(|e| e.passkeys().is_empty());
        free.map(Entry::item)
            .filter(|item| item.uris.iter().any(|uri| passkey::belongs(uri, site)))
            .map(|item| Login {
                id: item.id,
                name: item.name,
                user: item.user,
            })
            .collect()
    }

    fn choose(&self, question: Question, progress: &Progress) -> Result<usize, Refusal> {
        progress.asking(true);
        let chosen = ask_owner(&question, progress);
        progress.asking(false);
        let chosen = chosen?;
        self.state().used = Used::now();
        Ok(chosen)
    }

    fn save(&self, passkey: &Passkey, login: Option<&str>) -> Result<(), String> {
        self.change(|| self.client.add_passkey(&self.session, passkey, login))
            .map_err(text)
    }

    fn count(&self, passkey: &Passkey) -> Result<u32, String> {
        let login = {
            let state = self.state();
            let mut entries = state.entries.iter();
            let entry = entries.find(|e| e.passkeys().iter().any(|p| p.id == passkey.id));
            entry.ok_or("This passkey is gone.")?.id.clone()
        };
        let mut count = 0;
        self.change(|| {
            count = self.client.count_passkey(&self.session, passkey, &login)?;
            Ok(())
        })
        .map_err(text)?;
        Ok(count)
    }

    fn folder(&self) -> Result<PathBuf, String> {
        folder()
    }

    fn failed(&self, error: &str) {
        hand::notify("The passkey didn't work", error);
    }
}

/// Shows the question in a window, which closes when the browser gives up.
fn ask_owner(question: &Question, progress: &Progress) -> Result<usize, Refusal> {
    let program = std::env::current_exe().map_err(|_| Refusal::Other)?;
    let mut child = Command::new(program)
        .arg("passkey")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Refusal::Other)?;
    // The window also closes when this input ends, so it stays open until there is an answer.
    let mut stdin = child.stdin.take();
    if let Some(stdin) = &mut stdin {
        drop(writeln!(stdin, "{}", question.serialize_json()));
    }
    let end = Instant::now() + QUESTION;
    let stopped = loop {
        if !matches!(child.try_wait(), Ok(None)) {
            break None;
        }
        if progress.cancelled() {
            break Some(Refusal::Cancelled);
        }
        if Instant::now() > end {
            break Some(Refusal::Denied);
        }
        std::thread::sleep(Duration::from_millis(30));
    };
    if let Some(refusal) = stopped {
        drop(child.kill());
        drop(child.wait());
        return Err(refusal);
    }
    let mut said = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        drop(stdout.read_to_string(&mut said));
    }
    let chosen = said.trim().parse().map_err(|_| Refusal::Denied)?;
    if chosen < question.choices.len().max(1) {
        Ok(chosen)
    } else {
        Err(Refusal::Denied)
    }
}

/// The socket of the desktop the owner is logged in to.
fn desktop() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let display = std::env::var_os("WAYLAND_DISPLAY")?;
    Some(Path::new(&runtime).join(display))
}

/// Opens the vault with the key on stdin, says so and stays until it is locked.
pub(crate) fn run(home: &Path) -> Result<(), String> {
    let (agent, listener) = match open(home) {
        Ok(opened) => opened,
        Err(error) => {
            println!("{error}");
            return Err(error);
        }
    };
    println!("open");
    let agent = Arc::new(agent);
    let watcher = Arc::clone(&agent);
    std::thread::spawn(move || watcher.watch());
    let keyed = Arc::clone(&agent);
    std::thread::spawn(move || offer_key(&keyed));
    let owner = std::fs::metadata(folder()?).map(|m| m.uid()).ok();
    loop {
        let conn = listener.accept().map_err(|e| e.to_string())?;
        if conn.peer().uid.is_none() || conn.peer().uid != owner {
            continue;
        }
        let agent = Arc::clone(&agent);
        std::thread::spawn(move || agent.serve(&conn));
    }
}

fn open(home: &Path) -> Result<(Agent, Listener), String> {
    let mut session = String::new();
    std::io::stdin()
        .take(4096)
        .read_to_string(&mut session)
        .map_err(|e| format!("can't read the key: {e}"))?;
    let session = session.trim().to_owned();
    let client = Client::new(home);
    let conf = Conf::load(home);
    let entries = client.list(&session).map_err(text)?;
    client.keep_or_forget(&session, conf.lock_after)?;
    lock().map_err(text)?;
    let folder = folder()?;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)
        .map_err(|e| format!("can't make {}: {e}", folder.display()))?;
    let mut state = State {
        entries,
        used: Used::now(),
        lock_after: Duration::from_secs(conf.lock_after),
        ssh: None,
        passkeys: conf.passkeys,
        key: None,
    };
    // The passwords are worth opening the vault for without the keys.
    drop(state.set_ssh(conf.ssh));
    let listener = Listener::bind(socket()?).map_err(|e| e.to_string())?;
    let agent = Agent {
        client,
        session,
        state: Mutex::new(state),
        changing: Mutex::new(()),
    };
    Ok((agent, listener))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_counts_while_the_computer_sleeps() {
        let hour = Duration::from_secs(3600);
        assert!(!Used::now().longer_ago_than(hour));
        let slept = Used(Instant::now(), SystemTime::now() - hour);
        assert!(slept.longer_ago_than(hour));
        let set_back = Used(Instant::now() - hour, SystemTime::now() + hour);
        assert!(set_back.longer_ago_than(hour));
    }

    #[test]
    fn keys_go_when_the_agent_does() {
        let folder = std::env::temp_dir().join(format!("tess-vault-ssh-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        let made = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(folder.join("key"))
            .status();
        // A build machine doesn't have to have OpenSSH.
        if made.is_ok_and(|status| status.success()) {
            let key = std::fs::read_to_string(folder.join("key")).expect("the key");
            let ssh = Ssh::start(&folder).expect("an agent");
            ssh.add("no key");
            ssh.add(&key);
            let list = |socket: &Path| {
                let mut list = Command::new("ssh-add");
                let list = list.arg("-l").env("SSH_AUTH_SOCK", socket).output();
                String::from_utf8(list.expect("ssh-add").stdout).expect("text")
            };
            let socket = ssh.socket.clone();
            assert_eq!(list(&socket).lines().count(), 1, "{}", list(&socket));
            assert!(list(&socket).contains("ED25519"));
            drop(ssh);
            assert!(UnixStream::connect(&socket).is_err());
        }
        std::fs::remove_dir_all(folder).expect("remove scratch");
    }
}
