//! An agent that runs on another device: its terminal here, which connects again when the connection
//! breaks, and the copy of its work in its worktrees here.

use g1::uic::tr;
use std::io::{Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use g1::ipc::Call;
use g1::terminal::{Remote, Terminal, TerminalOptions};
use tess_code_executor::protocol::{File, Info, Input, Output, Program, Request, Tree};
use tess_code_executor::transfer;

use crate::devices::{ask, give, lock, send_branch, take};
use crate::project::Away;
use crate::team::{Member, Office};

/// How often the work of an agent is copied here.
const COPY: Duration = Duration::from_secs(5);
/// The shortest and longest wait before connecting again.
const AGAIN: Duration = Duration::from_secs(2);
const LATER: Duration = Duration::from_secs(30);
/// How long what the terminal sends is dropped after it was shown the past. It answers the questions
/// in there again, which nobody waits for.
const ECHO: Duration = Duration::from_millis(300);

/// Makes the program of an agent from what the device is and where its folders are there.
type Make = Box<dyn Fn(&Info, &[PathBuf], &str) -> Result<Program, String> + Send>;

/// What runs in a terminal on a device.
pub(crate) enum What {
    Agent {
        /// The conversation, whose change starts the program anew.
        conversation: String,
        files: Vec<File>,
        make: Make,
    },
    /// The owner's shell in the agent's folder.
    Shell,
}

pub(crate) struct Session {
    pub office: Office,
    pub away: Away,
    pub member: Member,
    pub what: What,
}

/// What the terminal and the thread that connects it share.
#[derive(Default)]
struct Line {
    call: Mutex<Option<Arc<Call>>>,
    /// Since when the terminal shows the present.
    live: Mutex<Option<Instant>>,
    size: Mutex<(u16, u16)>,
    ended: Mutex<Option<i32>>,
    /// The terminal is gone.
    closed: AtomicBool,
}

/// Why a program on a device can't run, for who shows its terminal. Empty while there is no reason.
pub(crate) type Failure = Arc<Mutex<String>>;

struct Typed(Arc<Line>);

impl Write for Typed {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let is_live = lock(&self.0.live).is_some_and(|since| since.elapsed() > ECHO);
        let call = lock(&self.0.call).clone().filter(|_| is_live);
        if let Some(call) = call {
            drop(call.send(&Input::Typed(bytes.to_vec())));
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Shown {
    chunks: Receiver<Vec<u8>>,
    rest: Vec<u8>,
}

impl Read for Shown {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        while self.rest.is_empty() {
            match self.chunks.recv() {
                Ok(chunk) => self.rest = chunk,
                Err(_) => return Ok(0),
            }
        }
        let count = to.len().min(self.rest.len());
        to[..count].copy_from_slice(&self.rest[..count]);
        self.rest.drain(..count);
        Ok(count)
    }
}

struct There {
    line: Arc<Line>,
    /// What to end with the terminal: the owner's shell. An agent goes on.
    ends: Option<(Office, String, String)>,
}

impl Remote for There {
    fn resize(&mut self, columns: u16, rows: u16) {
        *lock(&self.line.size) = (columns, rows);
        if let Some(call) = &*lock(&self.line.call) {
            drop(call.send(&Input::Size(columns, rows)));
        }
    }

    fn exit_status(&mut self) -> Option<ExitStatus> {
        lock(&self.line.ended).map(|code| ExitStatus::from_raw((code & 0xff) << 8))
    }
}

impl Drop for There {
    fn drop(&mut self) {
        self.line.closed.store(true, Ordering::Relaxed);
        if let Some(call) = lock(&self.line.call).take() {
            call.cancel();
        }
        if let Some((office, device, session)) = self.ends.take()
            && office.devices.is_ready(&device)
        {
            std::thread::spawn(move || {
                let (conn, _) = office.devices.connect(&device)?;
                ask::<()>(&conn, &Request::End { session })
            });
        }
    }
}

/// How a connection of a terminal ended.
enum End {
    /// It is worth trying again.
    Lost(String),
    Failed(String),
    Exited(i32),
}

impl Session {
    fn id(&self) -> String {
        let end = match self.what {
            What::Agent { .. } => "",
            What::Shell => "/shell",
        };
        format!("{}/{}{end}", self.member.project, self.away.id)
    }

    /// The repositories the agent works in: their names, and its worktrees here.
    fn folders(&self) -> Vec<(String, PathBuf)> {
        repositories(&self.member)
    }

    /// Shows the session in a terminal, now or as soon as the device can be reached.
    pub(crate) fn show(self, options: TerminalOptions) -> Result<(Terminal, Failure), String> {
        let line = Arc::new(Line::default());
        *lock(&line.size) = (80, 24);
        let (send, chunks) = channel();
        let rest = Vec::new();
        let there = There {
            line: Arc::clone(&line),
            ends: matches!(self.what, What::Shell)
                .then(|| (self.office.clone(), self.away.device.clone(), self.id())),
        };
        let shown = Shown { chunks, rest };
        let terminal = Terminal::attach(shown, Typed(Arc::clone(&line)), there, options)
            .map_err(|e| tr!("The terminal doesn't start: {error}", error = e))?;
        let failure = Failure::default();
        let why = Arc::clone(&failure);
        if matches!(self.what, What::Agent { .. }) {
            let (office, member, line) =
                (self.office.clone(), self.member.clone(), Arc::clone(&line));
            std::thread::spawn(move || copy(&office, &member, &line));
        }
        std::thread::spawn(move || self.keep(&line, &send, &why));
        Ok((terminal, failure))
    }

    /// Connects the terminal, again and again, until its program ends.
    fn keep(&self, line: &Arc<Line>, shown: &Sender<Vec<u8>>, why: &Failure) {
        let device = &self.away.device;
        let mut wait = AGAIN;
        let mut seen = false;
        drop(
            shown.send(
                format!("{}\r\n", tr!("Connecting to {device}…", device = device)).into_bytes(),
            ),
        );
        while !line.closed.load(Ordering::Relaxed) {
            let end = self.once(line, shown, &mut seen);
            *lock(&line.call) = None;
            // It worked for a while, so this is a new problem.
            if lock(&line.live).take().is_some() {
                wait = AGAIN;
            }
            match end {
                Ok(End::Exited(code)) => {
                    *lock(&line.ended) = Some(code);
                    return;
                }
                Ok(End::Failed(error)) => {
                    *lock(why) = error;
                    *lock(&line.ended) = Some(1);
                    return;
                }
                Ok(End::Lost(error)) | Err(error) => {
                    // Later the screen of the program stays, and the column says it.
                    if !seen {
                        let seconds = wait.as_secs();
                        let text = format!(
                            "{error}\r\n{}\r\n",
                            tr!("Trying again in {seconds} s…", seconds = seconds)
                        );
                        drop(shown.send(text.into_bytes()));
                    }
                }
            }
            let until = Instant::now() + wait;
            while Instant::now() < until && !line.closed.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(200));
            }
            wait = (wait * 2).min(LATER);
        }
    }

    fn once(
        &self,
        line: &Arc<Line>,
        shown: &Sender<Vec<u8>>,
        seen: &mut bool,
    ) -> Result<End, String> {
        let (conn, info) = self.office.devices.connect(&self.away.device)?;
        if let Err(error) = self.start(&conn, &info) {
            return Ok(if conn.is_closed() {
                End::Lost(error)
            } else {
                End::Failed(error)
            });
        }
        let call = Arc::new(conn.open());
        let (columns, rows) = *lock(&line.size);
        call.send(&Request::Attach {
            session: self.id(),
            columns,
            rows,
        })
        .map_err(|e| e.to_string())?;
        *lock(&line.call) = Some(Arc::clone(&call));
        if line.closed.load(Ordering::Relaxed) {
            call.cancel();
        }
        let mut fresh = true;
        loop {
            match call.recv::<Output>() {
                Ok(Some(Output::Shown(bytes))) => {
                    if std::mem::take(&mut fresh) {
                        // What was on the screen comes again.
                        drop(shown.send(b"\x1bc".to_vec()));
                    }
                    *seen = true;
                    drop(shown.send(bytes));
                }
                Ok(Some(Output::Live)) => {
                    *lock(&line.live) = Some(Instant::now());
                    // It may have changed since the call began.
                    let (columns, rows) = *lock(&line.size);
                    drop(call.send(&Input::Size(columns, rows)));
                }
                Ok(Some(Output::Ended(code))) => return Ok(End::Exited(code)),
                Ok(Some(Output::Missing)) => return Ok(End::Lost(tr!("It is gone."))),
                Ok(None) => return Ok(End::Lost(tr!("The device stopped answering."))),
                Err(e) => return Ok(End::Lost(e.to_string())),
            }
        }
    }

    /// Makes sure that the program runs on the device.
    fn start(&self, conn: &g1::ipc::Conn, info: &Info) -> Result<(), String> {
        let member = &self.member;
        let folders = self.folders();
        let first = folders.first().ok_or(tr!(
            "An agent on a device needs a git repository, and this project has none."
        ))?;
        let start = |conversation: &str, program| Request::Start {
            session: self.id(),
            project: member.project.clone(),
            agent: self.away.id.clone(),
            folder: first.0.clone(),
            conversation: conversation.into(),
            token: member.token.clone(),
            program,
        };
        let What::Agent {
            conversation,
            files,
            make,
        } = &self.what
        else {
            return ask::<String>(conn, &start("", Program::default())).map(drop);
        };
        let trees = give(conn, &member.project, &self.away.id, &folders)?;
        let paths: Vec<String> = ask(
            conn,
            &Request::Open {
                project: member.project.clone(),
                agent: self.away.id.clone(),
                branch: member.branch.clone(),
                trees,
                files: files.clone(),
            },
        )?;
        let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        let program = make(info, &paths, &member.token)?;
        let token: String = ask(conn, &start(conversation, program))?;
        // One that ran already goes on with the token it was started with.
        self.office
            .team()
            .rename(&member.project, &member.name, token);
        Ok(())
    }
}

/// The repositories of a member with worktrees of its own, by name.
pub(crate) fn repositories(member: &Member) -> Vec<(String, PathBuf)> {
    let own = member.places.iter().filter(|place| place.origin.is_some());
    own.map(|place| (place.name.clone(), place.path.clone()))
        .collect()
}

/// Makes the worktrees of a member here the same as on its device. Returns whether they changed.
pub(crate) fn bring(office: &Office, member: &Member) -> Result<bool, String> {
    let Some(away) = &member.away else {
        return Ok(false);
    };
    let (conn, _) = office.devices.connect(&away.device)?;
    let mut changed = false;
    for (folder, dir) in repositories(member) {
        let who = (member.name.as_str(), away.id.as_str());
        let tree = take(&conn, &member.project, who, &folder, &dir).map_err(|e| {
            let (name, device) = (&member.name, &away.device);
            tr!(
                "The work of {name} in {folder} doesn't come from {device}: {error}",
                name = name,
                folder = folder,
                device = device,
                error = e
            )
        })?;
        if let Some(tree) = tree {
            office.alone(|| transfer::mirror(&dir, &member.name, &member.branch, &tree))?;
            changed = true;
        }
    }
    Ok(changed)
}

/// Copies the work of an agent here every few seconds, and the project's branch to the agent.
fn copy(office: &Office, member: &Member, line: &Line) {
    let Some(away) = &member.away else {
        return;
    };
    let origins: Vec<(&str, &PathBuf)> = member
        .places
        .iter()
        .filter_map(|place| Some((place.name.as_str(), place.origin.as_ref()?)))
        .collect();
    let mut sent = vec![String::new(); origins.len()];
    let mut last: Option<Instant> = None;
    while !line.closed.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(200));
        let is_due = last.is_none_or(|last| last.elapsed() > COPY);
        // Its folders are there once it was shown.
        if !is_due || lock(&line.live).is_none() {
            continue;
        }
        if let Ok((conn, _)) = office.devices.connect(&away.device) {
            for ((folder, dir), sent) in origins.iter().zip(&mut sent) {
                if let Ok(head) = send_branch(&conn, &member.project, folder, dir, sent) {
                    *sent = head;
                }
            }
            if bring(office, member).unwrap_or(false) {
                office.wake();
            }
        }
        last = Some(Instant::now());
    }
}

/// Ends an agent on its device and removes its work there, once all of it is here.
pub(crate) fn close(office: &Office, member: &Member) -> Result<(), String> {
    let Some(away) = &member.away else {
        return Ok(());
    };
    let closed = bring(office, member).and_then(|_| {
        let (conn, _) = office.devices.connect(&away.device)?;
        let seen: Vec<Tree> = repositories(member)
            .iter()
            .map(|(folder, dir)| transfer::mirrored_tree(dir, &member.name, folder))
            .collect();
        ask(
            &conn,
            &Request::Close {
                project: member.project.clone(),
                agent: away.id.clone(),
                seen,
            },
        )
    });
    for (_, dir) in repositories(member) {
        transfer::forget_mirror(&dir, &member.name);
    }
    closed.map_err(|error| {
        tr!(
            "{name} may still run on {device}, with its work under ~/.tess-code/work there: {error}",
            name = member.name,
            device = away.device,
            error = error
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::tests::local;
    use crate::git::tests::{Scratch, commit};
    use crate::git::{self, git};
    use crate::team::Place;

    fn wait(what: &str, done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed().as_secs() < 60, "{what} takes too long");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn an_agent_on_a_device_works_there_and_its_work_comes_here() {
        let scratch = Scratch::new("away");
        let app = scratch.repository("app");
        let tree = scratch.0.join("tree");
        git::add_worktree(&app, "code/two", &tree).expect("worktree");
        let (devices, there) = local(&scratch);
        let office = Office::new(devices);
        let away = Away {
            device: "box".into(),
            id: "two-1".into(),
        };
        let member = Member {
            token: "secret".into(),
            project: "p".into(),
            name: "two".into(),
            program: "sh".into(),
            branch: "code/two".into(),
            has_tools: false,
            away: Some(away.clone()),
            places: vec![Place {
                name: "app".into(),
                path: tree.clone(),
                origin: Some(app.clone()),
            }],
            pages: None,
            inbox: Vec::new(),
        };
        office.team().join(member.clone());
        let session = |token: &str| Session {
            office: office.clone(),
            away: away.clone(),
            member: Member {
                token: token.into(),
                ..member.clone()
            },
            what: What::Agent {
                conversation: "a".into(),
                files: vec![File {
                    folder: "app".into(),
                    path: "AGENTS.md".into(),
                    bytes: b"rules".to_vec(),
                    executable: false,
                }],
                make: Box::new(|_, paths, _| {
                    assert!(paths[0].is_absolute());
                    Ok(Program {
                        name: "sh".into(),
                        arguments: vec![
                            "-c".into(),
                            "cat AGENTS.md; while read x; do sh -c \"$x\"; done; exit 3".into(),
                        ],
                        environment: Vec::new(),
                    })
                }),
            },
        };
        let shows = |terminal: &Terminal, text: &str| {
            terminal
                .screen()
                .is_ok_and(|screen| (0..screen.rows).any(|row| screen.line(row).contains(text)))
        };
        let (terminal, _) = session("secret")
            .show(TerminalOptions::default())
            .expect("shown");
        wait("the start", || shows(&terminal, "rules"));
        std::thread::sleep(ECHO * 2);
        terminal.send("echo draft > new\r");
        wait("the copy", || tree.join("new").exists());
        assert!(!tree.join("AGENTS.md").exists());

        // The project's branch gets there.
        commit(&app, "more", "1");
        let head = git(&app, &["rev-parse", "HEAD"]).expect("head");
        let far = there.join(format!(
            "work/{}/p/agents/two-1/app",
            crate::devices::client(office.devices.root().expect("root")).expect("client")
        ));
        wait("the branch", || {
            git(&far, &["rev-parse", "refs/heads/main"]).as_deref() == Ok(head.as_str())
        });

        // Another terminal finds the same program, and its token.
        drop(terminal);
        let (mut terminal, _) = session("other")
            .show(TerminalOptions::default())
            .expect("shown");
        wait("the return", || shows(&terminal, "draft"));
        let token = office.team().member("p", "two").expect("member").token;
        assert_eq!(token, "secret");

        let (shell, _) = Session {
            what: What::Shell,
            ..session("x")
        }
        .show(TerminalOptions::default())
        .expect("shell");
        std::thread::sleep(ECHO * 4);
        shell.send("echo $((40+2)) > ../from-shell\r");
        wait("the shell", || far.with_file_name("from-shell").exists());
        drop(shell);

        terminal.send("exit\r\u{4}");
        let ended = Mutex::new(&mut terminal);
        wait("the end", || lock(&ended).exit_status().is_some());
        assert_eq!(terminal.exit_status().and_then(|s| s.code()), Some(3));

        std::fs::write(far.join("last"), "x").expect("write");
        assert_eq!(close(&office, &member), Ok(()));
        assert!(tree.join("last").exists() && !far.exists());
    }
}
