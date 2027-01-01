//! Copying, moving, trashing, archives and undo. Each operation runs on a thread of its own, says
//! how far it is and can be stopped.
//!
//! A file arrives under a temporary name and is renamed when it is whole, so stopping never leaves
//! half a file, and what a copy replaces goes to the trash first where there is one.

use g1::uic::{tr, trn};
use std::collections::HashSet;
use std::fs::{self, File, FileTimes};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use g1::Mutex;

use crate::archive::{self, Problem, Secret};
use crate::paths;
use crate::trash::{self, Trashed};

/// Bytes copied between two looks at whether to stop.
const CHUNK: u64 = 8 << 20;

/// What to do with a name that is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Clash {
    Skip,
    /// Folders are merged, files replaced.
    Replace,
    KeepBoth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Zip,
    TarZst,
    TarGz,
    SevenZip,
}

impl Format {
    pub(crate) const ALL: [Format; 4] =
        [Format::Zip, Format::TarZst, Format::TarGz, Format::SevenZip];

    pub(crate) fn ext(self) -> &'static str {
        match self {
            Format::Zip => ".zip",
            Format::TarZst => ".tar.zst",
            Format::TarGz => ".tar.gz",
            Format::SevenZip => ".7z",
        }
    }

    /// Whether it can have a password.
    pub(crate) fn locks(self) -> bool {
        matches!(self, Format::Zip | Format::SevenZip)
    }
}

/// An archive to extract.
#[derive(Debug, Clone)]
pub(crate) struct Unpack {
    pub(crate) archive: PathBuf,
    pub(crate) password: Option<Secret>,
    /// The folder for what is in it, or none to put it beside the archive.
    pub(crate) to: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub(crate) enum Op {
    Copy {
        from: Vec<PathBuf>,
        to: PathBuf,
        clash: Clash,
    },
    Move {
        from: Vec<PathBuf>,
        to: PathBuf,
        clash: Clash,
    },
    Link {
        from: Vec<PathBuf>,
        to: PathBuf,
    },
    Trash(Vec<PathBuf>),
    Delete(Vec<PathBuf>),
    Restore(Vec<Trashed>),
    /// Deletes these out of the trash.
    Erase(Vec<Trashed>),
    Rename {
        from: PathBuf,
        name: String,
    },
    NewFolder(PathBuf),
    NewFile(PathBuf),
    Compress {
        from: Vec<PathBuf>,
        to: PathBuf,
        password: Option<Secret>,
    },
    /// What clashes is for the names that are taken in a chosen folder.
    Extract(Vec<Unpack>, Clash),
    Undo(Vec<Step>),
}

impl Op {
    /// What it is doing, for the progress panel.
    pub(crate) fn doing(&self) -> String {
        match self {
            Op::Copy { from, .. } => tr!("Copying {items}", items = items(from.len())),
            Op::Move { from, .. } => tr!("Moving {items}", items = items(from.len())),
            Op::Link { from, .. } => tr!("Linking {items}", items = items(from.len())),
            Op::Trash(from) => tr!("Moving to the trash: {items}", items = items(from.len())),
            Op::Delete(from) => tr!("Deleting {items}", items = items(from.len())),
            Op::Restore(from) => tr!("Restoring {items}", items = items(from.len())),
            Op::Erase(from) => tr!("Deleting {items}", items = items(from.len())),
            Op::Rename { .. } => tr!("Renaming"),
            Op::NewFolder(_) | Op::NewFile(_) => tr!("Creating"),
            Op::Compress { from, .. } => tr!("Compressing {items}", items = items(from.len())),
            Op::Extract(from, _) => tr!("Extracting {items}", items = items(from.len())),
            Op::Undo(_) => tr!("Undoing"),
        }
    }
}

pub(crate) fn items(n: usize) -> String {
    trn!(n as u64, "{n} item", "{n} items")
}

/// One thing that undoes a part of an operation.
#[derive(Debug, Clone)]
pub(crate) enum Step {
    MoveBack { from: PathBuf, to: PathBuf },
    Trash(PathBuf),
    Restore(Trashed),
}

/// How far an operation is, read by the window while it runs.
#[derive(Default)]
pub(crate) struct Progress {
    pub(crate) done: AtomicU64,
    /// Bytes in all, or 0 where that isn't known.
    pub(crate) total: AtomicU64,
    pub(crate) stop: AtomicBool,
    pub(crate) name: Mutex<String>,
}

impl Progress {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub(crate) fn fraction(&self) -> Option<f32> {
        let total = self.total.load(Ordering::Relaxed);
        (total > 0).then(|| (self.done.load(Ordering::Relaxed) as f64 / total as f64) as f32)
    }
}

/// How an operation ended.
#[derive(Debug, Default)]
pub(crate) struct Done {
    pub(crate) text: String,
    /// In the order to do them.
    pub(crate) undo: Vec<Step>,
    /// The files it made, for the window to select.
    pub(crate) made: Vec<PathBuf>,
    pub(crate) failed: Vec<String>,
    /// What a drive without a trash kept, for the window to ask about.
    pub(crate) no_trash: Vec<PathBuf>,
    pub(crate) stopped: bool,
}

struct Run<'a> {
    progress: &'a Progress,
    done: Done,
    count: usize,
}

/// The paths of `from` whose names are taken in `to` by something else.
pub(crate) fn clashes(from: &[PathBuf], to: &Path) -> Vec<PathBuf> {
    from.iter()
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| paths::exists(&to.join(name)) && !same(path, &to.join(name)))
        })
        .cloned()
        .collect()
}

/// Whether both paths are one place, also when a folder above them is a link.
fn same(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| Some(p.parent()?.canonicalize().ok()?.join(p.file_name()?));
    a.file_name() == b.file_name() && real(a) == real(b)
}

pub(crate) fn run(op: Op, progress: &Progress) -> Done {
    let mut run = Run {
        progress,
        done: Done::default(),
        count: 0,
    };
    let verb = match op {
        Op::Copy { from, to, clash } => {
            run.measure(&from);
            run.transfer(&from, &to, clash, false);
            "Copied"
        }
        Op::Move { from, to, clash } => {
            run.transfer(&from, &to, clash, true);
            "Moved"
        }
        Op::Link { from, to } => {
            run.each(from, |run, path| {
                let to = paths::free(&to.join(path.file_name().unwrap_or_default()));
                std::os::unix::fs::symlink(&path, &to)?;
                run.made(to);
                Ok(())
            });
            "Linked"
        }
        Op::Trash(from) => {
            run.each(from, |run, path| {
                match trash::put(&path) {
                    Ok(item) => run.done.undo.push(Step::Restore(item)),
                    Err(e) if e.kind() == io::ErrorKind::Unsupported => {
                        run.done.no_trash.push(path);
                        run.count -= 1;
                    }
                    Err(e) => return Err(e),
                }
                Ok(())
            });
            "Moved to the trash:"
        }
        Op::Delete(from) => {
            run.each(from, |_, path| {
                if guarded(&path) {
                    return Err(io::Error::other(tr!("The system needs this folder.")));
                }
                trash::remove(&path)
            });
            "Deleted"
        }
        Op::Restore(from) => {
            run.each_of(
                from,
                |t| t.origin.clone(),
                |run, item| {
                    let to = trash::restore(&item)?;
                    run.done.undo.push(Step::Trash(to));
                    Ok(())
                },
            );
            "Restored"
        }
        Op::Erase(from) => {
            run.each_of(from, |t| t.origin.clone(), |_, item| trash::erase(&item));
            "Deleted"
        }
        Op::Rename { from, name } => {
            run.each(vec![from], |run, from| rename(run, &from, &name));
            "Renamed"
        }
        Op::NewFolder(path) => {
            run.each(vec![path], |run, path| {
                fs::create_dir(&path)?;
                run.made(path);
                Ok(())
            });
            "Created"
        }
        Op::NewFile(path) => {
            run.each(vec![path], |run, path| {
                File::create_new(&path)?;
                run.made(path);
                Ok(())
            });
            "Created"
        }
        Op::Compress { from, to, password } => {
            let n = from.len();
            run.measure(&from);
            run.each(vec![to], |run, to| {
                compress(run, &from, &to, password.as_ref())
            });
            run.count *= n;
            "Compressed"
        }
        Op::Extract(from, clash) => {
            let size = |u: &Unpack| fs::metadata(&u.archive).map_or(0, |m| m.len());
            let total: u64 = from.iter().map(size).sum();
            progress.total.store(total.max(1), Ordering::Relaxed);
            let mut before = 0;
            run.each_of(
                from,
                |u| u.archive.clone(),
                |run, unpack| {
                    let counted = before;
                    before += size(&unpack);
                    extract(run, &unpack, clash, counted)
                },
            );
            "Extracted"
        }
        Op::Undo(steps) => {
            run.each_of(steps, step_path, |_, step| undo(step));
            "Undid"
        }
    };
    let mut done = run.done;
    done.stopped = progress.stopped();
    done.undo.reverse();
    done.text = match run.count {
        0 => String::new(),
        n => done_text(verb, n),
    };
    done
}

/// What a finished operation says about its `n` files.
fn done_text(verb: &str, n: usize) -> String {
    let items = items(n);
    match verb {
        "Copied" => tr!("Copied {items}", items = items),
        "Moved" => tr!("Moved {items}", items = items),
        "Linked" => tr!("Linked {items}", items = items),
        "Moved to the trash:" => tr!("Moved to the trash: {items}", items = items),
        "Deleted" => tr!("Deleted {items}", items = items),
        "Restored" => tr!("Restored {items}", items = items),
        "Compressed" => tr!("Compressed {items}", items = items),
        "Extracted" => tr!("Extracted {items}", items = items),
        "Renamed" => tr!("Renamed"),
        "Created" => tr!("Created"),
        _ => tr!("Undone"),
    }
}

fn step_path(step: &Step) -> PathBuf {
    match step {
        Step::MoveBack { to, .. } => to.clone(),
        Step::Trash(path) => path.clone(),
        Step::Restore(item) => item.origin.clone(),
    }
}

fn undo(step: Step) -> io::Result<()> {
    match step {
        Step::MoveBack { from, to } => {
            if paths::exists(&to) {
                return Err(io::Error::other(tr!("Its old place is taken.")));
            }
            let quiet = Progress::default();
            let mut run = Run {
                progress: &quiet,
                done: Done::default(),
                count: 0,
            };
            if !run.place(&from, &to, true, Clash::Skip) {
                let why = run.done.failed.pop().unwrap_or_default();
                return Err(io::Error::other(why));
            }
            Ok(())
        }
        Step::Trash(path) => trash::put(&path).map(drop),
        Step::Restore(item) => trash::restore(&item).map(drop),
    }
}

/// Folders that are never deleted, whatever the owner's rights.
fn guarded(path: &Path) -> bool {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    path.components().count() <= 2 && path.is_dir() || path == paths::home()
}

fn rename(run: &mut Run, from: &Path, name: &str) -> io::Result<()> {
    if let Some(why) = paths::bad_name(name) {
        return Err(io::Error::other(why));
    }
    let to = from.with_file_name(name);
    if to == from {
        run.count -= 1;
        return Ok(());
    }
    // On a drive that ignores case, `a` and `A` are one file, which may change its spelling.
    let id = |p: &Path| {
        use std::os::unix::fs::MetadataExt;
        p.symlink_metadata().map(|m| (m.dev(), m.ino())).ok()
    };
    let respelled = from.file_name().unwrap_or_default().to_string_lossy();
    if paths::exists(&to)
        && !(id(from) == id(&to) && respelled.to_lowercase() == name.to_lowercase())
    {
        return Err(io::Error::other(tr!("That name is taken.")));
    }
    fs::rename(from, &to)?;
    run.done.undo.push(Step::MoveBack {
        from: to.clone(),
        to: from.to_owned(),
    });
    run.done.made.push(to);
    Ok(())
}

impl Run<'_> {
    fn made(&mut self, path: PathBuf) {
        self.done.undo.push(Step::Trash(path.clone()));
        self.done.made.push(path);
    }

    fn fail(&mut self, path: &Path, error: impl std::fmt::Display) {
        let name = path.file_name().unwrap_or(path.as_os_str());
        self.done
            .failed
            .push(format!("{}: {error}", name.to_string_lossy()));
    }

    fn each(&mut self, from: Vec<PathBuf>, act: impl FnMut(&mut Self, PathBuf) -> io::Result<()>) {
        self.each_of(from, PathBuf::clone, act);
    }

    fn each_of<T>(
        &mut self,
        from: Vec<T>,
        path: impl Fn(&T) -> PathBuf,
        mut act: impl FnMut(&mut Self, T) -> io::Result<()>,
    ) {
        for item in from {
            if self.progress.stopped() {
                return;
            }
            let path = path(&item);
            self.name(&path);
            self.count += 1;
            if let Err(e) = act(self, item) {
                self.count -= 1;
                // Stopping is no failure.
                if !self.progress.stopped() {
                    self.fail(&path, plain(&e));
                }
            }
        }
    }

    fn name(&self, path: &Path) {
        *self.progress.name.lock() = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
    }

    /// Adds up the bytes to copy.
    fn measure(&self, from: &[PathBuf]) {
        let mut total = 0;
        for path in from {
            total += weigh(path, &self.progress.stop).0;
        }
        self.progress.total.store(total.max(1), Ordering::Relaxed);
    }

    fn transfer(&mut self, from: &[PathBuf], to: &Path, clash: Clash, moving: bool) {
        let inside = to.canonicalize().unwrap_or_else(|_| to.to_owned());
        for path in from {
            if self.progress.stopped() {
                return;
            }
            let Some(name) = path.file_name() else {
                self.fail(path, tr!("It has no name."));
                continue;
            };
            let target = to.join(name);
            let real = path.canonicalize().unwrap_or_else(|_| path.clone());
            let link = path.is_symlink();
            if !link && real.is_dir() && inside.starts_with(&real) {
                self.fail(path, tr!("A folder can't go inside itself."));
                continue;
            }
            let (target, clash) = if same(path, &target) {
                if moving {
                    continue;
                }
                (paths::free(&target), Clash::KeepBoth)
            } else {
                (target, clash)
            };
            if self.place(path, &target, moving, clash) {
                self.count += 1;
            }
        }
    }

    /// Puts `from` at `to`; false when it was skipped or failed.
    fn place(&mut self, from: &Path, to: &Path, moving: bool, clash: Clash) -> bool {
        if self.progress.stopped() {
            return false;
        }
        self.name(from);
        let mut to = to.to_owned();
        let mut replace = false;
        if let Ok(there) = to.symlink_metadata() {
            match clash {
                Clash::Skip => return false,
                Clash::KeepBoth => to = paths::free(&to),
                Clash::Replace => {
                    let folder = from.symlink_metadata().is_ok_and(|m| m.is_dir());
                    if folder && there.is_dir() {
                        return self.merge(from, &to, moving);
                    }
                    replace = true;
                }
            }
        }
        match self.bring(from, &to, moving, replace) {
            Ok(()) => {
                self.done.undo.push(if moving {
                    Step::MoveBack {
                        from: to.clone(),
                        to: from.to_owned(),
                    }
                } else {
                    Step::Trash(to.clone())
                });
                self.done.made.push(to);
                true
            }
            Err(e) => {
                if !self.progress.stopped() {
                    self.fail(from, plain(&e));
                }
                false
            }
        }
    }

    /// Moves what was just extracted to `to`. Undoing trashes it, since where it came from is
    /// gone by then.
    fn adopt(&mut self, from: &Path, to: &Path, clash: Clash) {
        let first = self.done.undo.len();
        self.place(from, to, true, clash);
        for step in &mut self.done.undo[first..] {
            if let Step::MoveBack { from, .. } = step {
                *step = Step::Trash(std::mem::take(from));
            }
        }
    }

    fn merge(&mut self, from: &Path, to: &Path, moving: bool) -> bool {
        let children = match fs::read_dir(from) {
            Ok(children) => children,
            Err(e) => {
                self.fail(from, plain(&e));
                return false;
            }
        };
        let mut all = true;
        for child in children.flatten() {
            all &= self.place(
                &child.path(),
                &to.join(child.file_name()),
                moving,
                Clash::Replace,
            );
        }
        if moving && all {
            // Fails when something else appeared in it, which then stays.
            let _ = fs::remove_dir(from);
        }
        all
    }

    fn bring(&mut self, from: &Path, to: &Path, moving: bool, replace: bool) -> io::Result<()> {
        if moving && !replace {
            match fs::rename(from, to) {
                Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
                done => return done,
            }
        }
        let part = partial(to);
        let mut copied = true;
        if moving && replace {
            match fs::rename(from, &part) {
                Ok(()) => copied = false,
                Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
                Err(e) => return Err(e),
            }
        }
        if copied {
            if moving && self.progress.total.load(Ordering::Relaxed) == 0 {
                self.measure(&[from.to_owned()]);
                self.progress.done.store(0, Ordering::Relaxed);
            }
            let failed = self.done.failed.len();
            let result = self.copy(from, &part);
            // A part of a folder that couldn't be read is reported and the rest kept, but then a
            // move must leave the original alone.
            let whole = self.done.failed.len() == failed;
            if result.is_err() || self.progress.stopped() || (moving && !whole) {
                let _ = trash::remove(&part);
                return Err(match result {
                    Err(e) => e,
                    Ok(()) => io::Error::other(tr!("It stays where it was.")),
                });
            }
        }
        let put = self.swap(&part, to, replace);
        if let Err(e) = put {
            if copied {
                let _ = trash::remove(&part);
            } else {
                let _ = fs::rename(&part, from);
            }
            return Err(e);
        }
        if moving && copied {
            trash::remove(from)?;
        }
        if moving {
            self.progress.total.store(0, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Gives the finished `part` its name, with what had it in the trash.
    fn swap(&mut self, part: &Path, to: &Path, replace: bool) -> io::Result<()> {
        if replace {
            match trash::put(to) {
                Ok(item) => self.done.undo.push(Step::Restore(item)),
                // The owner chose to replace it, and renaming over a file does.
                Err(e) if e.kind() == io::ErrorKind::Unsupported => {
                    if to.symlink_metadata()?.is_dir() {
                        return Err(io::Error::other(tr!("A folder has that name.")));
                    }
                }
                Err(e) => return Err(e),
            }
        }
        fs::rename(part, to)
    }

    fn copy(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        if self.progress.stopped() {
            return Err(io::Error::other(tr!("Stopped.")));
        }
        let data = from.symlink_metadata()?;
        if data.is_symlink() {
            return std::os::unix::fs::symlink(fs::read_link(from)?, to);
        }
        if data.is_dir() {
            fs::create_dir(to)?;
            for child in fs::read_dir(from)? {
                let child = child?;
                if let Err(e) = self.copy(&child.path(), &to.join(child.file_name())) {
                    if self.progress.stopped() || e.kind() == io::ErrorKind::StorageFull {
                        return Err(e);
                    }
                    self.fail(&child.path(), plain(&e));
                }
            }
            // Last, since a folder may forbid writing, and drives without rights refuse this.
            let _ = fs::set_permissions(to, data.permissions());
            let _ = File::open(to).and_then(|f| f.set_times(times(&data)));
            return Ok(());
        }
        if !data.is_file() {
            return Err(io::Error::other(tr!(
                "Only files, folders and links can be copied."
            )));
        }
        self.name(from);
        let mut input = File::open(from)?;
        let mut output = File::create_new(to)?;
        loop {
            // Between two files this shares their data on btrfs instead of copying it.
            let n = io::copy(&mut (&mut input).take(CHUNK), &mut output)?;
            self.progress.done.fetch_add(n, Ordering::Relaxed);
            if n == 0 {
                break;
            }
            if self.progress.stopped() {
                return Err(io::Error::other(tr!("Stopped.")));
            }
        }
        let _ = output.set_permissions(data.permissions());
        let _ = output.set_times(times(&data));
        Ok(())
    }
}

fn times(data: &fs::Metadata) -> FileTimes {
    let mut times = FileTimes::new();
    if let Ok(t) = data.modified() {
        times = times.set_modified(t);
    }
    if let Ok(t) = data.accessed() {
        times = times.set_accessed(t);
    }
    times
}

/// A hidden name beside `to` that nothing has.
fn partial(to: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    to.with_file_name(format!(".tess-files-{}-{n}.part", std::process::id()))
}

/// The bytes and the number of files in `path`.
pub(crate) fn weigh(path: &Path, stop: &AtomicBool) -> (u64, u64) {
    let Ok(data) = path.symlink_metadata() else {
        return (0, 0);
    };
    if !data.is_dir() {
        return (data.len(), 1);
    }
    let mut sum = (0, 0);
    for child in fs::read_dir(path).into_iter().flatten().flatten() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let part = weigh(&child.path(), stop);
        sum = (sum.0 + part.0, sum.1 + part.1);
    }
    sum
}

/// An error in words, without the number of the system's.
pub(crate) fn plain(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::PermissionDenied => tr!("You don't have permission."),
        io::ErrorKind::NotFound => tr!("It isn't there anymore."),
        io::ErrorKind::AlreadyExists => tr!("That name is taken."),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => tr!("The drive is full."),
        io::ErrorKind::ReadOnlyFilesystem => tr!("This place is read-only."),
        io::ErrorKind::ResourceBusy => tr!("It is in use."),
        _ => {
            let text = error.to_string();
            text.split(" (os error").next().unwrap_or(&text).to_owned()
        }
    }
}

/// Runs `bsdtar` until it ends or is stopped.
fn bsdtar(run: &Run, command: &mut Command) -> io::Result<()> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| io::Error::other(format!("bsdtar can't run: {e}")))?;
    let mut errors = child.stderr.take();
    let said = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(errors) = &mut errors {
            let _ = errors.read_to_string(&mut text);
        }
        text
    });
    let status = loop {
        let io = fs::read_to_string(format!("/proc/{}/io", child.id())).unwrap_or_default();
        if let Some(read) = io
            .lines()
            .find_map(|l| l.strip_prefix("rchar: ")?.parse().ok())
        {
            let total = run.progress.total.load(Ordering::Relaxed);
            run.progress.done.store(total.min(read), Ordering::Relaxed);
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if run.progress.stopped() {
            child.kill()?;
            child.wait()?;
            return Err(io::Error::other(tr!("Stopped.")));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    if status.success() {
        return Ok(());
    }
    let said = said.join().unwrap_or_default();
    let line = said
        .lines()
        .next()
        .map_or_else(|| tr!("The archive is damaged."), str::to_owned);
    Err(io::Error::other(
        line.trim_start_matches("bsdtar: ").to_owned(),
    ))
}

fn compress(
    run: &mut Run,
    from: &[PathBuf],
    to: &Path,
    password: Option<&Secret>,
) -> io::Result<()> {
    if paths::exists(to) {
        return Err(io::Error::other(tr!("That name is taken.")));
    }
    let dir = from.first().and_then(|p| p.parent());
    let dir = dir.ok_or_else(|| io::Error::other(tr!("Nothing was chosen.")))?;
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    // The format is picked by the ending, so the temporary name keeps it.
    let format = Format::ALL.into_iter().find(|f| name.ends_with(f.ext()));
    let part = partial(to);
    let part = part.with_extension(format.map_or("zip", |f| &f.ext()[1..]));
    let packed = match password {
        Some(password) => {
            archive::pack_locked(dir, from, &part, password, run.progress).map_err(failure)
        }
        None => {
            let mut command = Command::new("bsdtar");
            command.arg("-acf").arg(&part).arg("-C").arg(dir);
            // The names are kept without the `./` that they are given with.
            command.args(["-s", r",^\./,,", "--"]);
            for path in from {
                // After `./` no name can read as an option or as `@archive`.
                command.arg(Path::new(".").join(path.strip_prefix(dir).unwrap_or(path)));
            }
            bsdtar(run, &mut command)
        }
    };
    let result = packed.and_then(|()| fs::rename(&part, to));
    if result.is_err() {
        let _ = fs::remove_file(&part);
        return result;
    }
    run.made(to.to_owned());
    Ok(())
}

fn failure(problem: Problem) -> io::Error {
    io::Error::other(problem.text())
}

/// Extracts one archive, by way of a folder of its own so that nothing half done is left.
///
/// Beside the archive it goes into a folder named after it, or without one when all is in one
/// thing already, under a free name. A chosen folder gets what is in the archive, and what is
/// there already is kept, replaced or skipped as `clash` says.
fn extract(run: &mut Run, unpack: &Unpack, clash: Clash, before: u64) -> io::Result<()> {
    let archive = &unpack.archive;
    let into = unpack.to.as_deref();
    let existing = into.filter(|to| paths::exists(to));
    if existing.is_some_and(|to| !to.is_dir()) {
        return Err(io::Error::other(tr!("A file has that name.")));
    }
    let mut made_above = None;
    let beside = match (existing, into) {
        (Some(to), _) => to.join("archive"),
        (None, Some(to)) => {
            made_above = to
                .ancestors()
                .skip(1)
                .take_while(|p| !paths::exists(p))
                .last()
                .map(Path::to_owned);
            if let Some(above) = to.parent() {
                fs::create_dir_all(above)?;
            }
            to.to_owned()
        }
        (None, None) => archive.clone(),
    };
    let part = partial(&beside);
    fs::create_dir(&part)?;
    let password = unpack.password.as_ref();
    let result = archive::extract(archive, password, &[], &part, run.progress, before)
        .map_err(failure)
        .and_then(|left_out| {
            if left_out > 0 {
                run.fail(
                    archive,
                    trn!(
                        left_out as u64,
                        "{n} link that leads outside was left out.",
                        "{n} links that lead outside were left out."
                    ),
                );
            }
            let mut inside: Vec<_> = fs::read_dir(&part)?.collect::<io::Result<_>>()?;
            if inside.is_empty() {
                return Err(io::Error::other(tr!("The archive is empty.")));
            }
            if existing.is_some() {
                inside.sort_by_key(|e| e.file_name());
                for entry in inside {
                    run.adopt(
                        &entry.path(),
                        &beside.with_file_name(entry.file_name()),
                        clash,
                    );
                }
                return Ok(());
            }
            let (from, to) = match (into, inside.pop()) {
                (None, Some(only)) if inside.is_empty() => {
                    (only.path(), archive.with_file_name(only.file_name()))
                }
                (None, _) => (part.clone(), archive.with_file_name(archive::stem(archive))),
                (Some(to), _) => (part.clone(), to.to_owned()),
            };
            let to = paths::free(&to);
            fs::rename(from, &to)?;
            // Undoing also takes the folders made above it.
            match &made_above {
                Some(above) => {
                    run.done.undo.push(Step::Trash(above.clone()));
                    run.done.made.push(to);
                }
                None => run.made(to),
            }
            Ok(())
        });
    if part.exists() {
        let _ = fs::remove_dir_all(&part);
    }
    if result.is_err()
        && let Some(above) = &made_above
    {
        // Only the empty folders that were made for it.
        for dir in into.into_iter().flat_map(|to| to.ancestors().skip(1)) {
            if fs::remove_dir(dir).is_err() || dir == above {
                break;
            }
        }
    }
    result
}

/// The files of `paths` that aren't inside another of them.
pub(crate) fn outermost(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let all: HashSet<PathBuf> = paths.iter().cloned().collect();
    paths
        .into_iter()
        .filter(|p| !p.ancestors().skip(1).any(|above| all.contains(above)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("tess-ops-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            for sub in ["a/deep", "b/a"] {
                fs::create_dir_all(dir.join(sub)).expect("folder");
            }
            fs::write(dir.join("a/one.txt"), "one").expect("file");
            fs::write(dir.join("a/deep/two.txt"), "two").expect("file");
            Dir(dir)
        }

        fn at(&self, path: &str) -> PathBuf {
            self.0.join(path)
        }

        fn read(&self, path: &str) -> String {
            fs::read_to_string(self.at(path)).unwrap_or_else(|_| format!("no {path}"))
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn go(op: Op) -> Done {
        run(op, &Progress::default())
    }

    #[test]
    fn copies_keep_both_and_merge() {
        let dir = Dir::new("copy");
        let copy = |clash| Op::Copy {
            from: vec![dir.at("a")],
            to: dir.at("b"),
            clash,
        };
        assert_eq!(clashes(&[dir.at("a")], &dir.at("b")), [dir.at("a")]);
        assert_eq!(go(copy(Clash::Skip)).made, Vec::<PathBuf>::new());
        assert_eq!(go(copy(Clash::KeepBoth)).made, [dir.at("b/a (2)")]);
        assert_eq!(dir.read("b/a (2)/deep/two.txt"), "two");
        fs::write(dir.at("b/a/own.txt"), "own").expect("file");
        let merged = go(copy(Clash::Replace));
        assert!(merged.failed.is_empty(), "{:?}", merged.failed);
        assert_eq!(dir.read("b/a/own.txt"), "own");
        assert_eq!(dir.read("b/a/deep/two.txt"), "two");
        assert_eq!(dir.read("a/one.txt"), "one");
        let beside = go(Op::Copy {
            from: vec![dir.at("a/one.txt")],
            to: dir.at("a"),
            clash: Clash::Replace,
        });
        assert_eq!(beside.made, [dir.at("a/one (2).txt")]);
    }

    #[test]
    fn a_move_is_undone_and_never_goes_inside_itself() {
        let dir = Dir::new("move");
        let inside = go(Op::Move {
            from: vec![dir.at("a")],
            to: dir.at("a/deep"),
            clash: Clash::Replace,
        });
        assert_eq!(inside.failed.len(), 1);
        assert_eq!(dir.read("a/one.txt"), "one");
        let moved = go(Op::Move {
            from: vec![dir.at("a/one.txt")],
            to: dir.at("b"),
            clash: Clash::Skip,
        });
        assert_eq!(moved.text, "Moved 1 item");
        assert_eq!(dir.read("b/one.txt"), "one");
        assert_eq!(go(Op::Undo(moved.undo)).text, "Undone");
        assert_eq!(dir.read("a/one.txt"), "one");
    }

    #[test]
    fn renaming_never_overwrites() {
        let dir = Dir::new("rename");
        fs::write(dir.at("a/taken"), "taken").expect("file");
        let to = |name: &str| {
            go(Op::Rename {
                from: dir.at("a/one.txt"),
                name: name.into(),
            })
        };
        assert_eq!(to("taken").failed.len(), 1);
        assert_eq!(to("../b/x").failed.len(), 1);
        assert_eq!(dir.read("a/taken"), "taken");
        assert_eq!(to("uno.txt").made, [dir.at("a/uno.txt")]);
    }

    #[test]
    fn a_stopped_copy_leaves_nothing_behind() {
        let dir = Dir::new("stop");
        let progress = Progress::default();
        progress.stop.store(true, Ordering::Relaxed);
        let mut run = Run {
            progress: &progress,
            done: Done::default(),
            count: 0,
        };
        assert!(run.bring(&dir.at("a"), &dir.at("c"), false, false).is_err());
        let left: Vec<_> = fs::read_dir(&dir.0).expect("list").flatten().collect();
        assert_eq!(left.len(), 2);
    }

    fn unpack(archive: PathBuf) -> Op {
        let unpack = Unpack {
            archive,
            password: None,
            to: None,
        };
        Op::Extract(vec![unpack], Clash::KeepBoth)
    }

    #[test]
    fn archives_come_back_out() {
        if Command::new("bsdtar").arg("--version").output().is_err() {
            return;
        }
        let dir = Dir::new("archive");
        fs::write(dir.at("a/@odd"), "odd").expect("file");
        for format in [Format::Zip, Format::TarGz] {
            let to = dir.at(&format!("many{}", format.ext()));
            let packed = go(Op::Compress {
                from: vec![dir.at("a/one.txt"), dir.at("a/@odd"), dir.at("a/deep")],
                to: to.clone(),
                password: None,
            });
            assert!(packed.failed.is_empty(), "{:?}", packed.failed);
            assert_eq!(packed.text, "Compressed 3 items");
            let out = go(unpack(to));
            assert_eq!(out.made, [dir.at("many")]);
            assert_eq!(dir.read("many/@odd"), "odd");
            assert_eq!(dir.read("many/deep/two.txt"), "two");
            fs::remove_dir_all(dir.at("many")).expect("clean up");
        }
        fs::write(dir.at("bad.zip"), "no archive").expect("file");
        assert_eq!(go(unpack(dir.at("bad.zip"))).failed.len(), 1);
    }

    #[test]
    fn system_folders_are_guarded() {
        for path in ["/", "/usr", "/home"] {
            assert!(guarded(Path::new(path)), "{path}");
        }
        assert!(guarded(&paths::home()));
        let dir = Dir::new("guard");
        assert!(!guarded(&dir.at("a")));
        let list = vec![dir.at("a"), dir.at("a/one.txt"), dir.at("b")];
        assert_eq!(outermost(list), [dir.at("a"), dir.at("b")]);
    }
}
