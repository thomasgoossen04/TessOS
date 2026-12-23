//! What takes up the space: the size of every folder of one drive, counted on a few threads.

use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

/// Smaller files are only counted together.
const LARGE: u64 = 1_000_000;
const THREADS: usize = 8;

#[derive(Debug, Default)]
pub(crate) struct Progress {
    pub(crate) files: AtomicU64,
    pub(crate) bytes: AtomicU64,
    pub(crate) stop: AtomicBool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Dir {
    pub(crate) path: PathBuf,
    pub(crate) parent: usize,
    /// With everything below it, as are the files.
    pub(crate) bytes: u64,
    pub(crate) files: u64,
    pub(crate) dirs: Vec<usize>,
    pub(crate) large: Vec<(PathBuf, u64)>,
    /// The files too small to name: how many and their bytes.
    pub(crate) small: (u64, u64),
    /// Its contents can't be read by the owner.
    pub(crate) closed: bool,
}

/// The folders of a drive. The first is where it is mounted, and each comes after its parent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Tree {
    pub(crate) dirs: Vec<Dir>,
}

/// A line of a folder's contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Item {
    Dir(usize),
    File(PathBuf, u64),
    Small(u64, u64),
}

impl Tree {
    /// What is in a folder, the largest first.
    pub(crate) fn items(&self, dir: usize) -> Vec<(Item, u64)> {
        let Some(dir) = self.dirs.get(dir) else {
            return Vec::new();
        };
        let dirs = dir
            .dirs
            .iter()
            .map(|d| (Item::Dir(*d), self.dirs[*d].bytes));
        let files = dir
            .large
            .iter()
            .map(|(path, bytes)| (Item::File(path.clone(), *bytes), *bytes));
        let mut items: Vec<(Item, u64)> = dirs.chain(files).collect();
        if dir.small.0 > 0 {
            items.push((Item::Small(dir.small.0, dir.small.1), dir.small.1));
        }
        items.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
        items
    }
}

/// A mounted file system in the text of `/proc/self/mountinfo`: where, and on which device.
fn mounts(text: &str) -> Vec<(PathBuf, String)> {
    text.lines()
        .filter_map(|line| {
            let (before, after) = line.split_once(" - ")?;
            let at = before.split(' ').nth(4)?;
            let source = after.split(' ').nth(1)?;
            Some((unescape(at), source.to_owned()))
        })
        .collect()
}

/// A path of `mountinfo`, where a space is `\040`.
fn unescape(text: &str) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let mut out = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        let code = after
            .get(..3)
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        match code.filter(|_| byte == b'\\') {
            Some(code) => {
                out.push(code);
                rest = &after[3..];
            }
            None => {
                out.push(byte);
                rest = after;
            }
        }
    }
    PathBuf::from(std::ffi::OsString::from_vec(out))
}

/// The folders in `root` where another drive begins. The other subvolumes of its own btrfs, such as
/// `/home` in `/`, stay in.
fn borders(text: &str, root: &Path) -> HashSet<PathBuf> {
    let mounts = mounts(text);
    let own = mounts.iter().rev().find(|(at, _)| at == root);
    let own = own.map(|(_, source)| source.clone());
    mounts
        .into_iter()
        .filter(|(at, source)| at != root && at.starts_with(root) && Some(source) != own.as_ref())
        .map(|(at, _)| at)
        .collect()
}

struct Shared {
    dirs: Vec<Dir>,
    /// Folders that wait for a thread.
    queue: Vec<usize>,
    /// Folders that are being read.
    busy: usize,
    /// Files with several names, which count once.
    seen: HashSet<(u64, u64)>,
}

/// Counts everything below `root` on its own drive. `None` when it was stopped.
pub(crate) fn scan(root: &Path, progress: &Arc<Progress>) -> Option<Tree> {
    let text = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    scan_within(root, &borders(&text, root), progress)
}

fn scan_within(root: &Path, borders: &HashSet<PathBuf>, progress: &Progress) -> Option<Tree> {
    let shared = Mutex::new(Shared {
        dirs: vec![Dir {
            path: root.to_owned(),
            ..Dir::default()
        }],
        queue: vec![0],
        busy: 0,
        seen: HashSet::new(),
    });
    let more = Condvar::new();
    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| work(&shared, &more, borders, progress));
        }
    });
    if progress.stop.load(Ordering::Relaxed) {
        return None;
    }
    let mut dirs = shared
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner)
        .dirs;
    for at in (1..dirs.len()).rev() {
        let (parent, bytes, files) = (dirs[at].parent, dirs[at].bytes, dirs[at].files);
        dirs[parent].bytes += bytes;
        dirs[parent].files += files;
        dirs[parent].dirs.push(at);
    }
    Some(Tree { dirs })
}

fn work(shared: &Mutex<Shared>, more: &Condvar, borders: &HashSet<PathBuf>, progress: &Progress) {
    let lock = || shared.lock().unwrap_or_else(PoisonError::into_inner);
    let mut state = lock();
    loop {
        if progress.stop.load(Ordering::Relaxed) {
            more.notify_all();
            return;
        }
        let Some(at) = state.queue.pop() else {
            if state.busy == 0 {
                more.notify_all();
                return;
            }
            state = more.wait(state).unwrap_or_else(PoisonError::into_inner);
            continue;
        };
        state.busy += 1;
        let path = state.dirs[at].path.clone();
        drop(state);
        let (read, below, linked) = read(&path, borders);
        progress.files.fetch_add(read.files, Ordering::Relaxed);
        progress.bytes.fetch_add(read.bytes, Ordering::Relaxed);
        state = lock();
        let dir = &mut state.dirs[at];
        *dir = Dir {
            path,
            parent: dir.parent,
            ..read
        };
        for (id, path, bytes) in linked {
            if state.seen.insert(id) {
                add(&mut state.dirs[at], path, bytes);
            }
        }
        for path in below {
            let next = state.dirs.len();
            state.dirs.push(Dir {
                path,
                parent: at,
                ..Dir::default()
            });
            state.queue.push(next);
        }
        state.busy -= 1;
        more.notify_all();
    }
}

fn add(dir: &mut Dir, path: PathBuf, bytes: u64) {
    dir.files += 1;
    dir.bytes += bytes;
    if bytes >= LARGE {
        dir.large.push((path, bytes));
    } else {
        dir.small.0 += 1;
        dir.small.1 += bytes;
    }
}

type Linked = Vec<((u64, u64), PathBuf, u64)>;

/// One folder: its own files, the folders in it, and its files that have several names.
fn read(path: &Path, borders: &HashSet<PathBuf>) -> (Dir, Vec<PathBuf>, Linked) {
    let mut dir = Dir::default();
    let (mut below, mut linked) = (Vec::new(), Vec::new());
    let Ok(entries) = std::fs::read_dir(path) else {
        dir.closed = true;
        return (dir, below, linked);
    };
    for entry in entries.flatten() {
        // This doesn't follow links.
        let Ok(data) = entry.metadata() else {
            continue;
        };
        let path = entry.path();
        if data.is_dir() {
            if !borders.contains(&path) {
                below.push(path);
            }
            continue;
        }
        let bytes = data.blocks() * 512;
        if data.nlink() > 1 {
            linked.push(((data.dev(), data.ino()), path, bytes));
        } else {
            add(&mut dir, path, bytes);
        }
    }
    (dir, below, linked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drive_ends_where_another_begins() {
        let text = "1 0 0:30 /@ / rw - btrfs /dev/sda2 rw\n\
                    2 1 0:30 /@home /home rw shared:1 - btrfs /dev/sda2 rw\n\
                    3 1 8:1 / /mnt/My\\040disk rw - ext4 /dev/sdb1 rw\n\
                    4 1 0:5 / /proc rw - proc proc rw\n";
        let all = borders(text, Path::new("/"));
        let want: HashSet<PathBuf> = ["/mnt/My disk", "/proc"].map(PathBuf::from).into();
        assert_eq!(all, want);
        assert!(borders(text, Path::new("/mnt/My disk")).is_empty());
    }

    #[test]
    fn folders_add_up() {
        let root = std::env::temp_dir().join(format!("tess-usage-{}", std::process::id()));
        let write = |path: &str, bytes: usize| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
            // Random enough that a compressing file system keeps its size.
            let mut rng = g1::Rng::new(bytes as u64);
            let data: Vec<u8> = (0..bytes).map(|_| rng.range(0..256u32) as u8).collect();
            let file = std::fs::File::create(&path).expect("a file");
            std::io::Write::write_all(&mut &file, &data).expect("written");
            file.sync_all().expect("on the drive");
        };
        write("a/deep/big", 3_000_000);
        write("a/small", 5_000);
        write("b/other", 2_000_000);
        write("skipped/no", 4_000_000);
        std::fs::hard_link(root.join("a/deep/big"), root.join("b/again")).expect("a link");
        let borders = HashSet::from([root.join("skipped")]);
        let progress = Progress::default();
        let tree = scan_within(&root, &borders, &progress).expect("a tree");
        std::fs::remove_dir_all(&root).expect("clean up");
        assert_eq!(tree.dirs[0].files, 3);
        assert_eq!(tree.dirs[0].dirs.len(), 2);
        let all = tree.dirs[0].bytes;
        assert!((5_000_000..5_200_000).contains(&all), "{all}");
        let items = tree.items(0);
        assert_eq!(items.iter().map(|(_, bytes)| bytes).sum::<u64>(), all);
        assert!(items[0].1 >= items[1].1);
        assert!(tree.dirs.iter().all(|d| !d.closed));

        progress.stop.store(true, Ordering::Relaxed);
        assert!(scan_within(Path::new("/usr"), &borders, &progress).is_none());
    }
}
