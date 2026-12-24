//! `tess-code`, coding agents side by side. See `docs/code/index.md`.

mod changes;
mod files;
mod git;
mod keys;
mod kind;
mod loaded;
mod pane;
mod project;
mod sample;
mod strip;
mod team;
mod view;
mod work;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use g1::cli::{Args, Commands};
use g1::ui::{AppOptions, WindowOptions};
use tess_ui::Appearance;

use team::Question;
use tess_code_executor::mcp;

/// Run coding agents side by side. The commands are for the agents, which run them to reach each
/// other.
#[derive(Args)]
struct Cli {
    /// Show sample projects and start or change nothing.
    simulate: bool,
    #[command]
    command: Option<Action>,
}

#[derive(Commands)]
enum Action {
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
    /// Merge the committed work of an agent, as the boss.
    Merge {
        #[arg(positional)]
        agent: String,
    },
    /// Serve the same as tools over the Model Context Protocol.
    Mcp { socket: PathBuf, agent: String },
}

fn command(action: Action) -> Result<(), String> {
    let question = match action {
        Action::Mcp { socket, agent } => {
            return mcp::serve(&|question| team::ask(&socket, &agent, question), false);
        }
        Action::Agents => Question::Agents,
        Action::Inbox => Question::Inbox,
        Action::Send { to, text } => Question::Send {
            to,
            text: text.join(" "),
        },
        Action::Merge { agent } => Question::Merge { agent },
    };
    let (Some(socket), Ok(agent)) = (std::env::var_os(team::SOCKET), std::env::var(team::AGENT))
    else {
        return Err("This is for agents that run in the Code app.".into());
    };
    let answer = team::ask(Path::new(&socket), &agent, question)?;
    writeln!(std::io::stdout(), "{}", answer.trim_end()).map_err(|e| e.to_string())
}

fn window(simulate: bool) -> Result<(), String> {
    tess_ui::avoid_broken_vulkan()?;
    // Held until the window closes: two windows would write over each other's projects.
    let mut _lock = None;
    let mut app = if simulate {
        view::Code::new(None, Appearance::default())
    } else {
        let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME is unset")?);
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is unset")?;
        let runtime = PathBuf::from(runtime);
        _lock = Some(
            g1::fs::FileLock::try_exclusive(runtime.join("tess-code.lock"))
                .map_err(|e| e.to_string())?
                .ok_or("The Code app is open already.")?,
        );
        let system = view::System {
            store: project::Store {
                root: home.join(".local/share/tessos/code"),
            },
            settings: home.join(".config/tessos/code.conf"),
            socket: runtime.join("tess-code.sock"),
            own_theme: !tess_ui::has_theme(),
            program: std::env::current_exe().map_err(|e| e.to_string())?,
        };
        view::Code::new(Some(system), Appearance::load())
    };
    app.open()?;
    let options = AppOptions {
        window: WindowOptions {
            title: "Code".into(),
            size: (1400, 860),
            min_size: Some((720, 480)),
            transparent: true,
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut app, options).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let done = match cli.command {
        Some(action) => command(action),
        None => window(cli.simulate),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            drop(writeln!(std::io::stderr(), "tess-code: {error}"));
            ExitCode::FAILURE
        }
    }
}
