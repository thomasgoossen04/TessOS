//! Moving the store to another drive and back.
//!
//! The store's path never changes: a folder on the drive is bind mounted over it. What says where
//! that folder is lives in the store's own subvolume, outside the root snapshots, so a rollback
//! keeps it.

use std::fs::Permissions;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// In the store's own subvolume while the store is elsewhere. Mounting the drive hides it.
const LOCATION: &str = ".location";
/// The same, in the folder on the drive, so it is read through the mounted store.
const MOVED: &str = ".moved";
/// File systems that keep owners and links.
const SUPPORTED: [&str; 3] = ["btrfs", "ext4", "xfs"];

/// A folder by its file system and its path from the top of that file system.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Location {
    uuid: String,
    fstype: String,
    path: PathBuf,
}

impl Location {
    fn file(&self) -> Result<String, String> {
        let path = self.path.to_str().filter(|p| !p.contains('\n'));
        Ok(format!(
            "uuid={}\nfstype={}\npath={}\n",
            self.uuid,
            self.fstype,
            path.ok_or("The folder's name can't be saved.")?
        ))
    }

    fn read(file: &Path) -> Result<Option<Self>, String> {
        let text = match std::fs::read_to_string(file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let mut lines = text.lines();
        let mut value = |key: &str| {
            lines
                .next()
                .and_then(|line| line.strip_prefix(key))
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| format!("{} is damaged.", file.display()))
        };
        Ok(Some(Self {
            uuid: value("uuid=")?,
            fstype: value("fstype=")?,
            path: value("path=")?.into(),
        }))
    }

    /// Whether one of the two folders is, or is inside, the other.
    fn overlaps(&self, other: &Self) -> bool {
        self.uuid == other.uuid
            && (self.path.starts_with(&other.path) || other.path.starts_with(&self.path))
    }
}

/// Whether the copy of an entry at `to` is still what `from` is.
fn same(from: &Path, to: &Path) -> std::io::Result<bool> {
    let a = from.symlink_metadata()?;
    let b = match to.symlink_metadata() {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if a.file_type() != b.file_type() {
        return Ok(false);
    }
    if a.is_symlink() {
        return Ok(std::fs::read_link(from)? == std::fs::read_link(to)?);
    }
    Ok(
        !a.is_file()
            || (a.len(), a.mtime(), a.mtime_nsec()) == (b.len(), b.mtime(), b.mtime_nsec()),
    )
}

fn remove(path: &Path) -> std::io::Result<()> {
    match path.symlink_metadata() {
        Ok(found) if found.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Removes what is in `folder`, not the folder.
fn clear(folder: &Path, keep: &str) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("can't empty {}: {e}", folder.display());
    for entry in std::fs::read_dir(folder).map_err(fail)? {
        let entry = entry.map_err(fail)?;
        if entry.file_name() == keep {
            continue;
        }
        if entry.file_type().map_err(fail)?.is_dir() {
            std::fs::remove_dir_all(entry.path()).map_err(fail)?;
        } else {
            std::fs::remove_file(entry.path()).map_err(fail)?;
        }
    }
    Ok(())
}

fn text(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| "The path isn't valid UTF-8.".into())
}

pub(crate) struct Drive<'a> {
    pub store: PathBuf,
    pub drives: PathBuf,
    pub run: &'a dyn Fn(&[&str]) -> Result<String, String>,
}

impl Drive<'_> {
    /// An error while the store is elsewhere and its drive is not attached.
    pub(crate) fn attached(&self) -> Result<(), String> {
        if self.store.join(LOCATION).exists() {
            return Err(
                "The drive holding the models isn't attached. Connect it and run \
                 `sudo tess-models mount`."
                    .into(),
            );
        }
        Ok(())
    }

    fn current(&self) -> Result<Option<Location>, String> {
        self.attached()?;
        Location::read(&self.store.join(MOVED))
    }

    pub(crate) fn describe(&self) -> Result<String, String> {
        self.attached()?;
        Ok(match self.current()? {
            None => format!("{} on the system drive", self.store.display()),
            Some(at) => format!(
                "{} on the drive {}, folder {}",
                self.store.display(),
                at.uuid,
                at.path.display()
            ),
        })
    }

    fn find(&self, column: &str, path: &Path) -> Result<String, String> {
        (self.run)(&["findmnt", "-n", "-o", column, "-T", text(path)?])
    }

    /// Where `folder` is, if the store may live there.
    fn locate(&self, folder: &Path) -> Result<Location, String> {
        let uuid = self.find("UUID", folder)?;
        let fstype = self.find("FSTYPE", folder)?;
        if uuid.is_empty() || !SUPPORTED.contains(&fstype.as_str()) {
            return Err("Choose a folder on a btrfs, ext4 or xfs drive.".into());
        }
        let top = PathBuf::from(self.find("TARGET", folder)?);
        let inside = folder.strip_prefix(&top).map_err(|e| e.to_string())?;
        let path = Path::new(&self.find("FSROOT", folder)?).join(inside);
        if uuid == self.find("UUID", Path::new("/"))? && self.in_system(&path)? {
            return Err(
                "That folder is in the system's root or the store itself. Choose another.".into(),
            );
        }
        Ok(Location { uuid, fstype, path })
    }

    /// Whether `path` of the system drive is in a root subvolume or the store. After a rollback the
    /// running root is `@old-N`, which the next start removes.
    fn in_system(&self, path: &Path) -> Result<bool, String> {
        let running = PathBuf::from(self.find("FSROOT", Path::new("/"))?);
        let first = path.iter().nth(1).and_then(|name| name.to_str());
        Ok(path.starts_with("/@")
            || path.starts_with("/@models")
            || first.is_some_and(|name| name.starts_with("@old-") || name == "@rollback")
            || (running != Path::new("/") && path.starts_with(running)))
    }

    /// Where the store's own subvolume is, while it is what is mounted there.
    fn own(&self) -> Result<Location, String> {
        let top = PathBuf::from(self.find("TARGET", &self.store)?);
        let inside = self.store.strip_prefix(&top).map_err(|e| e.to_string())?;
        Ok(Location {
            uuid: self.find("UUID", &self.store)?,
            fstype: self.find("FSTYPE", &self.store)?,
            path: Path::new(&self.find("FSROOT", &self.store)?).join(inside),
        })
    }

    /// Mounts the whole file system of `at`, once, and returns the folder there.
    fn reach(&self, at: &Location) -> Result<PathBuf, String> {
        let top = self.drives.join(&at.uuid);
        if (self.run)(&["mountpoint", "-q", text(&top)?]).is_err() {
            let source = format!("UUID={}", at.uuid);
            let mut argv = vec!["mount", "--mkdir"];
            if at.fstype == "btrfs" {
                argv.extend(["-o", "subvolid=5"]);
            }
            argv.extend([source.as_str(), text(&top)?]);
            (self.run)(&argv)?;
        }
        Ok(top.join(at.path.strip_prefix("/").unwrap_or(&at.path)))
    }

    fn bind(&self, folder: &Path) -> Result<(), String> {
        (self.run)(&["mount", "--bind", text(folder)?, text(&self.store)?]).map(drop)
    }

    fn unmount(&self) -> Result<(), String> {
        (self.run)(&["umount", text(&self.store)?])
            .map(drop)
            .map_err(|e| format!("Close the apps using the models and try again. {e}"))
    }

    fn permit(&self, mode: u32) -> Result<(), String> {
        std::fs::set_permissions(&self.store, Permissions::from_mode(mode))
            .map_err(|e| e.to_string())
    }

    fn copy(&self, from: &Path, to: &Path) -> Result<(), String> {
        let from = format!("{}/.", text(from)?);
        (self.run)(&["cp", "-a", "--reflink=auto", "--", &from, text(to)?])?;
        (self.run)(&["sync"]).map(drop)
    }

    /// Brings the copy in `to` up to what `from` holds now.
    fn catch_up(&self, from: &Path, to: &Path, top: bool) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("can't check the copy of {}: {e}", from.display());
        let own = |name: &std::ffi::OsStr| top && (name == LOCATION || name == MOVED);
        for entry in std::fs::read_dir(from).map_err(fail)? {
            let name = entry.map_err(fail)?.file_name();
            if own(&name) {
                continue;
            }
            let (source, copy) = (from.join(&name), to.join(&name));
            let folder = |path: &Path| path.symlink_metadata().is_ok_and(|found| found.is_dir());
            if folder(&source) && folder(&copy) {
                self.catch_up(&source, &copy, false)?;
            } else if !same(&source, &copy).map_err(fail)? {
                remove(&copy).map_err(fail)?;
                let (source, copy) = (text(&source)?, text(&copy)?);
                (self.run)(&["cp", "-a", "--reflink=auto", "--", source, copy])?;
            }
        }
        for entry in std::fs::read_dir(to).map_err(fail)? {
            let name = entry.map_err(fail)?.file_name();
            if !own(&name) && from.join(&name).symlink_metadata().is_err() {
                remove(&to.join(&name)).map_err(fail)?;
            }
        }
        Ok(())
    }

    /// Mounts the store as it was before a move that did not happen.
    fn put_back(&self, old: Option<&Location>, from: &Path) -> Result<(), String> {
        match old {
            None => (self.run)(&["mount", text(&self.store)?]).map(drop),
            Some(_) => self.bind(from),
        }
    }

    /// Nothing is removed until a complete copy is found where the next boot looks for it. What is
    /// written during the copy is copied again once the store is unmounted and nothing can write.
    pub(crate) fn move_to(&self, folder: &Path) -> Result<(), String> {
        // The whole system drive is mounted when the store or its new folder is on it. It goes
        // again at the end, after the bind, which outlives it.
        let top = self.drives.join(self.find("UUID", Path::new("/"))?);
        let mounted = || (self.run)(&["mountpoint", "-q", text(&top)?]).map(drop);
        let before = mounted().is_ok();
        let moved = self.relocate(folder);
        if !before && mounted().is_ok() {
            let _ = (self.run)(&["umount", text(&top)?]);
        }
        moved
    }

    fn relocate(&self, folder: &Path) -> Result<(), String> {
        let old = self.current()?;
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        let folder = folder.canonicalize().map_err(|e| e.to_string())?;
        let store = self.store.canonicalize().map_err(|e| e.to_string())?;
        if folder.starts_with(&store) || folder.starts_with(&self.drives) {
            return Err("Choose a folder outside the store.".into());
        }
        if std::fs::read_dir(&folder)
            .map_err(|e| e.to_string())?
            .next()
            .is_some()
        {
            return Err("Choose an empty folder.".into());
        }
        let new = self.locate(&folder)?;
        if old.as_ref().is_some_and(|old| old.overlaps(&new)) {
            return Err("The store is there already.".into());
        }
        let saved = new.file()?;
        // The original by a way that stays when the store is unmounted.
        let original = match &old {
            None => self.own()?,
            Some(old) => old.clone(),
        };
        let from = self.reach(&original)?;
        let prepared = self.copy(&self.store, &folder).and_then(|()| {
            std::fs::write(folder.join(MOVED), &saved).map_err(|e| e.to_string())?;
            let reached = self.reach(&new)?;
            if Location::read(&reached.join(MOVED))?.as_ref() != Some(&new) {
                return Err("The copy isn't where the drive is mounted.".into());
            }
            // Unmounting fails while a file is open.
            self.unmount()?;
            Ok(reached)
        });
        let reached = match prepared {
            Ok(reached) => reached,
            Err(error) => {
                let _ = clear(&folder, "");
                return Err(error);
            }
        };
        // What says where the store is goes in the store's own subvolume.
        let note = match &old {
            None => from.join(LOCATION),
            Some(_) => self.store.join(LOCATION),
        };
        let complete = match &old {
            // Keeps apps from writing to the root subvolume meanwhile.
            None => self.permit(0o555),
            Some(_) => Ok(()),
        }
        .and_then(|()| self.catch_up(&from, &reached, true))
        .and_then(|()| (self.run)(&["sync"]))
        .and_then(|_| std::fs::write(note, &saved).map_err(|e| e.to_string()));
        if let Err(error) = complete {
            let _ = clear(&folder, "");
            self.put_back(old.as_ref(), &from)?;
            return Err(error);
        }
        let cleared = match &old {
            None => clear(&from, LOCATION),
            Some(_) => clear(&from, ""),
        };
        if old.is_none() {
            (self.run)(&["mount", text(&self.store)?])?;
        }
        // Without the drive, apps fail instead of downloading to the system drive.
        self.permit(0o555)?;
        self.bind(&reached)?;
        cleared
    }

    pub(crate) fn restore(&self) -> Result<(), String> {
        let old = self.current()?.ok_or("The store is on the system drive.")?;
        let from = self.reach(&old)?;
        self.unmount()?;
        // Only root writes while the files come back: a failure empties the store again.
        let copied = self
            .permit(0o700)
            .and_then(|()| {
                clear(&self.store, LOCATION)?;
                self.copy(&from, &self.store)
            })
            .and_then(|()| self.permit(0o2775));
        if let Err(error) = copied {
            let _ = clear(&self.store, LOCATION);
            let _ = self.permit(0o555);
            self.bind(&from)?;
            return Err(error);
        }
        for file in [LOCATION, MOVED] {
            std::fs::remove_file(self.store.join(file)).map_err(|e| e.to_string())?;
        }
        clear(&from, "")
    }

    /// Attaches a moved store. Does nothing for one on the system drive or already attached.
    pub(crate) fn mount(&self) -> Result<(), String> {
        let Some(at) = Location::read(&self.store.join(LOCATION))? else {
            return Ok(());
        };
        // A drive may appear a little after the system has started.
        let mut tries = 30;
        let folder = loop {
            match self.reach(&at) {
                Ok(folder) => break folder,
                Err(error) if tries == 0 => return Err(error),
                Err(_) => {
                    tries -= 1;
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        };
        if Location::read(&folder.join(MOVED))?.as_ref() != Some(&at) {
            return Err(format!("{} no longer holds the models.", at.path.display()));
        }
        self.bind(&folder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::os::unix::fs::symlink;

    /// Stands in for mounts with links: a mounted folder is a link to it, and what it hides is
    /// set aside. Each drive is a folder in `dir` named after its UUID.
    /// Renaming a folder needs it writable; mounting over one does not.
    fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
        let mode = std::fs::metadata(from)?.permissions();
        std::fs::set_permissions(from, Permissions::from_mode(0o755))?;
        std::fs::rename(from, to)?;
        std::fs::set_permissions(to, mode)
    }

    struct Fake {
        dir: PathBuf,
        busy: Cell<bool>,
        full: Cell<bool>,
        /// Another program writes to the store right after it was copied.
        late: Cell<bool>,
        /// Catching up on that fails.
        late_full: Cell<bool>,
    }

    impl Fake {
        fn run(&self, argv: &[&str]) -> Result<String, String> {
            let hidden = self.dir.join("hidden");
            let done = Ok(String::new());
            let fail = |e: std::io::Error| e.to_string();
            match argv {
                ["findmnt", "-n", "-o", column, "-T", path] => {
                    let store = self.dir.join("system/store");
                    let drive = Path::new(path)
                        .strip_prefix(&self.dir)
                        .ok()
                        .and_then(|p| p.iter().next())
                        .map_or("system".into(), |p| p.to_string_lossy().into_owned());
                    Ok(match *column {
                        "UUID" => drive,
                        "FSTYPE" => "ext4".into(),
                        // The store's subvolume is mounted on its own.
                        "TARGET" if Path::new(path) == store => text(&store)?.into(),
                        "TARGET" => text(&self.dir.join(drive))?.into(),
                        "FSROOT" if Path::new(path) == store => "/@models".into(),
                        "FSROOT" if *path == "/" => "/@old-3".into(),
                        _ => "/".into(),
                    })
                }
                ["mountpoint", "-q", path] if Path::new(path).exists() => done,
                ["mountpoint", ..] => Err("not mounted".into()),
                ["mount", "--mkdir", source, at] => {
                    let drive = self.dir.join(source.trim_start_matches("UUID="));
                    std::fs::create_dir_all(Path::new(at).parent().expect("parent"))
                        .map_err(fail)?;
                    symlink(drive, at).map_err(fail)?;
                    done
                }
                ["mount", "--bind", from, at] => {
                    // A bind outlives the unmount of the path it was made through.
                    let from = Path::new(from).canonicalize().map_err(fail)?;
                    rename(Path::new(at), &hidden).map_err(fail)?;
                    symlink(from, at).map_err(fail)?;
                    done
                }
                ["umount", top] if Path::new(top).parent() == Some(&self.dir.join("run")) => {
                    std::fs::remove_file(top).map_err(fail)?;
                    done
                }
                ["umount", _] if self.busy.get() => Err("target is busy".into()),
                ["umount", at] if Path::new(at) == self.dir.join("system/store") => {
                    let at = Path::new(at);
                    if at.is_symlink() {
                        std::fs::remove_file(at).map_err(fail)?;
                        rename(&hidden, at).map_err(fail)?;
                    } else {
                        // The subvolume is then only reached from the top of the drive.
                        rename(at, &self.dir.join("system/@models")).map_err(fail)?;
                        std::fs::create_dir(at).map_err(fail)?;
                    }
                    done
                }
                ["mount", at] => {
                    let subvolume = self.dir.join("system/@models");
                    if subvolume.exists() {
                        let at = Path::new(at);
                        std::fs::set_permissions(at, Permissions::from_mode(0o755))
                            .map_err(fail)?;
                        std::fs::remove_dir(at).map_err(fail)?;
                        rename(&subvolume, at).map_err(fail)?;
                    }
                    done
                }
                ["cp", ..] if self.full.get() => Err("no space left".into()),
                ["cp", "-a", _, _, from, to] if from.ends_with("/.") => {
                    let printed = crate::run(argv)?;
                    let source = Path::new(from);
                    if self.late.get() && !Path::new(to).starts_with(self.dir.join("system")) {
                        std::fs::write(source.join("model"), "new weights").map_err(fail)?;
                        std::fs::write(source.join("late"), "downloaded").map_err(fail)?;
                        std::fs::remove_file(source.join("partial")).map_err(fail)?;
                        self.full.set(self.late_full.get());
                    }
                    Ok(printed)
                }
                ["cp", ..] => crate::run(argv),
                _ => done,
            }
        }
    }

    #[test]
    fn a_moved_store_keeps_its_path_and_comes_back() {
        let dir = std::env::temp_dir().join(format!("tess-models-move-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("system/store")).expect("store");
        let dir = dir.canonicalize().expect("scratch");
        let fake = Fake {
            dir: dir.clone(),
            busy: Cell::new(false),
            full: Cell::new(false),
            late: Cell::new(false),
            late_full: Cell::new(false),
        };
        let run = |argv: &[&str]| fake.run(argv);
        let store = dir.join("system/store");
        let drive = Drive {
            store: store.clone(),
            drives: dir.join("run"),
            run: &run,
        };
        std::fs::write(store.join("model"), "weights").expect("model");
        let read = || std::fs::read_to_string(store.join("model")).expect("read");

        fake.busy.set(true);
        assert!(drive.move_to(&dir.join("second/models")).is_err());
        fake.busy.set(false);
        fake.full.set(true);
        assert!(drive.move_to(&dir.join("second/models")).is_err());
        fake.full.set(false);
        assert!(!store.is_symlink() && read() == "weights");

        drive.move_to(&dir.join("second/models")).expect("move");
        assert!(store.is_symlink() && read() == "weights");
        assert!(!dir.join("hidden/model").exists());
        assert!(drive.move_to(&dir.join("second/models/sub")).is_err());

        drive
            .move_to(&dir.join("third/models"))
            .expect("move again");
        assert_eq!(read(), "weights");
        assert!(!dir.join("second/models/model").exists());

        // A restart leaves the drive unattached until the service runs.
        fake.run(&["umount", text(&store).expect("path")])
            .expect("restart");
        assert!(drive.attached().is_err());
        drive.mount().expect("attach");
        assert_eq!(read(), "weights");

        fake.full.set(true);
        assert!(drive.restore().is_err());
        fake.full.set(false);
        assert!(store.is_symlink() && read() == "weights");

        drive.restore().expect("restore");
        assert!(!store.is_symlink() && read() == "weights");
        assert!(!store.join(LOCATION).exists() && !store.join(MOVED).exists());
        assert!(!dir.join("third/models/model").exists());
        std::fs::remove_dir_all(dir).expect("clean up");
    }

    #[test]
    fn what_is_written_during_a_copy_is_moved_too() {
        let dir = std::env::temp_dir().join(format!("tess-models-late-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("system/store")).expect("store");
        let dir = dir.canonicalize().expect("scratch");
        let fake = Fake {
            dir: dir.clone(),
            busy: Cell::new(false),
            full: Cell::new(false),
            late: Cell::new(true),
            late_full: Cell::new(true),
        };
        let run = |argv: &[&str]| fake.run(argv);
        let store = dir.join("system/store");
        let drive = Drive {
            store: store.clone(),
            drives: dir.join("run"),
            run: &run,
        };
        let write = |name: &str, what: &str| std::fs::write(store.join(name), what).expect(name);
        let read = |name: &str| std::fs::read_to_string(store.join(name)).expect("read");
        write("model", "weights");
        write("partial", "half");

        // The catching up fails: the store is as it was, with what was written.
        assert!(drive.move_to(&dir.join("second/models")).is_err());
        assert!(!store.is_symlink() && read("model") == "new weights");
        assert_eq!(read("late"), "downloaded");
        assert!(!store.join(LOCATION).exists());
        assert!(!dir.join("second/models/model").exists());

        fake.full.set(false);
        fake.late_full.set(false);
        for (at, folder) in [("second", "second/models"), ("third", "third/models")] {
            write("model", "weights");
            write("partial", "half");
            std::fs::remove_file(store.join("late")).expect("again");
            drive.move_to(&dir.join(folder)).expect(at);
            assert_eq!(read("model"), "new weights");
            assert_eq!(read("late"), "downloaded");
            assert!(!store.join("partial").exists());
        }
        // What the drive hides is read-only, which would keep it from being removed.
        std::fs::set_permissions(dir.join("hidden"), Permissions::from_mode(0o755)).expect("open");
        std::fs::remove_dir_all(dir).expect("clean up");
    }

    #[test]
    fn the_store_moves_to_another_folder_of_the_system_drive() {
        let dir = std::env::temp_dir().join(format!("tess-models-same-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("system/store")).expect("store");
        let dir = dir.canonicalize().expect("scratch");
        let fake = Fake {
            dir: dir.clone(),
            busy: Cell::new(true),
            full: Cell::new(false),
            late: Cell::new(false),
            late_full: Cell::new(false),
        };
        let run = |argv: &[&str]| fake.run(argv);
        let store = dir.join("system/store");
        let drive = Drive {
            store: store.clone(),
            drives: dir.join("run"),
            run: &run,
        };
        std::fs::write(store.join("model"), "weights").expect("model");
        let read = || std::fs::read_to_string(store.join("model")).expect("read");
        let top = dir.join("run/system");
        let folder = dir.join("system/home/models");

        // A move that fails doesn't leave the whole drive mounted.
        assert!(drive.move_to(&folder).is_err());
        assert!(!top.is_symlink() && read() == "weights");

        fake.busy.set(false);
        drive.move_to(&folder).expect("move");
        assert!(store.is_symlink() && read() == "weights");
        assert!(!top.is_symlink() && !dir.join("system/@models/model").exists());

        drive.restore().expect("restore");
        assert!(!store.is_symlink() && read() == "weights");
        // What the drive hides is read-only, which would keep it from being removed.
        std::fs::remove_dir_all(dir).expect("clean up");
    }

    #[test]
    fn the_running_root_and_old_roots_are_refused() {
        let dir = std::env::temp_dir();
        let run = |argv: &[&str]| match argv {
            ["findmnt", .., "FSROOT", "-T", "/"] => Ok("/@snapshot-root".into()),
            _ => Ok(String::new()),
        };
        let drive = Drive {
            store: dir.clone(),
            drives: dir,
            run: &run,
        };
        let refused = |path: &str| drive.in_system(Path::new(path)).expect("root");
        for path in [
            "/@/x",
            "/@models/x",
            "/@old-3/x",
            "/@rollback",
            "/@snapshot-root/x",
        ] {
            assert!(refused(path), "{path}");
        }
        for path in ["/@home/x", "/models"] {
            assert!(!refused(path), "{path}");
        }
    }
}
