//! Follows the clipboard with `wl-paste` and reads what programs put on it.

use g1::Mutex;
use g1::ui::Image;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::Receiver;
use std::time::Duration;

use crate::history::{History, Kind};

/// The most bytes one text or picture may have.
const LARGEST: u64 = 32 << 20;
/// The sides a picture's small copy fits in, in pixels.
const THUMB: (u32, u32) = (560, 200);
/// Password managers offer this type beside a password.
const SECRET: &str = "x-kde-passwordManagerHint";

/// Whether something in this `CLIPBOARD_STATE` of `wl-paste` belongs in the history. A password is
/// `sensitive`.
pub(crate) fn keeps(state: &str) -> bool {
    state == "data"
}

/// Runs `tess-clipboard changed` at each change, for as long as this process lives.
pub(crate) fn watch() {
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    loop {
        // A watcher left behind by a crash would tell the next process everything twice.
        let status = Command::new("setpriv")
            .args(["--pdeathsig", "TERM", "wl-paste", "--watch"])
            .arg(&program)
            .arg("changed")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status();
        if let Err(e) = status {
            eprintln!("tess-clipboard: can't follow the clipboard: {e}");
        }
        std::thread::sleep(Duration::from_secs(5));
    }
}

/// Adds what is on the clipboard after each change.
pub(crate) fn take_in(changes: &Receiver<()>, history: &Mutex<History>) {
    while changes.recv().is_ok() {
        // Only the last of several changes can still be read.
        while changes.try_recv().is_ok() {}
        let types = paste(&["--list-types"]).unwrap_or_default();
        let types = String::from_utf8_lossy(&types);
        let Some((mime, kind)) = choose(&types) else {
            continue;
        };
        let Some(bytes) = paste(&["--no-newline", "--type", mime]) else {
            continue;
        };
        // A password can have taken its place since the types were read.
        let now = paste(&["--list-types"]).unwrap_or_default();
        if choose(&String::from_utf8_lossy(&now)).is_none() {
            continue;
        }
        let kind = match kind {
            Kind::Picture(..) => Kind::Picture(thumb(mime, &bytes), png_size(&bytes)),
            kind => kind,
        };
        history.lock().add(kind, mime, bytes);
    }
}

/// The type to keep of those a program offers.
fn choose(types: &str) -> Option<(&str, Kind)> {
    let types: Vec<&str> = types.lines().map(str::trim).collect();
    if types.contains(&SECRET) {
        return None;
    }
    let first = |wanted: &[&str]| {
        let found = wanted.iter().find_map(|w| types.iter().find(|t| *t == w));
        found.copied()
    };
    // Browsers offer a picture with its HTML, and office programs a text with a picture of it.
    if let Some(files) = first(&["text/uri-list"]) {
        return Some((files, Kind::Files));
    }
    let texts = [
        "text/plain;charset=utf-8",
        "UTF8_STRING",
        "text/plain",
        "STRING",
    ];
    if let Some(text) = first(&texts) {
        return Some((text, Kind::Text));
    }
    first(&[
        "image/png",
        "image/jpeg",
        "image/webp",
        "image/gif",
        "image/bmp",
    ])
    .map(|picture| (picture, Kind::Picture(None, None)))
}

/// What `wl-paste` prints; none when it fails, takes too long or prints more than [`LARGEST`].
fn paste(args: &[&str]) -> Option<Vec<u8>> {
    // The program that offers it may never answer.
    let mut child = Command::new("timeout")
        .args(["5", "wl-paste"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()?
        .take(LARGEST + 1)
        .read_to_end(&mut bytes);
    // With its output closed, a longer answer ends here too.
    let done = child.wait().ok()?.success();
    (done && read.is_ok() && bytes.len() as u64 <= LARGEST).then_some(bytes)
}

fn thumb(mime: &str, picture: &[u8]) -> Option<Image> {
    let format = mime.strip_prefix("image/")?;
    let mut magick = Command::new("magick")
        .args(["-limit", "memory", "512MiB", "-limit", "thread", "2"])
        // The format is fixed, so the content can't choose another reader.
        .arg(format!("{format}:-[0]"))
        .args(["-auto-orient", "-thumbnail"])
        .arg(format!("{}x{}>", THUMB.0, THUMB.1))
        .args(["-depth", "8", "-print", "%w %h\n", "rgba:-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdin = magick.stdin.take();
    let out = std::thread::scope(|scope| {
        scope.spawn(|| stdin.map(|mut pipe| pipe.write_all(picture)));
        magick.wait_with_output().ok()
    })?;
    let line = out.stdout.iter().position(|b| *b == b'\n')?;
    let size = std::str::from_utf8(&out.stdout[..line]).ok()?;
    let (width, height) = size.split_once(' ')?;
    let (width, height): (u32, u32) = (width.parse().ok()?, height.parse().ok()?);
    let pixels = &out.stdout[line + 1..];
    let whole = width > 0 && pixels.len() == width as usize * height as usize * 4;
    whole.then(|| Image::from_rgba(width, height, pixels.to_vec()))
}

/// The size at the start of a PNG.
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let number = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    Some((number(16)?, number(20)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_stay_out() {
        assert!(keeps("data"));
        for state in ["sensitive", "clear", "nil", ""] {
            assert!(!keeps(state));
        }
        assert_eq!(choose(&format!("text/plain\n{SECRET}\n")), None);
    }

    #[test]
    fn the_most_useful_type_is_kept() {
        let chosen = |types: &str| choose(types).map(|(mime, _)| mime.to_owned());
        assert_eq!(
            chosen("text/html\ntext/plain\ntext/plain;charset=utf-8\n").as_deref(),
            Some("text/plain;charset=utf-8")
        );
        assert_eq!(
            chosen("text/html\nimage/png\n").as_deref(),
            Some("image/png")
        );
        assert_eq!(chosen("image/png\nSTRING\n").as_deref(), Some("STRING"));
        assert_eq!(
            chosen("text/plain\ntext/uri-list\n").as_deref(),
            Some("text/uri-list")
        );
        assert_eq!(chosen("application/x-own\n"), None);
    }

    #[test]
    fn a_png_says_its_size() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend([0, 0, 2, 0, 0, 0, 1, 0]);
        assert_eq!(png_size(&png), Some((512, 256)));
        assert_eq!(png_size(&png[..18]), None);
        assert_eq!(png_size(b"GIF89a"), None);
    }
}
