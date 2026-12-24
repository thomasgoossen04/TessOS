//! How git is run.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

/// How git runs everywhere here. It never asks in a terminal, and reading the state of a checkout
/// takes no lock, which would make the commands of the agent in it fail.
pub fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .arg("--literal-pathspecs")
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_EDITOR", "true")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// Why a git command failed, from what it wrote.
pub fn failure(output: &Output) -> String {
    let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let said = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    match (error.is_empty(), said.is_empty()) {
        (false, _) => error,
        (true, false) => said,
        (true, true) => format!("git ended with an error ({})", output.status),
    }
}

/// What the command writes, or its error.
pub fn output(mut command: Command, input: &[u8]) -> Result<Vec<u8>, String> {
    if !input.is_empty() {
        command.stdin(Stdio::piped());
    }
    let mut child = command.spawn().map_err(|e| format!("can't run git: {e}"))?;
    let output: Output = std::thread::scope(|scope| {
        if let Some(mut stdin) = child.stdin.take() {
            scope.spawn(move || drop(stdin.write_all(input)));
        }
        child.wait_with_output()
    })
    .map_err(|e| format!("can't run git: {e}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(failure(&output))
    }
}

pub fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let written = output(command(dir, args), &[])?;
    Ok(String::from_utf8_lossy(&written).trim_end().to_owned())
}
