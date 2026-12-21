//! Copying and cutting files, shared with other programs as a list of addresses through
//! `wl-clipboard`. That list can't say that files were cut, so it is also kept in a file of ours.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::paths;

const LIST: &str = "text/uri-list";

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Clip {
    pub(crate) cut: bool,
    pub(crate) files: Vec<PathBuf>,
}

impl Clip {
    fn list(&self) -> String {
        self.files
            .iter()
            .map(|f| format!("{}\r\n", paths::uri(f)))
            .collect()
    }

    fn parse(list: &str) -> Vec<PathBuf> {
        list.lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(paths::from_uri)
            .collect()
    }
}

fn file() -> PathBuf {
    paths::runtime().join("tessos/files-clipboard")
}

pub(crate) fn set(clip: &Clip) -> Result<(), String> {
    let text = format!("{}\n{}", if clip.cut { "cut" } else { "copy" }, clip.list());
    g1::fs::write_atomic(file(), text.as_bytes()).map_err(|e| e.to_string())?;
    // Without `wl-copy`, copying between our own windows still works.
    let copy = Command::new("wl-copy")
        .args(["--type", LIST])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut copy) = copy {
        if let Some(mut stdin) = copy.stdin.take() {
            let _ = stdin.write_all(clip.list().as_bytes());
        }
        let _ = copy.wait();
    }
    Ok(())
}

fn paste(kind: &str) -> Option<Vec<u8>> {
    let out = Command::new("wl-paste")
        .args(["--no-newline", "--type", kind])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

fn own() -> Clip {
    read(&std::fs::read_to_string(file()).unwrap_or_default())
}

fn read(text: &str) -> Clip {
    let (first, list) = text.split_once('\n').unwrap_or_default();
    Clip {
        cut: first == "cut",
        files: Clip::parse(list),
    }
}

/// The files to paste, whichever program copied them.
pub(crate) fn get() -> Clip {
    let own = own();
    if Command::new("wl-paste").arg("--version").output().is_err() {
        return own;
    }
    let Some(list) = paste(LIST) else {
        return Clip::default();
    };
    let files = Clip::parse(&String::from_utf8_lossy(&list));
    Clip {
        cut: own.cut && own.files == files,
        files,
    }
}

/// Cut files are gone from where they were once pasted.
pub(crate) fn pasted() {
    let _ = std::fs::remove_file(file());
    let _ = Command::new("wl-copy")
        .arg("--clear")
        .stdin(Stdio::null())
        .status();
}

/// Saves a copied picture, such as a screenshot, as a new file in `dir`.
pub(crate) fn picture(dir: &Path) -> Option<PathBuf> {
    let pixels = paste("image/png").filter(|p| p.starts_with(b"\x89PNG"))?;
    let path = paths::free(&dir.join("Pasted picture.png"));
    let mut out = std::fs::File::create_new(&path).ok()?;
    out.write_all(&pixels).ok()?;
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_survives_other_programs() {
        let clip = Clip {
            cut: true,
            files: vec!["/a b".into(), "/ü".into()],
        };
        assert_eq!(read(&format!("cut\n{}", clip.list())), clip);
        assert_eq!(read(""), Clip::default());
        assert_eq!(
            Clip::parse("# x\r\nfile:///y\r\nhttps://z\r\n"),
            [Path::new("/y")]
        );
    }
}
