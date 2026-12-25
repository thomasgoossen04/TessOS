//! `tess-code-executor`, the Code app's program on other devices. See `docs/code-executor/index.md`.

use std::io::Write;
use std::process::ExitCode;

use g1::cli::{Args, Commands};
use g1::ipc::Conn;
use tess_code_executor::protocol::{Ask, Question, Request};
use tess_code_executor::{AGENT, daemon, install, mcp};

/// Runs commands and agents of the Code app on this device. The Code app sets it up over SSH; agents use
/// `agents`, `inbox` and `send`.
#[derive(Args)]
struct Cli {
    #[command]
    command: Action,
}

#[derive(Commands)]
enum Action {
    /// Set up or update the executor and let a key use it.
    Install {
        client: String,
        /// The public half of an ed25519 key, without its type
        key: String,
    },
    /// Take the key back and remove the executor if no other uses it.
    Uninstall { client: String },
    /// Run in the owner's session and answer.
    Serve,
    /// Connect the standard streams to the executor that runs.
    Connect,
    /// Show the agents of this project.
    Agents,
    /// Read the messages other agents sent to this one.
    Inbox,
    /// Send a message to another agent.
    Send {
        #[arg(positional)]
        to: String,
        #[arg(positional)]
        text: Vec<String>,
    },
    /// Serve the same as tools over the Model Context Protocol.
    Mcp { agent: String },
}

fn ask(token: String, question: Question, opened: mcp::Opened) -> Result<String, String> {
    let gone = |e: g1::ipc::Error| format!("Can't reach the executor: {e}");
    let conn = Conn::connect(daemon::socket(&daemon::root()?)).map_err(gone)?;
    opened(&conn);
    conn.request::<Request, Result<String, String>>(&Request::Ask(Ask { token, question }))
        .map_err(gone)?
}

fn run(action: Action) -> Result<(), String> {
    let question = match action {
        Action::Install { client, key } => return install::install(&client, &key),
        Action::Uninstall { client } => return install::uninstall(&client),
        Action::Serve => return daemon::serve(&daemon::root()?),
        Action::Connect => return install::connect(),
        Action::Mcp { agent } => {
            return mcp::serve(
                &|question, opened| ask(agent.clone(), question, opened),
                mcp::Offer::default(),
            );
        }
        Action::Agents => Question::Agents,
        Action::Inbox => Question::Inbox,
        Action::Send { to, text } => Question::Send {
            to,
            text: text.join(" "),
        },
    };
    let token = std::env::var(AGENT).map_err(|_| "This is for agents of the Code app.")?;
    let answer = ask(token, question, &mut |_| {})?;
    writeln!(std::io::stdout(), "{}", answer.trim_end()).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            drop(writeln!(std::io::stderr(), "tess-code-executor: {error}"));
            ExitCode::FAILURE
        }
    }
}
