//! Previews of pictures, videos and PDFs, made off the UI thread by ImageMagick, FFmpeg and Poppler
//! and kept in `~/.cache/tessos/thumbnails` by path, size and time of change.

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

use crate::entry::Entry;
use crate::{apps, paths};

/// Both sides of a preview, in pixels.
const SIDE: u32 = 224;
const BYTES: usize = (SIDE * SIDE * 4) as usize;
/// Previews held in memory at once, and on disk.
const HELD: usize = 400;
const KEPT: usize = 2000;
const WORKERS: usize = 3;
/// The longest one may take.
const PATIENCE: Duration = Duration::from_secs(15);
/// How long until a missing icon is looked for again.
const AGAIN: Duration = Duration::from_secs(20);
/// Larger pictures are left alone.
const LARGEST: u64 = 200 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Maker {
    /// ImageMagick, with the format it must read the file as. Naming it keeps a file that claims
    /// to be a picture from being run as one of ImageMagick's scripts.
    Picture(&'static str),
    Video,
    Pdf,
    /// The icon a `.desktop` file names.
    Shortcut,
    /// A program's icon, small ones drawn large.
    Icon(&'static str),
}

fn maker(name: &str) -> Option<Maker> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => Maker::Picture("png"),
        "jpg" | "jpeg" => Maker::Picture("jpeg"),
        "gif" => Maker::Picture("gif"),
        "webp" => Maker::Picture("webp"),
        "bmp" => Maker::Picture("bmp"),
        "tif" | "tiff" => Maker::Picture("tiff"),
        "avif" => Maker::Picture("avif"),
        "heic" | "heif" => Maker::Picture("heic"),
        "jxl" => Maker::Picture("jxl"),
        "ico" => Maker::Picture("ico"),
        "svg" => Maker::Picture("svg"),
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "mpg" | "mpeg" | "wmv" | "flv" | "ogv" => {
            Maker::Video
        }
        "pdf" => Maker::Pdf,
        "desktop" => Maker::Shortcut,
        _ => return None,
    })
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
    (path, size, modified, SIDE).hash(&mut hasher);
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
        if entry.dir || entry.size == 0 {
            return None;
        }
        let maker = maker(&entry.name)?;
        if matches!(maker, Maker::Picture(_)) && entry.size > LARGEST {
            return None;
        }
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
            _ => {
                let made = make(&job).unwrap_or_default();
                // An empty file says that this one has no preview.
                let _ = g1::fs::write_atomic(&kept, &made);
                made
            }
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
    let format = match maker(&path.to_string_lossy()) {
        Some(Maker::Picture(format)) => format,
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

fn magick(input: &str) -> Command {
    let mut command = Command::new("magick");
    command
        .args(["-limit", "memory", "512MiB", "-limit", "thread", "2"])
        .args(["-background", "none"])
        .arg(input)
        .args(["-auto-orient", "-thumbnail"])
        .arg(format!("{SIDE}x{SIDE}"))
        .args(["-gravity", "center", "-extent"])
        .arg(format!("{SIDE}x{SIDE}"))
        .args(["-depth", "8", "rgba:-"]);
    command
}

fn make(job: &Job) -> Option<Vec<u8>> {
    let file = || File::open(&job.path).ok();
    match job.maker {
        // Through its input, so that no part of the name is read as an instruction.
        Maker::Picture(format) => finish(magick(&format!("{format}:-[0]")).stdin(file()?)),
        // The density comes before the input, so that a small drawing is drawn large.
        Maker::Icon(format) => {
            let mut command = Command::new("magick");
            command.args(["-density", "384"]);
            command.args(magick(&format!("{format}:-[0]")).get_args());
            finish(command.stdin(file()?))
        }
        Maker::Shortcut => None,
        Maker::Video => {
            let frame = |at: &str| {
                let scale = format!(
                    "thumbnail=20,scale={SIDE}:{SIDE}:force_original_aspect_ratio=decrease,\
                     format=rgba,pad={SIDE}:{SIDE}:-1:-1:color=black@0"
                );
                let mut input = std::ffi::OsString::from("file:");
                input.push(&job.path);
                finish(
                    Command::new("ffmpeg")
                        .args(["-v", "error", "-nostdin", "-threads", "2", "-ss", at, "-i"])
                        .arg(input)
                        .args(["-frames:v", "1", "-an", "-sn", "-vf", &scale])
                        .args(["-f", "rawvideo", "-pix_fmt", "rgba", "-"]),
                )
            };
            // The first seconds are often black; a short video has nothing after them.
            frame("5").or_else(|| frame("0"))
        }
        Maker::Pdf => {
            let mut pages = Command::new("pdftoppm")
                .args(["-png", "-singlefile", "-f", "1", "-scale-to"])
                .arg((SIDE * 2).to_string())
                .arg("-")
                .stdin(file()?)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .ok()?;
            let page = pages.stdout.take().map(Stdio::from);
            let pixels = page.and_then(|page| finish(magick("png:-").stdin(page)));
            end(&mut pages, Instant::now());
            pixels
        }
    }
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

/// The pixels a command prints, if it prints a whole preview.
fn finish(command: &mut Command) -> Option<Vec<u8>> {
    let start = Instant::now();
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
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
    fn a_picture_becomes_a_square_preview() {
        if Command::new("magick").arg("-version").output().is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("tess-thumbs-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("folder");
        let path = dir.join("-odd [1] %d.ppm.png");
        let mut save = Command::new("magick");
        save.args(["-size", "40x20", "xc:red", "png:-"]);
        fs::write(&path, save.output().expect("magick").stdout).expect("picture");
        let make = |path: &Path| {
            make(&Job {
                path: path.into(),
                key: 0,
                maker: maker(&path.to_string_lossy()).expect("a maker"),
            })
        };
        let pixels = make(&path).expect("a preview");
        let at = |x: u32, y: u32| &pixels[((y * SIDE + x) * 4) as usize..][..4];
        assert_eq!(at(SIDE / 2, SIDE / 2), [255, 0, 0, 255]);
        assert_eq!(at(SIDE / 2, 2)[3], 0);
        let script = dir.join("script.png");
        fs::write(&script, "push graphic-context\nviewbox 0 0 9 9\n").expect("script");
        assert_eq!(make(&script), None);
        fs::remove_dir_all(dir).expect("clean up");
    }
}
