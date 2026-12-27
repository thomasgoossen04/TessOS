//! Says which song starts, for owners who turned that on.

use g1::fs::FileLock;
use std::process::Command;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;
use tess_music::{Config, Player, Track, players};

/// Browsers send the title before the rest, and a skip goes past songs.
const SETTLE: Duration = Duration::from_millis(800);

/// What the owner hears as one song.
fn song(track: &Track) -> (String, String) {
    (track.title.clone(), track.artist.clone())
}

/// The track to announce, when it is another one than `last`.
fn news<'a>(last: &mut Option<(String, String)>, players: &'a [Player]) -> Option<&'a Track> {
    let track = &players.first().filter(|player| player.playing())?.track;
    let now = song(track);
    if track.title.is_empty() || last.as_ref() == Some(&now) {
        return None;
    }
    *last = Some(now);
    Some(track)
}

fn details(track: &Track) -> String {
    let parts = [track.artist.as_str(), track.album.as_str()];
    let parts: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
    parts.join(" · ")
}

/// Shows a notification in place of the one `id`, and returns the id of the new one.
fn show(track: &Track, id: Option<&str>) -> Option<String> {
    let mut command = Command::new("notify-send");
    command.args(["-a", "Music", "-i", "music", "-e", "-p", "-t", "4000"]);
    if let Some(id) = id {
        command.args(["-r", id]);
    }
    let output = command
        .args(["--", &track.title, &details(track)])
        .output()
        .ok()?;
    let id = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && id.bytes().all(|b| b.is_ascii_digit()) && !id.is_empty())
        .then_some(id)
}

/// Runs for the session, once.
pub(crate) fn watch() -> Result<(), String> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
    let lock = std::path::Path::new(&dir).join("tess-music-watch.lock");
    let Some(_guard) = FileLock::try_exclusive(lock).map_err(|e| e.to_string())? else {
        return Ok(());
    };
    let (send, receive) = channel();
    std::thread::spawn(move || players::watch(|players| send.send(players).is_ok()));
    // What plays already is not news.
    let first = receive.recv().map_err(|e| e.to_string())?;
    let mut last = first.first().map(|player| song(&player.track));
    let mut shown: Option<String> = None;
    while let Ok(mut players) = receive.recv() {
        loop {
            match receive.recv_timeout(SETTLE) {
                Ok(later) => players = later,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        }
        if let Some(track) = news(&mut last, &players)
            && Config::load().notify
        {
            shown = show(track, shown.as_deref());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_is_announced_once() {
        let mut players = Player::sample();
        let mut last = None;
        assert!(news(&mut last, &players).is_some());
        assert!(news(&mut last, &players).is_none());
        players[0].track.title = "Another".into();
        players[0].status = tess_music::Status::Paused;
        assert!(news(&mut last, &players).is_none());
        players[0].status = tess_music::Status::Playing;
        assert_eq!(
            news(&mut last, &players).map(details),
            Some("Artist · Album".into())
        );
        assert!(news(&mut last, &[]).is_none());
    }
}
