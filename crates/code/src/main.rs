//! `tess-code`, coding agents side by side. See `docs/code/index.md`.

mod about;
mod away;
mod changes;
mod devices;
mod files;
mod git;
mod keys;
mod kind;
mod loaded;
mod pane;
mod plugin;
mod preview;
mod project;
mod sample;
mod setup;
mod strip;
mod team;
mod tidy;
mod view;
mod work;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use g1::cli::{Args, Commands};
use g1::ui::{AppOptions, LinuxOptions, WindowOptions};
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
    /// Show the owner a file as a page beside this agent.
    OpenPage {
        #[arg(positional)]
        file: String,
    },
    /// Close the page of a file, or all of this agent's pages.
    ClosePage {
        #[arg(positional)]
        file: Option<String>,
    },
    /// Show the owner's other devices this project may use.
    Devices,
    /// Run a command on another device, on a copy of this agent's files.
    Run {
        #[arg(positional)]
        device: String,
        /// The project's folder to run in, instead of the first.
        folder: Option<String>,
        /// How long it may take.
        minutes: Option<u64>,
        #[arg(positional)]
        command: Vec<String>,
    },
    /// Serve the same as tools over the Model Context Protocol.
    Mcp {
        socket: PathBuf,
        agent: String,
        /// Include the tools for other devices.
        devices: bool,
        /// Include the tools for pages.
        pages: bool,
    },
    /// For the owner: set up another device for agents and their commands, through ssh.
    AddDevice {
        #[arg(positional)]
        name: String,
        /// What ssh calls it, such as me@10.0.0.2.
        #[arg(positional)]
        address: String,
    },
    /// For the owner: install this version of the executor on a device.
    UpdateDevice {
        #[arg(positional)]
        name: String,
    },
    /// For the owner: remove the executor and its key from a device.
    RemoveDevice {
        #[arg(positional)]
        name: String,
        /// Forget it on this computer without asking the device.
        only_here: bool,
    },
}

fn home() -> Result<PathBuf, String> {
    Ok(PathBuf::from(
        std::env::var_os("HOME").ok_or("HOME is unset")?,
    ))
}

fn store() -> Result<project::Store, String> {
    Ok(project::Store {
        root: home()?.join(".local/share/tessos/code"),
    })
}

/// `file` as an absolute path if it is in the folder the command runs in; the app knows the others.
fn here(file: String) -> String {
    let path = std::env::current_dir().map(|dir| dir.join(&file));
    match path {
        Ok(path) if path.exists() => path.to_string_lossy().into_owned(),
        _ => file,
    }
}

fn command(action: Action) -> Result<(), String> {
    let question = match action {
        Action::Mcp {
            socket,
            agent,
            devices,
            pages,
        } => {
            return mcp::serve(
                &|question, opened| team::ask(&socket, &agent, question, opened),
                mcp::Offer { devices, pages },
            );
        }
        Action::AddDevice { name, address } => {
            return setup::add(&store()?.devices(), &name, &address);
        }
        Action::UpdateDevice { name } => {
            let root = store()?.devices();
            return setup::add(&root, &name, &setup::address(&root, &name)?);
        }
        Action::RemoveDevice { name, only_here } => {
            return setup::remove(&store()?.devices(), &name, only_here);
        }
        Action::Devices => Question::Devices,
        Action::Run {
            device,
            folder,
            minutes,
            command,
        } => Question::Run {
            device,
            command: command.join(" "),
            folder: folder.unwrap_or_default(),
            minutes: minutes.unwrap_or(mcp::USUAL_MINUTES),
        },
        Action::Agents => Question::Agents,
        Action::Inbox => Question::Inbox,
        Action::Send { to, text } => Question::Send {
            to,
            text: text.join(" "),
        },
        Action::Merge { agent } => Question::Merge { agent },
        Action::OpenPage { file } => Question::OpenPage { file: here(file) },
        Action::ClosePage { file } => Question::ClosePage {
            file: file.map(here).unwrap_or_default(),
        },
    };
    let (Some(socket), Ok(agent)) = (std::env::var_os(team::SOCKET), std::env::var(team::AGENT))
    else {
        return Err("This is for agents that run in the Code app.".into());
    };
    let answer = team::ask(Path::new(&socket), &agent, question, &mut |_| {})?;
    writeln!(std::io::stdout(), "{}", answer.trim_end()).map_err(|e| e.to_string())
}

fn window(simulate: bool) -> Result<(), String> {
    // Held until the window closes: two windows would write over each other's projects.
    let mut _lock = None;
    let mut pages = None;
    let mut app = if simulate {
        view::Code::new(None, Appearance::default())
    } else {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is unset")?;
        let runtime = PathBuf::from(runtime);
        _lock = Some(
            g1::fs::FileLock::try_exclusive(runtime.join("tess-code.lock"))
                .map_err(|e| e.to_string())?
                .ok_or("The Code app is open already.")?,
        );
        let folder = runtime.join("tess-code-pages");
        // A crash can leave some.
        drop(std::fs::remove_dir_all(&folder));
        pages = Some(folder.clone());
        let system = view::System {
            store: store()?,
            pages: folder,
            settings: home()?.join(".config/tessos/code.conf"),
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
            linux: LinuxOptions {
                app_id: "tess-code".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let done = g1::ui::run(&mut app, options).map_err(|e| e.to_string());
    if let Some(pages) = pages {
        drop(std::fs::remove_dir_all(pages));
    }
    done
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
