//! Serves the tools for 3D models and pictures to the agent of the story chat, which works in `Art` of the
//! chat's folder. The agent's program reaches it over a socket, through `tess-fiction-writer mcp` or
//! `tess-fiction-writer art`.

use crate::art;
use g1::{
    ipc::{Conn, Listener},
    llm::JsonValue,
    ui::Waker,
};
use std::{
    fs, io,
    path::{Component, Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tess_code::models::{self, Ask, Desk, Making, ModelTask, Offer, Question, making};

/// How the commands of an agent without tools find the chat.
const SOCKET: &str = "FICTION_ART_SOCKET";
const TOKEN: &str = "FICTION_ART_TOKEN";
/// The name of the tools in the agent's settings.
pub(crate) const SERVER: &str = "art";
/// The tool that runs scripts, which is only used when the owner allows it.
pub(crate) const RUN: &str = "model_run";
/// Where the agent works, in the folder of the chat.
pub(crate) const WORK: &str = "Art";
/// Where earlier versions are, in the folder of the chat.
pub(crate) const VERSIONS: &str = "Versions";
const GUIDE: &str = include_str!("art-guide.md");
const HELLO: &str = "With these tools you make 3D models and pictures of them for the series, in Art/ of \
                     your folder. Read model_guide before you start, and again when you forgot what it says.";

/// A script that waits for the owner's answer.
#[derive(Clone)]
pub(crate) struct Wish {
    pub file: String,
    pub script: String,
    answer: Option<bool>,
}

#[derive(Default)]
struct State {
    closed: bool,
    /// The part that the owner has chosen in each open model.
    chosen: Vec<(PathBuf, String)>,
    /// What the agent hears with its next answer.
    told: Vec<String>,
    wish: Option<Wish>,
}

struct Shared {
    root: PathBuf,
    token: String,
    /// Whether the app asks before a script runs, for a program that doesn't ask itself.
    asks: bool,
    state: Mutex<State>,
    answered: Condvar,
    /// One script asks at a time.
    asking: Mutex<()>,
    waker: Mutex<Waker>,
}

/// The tools of one chat, which end with it.
pub(crate) struct Studio {
    shared: Arc<Shared>,
    socket: PathBuf,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn desk(root: &Path) -> Desk {
    Desk {
        roots: vec![root.to_owned()],
        kept: root.join(VERSIONS),
        sees: true,
        packs: true,
    }
}

/// The path of a file as the agent names it, under the folder of the chat and without links.
fn inside(root: &Path, file: &str) -> Result<String, String> {
    let path = Path::new(file);
    let path = path.strip_prefix(root).unwrap_or(path);
    let mut at = root.to_owned();
    for part in path.components() {
        let Component::Normal(part) = part else {
            return Err(format!("Use a path in your folder, not {file}."));
        };
        at.push(part);
        if at.symlink_metadata().is_ok_and(|info| info.is_symlink()) {
            return Err(format!("{file} is a link, which isn't followed."));
        }
    }
    let path = path.to_str().filter(|path| !path.is_empty());
    path.map(str::to_owned)
        .ok_or_else(|| "Say which file.".into())
}

/// The path of a file that the agent makes, which is in `Art`.
fn made(root: &Path, file: &str) -> Result<String, String> {
    let file = inside(root, file)?;
    if !file.starts_with("Art/") {
        return Err(format!(
            "Make your files in Art/, such as Art/{}. Accepted/ has the saved ones, which only the owner replaces.",
            file.strip_prefix("Accepted/").unwrap_or(&file)
        ));
    }
    Ok(file)
}

impl Studio {
    pub(crate) fn open(root: &Path, asks: bool) -> io::Result<Studio> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let runtime =
            std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
        let socket = runtime.join(format!(
            "tess-fiction-writer-{}-{}.sock",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let listener = Listener::bind(&socket).map_err(io::Error::other)?;
        let shared = Arc::new(Shared {
            root: root.to_owned(),
            token: models::token(),
            asks,
            state: Mutex::default(),
            answered: Condvar::new(),
            asking: Mutex::default(),
            waker: Mutex::default(),
        });
        let studio = Studio {
            shared: shared.clone(),
            socket,
        };
        std::thread::spawn(move || {
            while let Ok(conn) = listener.accept() {
                if shared.closed() {
                    break;
                }
                let shared = shared.clone();
                std::thread::spawn(move || {
                    while let Some(call) = conn.next_call() {
                        if let Ok(Some(ask)) = call.recv::<Ask>() {
                            let gone = || conn.is_closed() || call.is_cancelled();
                            drop(call.reply(&shared.answer(ask, &gone)));
                        }
                    }
                });
            }
        });
        Ok(studio)
    }

    /// What an agent's program runs to get the tools.
    pub(crate) fn server(&self) -> io::Result<(String, [String; 3])> {
        let program = std::env::current_exe()?;
        let socket = self.socket.to_string_lossy().into_owned();
        Ok((
            program.to_string_lossy().into_owned(),
            ["mcp".into(), socket, self.shared.token.clone()],
        ))
    }

    /// What the commands of an agent without tools need to find the chat.
    pub(crate) fn environment(&self) -> [(&'static str, String); 2] {
        [
            (SOCKET, self.socket.to_string_lossy().into_owned()),
            (TOKEN, self.shared.token.clone()),
        ]
    }

    /// Keeps up with the window: who to wake, and the parts that are chosen in it.
    pub(crate) fn follow(&self, waker: Waker, chosen: Vec<(PathBuf, String)>) {
        *lock(&self.shared.waker) = waker;
        lock(&self.shared.state).chosen = chosen;
    }

    /// The script that waits for an answer.
    pub(crate) fn wish(&self) -> Option<Wish> {
        let state = lock(&self.shared.state);
        state.wish.clone().filter(|wish| wish.answer.is_none())
    }

    pub(crate) fn answer(&self, allowed: bool) {
        if let Some(wish) = &mut lock(&self.shared.state).wish {
            wish.answer = Some(allowed);
        }
        self.shared.answered.notify_all();
    }

    /// Lets the agent know something with its next answer.
    pub(crate) fn tell(&self, what: String) {
        lock(&self.shared.state).told.push(what);
    }
}

impl Drop for Studio {
    fn drop(&mut self) {
        lock(&self.shared.state).closed = true;
        self.shared.answered.notify_all();
        // Ends the wait for the next connection.
        drop(Conn::connect(&self.socket));
    }
}

impl Shared {
    fn closed(&self) -> bool {
        lock(&self.state).closed
    }

    fn answer(&self, ask: Ask, gone: &(dyn Fn() -> bool + Sync)) -> Result<String, String> {
        if ask.token != self.token {
            return Err("This chat has ended.".into());
        }
        let gone = || gone() || self.closed();
        let (file, task) = match ask.question {
            Question::Introduce => return Ok(HELLO.into()),
            Question::Model { file, task } => (file, task),
            _ => return Err("There is no such tool.".into()),
        };
        let answer = self.model(&file, task, &gone);
        lock(&self.waker).wake();
        let told = std::mem::take(&mut lock(&self.state).told);
        let with = |text: String| {
            let mut lines = told.clone();
            lines.push(text);
            lines.join("\n")
        };
        answer.map(with).map_err(with)
    }

    fn model(
        &self,
        file: &str,
        mut task: ModelTask,
        gone: &(dyn Fn() -> bool + Sync),
    ) -> Result<String, String> {
        let root = &self.root;
        let desk = desk(root);
        if task == ModelTask::Guide {
            let tools = desk.answer("", &task, "", gone)?.text;
            return Ok(format!("{GUIDE}\n{tools}"));
        }
        let file = match task {
            ModelTask::Run { .. } | ModelTask::Undo => made(root, file)?,
            _ => inside(root, file)?,
        };
        let mut begun = None;
        match &mut task {
            ModelTask::Run { script } => {
                self.permit(&file, script, gone)?;
                begun = self.begin(&file)?;
            }
            ModelTask::Export { to } => *to = made(root, to)?,
            ModelTask::Render(still) => {
                still.to = if still.to.is_empty() {
                    let saved = file
                        .strip_prefix("Accepted/")
                        .or_else(|| file.strip_prefix("Art/"));
                    if saved.is_some_and(art::valid) {
                        format!("{WORK}/{}/{}.jpg", art::PICTURES, art::title(&file))
                    } else {
                        String::new()
                    }
                } else {
                    still.to.clone()
                };
                if still.to.is_empty() {
                    made(root, &file)?;
                } else {
                    still.to = made(root, &still.to)?;
                }
            }
            _ => {}
        }
        let path = root.join(&file);
        let chosen = lock(&self.state).chosen.clone();
        let chosen = chosen.iter().find(|(of, _)| *of == path);
        let chosen = chosen.map_or("", |(_, part)| part);
        let done = desk.answer(&file, &task, chosen, gone);
        if let Some(begun) = begun {
            if done.is_err() {
                drop(fs::remove_file(begun));
            } else {
                return done.map(|done| {
                    format!(
                        "It started from the saved model. That one stays as it is until the owner replaces it.\n{}",
                        done.text
                    )
                });
            }
        }
        done.map(|done| done.text)
    }

    /// Starts a model that the series has from what was saved, and says which file it made.
    fn begin(&self, file: &str) -> Result<Option<PathBuf>, String> {
        let here = self.root.join(file);
        let key = file.strip_prefix("Art/").unwrap_or(file);
        if here.exists() || !art::valid(key) {
            return Ok(None);
        }
        let saved = match art::read(&self.root.join("Accepted"), key) {
            Ok(saved) => saved,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("The saved model can't be read: {e}")),
        };
        let folder = here.parent().ok_or("It has no folder.")?;
        fs::create_dir_all(folder)
            .and_then(|()| g1::fs::write_atomic(&here, &saved).map_err(io::Error::other))
            .map_err(|e| format!("The saved model can't be copied: {e}"))?;
        Ok(Some(here))
    }

    /// Waits for the owner to allow a script.
    fn permit(&self, file: &str, script: &str, gone: &dyn Fn() -> bool) -> Result<(), String> {
        if !self.asks {
            return Ok(());
        }
        let _one = lock(&self.asking);
        lock(&self.state).wish = Some(Wish {
            file: file.to_owned(),
            script: script.to_owned(),
            answer: None,
        });
        lock(&self.waker).wake();
        loop {
            if gone() {
                lock(&self.state).wish = None;
                return Err("The chat has ended.".into());
            }
            let state = lock(&self.state);
            let waited = self
                .answered
                .wait_timeout(state, Duration::from_millis(200));
            let mut state = waited.unwrap_or_else(PoisonError::into_inner).0;
            if let Some(answer) = state.wish.as_ref().and_then(|wish| wish.answer) {
                state.wish = None;
                return if answer {
                    Ok(())
                } else {
                    Err("The owner didn't allow this script, so nothing was changed. Ask what they want instead.".into())
                };
            }
        }
    }
}

/// What Blender does for the chat with this folder.
pub(crate) fn busy(root: &Path) -> Vec<Making> {
    let mut all = making();
    all.retain(|made| made.model.starts_with(root));
    all
}

/// Whether there is an earlier version of a file of the agent.
pub(crate) fn undoes(root: &Path, file: &str) -> bool {
    desk(root).undoes(&root.join(file))
}

/// Brings back the version of a file from before its last change.
pub(crate) fn undo(root: &Path, file: &str) -> Result<(), String> {
    desk(root)
        .answer(&made(root, file)?, &ModelTask::Undo, "", &|| false)
        .map(drop)
}

/// The model or the drawing that a picture of the agent was made from.
pub(crate) fn source(root: &Path, picture: &str) -> Option<PathBuf> {
    desk(root).source(&root.join(picture))
}

/// What an agent's program runs: `mcp SOCKET TOKEN` for the tools, or `art TOOL FILE name=value…` for one of them.
pub(crate) fn command(arguments: &[String]) -> Result<String, String> {
    match arguments {
        [mode, socket, token] if mode == "mcp" => {
            let offer = Offer {
                models: true,
                ..Offer::default()
            };
            models::serve(
                &|question, opened| models::ask(Path::new(socket), token, question, opened),
                offer,
            )?;
            Ok(String::new())
        }
        [mode, tool, rest @ ..] if mode == "art" => {
            let (Some(socket), Ok(token)) = (std::env::var_os(SOCKET), std::env::var(TOKEN)) else {
                return Err("This is for the AI of the story chat in Fiction Writer.".into());
            };
            let question = models::question(&call(tool, rest)?)?;
            models::ask(Path::new(&socket), &token, question, &mut |_| {})
        }
        _ => Err("Start Fiction Writer without anything behind its name.".into()),
    }
}

/// A command as the call of a tool.
fn call(tool: &str, rest: &[String]) -> Result<JsonValue, String> {
    let mut inputs = Vec::new();
    for (at, word) in rest.iter().enumerate() {
        let (name, value) = match word.split_once('=') {
            Some((name, value)) if at > 0 => (name, value),
            _ if at == 0 => ("file", word.as_str()),
            _ => return Err(format!("Write {word} as name=value.")),
        };
        // A script is long, so its file is named.
        let value = if name == "script" {
            fs::read_to_string(value).map_err(|e| format!("Can't read {value}: {e}"))?
        } else {
            value.to_owned()
        };
        inputs.push((name.to_owned(), JsonValue::from(value)));
    }
    Ok(JsonValue::object([
        ("name", tool.into()),
        ("arguments", JsonValue::Object(inputs)),
    ]))
}

#[cfg(test)]
impl Studio {
    /// Asks as the agent's program does, over the socket.
    pub(crate) fn ask(&self, file: &str, task: ModelTask) -> Result<String, String> {
        let question = Question::Model {
            file: file.into(),
            task,
        };
        models::ask(&self.socket, &self.shared.token, question, &mut |_| {})
    }

    pub(crate) fn ask_in_background(
        &self,
        file: &str,
        script: &str,
    ) -> std::thread::JoinHandle<Result<String, String>> {
        let (socket, token) = (self.socket.clone(), self.shared.token.clone());
        let question = Question::Model {
            file: file.into(),
            task: ModelTask::Run {
                script: script.into(),
            },
        };
        std::thread::spawn(move || models::ask(&socket, &token, question, &mut |_| {}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            drop(fs::remove_dir_all(&self.0));
        }
    }

    fn folder(name: &str) -> io::Result<Temp> {
        let path = std::env::temp_dir().join(format!("studio-{name}-{}", std::process::id()));
        fs::create_dir_all(path.join("Art/Ideas"))?;
        fs::create_dir_all(path.join("Accepted/Models/World"))?;
        Ok(Temp(path.canonicalize()?))
    }

    #[test]
    fn the_agent_works_in_art_alone() -> io::Result<()> {
        let dir = folder("places")?;
        let studio = Studio::open(&dir.0, false)?;
        let guide = studio.ask("", ModelTask::Guide).expect("the guide");
        assert!(guide.contains("Silhouettes before details") && guide.contains("`model_run("));

        let run = || ModelTask::Run {
            script: "print(1)".into(),
        };
        fs::write(dir.0.join("Accepted/Models/World/Ship.blend"), "saved")?;
        fs::write(dir.0.join("secret.blend"), "x")?;
        std::os::unix::fs::symlink(dir.0.join("secret.blend"), dir.0.join("Art/Link.blend"))?;
        let outside = format!("{}/Art/../secret.blend", dir.0.display());
        for (file, says) in [
            (
                "Accepted/Models/World/Ship.blend",
                "Make your files in Art/",
            ),
            ("secret.blend", "Make your files in Art/"),
            ("../secret.blend", "in your folder"),
            ("/etc/passwd", "in your folder"),
            (&*outside, "in your folder"),
            ("Art/Link.blend", "is a link"),
            ("", "which file"),
        ] {
            let error = studio.ask(file, run()).expect_err(file);
            assert!(error.contains(says), "{file}: {error}");
        }
        let to = |to: &str| ModelTask::Export { to: to.into() };
        let ship = "Accepted/Models/World/Ship.blend";
        for target in ["Accepted/Models/World/Ship.glb", "../Ship.glb", "Ship.glb"] {
            assert!(studio.ask(ship, to(target)).is_err(), "{target}");
        }
        assert!(studio.ask("Accepted/Gone.blend", ModelTask::Info).is_err());
        let saved = fs::read(dir.0.join(ship))?;
        assert_eq!(saved, b"saved");

        // A script that can't work on a broken model leaves nothing behind.
        assert!(studio.ask("Art/Models/World/Ship.blend", run()).is_err());
        assert!(!dir.0.join("Art/Models/World/Ship.blend").exists());

        let token = studio.shared.token.clone();
        let socket = studio.socket.clone();
        let ask = |token: &str| models::ask(&socket, token, Question::Introduce, &mut |_| {});
        assert!(ask(&token).is_ok() && ask("another").is_err());
        assert!(
            models::ask(&socket, &token, Question::Inbox, &mut |_| {}).is_err(),
            "there is no team"
        );
        studio.tell("Undone.".into());
        let heard = studio.ask("", ModelTask::Guide).expect("the guide");
        assert!(heard.starts_with("Undone.\n"));
        drop(studio);
        assert!(ask(&token).is_err(), "the tools end with the chat");
        Ok(())
    }

    #[test]
    fn a_script_waits_for_its_answer() -> io::Result<()> {
        let dir = folder("waits")?;
        let studio = Studio::open(&dir.0, true)?;
        let wait = || {
            for _ in 0..500 {
                if let Some(wish) = studio.wish() {
                    return wish;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("no question");
        };
        let first = studio.ask_in_background("Art/Ideas/A.blend", "one");
        let wish = wait();
        assert_eq!((&*wish.file, &*wish.script), ("Art/Ideas/A.blend", "one"));
        studio.answer(false);
        assert!(first.join().expect("an answer").is_err());
        assert!(studio.wish().is_none());

        let second = studio.ask_in_background("Art/Ideas/A.blend", "two");
        wait();
        drop(studio);
        let ended = second.join().expect("an answer");
        assert!(ended.is_err(), "the chat ended: {ended:?}");
        Ok(())
    }

    #[test]
    fn a_command_is_a_call_of_a_tool() -> Result<(), String> {
        let words = |words: &[&str]| words.iter().map(|&w| w.to_owned()).collect::<Vec<_>>();
        let asked = |tool: &str, rest: &[&str]| models::question(&call(tool, &words(rest))?);
        let Question::Model { file, task } = asked(
            "model_render",
            &[
                "Art/Ideas/A=B.blend",
                "style=ink",
                "from=-35 20",
                "size=800x600",
            ],
        )?
        else {
            panic!("not about a model");
        };
        assert_eq!(file, "Art/Ideas/A=B.blend");
        let ModelTask::Render(still) = task else {
            panic!("not a picture");
        };
        assert_eq!(
            (&*still.style, &*still.from, still.width),
            ("ink", "-35 20", 800)
        );
        assert!(asked("model_guide", &[]).is_ok());
        assert!(asked("model_render", &["a.blend", "ink"]).is_err());
        assert!(asked("model_run", &["a.blend", "script=/gone.py"]).is_err());
        assert!(asked("model_paint", &["a.blend"]).is_err());
        assert!(command(&words(&["--help"])).is_err());
        Ok(())
    }
}
