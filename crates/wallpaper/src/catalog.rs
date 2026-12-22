//! The videos offered for download. The package ships the list with a small picture of each; a
//! video comes from its publisher's own server when the owner picks it, and is checked.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use g1::llm::DeJson;

use crate::config::Config;

/// Where the package puts `catalog.json` and the pictures.
pub const FOLDER: &str = "/usr/share/tessos/live-wallpapers";

#[derive(Debug, Clone, Default, PartialEq, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
pub struct Item {
    /// Names its picture and its download.
    pub id: String,
    pub title: String,
    pub group: String,
    /// Who made it, as its license asks to be told.
    pub credit: String,
    pub license: String,
    /// Where its publisher describes it.
    pub page: String,
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    /// `sha256:` or `sha1:` and the publisher's checksum.
    pub sum: String,
}

/// How far a download is, and the wish to stop it.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub stop: AtomicBool,
}

pub fn parse(json: &str) -> Result<Vec<Item>, String> {
    let items = Vec::<Item>::deserialize_json(json).map_err(|e| e.to_string())?;
    if let Some(bad) = items.iter().find(|item| !item.sound()) {
        return Err(format!("the catalog's entry `{}` is wrong", bad.id));
    }
    Ok(items)
}

pub fn load() -> Result<Vec<Item>, String> {
    let path = Path::new(FOLDER).join("catalog.json");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("can't read {}: {e}", path.display()))?;
    parse(&text)
}

/// Where downloads are kept.
pub fn folder(home: &Path) -> PathBuf {
    home.join(".local/share/tessos/wallpapers")
}

impl Item {
    /// Whether the entry can only name a file in our folder and an address on the web.
    fn sound(&self) -> bool {
        let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_';
        let hex = |s: &str, len| s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit());
        !self.id.is_empty()
            && self.id.bytes().all(plain)
            && self.url.starts_with("https://")
            && self.page.starts_with("https://")
            && !self.credit.is_empty()
            && !self.license.is_empty()
            && self.bytes > 0
            && match self.sum.split_once(':') {
                Some(("sha256", sum)) => hex(sum, 64),
                Some(("sha1", sum)) => hex(sum, 40),
                _ => false,
            }
    }

    pub fn file(&self, home: &Path) -> PathBuf {
        let ext = match self.url.rsplit_once('.') {
            Some((_, "webm")) => "webm",
            _ => "mp4",
        };
        folder(home).join(format!("{}.{ext}", self.id))
    }

    pub fn picture(&self) -> PathBuf {
        Path::new(FOLDER).join(format!("{}.jpg", self.id))
    }

    /// Whether every word of `query` is in what is known about it.
    pub fn matches(&self, query: &str) -> bool {
        let text = format!("{} {} {}", self.title, self.group, self.credit).to_lowercase();
        query
            .to_lowercase()
            .split_whitespace()
            .all(|word| text.contains(word))
    }

    /// Downloads and checks it, going on where an earlier try stopped.
    pub fn download(&self, home: &Path, progress: &Progress) -> Result<PathBuf, String> {
        let file = self.file(home);
        if file.is_file() {
            return Ok(file);
        }
        std::fs::create_dir_all(folder(home)).map_err(|e| e.to_string())?;
        let part = folder(home).join(format!(".{}.part", self.id));
        // A partial file of the full size is whole or wrong, and curl can't go on after it.
        if part.metadata().is_ok_and(|m| m.len() >= self.bytes) {
            std::fs::remove_file(&part).map_err(|e| e.to_string())?;
        }
        let mut curl = Command::new("curl")
            .args(["-fsSL", "--proto", "=https", "--proto-redir", "=https"])
            .args(["--retry", "3", "--retry-max-time", "20"])
            .args(["-C", "-", "--connect-timeout", "20"])
            .args(["--speed-time", "60", "--speed-limit", "1000"])
            .args(["--max-filesize", &self.bytes.to_string()])
            .args(["-A", "TessOS wallpapers", "-o"])
            .arg(&part)
            .arg(&self.url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("curl can't run: {e}"))?;
        let status = loop {
            let done = part.metadata().map_or(0, |m| m.len());
            progress.done.store(done, Ordering::Relaxed);
            if progress.stop.load(Ordering::Relaxed) {
                // Fails only when it has just ended.
                let _ = curl.kill();
                let _ = curl.wait();
                return Err("Stopped.".into());
            }
            if let Some(status) = curl.try_wait().map_err(|e| e.to_string())? {
                break status;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        match status.code() {
            Some(0) => {}
            // The server's answer was an error.
            Some(22) => return Err("Its publisher doesn't give it out now. Try later.".into()),
            _ => return Err("It could not be downloaded. Check the internet connection.".into()),
        }
        if !self.is_whole(&part)? {
            let _ = std::fs::remove_file(&part);
            return Err("The download was damaged. Try again.".into());
        }
        std::fs::rename(&part, &file).map_err(|e| e.to_string())?;
        Ok(file)
    }

    fn is_whole(&self, file: &Path) -> Result<bool, String> {
        let (kind, wanted) = self.sum.split_once(':').unwrap_or_default();
        let out = Command::new(format!("{kind}sum"))
            .arg("--")
            .arg(file)
            .output()
            .map_err(|e| format!("{kind}sum can't run: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout);
        let sum = text.trim_start_matches('\\').split(' ').next();
        Ok(sum.is_some_and(|sum| sum.eq_ignore_ascii_case(wanted)))
    }
}

/// The downloaded videos with their sizes, oldest first.
pub fn downloads(home: &Path) -> Vec<(PathBuf, u64)> {
    let mut files: Vec<_> = std::fs::read_dir(folder(home))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|e| {
            let data = e.metadata().ok().filter(|m| m.is_file())?;
            Some((data.modified().ok()?, e.path(), data.len()))
        })
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|(_, path, len)| (path, len))
        .collect()
}

/// Removes the oldest downloads over the config's limit, never one that is on a monitor or `new`.
pub fn tidy(home: &Path, config: &Config, new: &Path) {
    let files = downloads(home);
    let limit = u64::from(config.keep_gb) * 1_000_000_000;
    let mut total: u64 = files.iter().map(|(_, len)| len).sum();
    for (file, len) in files {
        if total <= limit {
            break;
        }
        if file != new && !config.shows(&file) && std::fs::remove_file(&file).is_ok() {
            total -= len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Source;

    const SHIPPED: &str = include_str!("../../../assets/live-wallpapers/catalog.json");

    #[test]
    fn the_shipped_catalog_is_sound_and_has_its_pictures() {
        let items = parse(SHIPPED).expect("the catalog");
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/live-wallpapers");
        let mut ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        for item in &items {
            assert!(
                assets.join(format!("{}.jpg", item.id)).is_file(),
                "{item:?}"
            );
            assert!(item.width >= 1920, "{item:?}");
        }
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), items.len(), "two entries have one id");
    }

    #[test]
    fn an_entry_can_not_leave_its_folder() {
        let good = parse(SHIPPED).expect("the catalog").remove(0);
        assert!(good.sound());
        for bad in [
            Item {
                id: "../x".into(),
                ..good.clone()
            },
            Item {
                url: "http://a/b.mp4".into(),
                ..good.clone()
            },
            Item {
                url: "file:///etc/passwd".into(),
                ..good.clone()
            },
            Item {
                sum: "md5:00".into(),
                ..good.clone()
            },
            Item {
                credit: String::new(),
                ..good.clone()
            },
        ] {
            assert!(!bad.sound(), "{bad:?}");
        }
    }

    #[test]
    fn tidying_keeps_what_is_shown_and_new() {
        let home = std::env::temp_dir().join(format!("tess-wall-tidy-{}", std::process::id()));
        std::fs::create_dir_all(folder(&home)).expect("a folder");
        let file = |name: &str| folder(&home).join(name);
        for name in ["old.mp4", "shown.mp4", "new.mp4"] {
            // Sparse, so the test writes nothing much.
            let made = std::fs::File::create(file(name)).expect("a file");
            made.set_len(600_000_000).expect("a size");
        }
        let config = Config {
            all: Source::File(file("shown.mp4")),
            keep_gb: 1,
            ..Config::default()
        };
        tidy(&home, &config, &file("new.mp4"));
        let left: Vec<PathBuf> = downloads(&home).into_iter().map(|(p, _)| p).collect();
        assert!(left.contains(&file("shown.mp4")) && left.contains(&file("new.mp4")));
        assert_eq!(left.len(), 2);
        std::fs::remove_dir_all(&home).expect("clean");
    }
}
