//! Searching by meaning: a program in the background that reads the owner's files, keeps what they
//! are about as vectors, and answers the windows' questions over a socket. Nothing of it leaves the
//! computer.

use g1::uic::tr;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use g1::Mutex;
use g1::fs::EntryKind;
use g1::ipc::{Conn, Listener, Message};
use g1::store::{Durability, Metric, Model, Store, StoreOptions};

use crate::engine::{self, Embedder, Engine};
use crate::entry::Kind;
use crate::{apps, paths, search};

/// Pieces a file is read in, each with a vector of its own.
const PARTS: u64 = 4;
/// Letters of a piece; the model reads about 1500.
const PIECE: usize = 1000;
/// The most files known, the last changed ones.
const MOST: usize = 60_000;
const BATCH: usize = 8;
/// Between two looks for changed files.
const REST: Duration = Duration::from_secs(120);
/// How alike a file and a question must be, from -1 to 1. Unrelated texts reach about 0.45.
const ALIKE: f32 = 0.5;
/// What a file gains when it holds the words of the question.
const WORDS: f32 = 0.12;
/// How much less alike than the best a file can be.
const MARGIN: f32 = 0.08;
pub(crate) const UNIT: &str = "tess-files-index.service";

#[derive(Message, Debug, Clone, PartialEq)]
pub(crate) enum Ask {
    Status,
    Search { query: String, under: String },
    Quit,
}

#[derive(Message, Debug, Clone, PartialEq)]
pub(crate) enum Answer {
    Status(Status),
    /// Paths, the best first.
    Found(Vec<String>),
    Failed(String),
    Bye,
}

#[derive(Message, Debug, Clone, Default, PartialEq)]
pub(crate) struct Status {
    /// The model answers questions.
    pub(crate) ready: bool,
    pub(crate) known: u64,
    /// Files waiting to be read.
    pub(crate) waiting: u64,
    pub(crate) problem: String,
}

/// A file in the index.
#[derive(Model, Debug, Clone)]
#[store(table = "files")]
struct Known {
    #[store(id)]
    id: u64,
    #[store(unique)]
    path: String,
    modified: i64,
    size: u64,
}

fn socket() -> PathBuf {
    paths::runtime().join("tessos/files-index.sock")
}

fn file() -> PathBuf {
    paths::data().join("tessos/files-index.g1s")
}

pub(crate) fn ask(ask: &Ask) -> Result<Answer, String> {
    let conn = Conn::connect(socket()).map_err(|e| e.to_string())?;
    conn.request(ask).map_err(|e| e.to_string())
}

/// Whether the owner turned it on, by the unit or, without one, by a mark of ours.
pub(crate) fn enabled() -> bool {
    mark().exists()
}

fn mark() -> PathBuf {
    paths::config().join("tessos/files-meaning")
}

/// Starts the program now and at each login.
pub(crate) fn turn_on() -> Result<(), String> {
    g1::fs::write_atomic(mark(), b"on\n").map_err(|e| e.to_string())?;
    if !systemctl(&["enable", "--now", UNIT]) {
        wake()?;
    }
    Ok(())
}

fn systemctl(args: &[&str]) -> bool {
    Command::new("systemctl")
        .arg("--user")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Starts the program when it should run and doesn't, such as where its unit isn't installed.
pub(crate) fn wake() -> Result<(), String> {
    if ask(&Ask::Status).is_ok() || systemctl(&["start", UNIT]) {
        return Ok(());
    }
    use std::os::unix::process::CommandExt;
    let program = g1::current_exe().map_err(|e| e.to_string())?;
    let mut child = Command::new(program)
        .arg("--index")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| e.to_string())?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Stops the program; `forget` also deletes the model and what it learned.
pub(crate) fn turn_off(forget: bool) -> Result<(), String> {
    if mark().exists() {
        fs::remove_file(mark()).map_err(|e| e.to_string())?;
    }
    systemctl(&["disable", "--now", UNIT]);
    let _ = ask(&Ask::Quit);
    if forget {
        engine::remove()?;
        if file().exists() {
            fs::remove_file(file()).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// The program itself, until it is asked to quit.
pub(crate) fn serve() -> Result<(), String> {
    let mut private = fs::DirBuilder::new();
    private.recursive(true).mode(0o700);
    for path in [socket(), file()] {
        let dir = path.parent().unwrap_or(Path::new("/"));
        private.create(dir).map_err(|e| e.to_string())?;
    }
    let listener = Listener::bind(socket()).map_err(|e| e.to_string())?;
    let model = engine::model().ok_or_else(|| tr!("The model isn't downloaded."))?;
    let engine = Engine::start(&model)?;
    let index = Arc::new(Index::open(&file(), engine.embedder())?);
    let reader = Arc::clone(&index);
    std::thread::spawn(move || {
        loop {
            let problem = reader.update(&paths::home()).err().unwrap_or_default();
            reader.status.lock().problem = problem;
            std::thread::sleep(REST);
        }
    });
    let uid = fs::metadata("/proc/self").map_or(0, |m| m.uid());
    let (quit, asked) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(conn) = listener.accept() {
            if conn.peer().uid != Some(uid) {
                continue;
            }
            let (index, quit) = (Arc::clone(&index), quit.clone());
            std::thread::spawn(move || {
                while let Some(call) = conn.next_call() {
                    let answer = match call.recv() {
                        Ok(Some(Ask::Status)) => Answer::Status(index.status.lock().clone()),
                        Ok(Some(Ask::Search { query, under })) => {
                            match index.search(&query, Path::new(&under)) {
                                Ok(found) => Answer::Found(found),
                                Err(why) => Answer::Failed(why),
                            }
                        }
                        Ok(Some(Ask::Quit)) => {
                            let _ = call.reply(&Answer::Bye);
                            std::thread::sleep(Duration::from_millis(50));
                            let _ = quit.send(());
                            return;
                        }
                        _ => continue,
                    };
                    let _ = call.reply(&answer);
                }
            });
        }
    });
    let _ = asked.recv();
    drop(engine);
    let _ = fs::remove_file(socket());
    Ok(())
}

struct Index {
    store: Store,
    embedder: Embedder,
    status: Mutex<Status>,
}

/// A file as the disk has it.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    path: String,
    dir: bool,
    modified: i64,
    size: u64,
}

impl Index {
    fn open(file: &Path, embedder: Embedder) -> Result<Index, String> {
        let options = StoreOptions {
            durability: Durability::Relaxed,
            cache_bytes: 16 << 20,
            ..Default::default()
        };
        // What is in it can be read again, so a damaged index is only started over.
        let store = Store::open(file, options).or_else(|_| {
            fs::remove_file(file).map_err(|e| e.to_string())?;
            Store::open(file, options).map_err(|e| e.to_string())
        })?;
        Ok(Index {
            store,
            embedder,
            status: Mutex::new(Status {
                ready: true,
                ..Default::default()
            }),
        })
    }

    /// Reads what changed below `root` and forgets what is gone.
    fn update(&self, root: &Path) -> Result<(), String> {
        let fail = |e: g1::store::Error| e.to_string();
        let table = self.store.table::<Known>().map_err(fail)?;
        let mut known: HashMap<String, Known> = table
            .query()
            .all()
            .map_err(fail)?
            .into_iter()
            .map(|k| (k.path.clone(), k))
            .collect();
        let mut new: Vec<(Option<u64>, Seen)> = Vec::new();
        let mut same = 0;
        for seen in look(root) {
            match known.remove(&seen.path) {
                Some(k) if k.modified == seen.modified && k.size == seen.size => same += 1,
                old => new.push((old.map(|k| k.id), seen)),
            }
        }
        for gone in known.into_values() {
            self.forget(gone.id)?;
        }
        let counts = |done: usize| {
            let mut status = self.status.lock();
            status.known = (same + done) as u64;
            status.waiting = (new.len() - done) as u64;
        };
        counts(0);
        for (n, batch) in new.chunks(BATCH).enumerate() {
            self.learn(batch)?;
            counts(((n + 1) * BATCH).min(new.len()));
        }
        if !new.is_empty() {
            self.store.sync().map_err(fail)?;
        }
        Ok(())
    }

    fn forget(&self, id: u64) -> Result<(), String> {
        self.store
            .write(|tx| {
                tx.table::<Known>()?.delete(id)?;
                for part in 0..PARTS {
                    tx.vectors("meaning").remove(id * PARTS + part)?;
                }
                tx.text("words").remove(id)?;
                Ok(())
            })
            .map_err(|e| e.to_string())
    }

    fn learn(&self, batch: &[(Option<u64>, Seen)]) -> Result<(), String> {
        let pieces: Vec<Vec<String>> = batch.iter().map(|(_, seen)| describe(seen)).collect();
        let mut vectors = self.embedder.embed(&pieces.concat())?.into_iter();
        for ((old, seen), pieces) in batch.iter().zip(&pieces) {
            if let Some(id) = old {
                self.forget(*id)?;
            }
            self.store
                .write(|tx| {
                    let id = tx.table::<Known>()?.insert(Known {
                        id: 0,
                        path: seen.path.clone(),
                        modified: seen.modified,
                        size: seen.size,
                    })?;
                    for (part, vector) in (0..).zip(vectors.by_ref().take(pieces.len())) {
                        tx.vectors("meaning").set(id * PARTS + part, &vector)?;
                    }
                    tx.text("words").set(id, &pieces.join("\n"))
                })
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// The files below `under` that are about `query`, the best first.
    fn search(&self, query: &str, under: &Path) -> Result<Vec<String>, String> {
        let fail = |e: g1::store::Error| e.to_string();
        let asked = self.embedder.embed(&[query.to_owned()])?.remove(0);
        // Of a small folder's files few may be among the nearest of all.
        let near = self.store.vectors("meaning");
        let near = near.search(&asked, 4000, Metric::Cosine).map_err(fail)?;
        let words = self.store.text("words").search(query, 200).map_err(fail)?;
        let top = words.first().map_or(1.0, |h| h.score).max(0.001);
        let mut alike: HashMap<u64, f32> = HashMap::new();
        for hit in near {
            let near = 1.0 - hit.distance;
            let best = alike.entry(hit.id / PARTS).or_insert(near);
            *best = best.max(near);
        }
        let mut scores = alike.clone();
        for hit in words {
            let gain = WORDS * hit.score / top;
            *scores.entry(hit.id).or_insert(ALIKE - WORDS) += gain;
        }
        let mut scores: Vec<(u64, f32)> = scores.into_iter().filter(|s| s.1 >= ALIKE).collect();
        scores.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let table = self.store.table::<Known>().map_err(fail)?;
        let mut found = Vec::new();
        let mut best: f32 = 0.0;
        for (id, score) in scores {
            if score < best - MARGIN || found.len() == 60 {
                break;
            }
            if let Some(known) = table.get(id).map_err(fail)?
                && Path::new(&known.path).starts_with(under)
                && paths::exists(Path::new(&known.path))
            {
                best = best.max(alike.get(&id).copied().unwrap_or_default());
                found.push(known.path);
            }
        }
        Ok(found)
    }
}

/// Everything of the owner's below `root`, without hidden files and what programs make.
fn look(root: &Path) -> Vec<Seen> {
    let mut all = Vec::new();
    let mut walk = g1::fs::walk(root);
    while let Some(entry) = walk.next() {
        let Ok(entry) = entry else { continue };
        let name = entry.path.file_name().unwrap_or_default().to_string_lossy();
        let dir = entry.kind == EntryKind::Dir;
        if name.starts_with('.') || dir && search::MADE.contains(&&*name) {
            if dir {
                walk.skip_dir();
            }
            continue;
        }
        let (Some(path), Ok(data)) = (entry.path.to_str(), entry.path.symlink_metadata()) else {
            continue;
        };
        if dir || data.is_file() {
            all.push(Seen {
                path: path.into(),
                dir,
                // A folder changes with every file in it, but its name says what it is.
                modified: if dir { 0 } else { data.mtime() },
                size: if dir { 0 } else { data.len() },
            });
        }
    }
    if all.len() > MOST {
        all.sort_by_key(|s| std::cmp::Reverse(if s.dir { i64::MAX } else { s.modified }));
        all.truncate(MOST);
    }
    all
}

/// What the model reads of a file: its name, where it is, what kind it is and how its text starts.
fn describe(seen: &Seen) -> Vec<String> {
    let path = Path::new(&seen.path);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let kind = if seen.dir {
        Kind::Folder
    } else {
        Kind::of(&name)
    };
    let place = path.parent().map(paths::short).unwrap_or_default();
    let spaced = |text: &str| -> String {
        text.trim_start_matches('~')
            .chars()
            .map(|c| if "/_-.".contains(c) { ' ' } else { c })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let title = format!(
        "{} ({name}). {}. {}",
        spaced(&name),
        kind.label(),
        spaced(&place)
    );
    let text = if private(&name) || seen.dir {
        String::new()
    } else {
        contents(path, kind)
    };
    let most = if kind == Kind::Code {
        1
    } else {
        PARTS as usize
    };
    let letters: Vec<char> = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .collect();
    let mut pieces: Vec<String> = letters
        .chunks(PIECE)
        .take(most)
        .map(|part| format!("{title}. {}", part.iter().collect::<String>()))
        .collect();
    if pieces.is_empty() {
        pieces.push(title);
    }
    pieces
}

/// Files that may hold secrets, of which only the name is read.
pub(crate) fn private(name: &str) -> bool {
    let name = name.to_lowercase();
    [
        "password",
        "passwd",
        "secret",
        "credential",
        "recovery",
        "token",
        "wallet",
    ]
    .iter()
    .any(|word| name.contains(word))
        || [
            ".pem", ".key", ".kdbx", ".gpg", ".asc", ".p12", ".pfx", ".ovpn", ".env",
        ]
        .iter()
        .any(|ending| name.ends_with(ending))
}

/// How the text in a file starts.
fn contents(path: &Path, kind: Kind) -> String {
    let limit = PIECE * PARTS as usize * 4;
    let ext = path.extension().unwrap_or_default().to_string_lossy();
    let part_of = |inside: &str| {
        let mut command = Command::new("bsdtar");
        let command = command.arg("-xOf").arg(path).arg("--").arg(inside);
        // Formatting takes many times the room of the text.
        without_tags(&output(command, limit * 12))
    };
    let text = match ext.to_ascii_lowercase().as_str() {
        "pdf" => {
            let mut command = Command::new("pdftotext");
            output(command.args(["-q", "-l", "5"]).arg(path).arg("-"), limit)
        }
        "docx" => part_of("word/document.xml"),
        "xlsx" => part_of("xl/sharedStrings.xml"),
        "pptx" => part_of("ppt/slides/slide1.xml"),
        "odt" | "ods" | "odp" => part_of("content.xml"),
        _ if matches!(kind, Kind::Text | Kind::Code | Kind::Sheet | Kind::Other)
            && apps::is_text(path) =>
        {
            let mut bytes = Vec::new();
            let read =
                fs::File::open(path).and_then(|f| f.take(limit as u64).read_to_end(&mut bytes));
            read.map_or(String::new(), |_| {
                String::from_utf8_lossy(&bytes).into_owned()
            })
        }
        _ => String::new(),
    };
    text.chars().take(limit).collect()
}

/// What a command prints first, giving up after ten seconds.
fn output(command: &mut Command, limit: usize) -> String {
    let Ok(mut child) = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return String::new();
    };
    let Some(out) = child.stdout.take() else {
        return String::new();
    };
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = out.take(limit as u64).read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) && !reader.is_finished() {
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = child.kill();
    let _ = child.wait();
    reader.join().unwrap_or_default()
}

fn without_tags(xml: &str) -> String {
    let mut text = String::new();
    let mut inside = false;
    for c in xml.chars() {
        match c {
            '<' => {
                inside = true;
                // The words of two paragraphs or cells touch otherwise.
                if !text.ends_with(' ') {
                    text.push(' ');
                }
            }
            '>' => inside = false,
            c if !inside => text.push(c),
            _ => {}
        }
    }
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::llm::{Client, FakeReply, FakeServer, Options};

    #[test]
    fn files_are_described_by_name_place_and_text() {
        let dir = std::env::temp_dir().join(format!("tess-describe-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("folder");
        let describe = |name: &str, text: &str| {
            let path = dir.join(name);
            fs::write(&path, text).expect("file");
            describe(&Seen {
                path: path.to_string_lossy().into(),
                dir: false,
                modified: 0,
                size: 1,
            })
        };
        let recipe = describe("oma_lasagne-2.txt", "gehakt\n\n  tomaten");
        assert_eq!(recipe.len(), 1);
        assert!(recipe[0].starts_with("oma lasagne 2 txt (oma_lasagne-2.txt). Text. "));
        assert!(recipe[0].ends_with(". gehakt tomaten"));
        assert_eq!(
            describe("long.txt", &"word ".repeat(5000)).len(),
            PARTS as usize
        );
        let secret = describe("Passwords.txt", "hunter2");
        assert!(!secret[0].contains("hunter2"));
        assert!(!describe("site.key", "hunter2")[0].contains("hunter2"));
        fs::remove_dir_all(dir).expect("clean up");
        assert_eq!(without_tags("<p>a &amp; b</p><p>c</p>").trim(), "a & b c");
    }

    #[test]
    fn learns_finds_and_forgets() {
        let dir = std::env::temp_dir().join(format!("tess-index-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let root = dir.join("home");
        fs::create_dir_all(&root).expect("folder");
        for name in ["cat.jpg", "tax.txt"] {
            fs::write(root.join(name), "x").expect("file");
        }
        let vectors =
            |v: &[[f32; 2]]| FakeReply::Embeddings(v.iter().map(|v| v.to_vec()).collect());
        let server = FakeServer::start(vec![
            vectors(&[[1.0, 0.0], [0.0, 1.0]]),
            vectors(&[[0.9, 0.1]]),
            vectors(&[[0.9, 0.1]]),
            vectors(&[[0.9, 0.1]]),
        ])
        .expect("server");
        let embedder = Embedder(Client::new(Options {
            embedding_model: "m".into(),
            ..server.options()
        }));
        let index = Index::open(&dir.join("index"), embedder).expect("index");
        index.update(&root).expect("update");
        assert_eq!(index.status.lock().known, 2);
        // Nothing changed, so the model isn't asked again.
        index.update(&root).expect("update");
        assert_eq!(server.requests().len(), 1);
        let cat = root.join("cat.jpg").to_string_lossy().into_owned();
        assert_eq!(index.search("kitten", &root), Ok(vec![cat]));
        assert_eq!(index.search("kitten", &dir.join("other")), Ok(vec![]));
        fs::remove_file(root.join("cat.jpg")).expect("remove");
        index.update(&root).expect("update");
        assert_eq!(index.search("kitten", &root), Ok(vec![]));
        fs::remove_dir_all(dir).expect("clean up");
    }
}
