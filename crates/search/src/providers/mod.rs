//! Built-in and custom script search providers.

pub mod apps;
pub mod calc;
pub mod commands;
pub mod files;
pub mod projects;
pub mod script;
pub mod settings;
pub mod windows;

use crate::config::SearchConfig;
use crate::provider::Registry;
use g1::uic::tr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Builds a [`Registry`] containing all enabled built-in and configured script providers.
pub fn build_registry(config: &SearchConfig, simulate: bool) -> Registry {
    let mut reg = Registry::new();

    reg.register(Box::new(apps::AppsProvider::new(
        config.terminal.clone(),
        simulate,
    )));
    reg.register(Box::new(windows::WindowsProvider::new(simulate)));
    reg.register(Box::new(calc::CalcProvider));
    reg.register(Box::new(settings::SettingsProvider::new(
        config.terminal.clone(),
    )));
    reg.register(Box::new(files::FilesProvider::new(config)));
    reg.register(Box::new(commands::CommandsProvider::new(
        config.terminal.clone(),
    )));
    reg.register(Box::new(projects::ProjectsProvider::new(config)));

    for (id, pcfg) in &config.provider_configs {
        if pcfg.is_script() {
            reg.register(Box::new(script::ScriptProvider::new(
                id.clone(),
                pcfg.clone(),
            )));
        }
    }

    reg.apply_config(config);
    reg
}

/// Expands a leading `~` or `~/` using `HOME`.
pub(crate) fn expand_tilde(path: &str) -> PathBuf {
    if let Some(home) = std::env::var_os("HOME") {
        if path == "~" {
            return PathBuf::from(home);
        }
        if let Some(rest) = path.strip_prefix("~/") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(path)
}

/// Replaces a leading `$HOME` prefix with `~` for compact display.
pub(crate) fn shorten_home(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME")
        && let Ok(rel) = path.strip_prefix(&home)
    {
        if rel.as_os_str().is_empty() {
            return "~".into();
        }
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}

/// Single-quotes `text` for safe interpolation into `sh -c`.
pub(crate) fn shell_quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('\'');
    for ch in text.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// Spawns `program` detached from stdin/stdout/stderr so closing spotlight never kills it.
pub(crate) fn spawn_detached(program: &str, args: &[String]) -> Result<(), String> {
    let mut command = Command::new(program);
    command.args(args);
    spawn(command)
}

/// Spawns `command` detached, as [`spawn_detached`] does.
pub(crate) fn spawn(mut command: Command) -> Result<(), String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| {
            let program = command.get_program().to_string_lossy();
            tr!(
                "failed to start `{program}`: {error}",
                program = program,
                error = e
            )
        })
}

/// Spawns a shell command line detached via `sh -c`.
pub(crate) fn spawn_shell(command: &str) -> Result<(), String> {
    spawn_detached("sh", &["-c".into(), command.into()])
}

/// Spawns a command inside the configured terminal emulator.
pub(crate) fn spawn_in_terminal(
    terminal: &str,
    working_dir: Option<&Path>,
    program_args: &[String],
) -> Result<(), String> {
    spawn(terminal_command(terminal, working_dir, program_args))
}

/// The command that opens the terminal emulator on `program_args`.
pub(crate) fn terminal_command(
    terminal: &str,
    working_dir: Option<&Path>,
    program_args: &[String],
) -> Command {
    let mut cmd = Command::new(terminal);
    if let Some(dir) = working_dir {
        if terminal.contains("ghostty") {
            cmd.arg(format!("--working-directory={}", dir.display()));
        } else {
            cmd.current_dir(dir);
        }
    }
    if !program_args.is_empty() {
        cmd.arg("-e").args(program_args);
    }
    cmd
}
