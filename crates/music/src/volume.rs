//! The volume of one player. Many players leave it out of MPRIS or report nonsense, so it is the
//! volume of their streams in PipeWire, found by the player's process. A player that is paused may
//! have none.

use crate::Player;
use g1::llm::JsonValue;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Stream {
    id: u32,
    process: Option<u32>,
    /// The names it goes by, in lower case.
    names: Vec<String>,
}

/// The programs' streams in the output of `pw-dump`.
fn parse(dump: &str) -> Vec<Stream> {
    let Ok(dump) = JsonValue::parse(dump) else {
        return Vec::new();
    };
    let stream = |object: &JsonValue| {
        let props = object.get("info")?.get("props")?;
        if props.get("media.class")?.as_str()? != "Stream/Output/Audio" {
            return None;
        }
        // It is a number or text, depending on the program.
        let process = props.get("application.process.id").and_then(|id| {
            let number = id.as_u64().and_then(|id| u32::try_from(id).ok());
            number.or_else(|| id.as_str()?.parse().ok())
        });
        let names = [
            "application.name",
            "application.process.binary",
            "node.name",
        ];
        Some(Stream {
            id: u32::try_from(object.get("id")?.as_u64()?).ok()?,
            process,
            names: names
                .iter()
                .filter_map(|key| Some(props.get(key)?.as_str()?.to_lowercase()))
                .collect(),
        })
    };
    dump.items().iter().filter_map(stream).collect()
}

fn parent(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, fields) = stat.rsplit_once(')')?;
    fields.split_whitespace().nth(1)?.parse().ok()
}

/// The streams of the player's process and the ones it started, or else those with its name.
fn choose(
    streams: &[Stream],
    app: &str,
    process: Option<u32>,
    parent: impl Fn(u32) -> Option<u32>,
) -> Vec<u32> {
    let belongs = |stream: &&Stream| {
        let mut at = stream.process;
        // Process trees are shallow; the limit is for one that changes meanwhile.
        for _ in 0..16 {
            match at {
                Some(pid) if pid > 1 => {
                    if Some(pid) == process {
                        return true;
                    }
                    at = parent(pid);
                }
                _ => break,
            }
        }
        false
    };
    let own: Vec<u32> = streams.iter().filter(belongs).map(|s| s.id).collect();
    if !own.is_empty() {
        return own;
    }
    let named = |stream: &&Stream| stream.names.iter().any(|name| name == app);
    streams.iter().filter(named).map(|s| s.id).collect()
}

fn run(program: &str, arguments: &[&str]) -> Option<String> {
    let output = Command::new(program).args(arguments).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    output.status.success().then_some(text)
}

fn streams(player: &Player) -> Vec<u32> {
    let dump = run("pw-dump", &[]).unwrap_or_default();
    let process = crate::players::process(&player.bus);
    choose(&parse(&dump), &player.app, process, parent)
}

/// How loud the player is, 0 to 1, or `None` without sound. It blocks.
pub fn read(player: &Player) -> Option<f32> {
    let id = streams(player).first()?.to_string();
    let said = run("wpctl", &["get-volume", &id])?;
    said.trim()
        .strip_prefix("Volume:")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// Sets how loud the player is, 0 to 1. It blocks.
pub fn set(player: &Player, volume: f32) {
    let volume = format!("{:.2}", volume.clamp(0.0, 1.0));
    for id in streams(player) {
        run("wpctl", &["set-volume", &id.to_string(), &volume]);
    }
}

/// Makes the player louder or quieter by `percent`. It blocks.
pub fn step(player: &Player, percent: i32) {
    let sign = if percent < 0 { '-' } else { '+' };
    let change = format!("{}%{sign}", percent.unsigned_abs());
    for id in streams(player) {
        run(
            "wpctl",
            &["set-volume", "-l", "1.0", &id.to_string(), &change],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUMP: &str = r#"[
        {"id": 40, "info": {"props": {"media.class": "Audio/Sink", "node.name": "firefox"}}},
        {"id": 62, "info": {"props": {"media.class": "Stream/Output/Audio",
            "application.name": "Firefox", "application.process.id": 30}}},
        {"id": 70, "info": {"props": {"media.class": "Stream/Output/Audio",
            "application.name": "spotify", "application.process.id": "50"}}},
        {"id": 71, "info": null}]"#;

    #[test]
    fn streams_belong_to_the_process_that_started_theirs() {
        let streams = parse(DUMP);
        assert_eq!(streams.len(), 2);
        let parent = |pid| (pid == 30).then_some(20);
        assert_eq!(choose(&streams, "other", Some(20), parent), [62]);
        assert_eq!(choose(&streams, "other", Some(50), parent), [70]);
        assert_eq!(choose(&streams, "spotify", Some(99), parent), [70]);
        assert!(choose(&streams, "mpv", Some(99), parent).is_empty());
        assert!(choose(&streams, "mpv", None, parent).is_empty());
    }
}
