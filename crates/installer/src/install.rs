//! Carries out a plan on the running system, printing to the terminal or reporting to the wizard.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use crate::config::Config;
use crate::plan::{self, Ids, Step};

/// What the wizard hears of a running installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Progress {
    Stage {
        name: &'static str,
        percent: u8,
    },
    /// A command or a line a command printed.
    Line(String),
    Finished(Result<(), String>),
}

/// Installs `config`, which must have passed [`Config::check`] and `check_system`. Without a
/// `report` channel, commands use the terminal.
pub(crate) fn install(config: &Config, report: Option<&Sender<Progress>>) -> Result<(), String> {
    let ids = Ids {
        luks: uuid()?,
        btrfs: uuid()?,
        efi: match &config.esp {
            Some(esp) => esp.volume.clone(),
            None => uuid()?.chars().take(8).collect(),
        },
    };
    for step in plan::steps(config, &ids) {
        if let Err(e) = apply(&step, report) {
            // Leave the disk free for another attempt; either may have nothing to undo.
            let _ = Command::new("umount").args(["-R", plan::TARGET]).status();
            if config.encryption.enabled() {
                let _ = Command::new("udevadm").arg("settle").status();
                let _ = Command::new("cryptsetup")
                    .args(["close", "--deferred", plan::MAPPING])
                    .status();
            }
            return Err(e);
        }
    }
    Ok(())
}

fn say(report: Option<&Sender<Progress>>, line: String) {
    match report {
        // A wizard that has gone away does not stop the installation.
        Some(report) => drop(report.send(Progress::Line(line))),
        None => println!("{line}"),
    }
}

fn apply(step: &Step, report: Option<&Sender<Progress>>) -> Result<(), String> {
    match step {
        Step::Stage { name, percent } => {
            match report {
                Some(report) => drop(report.send(Progress::Stage {
                    name,
                    percent: *percent,
                })),
                None => println!("== {name}"),
            }
            Ok(())
        }
        Step::Run { argv, input } => run(argv, input.as_deref(), report),
        Step::Write { path, contents } => {
            say(report, format!("> write {path}"));
            std::fs::write(path, contents).map_err(|e| format!("can't write {path}: {e}"))
        }
        Step::Link { path, to } => {
            say(report, format!("> link {path} -> {to}"));
            match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    Err(format!("can't remove {path}: {e}"))
                }
                _ => std::os::unix::fs::symlink(to, path)
                    .map_err(|e| format!("can't link {path}: {e}")),
            }
        }
    }
}

fn run(
    argv: &[String],
    input: Option<&str>,
    report: Option<&Sender<Progress>>,
) -> Result<(), String> {
    let line = argv.join(" ");
    say(report, format!("> {line}"));
    let (program, args) = argv.split_first().ok_or("empty command")?;
    let fail = |e: std::io::Error| format!("can't run {program}: {e}");
    let mut command = Command::new(program);
    command.args(args).stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let mut output = None;
    if let Some(report) = report {
        let (reader, writer) = std::io::pipe().map_err(fail)?;
        command.stdout(writer.try_clone().map_err(fail)?);
        command.stderr(writer);
        output = Some(forward(reader, report.clone()));
    }
    let mut child = command.spawn().map_err(fail)?;
    // The command holds the pipe's write ends; the output only ends once they are closed.
    drop(command);
    if let (Some(mut pipe), Some(input)) = (child.stdin.take(), input) {
        pipe.write_all(input.as_bytes()).map_err(fail)?;
    }
    let status = child.wait().map_err(fail)?;
    if let Some(done) = output {
        // A daemon the command left behind may keep the pipe open, so this wait is bounded.
        let _ = done.recv_timeout(Duration::from_millis(500));
    }
    status
        .success()
        .then_some(())
        .ok_or_else(|| format!("`{line}` failed: {status}"))
}

/// Reports every line of `output`; the returned channel closes when it ends.
fn forward(output: std::io::PipeReader, report: Sender<Progress>) -> std::sync::mpsc::Receiver<()> {
    let (done, finished) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(output).split(b'\n') {
            let Ok(line) = line else { break };
            let line = String::from_utf8_lossy(&line).into_owned();
            if report.send(Progress::Line(line)).is_err() {
                break;
            }
        }
        drop(done);
    });
    finished
}

fn uuid() -> Result<String, String> {
    std::fs::read_to_string("/proc/sys/kernel/random/uuid")
        .map(|s| s.trim().to_string())
        .map_err(|e| format!("can't make a UUID: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_of_a_command_is_reported() {
        let (report, heard) = channel();
        let argv: Vec<String> = ["sh", "-c", "cat; echo err >&2; exit 3"]
            .map(String::from)
            .into();
        let result = run(&argv, Some("typed\n"), Some(&report));
        assert!(result.is_err_and(|e| e.ends_with("exit status: 3")));
        drop(report);
        let lines: Vec<Progress> = heard.iter().collect();
        for wanted in ["typed", "err"] {
            assert!(lines.contains(&Progress::Line(wanted.into())), "{lines:?}");
        }
    }
}
