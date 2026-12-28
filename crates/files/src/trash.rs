//! The trash every Linux desktop shares: one in the home folder, and one on each other drive so
//! that throwing away a large file there copies nothing. It follows the freedesktop.org
//! [trash specification](https://specifications.freedesktop.org/trash-spec/latest/).

use g1::uic::tr;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use crate::{paths, sys};

/// A trashed file or folder.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Trashed {
    /// Where it is in the trash.
    pub(crate) file: PathBuf,
    /// The note beside it that says where it came from.
    pub(crate) info: PathBuf,
    pub(crate) origin: PathBuf,
    /// When it was thrown away, as the note has it.
    pub(crate) when: String,
}

/// A trash folder, and the folder its notes' paths start at.
#[derive(Debug, Clone)]
struct Can {
    dir: PathBuf,
    top: Option<PathBuf>,
}

fn uid() -> u32 {
    fs::metadata("/proc/self").map_or(0, |m| m.uid())
}

fn home_can() -> Can {
    Can {
        dir: paths::data().join("Trash"),
        top: None,
    }
}

fn can_on(top: PathBuf) -> Can {
    Can {
        dir: top.join(format!(".Trash-{}", uid())),
        top: Some(top),
    }
}

/// The mount points in `/proc/self/mountinfo`.
pub(crate) fn mounts(info: &str) -> Vec<PathBuf> {
    info.lines()
        .filter_map(|line| line.split(' ').nth(4))
        .map(|escaped| {
            let mut text = escaped.to_owned();
            for (code, plain) in [
                ("\\040", " "),
                ("\\011", "\t"),
                ("\\012", "\n"),
                ("\\134", "\\"),
            ] {
                text = text.replace(code, plain);
            }
            PathBuf::from(text)
        })
        .collect()
}

fn mounted() -> Vec<PathBuf> {
    mounts(&fs::read_to_string("/proc/self/mountinfo").unwrap_or_default())
}

/// The drive `path` is on: the longest mount point above it.
fn top_of(path: &Path) -> PathBuf {
    mounted()
        .into_iter()
        .filter(|m| path.starts_with(m) && m != path)
        .max_by_key(|m| m.components().count())
        .unwrap_or_else(|| "/".into())
}

/// Moves `path` to the trash of its drive. `ErrorKind::Unsupported` means the drive can't have one.
pub(crate) fn put(path: &Path) -> io::Result<Trashed> {
    put_in(path, &home_can(), top_of)
}

fn put_in(path: &Path, home: &Can, top_of: impl Fn(&Path) -> PathBuf) -> io::Result<Trashed> {
    // The folder's real place, so that a restore finds it without the link, but never the link's
    // own target.
    let path = match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => parent.canonicalize()?.join(name),
        _ => return Err(io::Error::other(tr!("That can't be moved to the trash."))),
    };
    path.symlink_metadata()?;
    match throw(&path, home) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => throw(&path, &can_on(top_of(&path)))
            .map_err(|e| match e.kind() {
                io::ErrorKind::CrossesDevices
                | io::ErrorKind::PermissionDenied
                | io::ErrorKind::ReadOnlyFilesystem
                | io::ErrorKind::Unsupported => {
                    io::Error::new(io::ErrorKind::Unsupported, tr!("This place has no trash."))
                }
                _ => e,
            }),
        done => done,
    }
}

fn throw(path: &Path, can: &Can) -> io::Result<Trashed> {
    if path.starts_with(&can.dir) || can.dir.starts_with(path) {
        return Err(io::Error::other(tr!("The trash can't be moved to itself.")));
    }
    let mut private = fs::DirBuilder::new();
    private.recursive(true).mode(0o700);
    private.create(can.dir.join("files"))?;
    private.create(can.dir.join("info"))?;
    let origin = match &can.top {
        Some(top) => path.strip_prefix(top).unwrap_or(path),
        None => path,
    };
    let now = sys::local(sys::now());
    let when = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        now.year, now.month, now.day, now.hour, now.minute, now.second
    );
    let note = format!(
        "[Trash Info]\nPath={}\nDeletionDate={when}\n",
        paths::encode(origin)
    );
    let name = path.file_name().unwrap_or_default().to_os_string();
    for n in 1u32.. {
        let mut stored = name.clone();
        if n > 1 {
            stored.push(format!(".{n}"));
        }
        let file = can.dir.join("files").join(&stored);
        stored.push(".trashinfo");
        let info = can.dir.join("info").join(stored);
        // The note is made first and only if it is new, which reserves the name.
        let mut out = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&info)
        {
            Ok(out) => out,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        if paths::exists(&file) {
            fs::remove_file(&info)?;
            continue;
        }
        if let Err(e) = out
            .write_all(note.as_bytes())
            .and_then(|()| fs::rename(path, &file))
        {
            let _ = fs::remove_file(&info);
            return Err(e);
        }
        return Ok(Trashed {
            file,
            info,
            origin: path.to_owned(),
            when,
        });
    }
    Err(io::Error::other(tr!("The trash is full.")))
}

/// Everything in the trash of every drive, the newest first.
pub(crate) fn list() -> Vec<Trashed> {
    let mut cans = vec![home_can()];
    let mut tops = mounted();
    tops.sort();
    tops.dedup();
    cans.extend(tops.into_iter().map(can_on));
    let mut all: Vec<Trashed> = cans.iter().flat_map(contents).collect();
    // One drive can be mounted in two places.
    all.sort_by(|a, b| b.when.cmp(&a.when).then_with(|| a.file.cmp(&b.file)));
    all
}

fn contents(can: &Can) -> Vec<Trashed> {
    let Ok(notes) = fs::read_dir(can.dir.join("info")) else {
        return Vec::new();
    };
    notes
        .flatten()
        .filter_map(|note| {
            let info = note.path();
            let name = info.file_stem()?.to_owned();
            if info.extension()? != "trashinfo" {
                return None;
            }
            let file = can.dir.join("files").join(name);
            file.symlink_metadata().ok()?;
            let text = fs::read_to_string(&info).ok()?;
            let value = |key: &str| text.lines().find_map(|line| line.strip_prefix(key));
            let origin = paths::decode(value("Path=")?);
            Some(Trashed {
                file,
                info,
                origin: match &can.top {
                    Some(top) => paths::clean(&top.join(origin)),
                    None => origin,
                },
                when: value("DeletionDate=").unwrap_or_default().to_owned(),
            })
        })
        .collect()
}

/// Puts it back where it was, beside whatever has its name by now, and returns where it is.
pub(crate) fn restore(item: &Trashed) -> io::Result<PathBuf> {
    if let Some(parent) = item.origin.parent() {
        fs::create_dir_all(parent)?;
    }
    let to = paths::free(&item.origin);
    fs::rename(&item.file, &to)?;
    let _ = fs::remove_file(&item.info);
    Ok(to)
}

/// Deletes it for good.
pub(crate) fn erase(item: &Trashed) -> io::Result<()> {
    remove(&item.file)?;
    fs::remove_file(&item.info)
}

/// Deletes a file or a folder with everything in it. A link goes, not what it points to.
pub(crate) fn remove(path: &Path) -> io::Result<()> {
    if path.symlink_metadata()?.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_thrown_away_comes_back() {
        let dir = std::env::temp_dir().join(format!("tess-files-trash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("drive")).expect("folder");
        let dir = dir.canonicalize().expect("real path");
        for can in [
            Can {
                dir: dir.join("home"),
                top: None,
            },
            can_on(dir.join("drive")),
        ] {
            let file = dir.join("drive/50% ü.txt");
            for text in ["first", "second"] {
                fs::write(&file, text).expect("file");
                put_in(&file, &can, |_| unreachable!()).expect("trash");
                assert!(!file.exists());
            }
            let mut held = contents(&can);
            held.sort_by(|a, b| a.file.cmp(&b.file));
            assert_eq!(held.len(), 2);
            assert!(held.iter().all(|t| t.origin == file));
            let back: Vec<PathBuf> = held.iter().map(|t| restore(t).expect("back")).collect();
            assert_eq!(back[0], file);
            assert_eq!(back[1], dir.join("drive/50% ü (2).txt"));
            assert!(contents(&can).is_empty());
            for path in back {
                fs::remove_file(path).expect("clean up");
            }
        }
        fs::remove_dir_all(dir).expect("clean up");
    }

    #[test]
    fn mount_points_with_spaces_are_read() {
        let info = "36 35 98:0 / /run/media/me/My\\040Stick rw - vfat /dev/sdb1 rw\n";
        assert_eq!(mounts(info), [PathBuf::from("/run/media/me/My Stick")]);
    }
}
