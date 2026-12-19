//! One store for AI models, shared by every app.

mod drive;
mod store;

use g1::cli::{Args, Commands};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Where the store is on an installed system.
const STORE: &str = "/var/lib/tessos/models";
/// Where the drives holding a moved store are mounted.
const DRIVES: &str = "/run/tessos/drives";

/// Keep one copy of every AI model.
#[derive(Args)]
struct Cli {
    #[command]
    command: Action,
}

#[derive(Commands)]
enum Action {
    /// Show what the store holds and where it is.
    List,
    /// Move a model into the store and leave a link where it was.
    Add {
        /// The model's file or folder.
        #[arg(positional)]
        path: PathBuf,
        /// Its name in the store, if not the name it has.
        name: Option<String>,
    },
    /// Make a model of the store appear at a path an app wants it at.
    Link {
        /// The model's name in the store.
        #[arg(positional)]
        name: String,
        /// Where the app looks for it.
        #[arg(positional)]
        path: PathBuf,
    },
    /// Move the store to an empty folder on another drive (needs sudo).
    Move {
        #[arg(positional)]
        folder: PathBuf,
    },
    /// Move the store back to the system drive (needs sudo).
    Restore,
    /// Attach a moved store; the boot service runs this.
    Mount,
}

/// Runs a system command and returns what it printed.
fn run(argv: &[&str]) -> Result<String, String> {
    let (program, args) = argv.split_first().ok_or("empty command")?;
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("can't run {program}: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "`{}` failed: {}",
            argv.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .trim_end_matches('\n')
        .to_owned())
}

fn root() -> Result<(), String> {
    let uid = std::fs::metadata("/proc/self")
        .map_err(|e| e.to_string())?
        .uid();
    if uid == 0 {
        Ok(())
    } else {
        Err("Run this with sudo.".into())
    }
}

fn main() -> Result<(), String> {
    let cli = Cli::parse();
    let folder = Path::new(STORE);
    if !folder.is_dir() {
        return Err(format!("There is no model store at {STORE}."));
    }
    let drive = drive::Drive {
        store: folder.into(),
        drives: DRIVES.into(),
        run: &run,
    };
    match cli.command {
        Action::List => {
            #[allow(clippy::print_stdout)]
            {
                println!("{}", drive.describe()?);
                for (name, bytes) in store::list(folder)? {
                    println!("{:>8.1} GB  {name}", bytes as f64 / 1e9);
                }
            }
            Ok(())
        }
        Action::Add { path, name } => {
            drive.attached()?;
            store::add(folder, &path, name.as_deref(), &run)
        }
        Action::Link { name, path } => {
            drive.attached()?;
            store::link(folder, &name, &path)
        }
        Action::Move { folder } => root().and_then(|()| drive.move_to(&folder)),
        Action::Restore => root().and_then(|()| drive.restore()),
        Action::Mount => root().and_then(|()| drive.mount()),
    }
}
