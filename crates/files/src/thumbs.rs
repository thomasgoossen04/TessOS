//! Previews of what is in files, made off the UI thread by `tess-preview` in a process of its own,
//! and the icons of shortcuts, both kept in `~/.cache/tessos/thumbnails` by path, size and time of change.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::fs::{self, File};
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use g1::ui::Image;
use tess_preview::kind::Kind;
use tess_preview::thumb;

use crate::entry::Entry;
use crate::{apps, index, paths};

/// Both sides of a preview, in pixels.
const SIDE: u32 = 224;
/// Counts the changes of how previews look, so that kept ones are made again.
const LOOKS: u32 = 1;
const BYTES: usize = (SIDE * SIDE * 4) as usize;
/// Previews held in memory at once, and on disk.
const HELD: usize = 400;
const KEPT: usize = 2000;
const WORKERS: usize = 3;
/// The longest one may take.
const PATIENCE: Duration = Duration::from_secs(20);
/// How long until a missing icon is looked for again.
const AGAIN: Duration = Duration::from_secs(20);
/// Larger files are left alone, unless only a part of them has to be read.
const LARGEST: u64 = 200 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Maker {
    /// `tess-preview`, from what is in the file.
    Contents,
    /// The icon a `.desktop` file names.
    Shortcut,
    /// A program's icon, small ones drawn large, with the format ImageMagick must read it as.
    /// Naming it keeps a file that claims to be a picture from being run as one of its scripts.
    Icon(&'static str),
}

/// What makes the preview of a file, unless there is nothing to see or it shouldn't be seen.
fn maker(name: &str, size: u64) -> Option<Maker> {
    if name.to_ascii_lowercase().ends_with(".desktop") {
        return Some(Maker::Shortcut);
    }
    // Without a known name, how it starts says what it is.
    let kind = Kind::of(name);
    if kind.is_some_and(|kind| !kind.has_thumbnail()) {
        return None;
    }
    let is_read_in_parts = matches!(
        kind,
        Some(Kind::Video | Kind::Audio | Kind::Pdf | Kind::Comic | Kind::Book)
    );
    if size > LARGEST && !is_read_in_parts {
        return None;
    }
    // A preview is a readable copy of a text, which stays in the cache.
    let is_picture = matches!(kind, Some(Kind::Picture(_) | Kind::Drawing | Kind::Video));
    (is_picture || !index::private(name)).then_some(Maker::Contents)
}

#[derive(Clone, PartialEq)]
struct Job {
    path: PathBuf,
    key: u64,
    maker: Maker,
}

type Queue = Arc<(Mutex<Vec<Job>>, Condvar)>;

/// The previews the window shows.
pub(crate) struct Thumbs {
    ready: HashMap<u64, (Option<Image>, u64)>,
    queue: Queue,
    results: Receiver<(u64, Option<Image>)>,
    asked: u64,
    /// When an icon that was missing was looked for again.
    again: HashMap<u64, Instant>,
}

fn key(path: &Path, size: u64, modified: i64) -> u64 {
    let mut hasher = DefaultHasher::new();
    (path, size, modified, SIDE, LOOKS).hash(&mut hasher);
    hasher.finish()
}

impl Thumbs {
    /// `wake` is called whenever a preview is done.
    pub(crate) fn new(wake: impl Fn() + Send + Clone + 'static) -> Thumbs {
        let queue: Queue = Queue::default();
        let (send, results) = channel();
        let dir = paths::cache().join("tessos/thumbnails");
        if !cfg!(test) {
            for _ in 0..WORKERS {
                let (queue, send, dir, wake) =
                    (Arc::clone(&queue), send.clone(), dir.clone(), wake.clone());
                std::thread::spawn(move || work(&queue, &send, &dir, &wake));
            }
            std::thread::spawn(move || prune(&dir));
        }
        Thumbs {
            ready: HashMap::new(),
            queue,
            results,
            asked: 0,
            again: HashMap::new(),
        }
    }

    /// The preview of `entry`, or none while it is being made or when it has none.
    pub(crate) fn get(&mut self, entry: &Entry) -> Option<Image> {
        // Without a mode it is in an archive, and no file to read.
        if entry.dir || entry.size == 0 || entry.mode == 0 {
            return None;
        }
        let maker = maker(&entry.name, entry.size)?;
        let key = key(&entry.path, entry.size, entry.modified);
        self.asked += 1;
        if let Some((image, used)) = self.ready.get_mut(&key) {
            *used = self.asked;
            // A program may be installed, or its icon written, after its shortcut.
            let missing = image.is_none() && maker == Maker::Shortcut;
            let waited = |at: &Instant| at.elapsed() > AGAIN;
            if !missing || !self.again.get(&key).is_none_or(waited) {
                return image.clone();
            }
            self.again.insert(key, Instant::now());
        }
        let job = Job {
            path: entry.path.clone(),
            key,
            maker,
        };
        let (queue, more) = &*self.queue;
        let mut queue = queue.lock().unwrap_or_else(|e| e.into_inner());
        // The last ones asked for are on screen, so they are made first.
        if queue.last() != Some(&job) {
            queue.retain(|j| j.key != key);
            queue.push(job);
            let extra = queue.len().saturating_sub(HELD);
            queue.drain(..extra);
            more.notify_one();
        }
        None
    }

    pub(crate) fn poll(&mut self) {
        while let Ok((key, image)) = self.results.try_recv() {
            self.ready.insert(key, (image, self.asked));
        }
        if self.ready.len() > HELD * 2 {
            let mut ages: Vec<u64> = self.ready.values().map(|(_, used)| *used).collect();
            ages.sort_unstable();
            let old = ages[ages.len() - HELD];
            self.ready.retain(|_, (_, used)| *used >= old);
        }
    }

    /// Forgets what is waiting, for when another folder opens.
    pub(crate) fn clear_queue(&self) {
        self.queue
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

fn work(queue: &Queue, send: &Sender<(u64, Option<Image>)>, dir: &Path, wake: &impl Fn()) {
    let mut busy: Option<u64> = None;
    loop {
        let job = {
            let (jobs, more) = &**queue;
            let mut jobs = jobs.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                match jobs.pop() {
                    // The window asks again until the answer has reached it.
                    Some(job) if Some(job.key) == busy => {}
                    Some(job) => break job,
                    None => jobs = more.wait(jobs).unwrap_or_else(|e| e.into_inner()),
                }
            }
        };
        busy = Some(job.key);
        let asked = job.key;
        let job = match job.maker {
            Maker::Shortcut => match icon_job(&job.path) {
                Some(job) => job,
                None if send.send((asked, None)).is_err() => return,
                None => {
                    wake();
                    continue;
                }
            },
            _ => job,
        };
        let kept = dir.join(format!("{:016x}", job.key));
        let pixels = match fs::read(&kept) {
            Ok(pixels) if pixels.len() == BYTES || pixels.is_empty() => pixels,
            _ => match make(&job) {
                Some(made) => {
                    // An empty file says that this one has no preview.
                    let _ = g1::fs::write_atomic(&kept, &made);
                    made
                }
                None => Vec::new(),
            },
        };
        let image = (pixels.len() == BYTES).then(|| Image::from_rgba(SIDE, SIDE, pixels));
        if send.send((asked, image)).is_err() {
            return;
        }
        wake();
    }
}

/// The job for the icon of a `.desktop` file, kept by the icon's own file so that a changed icon
/// is drawn again.
fn icon_job(shortcut: &Path) -> Option<Job> {
    use std::os::unix::fs::MetadataExt;
    let path = apps::shortcut_icon(shortcut)?;
    let format = match Kind::of(&path.file_name()?.to_string_lossy()) {
        Some(Kind::Picture(format)) => format,
        Some(Kind::Drawing) => "svg",
        _ if path.extension()? == "xpm" => "xpm",
        _ => return None,
    };
    let data = fs::metadata(&path).ok().filter(|d| d.len() <= LARGEST)?;
    let maker = Maker::Icon(format);
    let key = key(&path, data.len(), data.mtime());
    Some(Job {
        path,
        // Apart from the preview of the same picture.
        key: key ^ 1,
        maker,
    })
}

/// The pixels of a preview, none of them when there is nothing to see. None when that isn't known,
/// as while the program that makes it is being replaced.
fn make(job: &Job) -> Option<Vec<u8>> {
    let mut command = match job.maker {
        Maker::Contents => {
            if Kind::read(&job.path).is_none_or(|kind| !kind.has_thumbnail()) {
                return Some(Vec::new());
            }
            let mut command = thumb::command(&job.path, SIDE as usize);
            command.stdin(Stdio::null());
            command
        }
        Maker::Shortcut => return None,
        Maker::Icon(format) => {
            let mut command = Command::new("magick");
            // The density comes before the input, so that a small drawing is drawn large.
            command
                .args(["-density", "384"])
                .args(["-limit", "memory", "512MiB", "-limit", "thread", "2"])
                .args(["-background", "none"])
                .arg(format!("{format}:-[0]"))
                .args(["-auto-orient", "-thumbnail"])
                .arg(format!("{SIDE}x{SIDE}"))
                .args(["-gravity", "center", "-extent"])
                .arg(format!("{SIDE}x{SIDE}"))
                .args(["-depth", "8", "rgba:-"])
                // Through its input, so that no part of the name is read as an instruction.
                .stdin(File::open(&job.path).ok()?);
            command
        }
    };
    let start = Instant::now();
    let child = command.stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    Some(finish(child.ok()?, start).unwrap_or_default())
}

/// Waits for `child` until [`PATIENCE`] after `start`; whether it ended well.
fn end(child: &mut Child, start: Instant) -> bool {
    while start.elapsed() < PATIENCE {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => return false,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}

/// The pixels a program prints, if it prints a whole preview.
fn finish(mut child: Child, start: Instant) -> Option<Vec<u8>> {
    let out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut pixels = Vec::with_capacity(BYTES);
        let read = out.take(BYTES as u64 + 1).read_to_end(&mut pixels);
        read.is_ok().then_some(pixels)
    });
    let ended = end(&mut child, start);
    let pixels = reader.join().ok().flatten()?;
    (ended && pixels.len() == BYTES).then_some(pixels)
}

/// Deletes the previews made longest ago.
fn prune(dir: &Path) {
    let mut kept: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    kept.sort();
    let extra = kept.len().saturating_sub(KEPT);
    for (_, path) in kept.into_iter().take(extra) {
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_has_the_icon_it_names() {
        let dir = std::env::temp_dir().join(format!("tess-icons-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("folder");
        let icon = dir.join("steam.png");
        fs::write(&icon, "picture").expect("icon");
        let shortcut = dir.join("steam.desktop");
        let write = |icon: &str| {
            let text = format!("[Desktop Entry]\nName=Steam\nIcon={icon}\n");
            fs::write(&shortcut, text).expect("shortcut");
        };
        write(&icon.to_string_lossy());
        let job = icon_job(&shortcut).expect("an icon");
        assert_eq!((job.path, job.maker), (icon, Maker::Icon("png")));
        write("tess-no-such-icon");
        assert!(icon_job(&shortcut).is_none());
        fs::remove_dir_all(dir).expect("clean up");
    }

    #[test]
    fn secrets_and_what_says_nothing_have_no_preview() {
        assert_eq!(maker("plan.md", 9), Some(Maker::Contents));
        assert_eq!(maker("unknown", 9), Some(Maker::Contents));
        assert_eq!(maker("Steam.desktop", 9), Some(Maker::Shortcut));
        assert_eq!(maker("passwords.txt", 9), None);
        assert_eq!(maker("site.pem", 9), None);
        assert_eq!(maker("wallet.jpg", 9), Some(Maker::Contents));
        assert_eq!(maker("a.zip", 9), None);
        assert_eq!(maker("scan.png", LARGEST + 1), None);
        assert_eq!(maker("film.mkv", LARGEST + 1), Some(Maker::Contents));
    }
}
