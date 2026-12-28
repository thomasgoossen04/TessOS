//! Folders and addresses: the owner's own folders, `file://` addresses and names that are free.

use g1::uic::tr;
use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf};

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| "/".into(), PathBuf::from)
}

fn base(variable: &str, fallback: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(fallback))
}

pub fn config() -> PathBuf {
    base("XDG_CONFIG_HOME", ".config")
}

pub fn data() -> PathBuf {
    base("XDG_DATA_HOME", ".local/share")
}

pub fn cache() -> PathBuf {
    base("XDG_CACHE_HOME", ".cache")
}

pub fn state() -> PathBuf {
    base("XDG_STATE_HOME", ".local/state")
}

/// The folder for sockets and what windows share until the owner logs out.
pub fn runtime() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from)
}

/// The system's data folders, the owner's first.
pub fn data_dirs() -> Vec<PathBuf> {
    let system = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut dirs = vec![data()];
    dirs.extend(
        system
            .split(':')
            .filter(|d| !d.is_empty())
            .map(PathBuf::from),
    );
    dirs
}

/// `path` with the home folder as `~`.
pub fn short(path: &Path) -> String {
    match path.strip_prefix(home()) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// What the owner typed as a folder: `~`, a full path, or one inside `dir`.
pub fn typed(text: &str, dir: &Path) -> PathBuf {
    let text = text.trim();
    if let Some(path) = from_uri(text) {
        return path;
    }
    let path = match text.strip_prefix('~') {
        Some("") => home(),
        Some(rest) if rest.starts_with('/') => home().join(rest.trim_start_matches('/')),
        _ => dir.join(text),
    };
    clean(&path)
}

/// `path` without `.` and `..`, by its names only.
pub fn clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            part => out.push(part),
        }
    }
    out
}

pub fn encode(path: &Path) -> String {
    let mut out = String::new();
    for byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(byte) {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub fn decode(text: &str) -> PathBuf {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    PathBuf::from(OsString::from_vec(out))
}

pub fn uri(path: &Path) -> String {
    format!("file://{}", encode(path))
}

/// The path of a `file://` address on this computer.
pub fn from_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.trim().strip_prefix("file://")?;
    let path = &rest[rest.find('/')?..];
    Some(decode(path))
}

/// Why `name` can't name a file, if it can't.
pub fn bad_name(name: &str) -> Option<String> {
    if name.trim().is_empty() {
        Some(tr!("Enter a name."))
    } else if name == "." || name == ".." || name.contains(['/', '\0']) {
        Some(tr!("A name can't hold a slash."))
    } else if name.len() > 255 {
        Some(tr!("That name is too long."))
    } else {
        None
    }
}

pub fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// `path`, or the first of `name (2).ext`, `name (3).ext`.. that is free.
pub fn free(path: &Path) -> PathBuf {
    if !exists(path) {
        return path.to_owned();
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let (stem, ext) = if path.is_dir() {
        (&*name, "")
    } else {
        split_name(&name)
    };
    let stem = numbered(stem).unwrap_or(stem);
    (2u32..)
        .map(|n| path.with_file_name(format!("{stem} ({n}){ext}")))
        .find(|p| !exists(p))
        .unwrap_or_else(|| path.to_owned())
}

/// The name and its extension with the dot, keeping `.tar.gz` and its like together.
pub fn split_name(name: &str) -> (&str, &str) {
    let Some(dot) = name.rfind('.').filter(|dot| *dot > 0) else {
        return (name, "");
    };
    let stem = &name[..dot];
    let dot = match stem.rfind('.') {
        Some(tar) if tar > 0 && stem[tar..].eq_ignore_ascii_case(".tar") => tar,
        _ => dot,
    };
    name.split_at(dot)
}

/// `photo` of `photo (3)`.
fn numbered(stem: &str) -> Option<&str> {
    let (before, number) = stem.strip_suffix(')')?.rsplit_once(" (")?;
    (!before.is_empty() && !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
        .then_some(before)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_keep_every_name() {
        for name in ["/a b/ünï#?.txt", "/50%/x", "/plain"] {
            let path = Path::new(name);
            assert_eq!(from_uri(&uri(path)).as_deref(), Some(path));
        }
        let raw = PathBuf::from(OsString::from_vec(b"/bad\xff".to_vec()));
        assert_eq!(from_uri(&uri(&raw)), Some(raw));
        assert_eq!(from_uri("file://host/x"), Some("/x".into()));
        assert_eq!(from_uri("https://x/y"), None);
        assert_eq!(decode("100%"), Path::new("100%"));
        assert_eq!(decode("%é1"), Path::new("%é1"));
    }

    #[test]
    fn names_split_before_their_extension() {
        assert_eq!(split_name("photo.jpg"), ("photo", ".jpg"));
        assert_eq!(split_name("src.tar.gz"), ("src", ".tar.gz"));
        assert_eq!(split_name(".bashrc"), (".bashrc", ""));
        assert_eq!(split_name("README"), ("README", ""));
        assert_eq!(split_name(".tar.gz"), (".tar", ".gz"));
    }

    #[test]
    fn typed_paths_start_at_the_folder() {
        let dir = Path::new("/srv/data");
        assert_eq!(typed("../x/./y", dir), Path::new("/srv/x/y"));
        assert_eq!(typed("/etc/", dir), Path::new("/etc"));
        assert_eq!(typed("~", dir), home());
        assert_eq!(typed("~notme", dir), Path::new("/srv/data/~notme"));
        assert_eq!(clean(Path::new("/../..")), Path::new("/"));
    }

    #[test]
    fn taken_names_get_the_next_number() {
        let dir = std::env::temp_dir().join(format!("tess-files-free-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("v1.2")).expect("folder");
        for name in ["a.tar.gz", "b (2).txt"] {
            std::fs::write(dir.join(name), "").expect("file");
        }
        assert_eq!(free(&dir.join("new")), dir.join("new"));
        assert_eq!(free(&dir.join("a.tar.gz")), dir.join("a (2).tar.gz"));
        assert_eq!(free(&dir.join("b (2).txt")), dir.join("b (3).txt"));
        assert_eq!(free(&dir.join("v1.2")), dir.join("v1.2 (2)"));
        std::fs::remove_dir_all(dir).expect("clean up");
    }
}
