//! inotify: one watch per directory, added and dropped as directories come and go.

use std::collections::HashMap;
use std::ffi::{CString, OsStr, c_char, c_int, c_ulong};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(crate) use super::unix::{Stamp, stamp, sync_dir};
use crate::watch::Dirty;
use crate::{EntryKind, walk};

const IN_MODIFY: u32 = 0x2;
const IN_CLOSE_WRITE: u32 = 0x8;
const IN_MOVED_FROM: u32 = 0x40;
const IN_MOVED_TO: u32 = 0x80;
const IN_CREATE: u32 = 0x100;
const IN_DELETE: u32 = 0x200;
const IN_DELETE_SELF: u32 = 0x400;
const IN_MOVE_SELF: u32 = 0x800;
const IN_Q_OVERFLOW: u32 = 0x4000;
const IN_IGNORED: u32 = 0x8000;
const IN_ONLYDIR: u32 = 0x0100_0000;
const IN_ISDIR: u32 = 0x4000_0000;
const WATCHED: u32 = IN_MODIFY
    | IN_CLOSE_WRITE
    | IN_MOVED_FROM
    | IN_MOVED_TO
    | IN_CREATE
    | IN_DELETE
    | IN_DELETE_SELF
    | IN_MOVE_SELF
    | IN_ONLYDIR;

const IN_NONBLOCK: c_int = 0o4000;
const IN_CLOEXEC: c_int = 0o2000000;
const POLLIN: i16 = 1;
const HEADER: usize = 16;

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    returned: i16,
}

unsafe extern "C" {
    fn inotify_init1(flags: c_int) -> c_int;
    fn inotify_add_watch(fd: c_int, path: *const c_char, mask: u32) -> c_int;
    fn inotify_rm_watch(fd: c_int, watch: c_int) -> c_int;
    fn poll(fds: *mut PollFd, count: c_ulong, timeout: c_int) -> c_int;
}

pub(crate) struct Backend {
    inotify: File,
    root: PathBuf,
    recursive: bool,
    /// The directory of each watch, relative to `root`.
    watches: HashMap<c_int, PathBuf>,
}

impl Backend {
    pub(crate) fn new(root: &Path, recursive: bool) -> io::Result<Backend> {
        // SAFETY: takes flags only.
        let fd = unsafe { inotify_init1(IN_NONBLOCK | IN_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut backend = Backend {
            // SAFETY: the descriptor was just made and nothing else owns it.
            inotify: unsafe { File::from_raw_fd(fd) },
            root: root.to_owned(),
            recursive,
            watches: HashMap::new(),
        };
        backend.add(Path::new(""))?;
        Ok(backend)
    }

    /// Watches the directory `dir` and, when recursive, those below it. One that disappears or
    /// cannot be read on the way is left out; running out of watches is an error.
    fn add(&mut self, dir: &Path) -> io::Result<()> {
        let full = match dir.as_os_str().is_empty() {
            true => self.root.clone(),
            false => self.root.join(dir),
        };
        let name = CString::new(full.as_os_str().as_bytes())?;
        // SAFETY: the descriptor is open and `name` is a C string that outlives the call.
        let watch = unsafe { inotify_add_watch(self.inotify.as_raw_fd(), name.as_ptr(), WATCHED) };
        if watch < 0 {
            let error = io::Error::last_os_error();
            let skippable = matches!(
                error.kind(),
                io::ErrorKind::NotFound
                    | io::ErrorKind::PermissionDenied
                    | io::ErrorKind::NotADirectory
            );
            return match skippable && !dir.as_os_str().is_empty() {
                true => Ok(()),
                false => Err(error),
            };
        }
        self.watches.insert(watch, dir.to_owned());
        if self.recursive {
            let mut entries = walk(&full);
            while let Some(entry) = entries.next() {
                let Ok(entry) = entry else { continue };
                if entry.kind == EntryKind::Dir {
                    entries.skip_dir();
                    if let Some(name) = entry.path.file_name() {
                        self.add(&dir.join(name))?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Drops the watches of a directory that moved away, as they would report its old path.
    fn forget(&mut self, dir: &Path) {
        let fd = self.inotify.as_raw_fd();
        self.watches.retain(|&watch, path| {
            let keep = !path.starts_with(dir);
            if !keep {
                // SAFETY: takes the descriptor and a number; a stale one is only an error.
                unsafe { inotify_rm_watch(fd, watch) };
            }
            keep
        });
    }

    pub(crate) fn wait(&mut self, timeout: Option<Duration>) -> io::Result<Vec<Dirty>> {
        let millis = timeout.map_or(-1, |t| {
            c_int::try_from(t.as_nanos().div_ceil(1_000_000)).unwrap_or(c_int::MAX)
        });
        let mut ready = PollFd {
            fd: self.inotify.as_raw_fd(),
            events: POLLIN,
            returned: 0,
        };
        // SAFETY: `ready` is one valid entry, matching the count.
        if unsafe { poll(&mut ready, 1, millis) } < 0 {
            let error = io::Error::last_os_error();
            return match error.kind() {
                io::ErrorKind::Interrupted => Ok(Vec::new()),
                _ => Err(error),
            };
        }
        let mut dirty = Vec::new();
        let mut buffer = [0; 16 * 1024];
        loop {
            let length = match self.inotify.read(&mut buffer) {
                Ok(length) => length,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(dirty),
                Err(e) => return Err(e),
            };
            let mut rest = &buffer[..length];
            while rest.len() >= HEADER {
                let field = |at: usize| {
                    u32::from_ne_bytes([rest[at], rest[at + 1], rest[at + 2], rest[at + 3]])
                };
                let (watch, mask) = (field(0) as c_int, field(4));
                let end = HEADER + field(12) as usize;
                let name = rest[HEADER..end]
                    .split(|&b| b == 0)
                    .next()
                    .unwrap_or_default();
                self.handle(watch, mask, OsStr::from_bytes(name), &mut dirty)?;
                rest = &rest[end..];
            }
        }
    }

    fn handle(
        &mut self,
        watch: c_int,
        mask: u32,
        name: &OsStr,
        dirty: &mut Vec<Dirty>,
    ) -> io::Result<()> {
        if mask & IN_Q_OVERFLOW != 0 {
            self.add(Path::new(""))?;
            dirty.push(Dirty::Tree(PathBuf::new()));
            return Ok(());
        }
        if mask & IN_IGNORED != 0 {
            self.watches.remove(&watch);
            return Ok(());
        }
        let Some(dir) = self.watches.get(&watch).cloned() else {
            return Ok(());
        };
        if mask & (IN_DELETE_SELF | IN_MOVE_SELF) != 0 {
            // Below the root the parent reports it.
            if dir.as_os_str().is_empty() {
                dirty.push(Dirty::Tree(dir));
            }
            return Ok(());
        }
        if mask & IN_ISDIR != 0 && self.recursive {
            let child = dir.join(name);
            if mask & IN_MOVED_FROM != 0 {
                self.forget(&child);
            }
            if mask & (IN_CREATE | IN_MOVED_TO) != 0 {
                self.add(&child)?;
                dirty.push(Dirty::Tree(child));
            }
        }
        dirty.push(Dirty::Dir(dir));
        Ok(())
    }
}
