//! Warns about AUR packages that are listed as compromised, before their build scripts run.

mod list;
mod makepkg;

use g1::cli::{Args, Commands};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The name yay runs this program by, in place of makepkg.
const WRAPPER: &str = "aur-makepkg";
const SOURCES: &str = "/etc/tessos/aur-lists";

/// Check AUR packages against lists of compromised ones.
#[derive(Args)]
struct Cli {
    #[command]
    command: Action,
}

#[derive(Commands)]
enum Action {
    /// Check package names.
    Check {
        #[arg(positional)]
        names: Vec<String>,
    },
    /// Check the installed packages that are in no repository.
    Installed,
}

fn cache() -> Result<PathBuf, String> {
    let dir = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(Path::new(&std::env::var_os("HOME")?).join(".cache")));
    Ok(dir.ok_or("HOME is unset")?.join("tess-aur"))
}

/// Says which of `names` are listed. Fails when there is no list to check against.
fn check(names: &[String]) -> Result<bool, String> {
    let listed = list::load(Path::new(SOURCES), &cache()?, &list::fetch)?;
    let mut any = false;
    for name in names.iter().filter(|name| listed.contains(*name)) {
        any = true;
        #[allow(clippy::print_stdout)]
        {
            println!("{name} is listed as compromised.");
        }
    }
    Ok(any)
}

fn run() -> Result<bool, String> {
    Ok(match Cli::parse().command {
        Action::Check { names } => check(&names)?,
        Action::Installed => {
            let output = std::process::Command::new("pacman")
                .arg("-Qmq")
                .output()
                .map_err(|e| format!("can't run pacman: {e}"))?;
            let names = String::from_utf8_lossy(&output.stdout);
            check(&names.lines().map(str::to_owned).collect::<Vec<_>>())?
        }
    })
}

#[allow(clippy::print_stderr)]
fn main() -> ExitCode {
    let mut args = std::env::args_os();
    let name = args.next().map(PathBuf::from);
    let result = if name.and_then(|p| p.file_name().map(|n| n == WRAPPER)) == Some(true) {
        cache().and_then(|cache| makepkg::run(args, &cache, Path::new(SOURCES)))
    } else {
        run()
    };
    match result {
        Ok(false) => ExitCode::SUCCESS,
        Ok(true) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("tess-aur: {e}");
            ExitCode::from(2)
        }
    }
}
