//! The messages. The app opens calls on a connection that goes through SSH; the executor opens calls
//! back on it for the requests of agents that run there. Who opens a call finishes its side after the
//! last thing it sends, or the answer is lost when the other side is done first.

use g1::ipc::Message;

/// Raised with any change to the messages. Their fields go by position, so both sides have to agree.
pub const PROTOCOL: u32 = 3;

/// The most bytes of a stream in one message.
pub const CHUNK: usize = 256 << 10;

/// What an agent asks for.
#[derive(Debug, Clone, PartialEq, Message)]
pub enum Question {
    /// What this agent is and how the team works.
    Introduce,
    Agents,
    Send {
        to: String,
        text: String,
    },
    Inbox,
    Merge {
        agent: String,
    },
    /// The other devices this project may use.
    Devices,
    Run {
        device: String,
        command: String,
        /// The project's first folder when empty.
        folder: String,
        minutes: u64,
    },
    /// Shows a file to the owner beside the agent.
    OpenPage {
        file: String,
    },
    /// Takes one away, or all of the agent's when empty.
    ClosePage {
        file: String,
    },
    /// Works on a 3D model.
    Model {
        file: String,
        task: ModelTask,
    },
}

#[derive(Debug, Clone, PartialEq, Message)]
pub enum ModelTask {
    /// How to make models, without a file.
    Guide,
    /// Runs a script on it, or starts it with one.
    Run {
        script: String,
    },
    /// What it is made of.
    Info,
    /// A picture of it, of one part and from one side when they aren't empty.
    Look {
        part: String,
        from: String,
    },
    /// Takes back the last script.
    Undo,
    Export {
        to: String,
    },
}

/// A question of the agent that `token` stands for.
#[derive(Debug, Clone, Message)]
pub struct Ask {
    pub token: String,
    pub question: Question,
}

/// A commit of one of the project's repositories and what isn't committed on top of it.
#[derive(Debug, Clone, Default, PartialEq, Message)]
pub struct Tree {
    pub folder: String,
    pub head: String,
    /// `head` itself when everything is committed.
    pub snapshot: String,
}

/// A file for agents, which git doesn't see.
#[derive(Debug, Clone, PartialEq, Message)]
pub struct File {
    pub folder: String,
    /// With `/` between its parts.
    pub path: String,
    pub bytes: Vec<u8>,
    pub executable: bool,
}

/// A program for a session.
#[derive(Debug, Clone, Default, PartialEq, Message)]
pub struct Program {
    /// Looked for in the device's `PATH`. Empty for the owner's shell.
    pub name: String,
    pub arguments: Vec<String>,
    pub environment: Vec<(String, String)>,
}

/// The first of these has to stay as it is: it is how versions that differ find out.
#[derive(Debug, Clone, Message)]
pub enum Request {
    /// Has to come first. Answered with `Result<Info, String>`.
    Hello {
        protocol: u32,
        /// Keeps the work of several computers apart.
        client: String,
        /// Whether requests of agents may come over this connection.
        answers: bool,
        /// Which programs to look for.
        programs: Vec<String>,
    },
    /// The commits a folder's repository has: `Result<Vec<String>, String>`.
    Haves { project: String, folder: String },
    /// Sets `refs` once the pack in the chunks (`Vec<u8>`) that follow is in: `Result<(), String>`.
    Give {
        project: String,
        folder: String,
        refs: Vec<(String, String)>,
    },
    /// How an agent's folder is now: `Result<Tree, String>`, and then chunks of a pack with what is
    /// missing in `have`, unless it is still `known`.
    Take {
        project: String,
        agent: String,
        folder: String,
        known: Tree,
        have: Vec<String>,
    },
    /// Runs `command` in a copy of `trees`: any number of [`Event`]s. Cancelling the call ends it.
    Run {
        project: String,
        agent: String,
        trees: Vec<Tree>,
        folder: String,
        command: String,
        seconds: u64,
    },
    /// Makes the worktrees of an agent that has none, and puts the files into them. Answered with
    /// their paths: `Result<Vec<String>, String>`.
    Open {
        project: String,
        agent: String,
        branch: String,
        trees: Vec<Tree>,
        files: Vec<File>,
    },
    /// Starts a program in an agent's first folder, unless one with the same `conversation` runs.
    /// Answered with the token of the one that runs: `Result<String, String>`.
    Start {
        session: String,
        project: String,
        agent: String,
        folder: String,
        conversation: String,
        token: String,
        program: Program,
    },
    /// Shows a session: the app sends [`Input`] and gets [`Output`].
    Attach {
        session: String,
        columns: u16,
        rows: u16,
    },
    /// Ends a session: `Result<(), String>`.
    End { session: String },
    /// Ends the sessions of an agent and removes its worktrees if they are as `seen`:
    /// `Result<(), String>`.
    Close {
        project: String,
        agent: String,
        seen: Vec<Tree>,
    },
    /// Forgets all work of this client that no agent has open: `Result<(), String>`.
    Forget,
    /// From an agent on the device itself: `Result<String, String>`.
    Ask(Ask),
}

/// What a device is.
#[derive(Debug, Clone, Default, PartialEq, Message)]
pub struct Info {
    pub version: String,
    /// `linux`, `macos` or `windows`.
    pub os: String,
    /// `x86_64` or `aarch64`.
    pub arch: String,
    pub processors: u64,
    /// This program.
    pub executor: String,
    /// The ones of [`Request::Hello`] that are installed.
    pub programs: Vec<String>,
}

impl Info {
    /// The system and processor as the owner knows them.
    pub fn system(&self) -> String {
        let os = match self.os.as_str() {
            "linux" => "Linux",
            "macos" => "macOS",
            "windows" => "Windows",
            other => other,
        };
        format!("{os}, {}", self.arch)
    }
}

/// What a command does.
#[derive(Debug, Clone, PartialEq, Message)]
pub enum Event {
    Output(Vec<u8>),
    /// It ended with this exit code, or without one for the reason in the text.
    Ended(Option<i32>, String),
}

#[derive(Debug, Clone, PartialEq, Message)]
pub enum Input {
    Typed(Vec<u8>),
    Size(u16, u16),
}

#[derive(Debug, Clone, PartialEq, Message)]
pub enum Output {
    Shown(Vec<u8>),
    /// What was shown before is all there; from here on it is live.
    Live,
    Ended(i32),
    /// There is no such session.
    Missing,
}
