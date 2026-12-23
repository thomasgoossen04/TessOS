//! Copies and saves captures away from the interface, as PNG made by ImageMagick.

use g1::ui::{Image, Rect, Size};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Receiver;

use crate::marks::{Mark, compose};
use crate::view::Shared;

pub(crate) struct Job {
    pub(crate) save: bool,
    /// The whole monitor, whose size in logical pixels is `viewport`.
    pub(crate) image: Image,
    pub(crate) viewport: Size,
    pub(crate) area: Rect,
    pub(crate) marks: Vec<Mark>,
}

/// Does the jobs in order, so the last copy is the one that stays.
pub(crate) fn work(queue: Receiver<Job>, shared: &Shared) {
    for job in queue {
        let picture = compose(&job.image, job.viewport, job.area, &job.marks);
        let done = png(&picture).and_then(|png| {
            if job.save {
                let path = save(&png)?;
                notify("Screenshot saved", &path.to_string_lossy());
            } else {
                copy(&png)?;
                shared.copied();
            }
            Ok(())
        });
        if let Err(e) = done {
            eprintln!("tess-snip: {e}");
            let title = if job.save {
                "The screenshot isn't saved"
            } else {
                "The screenshot isn't copied"
            };
            notify(title, &e);
        }
    }
}

pub(crate) fn runtime() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from)
}

pub(crate) fn notify(title: &str, text: &str) {
    drop(
        Command::new("notify-send")
            .args(["--app-name=Snipping tool", "--", title, text])
            .stderr(Stdio::null())
            .status(),
    );
}

fn png(image: &Image) -> Result<Vec<u8>, String> {
    let failed = |e: std::io::Error| format!("can't run magick: {e}");
    let mut magick = Command::new("magick")
        .args(["-size", &format!("{}x{}", image.width(), image.height())])
        // Screens are mostly flat, so the quickest compression is small enough.
        .args(["-depth", "8", "rgba:-", "-alpha", "off"])
        .args(["-define", "png:compression-level=2", "png:-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(failed)?;
    let stdin = magick.stdin.take();
    std::thread::scope(|scope| {
        scope.spawn(|| stdin.map(|mut pipe| pipe.write_all(image.pixels())));
        let out = magick.wait_with_output().map_err(failed)?;
        if out.status.success() && !out.stdout.is_empty() {
            Ok(out.stdout)
        } else {
            Err("magick made no picture".into())
        }
    })
}

/// `wl-copy` stays behind to hand out the picture until something else is copied.
fn copy(png: &[u8]) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("can't run wl-copy: {e}");
    let mut copy = Command::new("wl-copy")
        .args(["--type", "image/png"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(failed)?;
    if let Some(mut stdin) = copy.stdin.take() {
        stdin.write_all(png).map_err(failed)?;
    }
    if copy.wait().map_err(failed)?.success() {
        Ok(())
    } else {
        Err("wl-copy failed".into())
    }
}

fn save(png: &[u8]) -> Result<PathBuf, String> {
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("there is no home folder")?);
    let config =
        std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    let dirs = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    let folder = pictures(&dirs, &home).join("Screenshots");
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let now = Command::new("date").arg("+%Y-%m-%d %H.%M.%S").output();
    let now = now.map_err(|e| format!("can't run date: {e}"))?.stdout;
    let name = format!("Screenshot {}", String::from_utf8_lossy(&now).trim());
    write_free(&folder, &name, png)
}

/// Writes a file beside the ones that have its name.
fn write_free(folder: &Path, name: &str, png: &[u8]) -> Result<PathBuf, String> {
    let mut path = folder.join(format!("{name}.png"));
    let mut count = 1;
    loop {
        let failed = |e: std::io::Error| format!("{}: {e}", path.display());
        match std::fs::File::create_new(&path) {
            Ok(mut file) => {
                file.write_all(png).map_err(failed)?;
                return Ok(path);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                count += 1;
                path = folder.join(format!("{name} ({count}).png"));
            }
            Err(e) => return Err(failed(e)),
        }
    }
}

/// The owner's folder for pictures, from the contents of `user-dirs.dirs`.
fn pictures(dirs: &str, home: &Path) -> PathBuf {
    let set = dirs
        .lines()
        .find_map(|l| l.trim().strip_prefix("XDG_PICTURES_DIR="))
        .map(|value| value.trim_matches('"'));
    match set {
        Some(value) => match value.strip_prefix("$HOME") {
            Some(rest) => home.join(rest.trim_matches('/')),
            None if value.starts_with('/') => value.into(),
            None => home.join("Pictures"),
        },
        None => home.join("Pictures"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pictures_folder_can_be_elsewhere() {
        let home = Path::new("/home/me");
        for (dirs, folder) in [
            ("", "/home/me/Pictures"),
            ("XDG_PICTURES_DIR=\"$HOME/Bilder\"\n", "/home/me/Bilder"),
            ("# x\nXDG_PICTURES_DIR=\"/data/p\"\n", "/data/p"),
            ("XDG_PICTURES_DIR=\"odd\"\n", "/home/me/Pictures"),
        ] {
            assert_eq!(pictures(dirs, home), Path::new(folder), "{dirs}");
        }
    }

    #[test]
    fn a_second_file_of_the_same_second_gets_a_number() {
        let folder = std::env::temp_dir().join(format!("tess-snip-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        let first = write_free(&folder, "Shot", b"1").expect("first");
        let second = write_free(&folder, "Shot", b"2").expect("second");
        assert_eq!(first, folder.join("Shot.png"));
        assert_eq!(second, folder.join("Shot (2).png"));
        assert_eq!(std::fs::read(first).expect("read"), b"1");
        std::fs::remove_dir_all(folder).expect("clean");
    }
}
