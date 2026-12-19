//! Moving the store to another drive and back.
//!
//! The store's path never changes: a folder on the drive is bind mounted over it. What says where
//! that folder is lives in the store's own subvolume, outside the root snapshots, so a rollback
//! keeps it.

use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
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
        let root = path.starts_with("/@") || path.starts_with("/@models");
        if root && uuid == self.find("UUID", Path::new("/"))? {
            return Err(
                "That folder is in the system's root or the store itself. Choose another.".into(),
            );
        }
        Ok(Location { uuid, fstype, path })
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

    /// Nothing is removed until a complete copy is found where the next boot looks for it.
    pub(crate) fn move_to(&self, folder: &Path) -> Result<(), String> {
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
        let prepared = self.copy(&self.store, &folder).and_then(|()| {
            std::fs::write(folder.join(MOVED), &saved).map_err(|e| e.to_string())?;
            let reached = self.reach(&new)?;
            if Location::read(&reached.join(MOVED))?.as_ref() != Some(&new) {
                return Err("The copy isn't where the drive is mounted.".into());
            }
            // Unmounting fails while a file is open. On the system drive it is put straight back.
            self.unmount()?;
            if old.is_none() {
                (self.run)(&["mount", text(&self.store)?])?;
            }
            Ok(reached)
        });
        let reached = match prepared {
            Ok(reached) => reached,
            Err(error) => {
                let _ = clear(&folder, "");
                return Err(error);
            }
        };
        std::fs::write(self.store.join(LOCATION), &saved).map_err(|e| e.to_string())?;
        match &old {
            None => clear(&self.store, LOCATION)?,
            Some(old) => clear(&self.reach(old)?, "")?,
        }
        // Without the drive, apps fail instead of downloading to the system drive.
        self.permit(0o555)?;
        self.bind(&reached)
    }

    pub(crate) fn restore(&self) -> Result<(), String> {
        let old = self.current()?.ok_or("The store is on the system drive.")?;
        let from = self.reach(&old)?;
        self.unmount()?;
        let copied = self.permit(0o2775).and_then(|()| {
            clear(&self.store, LOCATION)?;
            self.copy(&from, &self.store)
        });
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
    }

    impl Fake {
        fn run(&self, argv: &[&str]) -> Result<String, String> {
            let hidden = self.dir.join("hidden");
            let done = Ok(String::new());
            let fail = |e: std::io::Error| e.to_string();
            match argv {
                ["findmnt", "-n", "-o", column, "-T", path] => {
                    let drive = Path::new(path)
                        .strip_prefix(&self.dir)
                        .ok()
                        .and_then(|p| p.iter().next())
                        .map_or("system".into(), |p| p.to_string_lossy().into_owned());
                    Ok(match *column {
                        "UUID" => drive,
                        "FSTYPE" => "ext4".into(),
                        "TARGET" => text(&self.dir.join(drive))?.into(),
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
                    rename(Path::new(at), &hidden).map_err(fail)?;
                    symlink(from, at).map_err(fail)?;
                    done
                }
                ["umount", _] if self.busy.get() => Err("target is busy".into()),
                ["umount", at] => {
                    if Path::new(at).is_symlink() {
                        std::fs::remove_file(at).map_err(fail)?;
                        rename(&hidden, Path::new(at)).map_err(fail)?;
                    }
                    done
                }
                ["cp", ..] if self.full.get() => Err("no space left".into()),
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
}
