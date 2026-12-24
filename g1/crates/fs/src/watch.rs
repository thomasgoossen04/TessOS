//! Changes below a path. A backend only says which directory to look at; comparing it with what
//! was there before gives the same events on every platform.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::{EntryKind, Error, sys};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Created,
    /// A file or link was written or replaced. Directories are never `Modified`.
    Modified,
    Removed,
}

/// One change. A rename is the old path `Removed` and the new one `Created`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// The watched path joined with the way to what changed.
    pub path: PathBuf,
    pub change: Change,
}

/// What a backend reports, relative to the watched directory.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Dirty {
    /// Entries of this directory may have changed.
    Dir(PathBuf),
    /// Anything below this directory may have changed.
    Tree(PathBuf),
}

type Seen = (EntryKind, sys::Stamp);

/// Watches a file, or a directory and everything below it, without following links in it.
/// Changes are collected by the operating system until they are asked for.
pub struct Watcher {
    state: State,
    backend: sys::Backend,
}

struct State {
    /// The path as given.
    path: PathBuf,
    /// The watched directory: `path`, or the one holding it when it is a file.
    dir: PathBuf,
    /// The name of the watched file.
    only: Option<OsString>,
    /// What is there, by path relative to `dir`.
    known: BTreeMap<PathBuf, Seen>,
    events: VecDeque<Event>,
}

impl Watcher {
    /// Starts watching. `path` must exist. A watched file may be replaced or removed and made
    /// again; a watched directory that is removed or renamed is not watched any longer.
    pub fn new(path: impl Into<PathBuf>) -> Result<Watcher, Error> {
        let path = path.into();
        let fail = |cause| Error::io(&path, cause);
        let (dir, only) = if fs::metadata(&path).map_err(fail)?.is_dir() {
            (path.clone(), None)
        } else {
            let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
            let name = path.file_name().ok_or(io::ErrorKind::InvalidInput);
            (
                parent.unwrap_or(Path::new(".")).to_owned(),
                Some(name.map_err(io::Error::from).map_err(fail)?.to_owned()),
            )
        };
        // Watching before looking, so that nothing is missed in between.
        let backend = sys::Backend::new(&dir, only.is_none()).map_err(fail)?;
        let mut state = State {
            path,
            dir,
            only,
            known: BTreeMap::new(),
            events: VecDeque::new(),
        };
        state.update(BTreeSet::from([Dirty::Tree(PathBuf::new())]));
        state.events.clear();
        Ok(Watcher { state, backend })
    }

    /// Blocks until something changes.
    pub fn wait(&mut self) -> Result<Event, Error> {
        loop {
            if let Some(event) = self.next_until(None)? {
                return Ok(event);
            }
        }
    }

    /// Blocks for at most `timeout`.
    pub fn wait_timeout(&mut self, timeout: Duration) -> Result<Option<Event>, Error> {
        self.next_until(Instant::now().checked_add(timeout))
    }

    /// A change that already happened.
    pub fn try_next(&mut self) -> Result<Option<Event>, Error> {
        self.wait_timeout(Duration::ZERO)
    }

    fn next_until(&mut self, deadline: Option<Instant>) -> Result<Option<Event>, Error> {
        loop {
            if let Some(event) = self.state.events.pop_front() {
                return Ok(Some(event));
            }
            let left = deadline.map(|at| at.saturating_duration_since(Instant::now()));
            let dirty = self
                .backend
                .wait(left)
                .map_err(|cause| Error::io(&self.state.path, cause))?;
            self.state.update(dirty.into_iter().collect());
            if self.state.events.is_empty() && left == Some(Duration::ZERO) {
                return Ok(None);
            }
        }
    }
}

impl State {
    fn update(&mut self, dirty: BTreeSet<Dirty>) {
        if dirty.is_empty() {
            return;
        }
        if let Some(name) = self.only.clone() {
            let name = PathBuf::from(name);
            let now = look(&self.dir.join(&name));
            self.compare(&name, now, false);
            return;
        }
        for dirty in dirty {
            match dirty {
                Dirty::Dir(dir) => self.scan(&dir, false),
                Dirty::Tree(dir) => self.scan(&dir, true),
            }
        }
    }

    /// Compares the entries of the directory `dir` with the known ones.
    fn scan(&mut self, dir: &Path, deep: bool) {
        let is_root = dir.as_os_str().is_empty();
        // A directory that is not known yet is reported whole by its parent.
        if !is_root && !matches!(self.known.get(dir), Some((EntryKind::Dir, _))) {
            return;
        }
        let listed = match fs::read_dir(self.dir.join(dir)) {
            Ok(listed) => Some(listed),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) if e.kind() == io::ErrorKind::NotADirectory => None,
            Err(_) => return,
        };
        let now: BTreeSet<PathBuf> = listed
            .into_iter()
            .flatten()
            .filter_map(|entry| Some(dir.join(entry.ok()?.file_name())))
            .collect();
        let gone: Vec<PathBuf> = below(&self.known, dir)
            .filter(|path| path.parent() == Some(dir) && !now.contains(*path))
            .cloned()
            .collect();
        for path in gone {
            self.remove(&path);
        }
        for path in now {
            let seen = look(&self.dir.join(&path));
            let was_dir = matches!(self.known.get(&path), Some((EntryKind::Dir, _)));
            let new = self.compare(&path, seen, true);
            if matches!(seen, Some((EntryKind::Dir, _))) && (new || deep && was_dir) {
                self.scan(&path, true);
            }
        }
    }

    /// Records what is at `path` and reports how that differs; true if it was not there before.
    fn compare(&mut self, path: &Path, now: Option<Seen>, report_new: bool) -> bool {
        let before = self.known.get(path).copied();
        match (before, now) {
            (None, None) => false,
            (Some(_), None) => {
                self.remove(path);
                false
            }
            (Some((kind, stamp)), Some(seen)) if kind == seen.0 => {
                if kind != EntryKind::Dir && stamp != seen.1 {
                    self.known.insert(path.to_owned(), seen);
                    self.report(path, Change::Modified);
                }
                false
            }
            (before, Some(seen)) => {
                if before.is_some() {
                    self.remove(path);
                }
                self.known.insert(path.to_owned(), seen);
                if report_new || self.only.is_some() {
                    self.report(path, Change::Created);
                }
                true
            }
        }
    }

    /// Forgets `path` and what is below it, contents first.
    fn remove(&mut self, path: &Path) {
        let gone: Vec<PathBuf> = below(&self.known, path).cloned().collect();
        for path in gone.iter().rev() {
            self.known.remove(path);
            self.report(path, Change::Removed);
        }
    }

    fn report(&mut self, path: &Path, change: Change) {
        let path = match self.only {
            Some(_) => self.path.clone(),
            None => self.path.join(path),
        };
        self.events.push_back(Event { path, change });
    }
}

/// `path`, if known, and every known path inside it.
fn below<'a>(
    known: &'a BTreeMap<PathBuf, Seen>,
    path: &'a Path,
) -> impl Iterator<Item = &'a PathBuf> {
    known
        .range(path.to_owned()..)
        .map(|(found, _)| found)
        .take_while(move |found| found.starts_with(path))
}

fn look(path: &Path) -> Option<Seen> {
    let data = fs::symlink_metadata(path).ok()?;
    Some((EntryKind::of(data.file_type()), sys::stamp(&data)))
}
