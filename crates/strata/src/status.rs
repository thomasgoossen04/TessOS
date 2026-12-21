//! What the chosen model is doing, for the apps that show it: read from the service's state, the
//! files downloaded so far and whether the server answers. It runs commands and waits on the
//! network, so it is read off the UI thread.

use crate::{CHOICE, Choice, DATA, LlamaModel, PORT, games};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    /// No model is chosen.
    Unset,
    /// The service doesn't run.
    Stopped,
    /// It stopped after a failure and tries again each minute, with why.
    Failed(String),
    /// Strata's Terminal is installed before its first start.
    Installing,
    /// Bytes on disk of about `total`.
    Downloading {
        done: u64,
        total: u64,
    },
    Loading,
    Ready,
    /// Strata is stopped while a game runs.
    Paused,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub phase: Phase,
    /// The service starts with the computer.
    pub enabled: bool,
    /// A game runs, so nothing of the model is on the graphics card.
    pub playing: bool,
}

/// The service of `user`.
pub fn unit(user: &str) -> String {
    format!("tess-strata@{user}.service")
}

/// The status of the model `CHOICE` names, served by `unit` for the user `uid` with `home`.
pub fn read(unit: &str, home: &Path, uid: u32) -> Status {
    let shown = Command::new("systemctl")
        .args([
            "show",
            unit,
            "--property=ActiveState,SubState,UnitFileState",
        ])
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    let property = |key: &str| {
        shown
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
            .unwrap_or_default()
            .to_owned()
    };
    let playing = games::playing(&games::flag(uid));
    let choice = std::fs::read_to_string(CHOICE)
        .ok()
        .and_then(|text| Choice::parse(&text).ok());
    let phase = match choice {
        None => Phase::Unset,
        Some(choice) => phase(
            &choice,
            &property("ActiveState"),
            &property("SubState"),
            playing,
            || last_error(unit),
            home,
        ),
    };
    Status {
        phase,
        enabled: property("UnitFileState") == "enabled",
        playing,
    }
}

fn phase(
    choice: &Choice,
    active: &str,
    sub: &str,
    playing: bool,
    error: impl FnOnce() -> String,
    home: &Path,
) -> Phase {
    match (active, sub) {
        ("failed", _) | ("activating", "auto-restart") => return Phase::Failed(error()),
        ("active" | "activating", _) => {}
        _ => return Phase::Stopped,
    }
    let model = LlamaModel::of(choice);
    if model.is_none() && playing {
        return Phase::Paused;
    }
    if answers(model.is_some()) {
        return Phase::Ready;
    }
    if model.is_none() && !home.join(".local/bin/strata").exists() {
        return Phase::Installing;
    }
    let (dir, needle, total) = match &model {
        Some(model) => (
            choice.data(),
            repository(model.source),
            model.download_gb * 1e9,
        ),
        None => (DATA, "", f64::from(choice.download_gb) * 1e9),
    };
    let done = size(Path::new(dir), needle);
    if (done as f64) < total * 0.97 {
        Phase::Downloading {
            done,
            total: total as u64,
        }
    } else {
        Phase::Loading
    }
}

/// The repository's own name: `Qwen3.6-35B-A3B-GGUF` of `unsloth/Qwen3.6-35B-A3B-GGUF:UD-Q4_K_M`.
fn repository(source: &str) -> &str {
    let name = source.split(':').next().unwrap_or(source);
    name.rsplit('/').next().unwrap_or(name)
}

/// The bytes of the files under `dir` whose path holds `needle`, without following links: the
/// Hugging Face cache links each file to its blob.
fn size(dir: &Path, needle: &str) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => size(&path, needle),
                Ok(kind) if kind.is_file() && path.to_string_lossy().contains(needle) => {
                    entry.metadata().map_or(0, |m| m.len())
                }
                _ => 0,
            }
        })
        .sum()
}

/// Whether the server answers with its model loaded: `llama-server` on `/health`, Strata, which
/// only serves once loaded, on its model list.
pub fn answers(llama: bool) -> bool {
    let path = if llama { "/health" } else { "/v1/models" };
    let wait = Duration::from_secs(2);
    let address = SocketAddr::from(([127, 0, 0, 1], PORT));
    let ask = || -> std::io::Result<bool> {
        let mut stream = TcpStream::connect_timeout(&address, wait)?;
        stream.set_read_timeout(Some(wait))?;
        write!(stream, "GET {path} HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
        let mut answer = [0; 12];
        stream.read_exact(&mut answer)?;
        Ok(answer.ends_with(b" 200"))
    };
    ask().unwrap_or(false)
}

/// Why the service last stopped, from the journal, which the owner can read as a member of wheel.
fn last_error(unit: &str) -> String {
    let said = Command::new("journalctl")
        .args([
            "--unit",
            unit,
            "--lines",
            "40",
            "--output",
            "cat",
            "--no-pager",
            "--quiet",
        ])
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    error_in(&said).unwrap_or_else(|| format!("It stopped. journalctl -u {unit} says why."))
}

/// The last error the service printed. `main` prints its `Err` as `Error: "…"`.
fn error_in(journal: &str) -> Option<String> {
    let line = journal
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix("Error: "))?;
    let text = line.strip_prefix('"').and_then(|l| l.strip_suffix('"'));
    Some(
        text.unwrap_or(line)
            .replace("\\\"", "\"")
            .replace("\\n", " "),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(family: &str, model: &str) -> Choice {
        Choice {
            family: family.into(),
            model: model.into(),
            download_gb: 12,
        }
    }

    #[test]
    fn the_service_state_comes_first() {
        let qwen = choice(crate::SMALL, "Qwen3.5-4B");
        let home = Path::new("/nonexistent");
        let failed = || "no network".to_string();
        assert_eq!(
            phase(&qwen, "failed", "failed", false, failed, home),
            Phase::Failed("no network".into())
        );
        assert_eq!(
            phase(&qwen, "activating", "auto-restart", false, failed, home),
            Phase::Failed("no network".into())
        );
        assert_eq!(
            phase(&qwen, "inactive", "dead", false, failed, home),
            Phase::Stopped
        );
        let strata = choice("swift", "IQ2_XS");
        assert_eq!(
            phase(&strata, "active", "running", true, failed, home),
            Phase::Paused
        );
    }

    #[test]
    fn counts_only_the_files_of_the_chosen_repository() {
        assert_eq!(
            repository("unsloth/Qwen3.6-35B-A3B-GGUF:UD-Q4_K_M"),
            "Qwen3.6-35B-A3B-GGUF"
        );
        let dir = std::env::temp_dir().join(format!("tess-strata-size-{}", std::process::id()));
        let blobs = dir.join("models--unsloth--Qwen3.5-4B-GGUF/blobs");
        std::fs::create_dir_all(&blobs).expect("dir");
        std::fs::write(blobs.join("abc.incomplete"), [0; 300]).expect("blob");
        std::fs::write(dir.join("other.gguf"), [0; 50]).expect("other");
        std::os::unix::fs::symlink(
            blobs.join("abc.incomplete"),
            dir.join("Qwen3.5-4B-GGUF.gguf"),
        )
        .expect("link");
        assert_eq!(size(&dir, "Qwen3.5-4B-GGUF"), 300);
        assert_eq!(size(&dir, ""), 350);
        std::fs::remove_dir_all(&dir).expect("clean");
    }

    #[test]
    fn finds_the_last_error_in_the_journal() {
        let journal = "Starting\nError: \"can't run llama-server: \\\"x\\\"\"\nretrying\n";
        assert_eq!(
            error_in(journal),
            Some("can't run llama-server: \"x\"".into())
        );
        assert_eq!(error_in("nothing\n"), None);
    }
}
