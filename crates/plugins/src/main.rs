//! `tess-plugins`: installs plugins, turns them on and off for the owner and passes on the theme.

#![allow(clippy::print_stdout, clippy::print_stderr)]

use g1::cli::{Args, Commands};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use tess_plugins::{Owner, Plugin};

/// Add and remove optional parts of TessOS.
#[derive(Args)]
struct Cli {
    #[command]
    command: Action,
}

#[derive(Commands)]
enum Action {
    /// Show the plugins and which are installed and on.
    List,
    /// Install a plugin and turn it on.
    Install {
        #[arg(positional)]
        plugin: String,
    },
    /// Turn a plugin off and remove its package.
    Remove {
        #[arg(positional)]
        plugin: String,
    },
    /// Turn an installed plugin on for you.
    Enable {
        #[arg(positional)]
        plugin: String,
    },
    /// Turn a plugin off for you and keep it installed.
    Disable {
        #[arg(positional)]
        plugin: String,
    },
    /// Give your plugins the desktop theme. TessOS runs this when the theme changes.
    Theme,
    /// Tell your plugins that the screen locks. The lock screen runs this.
    Lock,
}

fn sudo(command: &[String]) -> Result<(), String> {
    let status = Command::new("/usr/bin/sudo")
        .arg("--")
        .args(command)
        .status()
        .map_err(|e| format!("can't run sudo: {e}"))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| format!("{} failed", command.join(" ")))
}

fn pacman(args: &[&str], packages: &[String]) -> Vec<String> {
    let mut command = vec!["/usr/bin/pacman".to_owned()];
    command.extend(args.iter().map(|arg| (*arg).to_owned()));
    command.push("--".into());
    command.extend_from_slice(packages);
    command
}

fn find(id: &str) -> Result<Plugin, String> {
    tess_plugins::find(id)
        .ok_or_else(|| format!("there is no plugin `{id}`; see tess-plugins list"))
}

fn run(action: Action) -> Result<(), String> {
    let proc = std::fs::metadata("/proc/self").map_err(|e| e.to_string())?;
    if proc.uid() == 0 {
        return Err("run this as the owner of the desktop, not as root".into());
    }
    let home: PathBuf = std::env::var_os("HOME").ok_or("HOME is unset")?.into();
    let owner = Owner::new(&home);
    match action {
        Action::List => {
            let on = owner.enabled();
            for plugin in tess_plugins::all() {
                let state = match (plugin.installed(), on.contains(&plugin.id)) {
                    (true, true) => "on",
                    (true, false) => "off",
                    (false, _) => "not installed",
                };
                println!("{:<10} {state:<14} {}", plugin.id, plugin.summary);
            }
            Ok(())
        }
        Action::Install { plugin } => {
            let plugin = find(&plugin)?;
            let install = pacman(&["-S", "--needed"], &plugin.packages());
            let install: Vec<&str> = install.iter().map(String::as_str).collect();
            sudo(&tess_plugins::fresh(&install))
                .map_err(|_| format!("could not install {}", plugin.package))?;
            for command in plugin.after_install(&std::env::var("USER").unwrap_or_default())? {
                sudo(&command)?;
            }
            owner.enable(&plugin.id)?;
            println!("{}", plugin.next);
            Ok(())
        }
        Action::Remove { plugin } => {
            let plugin = find(&plugin)?;
            owner.disable(&plugin.id)?;
            for command in plugin.before_remove() {
                sudo(&command)?;
            }
            sudo(&pacman(&["-Rs"], &[plugin.package]))
        }
        Action::Enable { plugin } => {
            let plugin = find(&plugin)?;
            owner.enable(&plugin.id)?;
            println!("{}", plugin.next);
            Ok(())
        }
        Action::Disable { plugin } => owner.disable(&plugin),
        Action::Theme => owner.theme(),
        Action::Lock => owner.lock(),
    }
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tess-plugins: {error}");
            ExitCode::FAILURE
        }
    }
}
