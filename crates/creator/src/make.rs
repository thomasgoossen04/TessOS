//! Makes an ISO: every piece is downloaded to its place in a `.part` file, checked, and the whole
//! checked once more before the file gets its name. A `.part` file that is left behind is taken up
//! again, and what is right in it isn't downloaded twice.

use std::fs::{File as Disk, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use g1::http::Client;
use graviola_quic::hashing::{Hash, HashContext, Sha256};

use crate::manifest::{File, Span};
use crate::net;

/// How many pieces are downloaded at once. The first is the thin ISO, as large as many packages.
const WORKERS: usize = 6;
/// How often each address of a piece is tried.
const TRIES: usize = 4;
/// The wait after the first round of tries; it doubles with each.
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 1000 });
const CHUNK: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Origin {
    Url(String),
    File(PathBuf),
}

/// A file whose bytes belong in the ISO, one span after the other.
#[derive(Debug, Clone)]
pub(crate) struct Piece {
    pub file: File,
    pub spans: Vec<Span>,
    /// Where to get it, the best place first.
    pub origins: Vec<Origin>,
}

/// An ISO and what it is made of.
#[derive(Debug, Clone)]
pub(crate) struct Plan {
    pub version: String,
    pub iso: File,
    pub pieces: Vec<Piece>,
}

/// How far a build is, for whoever shows it; `cancel` ends it.
#[derive(Default)]
pub(crate) struct Status {
    pub cancel: AtomicBool,
    /// The ISO is complete and is being read back.
    pub checking: AtomicBool,
    /// The bytes that are done of `total`, downloaded or read back.
    pub done: AtomicU64,
    pub total: AtomicU64,
}

impl Status {
    /// Between 0 and 1.
    pub(crate) fn fraction(&self) -> f32 {
        let total = self.total.load(Ordering::Relaxed).max(1);
        (self.done.load(Ordering::Relaxed) as f64 / total as f64) as f32
    }

    fn cancelled(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err("Cancelled.".into());
        }
        Ok(())
    }
}

/// Makes the ISO of `plan` in `target`, a folder or the name of the file, and returns its path.
pub(crate) fn make(
    client: &Client,
    plan: &Plan,
    target: &Path,
    status: &Status,
) -> Result<PathBuf, String> {
    let iso = if target.is_dir() {
        target.join(&plan.iso.name)
    } else {
        target.to_path_buf()
    };
    let shown = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    status.total.store(plan.iso.size, Ordering::Relaxed);
    if iso.exists() {
        status.checking.store(true, Ordering::Relaxed);
        return match check(&iso, &plan.iso, status) {
            Ok(()) => Ok(iso),
            Err(_) if status.cancel.load(Ordering::Relaxed) => Err("Cancelled.".into()),
            Err(_) => Err(format!("{} is another file; move it away", iso.display())),
        };
    }
    let mut part = iso.clone().into_os_string();
    part.push(".part");
    let part = PathBuf::from(part);
    let resumed = part.metadata().is_ok_and(|m| m.len() == plan.iso.size);
    let disk = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&part)
        .map_err(|e| shown(&part, e))?;
    disk.set_len(plan.iso.size).map_err(|e| shown(&part, e))?;
    drop(disk);
    download(client, plan, &part, resumed, status)?;
    status.done.store(0, Ordering::Relaxed);
    status.checking.store(true, Ordering::Relaxed);
    check(&part, &plan.iso, status)?;
    std::fs::rename(&part, &iso).map_err(|e| shown(&iso, e))?;
    Ok(iso)
}

fn download(
    client: &Client,
    plan: &Plan,
    part: &Path,
    resumed: bool,
    status: &Status,
) -> Result<(), String> {
    let next = AtomicUsize::new(0);
    let failed = Mutex::new(None);
    let work = || -> Result<(), String> {
        let mut disk = OpenOptions::new()
            .read(true)
            .write(true)
            .open(part)
            .map_err(|e| format!("{}: {e}", part.display()))?;
        while let Some(piece) = plan.pieces.get(next.fetch_add(1, Ordering::Relaxed)) {
            if resumed && there(&mut disk, piece, status)? {
                continue;
            }
            fetch(client, piece, &mut disk, status)?;
        }
        Ok(())
    };
    std::thread::scope(|scope| {
        for _ in 0..WORKERS {
            scope.spawn(|| {
                if let Err(error) = work() {
                    let mut failed = failed.lock().unwrap_or_else(PoisonError::into_inner);
                    // The others end with "Cancelled." after the first.
                    failed.get_or_insert(error);
                    status.cancel.store(true, Ordering::Relaxed);
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap_or_else(PoisonError::into_inner);
    failed.map_or(Ok(()), Err)
}

/// Whether an earlier run left the piece in the file.
fn there(disk: &mut Disk, piece: &Piece, status: &Status) -> Result<bool, String> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0; CHUNK];
    let mut read = 0;
    for span in &piece.spans {
        let mut left = span.len;
        disk.seek(SeekFrom::Start(span.offset))
            .map_err(|e| e.to_string())?;
        while left > 0 {
            status.cancelled()?;
            let some = &mut buffer[..left.min(CHUNK as u64) as usize];
            disk.read_exact(some).map_err(|e| e.to_string())?;
            hash.update(some);
            left -= some.len() as u64;
            read += some.len() as u64;
        }
    }
    let good = hex(hash) == piece.file.sha256;
    if good {
        status.done.fetch_add(read, Ordering::Relaxed);
    }
    Ok(good)
}

/// Downloads a piece, from another address or from where it stopped when a connection breaks.
fn fetch(client: &Client, piece: &Piece, disk: &mut Disk, status: &Status) -> Result<(), String> {
    let mut error = String::new();
    let mut got = Got::new(&piece.spans);
    for round in 0..TRIES {
        for origin in &piece.origins {
            status.cancelled()?;
            match got.read(client, origin, piece.file.size, disk, status) {
                Ok(()) if hex(got.hash.clone()) == piece.file.sha256 => return Ok(()),
                Ok(()) => error = "it is damaged".into(),
                Err(Stop::Disk(why)) => return Err(why),
                // What came until then is kept.
                Err(Stop::Origin(why)) => {
                    error = why;
                    continue;
                }
            }
            got.restart(status);
        }
        if round + 1 < TRIES {
            wait(PAUSE * (1 << round), status)?;
        }
    }
    Err(format!("Can't download {}: {error}.", piece.file.name))
}

fn wait(time: Duration, status: &Status) -> Result<(), String> {
    const STEP: Duration = Duration::from_millis(100);
    for _ in 0..time.as_millis() / STEP.as_millis() {
        status.cancelled()?;
        std::thread::sleep(STEP);
    }
    Ok(())
}

enum Stop {
    /// Another address or another try may do.
    Origin(String),
    Disk(String),
}

/// The bytes of a piece that are in the file.
struct Got<'a> {
    spans: &'a [Span],
    len: u64,
    hash: <Sha256 as Hash>::Context,
}

impl<'a> Got<'a> {
    fn new(spans: &'a [Span]) -> Self {
        let hash = Sha256::new();
        Got {
            spans,
            len: 0,
            hash,
        }
    }

    fn restart(&mut self, status: &Status) {
        status.done.fetch_sub(self.len, Ordering::Relaxed);
        *self = Got::new(self.spans);
    }

    /// Reads on until the piece has `size` bytes.
    fn read(
        &mut self,
        client: &Client,
        origin: &Origin,
        size: u64,
        disk: &mut Disk,
        status: &Status,
    ) -> Result<(), Stop> {
        let mut input: Box<dyn Read> = match origin {
            Origin::Url(url) => {
                let (answer, from) = net::open(client, url, self.len).map_err(Stop::Origin)?;
                if from != self.len {
                    self.restart(status);
                }
                Box::new(answer)
            }
            Origin::File(path) => {
                let open = |from| {
                    let mut file = Disk::open(path)?;
                    file.seek(SeekFrom::Start(from))?;
                    Ok::<_, std::io::Error>(file)
                };
                let file = open(self.len);
                Box::new(file.map_err(|e| Stop::Origin(format!("{}: {e}", path.display())))?)
            }
        };
        let mut buffer = vec![0; CHUNK];
        while self.len < size {
            status.cancelled().map_err(Stop::Disk)?;
            let most = (size - self.len).min(CHUNK as u64) as usize;
            let read = match input.read(&mut buffer[..most]) {
                Ok(0) => return Err(Stop::Origin("the connection ended early".into())),
                Ok(read) => read,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(Stop::Origin(e.to_string())),
            };
            self.write(&buffer[..read], disk)
                .map_err(|e| Stop::Disk(format!("Can't write the ISO: {e}")))?;
            status.done.fetch_add(read as u64, Ordering::Relaxed);
        }
        Ok(())
    }

    fn write(&mut self, mut bytes: &[u8], disk: &mut Disk) -> std::io::Result<()> {
        self.hash.update(bytes);
        while !bytes.is_empty() {
            let place = place(self.spans, self.len)
                .ok_or_else(|| std::io::Error::other("the piece is too long"))?;
            let (now, later) = bytes.split_at(place.len.min(bytes.len() as u64) as usize);
            disk.seek(SeekFrom::Start(place.offset))?;
            disk.write_all(now)?;
            self.len += now.len() as u64;
            bytes = later;
        }
        Ok(())
    }
}

/// Where byte `at` of a piece belongs, and how many of the next ones follow it there.
fn place(spans: &[Span], mut at: u64) -> Option<Span> {
    for span in spans {
        if at < span.len {
            return Some(Span {
                offset: span.offset + at,
                len: span.len - at,
            });
        }
        at -= span.len;
    }
    None
}

/// Reads the whole ISO back.
fn check(path: &Path, iso: &File, status: &Status) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut file = Disk::open(path).map_err(fail)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 4 * CHUNK];
    loop {
        status.cancelled()?;
        match file.read(&mut buffer).map_err(fail)? {
            0 => break,
            read => {
                hash.update(&buffer[..read]);
                status.done.fetch_add(read as u64, Ordering::Relaxed);
            }
        }
    }
    if hex(hash) != iso.sha256 {
        return Err("The finished ISO is damaged. Try again.".into());
    }
    Ok(())
}

fn hex(hash: <Sha256 as Hash>::Context) -> String {
    let digest = hash.finish();
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn sum(data: &[u8]) -> String {
        let mut hash = Sha256::new();
        hash.update(data);
        hex(hash)
    }

    fn file(name: &str, data: &[u8]) -> File {
        File {
            name: name.into(),
            size: data.len() as u64,
            sha256: sum(data),
        }
    }

    /// Serves `data`, and ends the first `breaks` answers half way.
    fn serve(data: Vec<u8>, breaks: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("port");
        let address = listener.local_addr().expect("address");
        std::thread::spawn(move || {
            for (count, stream) in listener.incoming().flatten().enumerate() {
                let mut stream = stream;
                let mut head = Vec::new();
                let mut byte = [0];
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n > 0) {
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).to_lowercase();
                let from = head
                    .split_once("range: bytes=")
                    .and_then(|(_, rest)| rest.split('-').next()?.parse::<usize>().ok());
                let body = &data[from.unwrap_or(0)..];
                let code = if from.is_some() {
                    "206 Partial"
                } else {
                    "200 OK"
                };
                let length = body.len();
                let body = &body[..if count < breaks { length / 2 } else { length }];
                let _ = write!(
                    stream,
                    "HTTP/1.1 {code}\r\ncontent-length: {length}\r\n\r\n"
                );
                let _ = stream.write_all(body);
            }
        });
        format!("http://{address}/file")
    }

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn folder(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("tess-creator-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("folder");
        Folder(path)
    }

    /// An ISO of 1 MB with a package of 300 kB in it.
    fn sample(folder: &Path, breaks: usize) -> (Vec<u8>, Plan) {
        let iso: Vec<u8> = (0..1_000_000u32)
            .map(|i| (i.wrapping_mul(i) >> 7) as u8)
            .collect();
        let package = iso[500_000..800_000].to_vec();
        let thin = [&iso[..500_000], &iso[800_000..]].concat();
        std::fs::write(folder.join("thin"), &thin).expect("thin");
        let span = |offset, len| Span { offset, len };
        let plan = Plan {
            version: "test".into(),
            iso: file("tessos.iso", &iso),
            pieces: vec![
                Piece {
                    file: file("thin", &thin),
                    spans: vec![span(0, 500_000), span(800_000, 200_000)],
                    origins: vec![Origin::File(folder.join("thin"))],
                },
                Piece {
                    file: file("package", &package),
                    spans: vec![span(500_000, 300_000)],
                    origins: vec![Origin::Url(serve(package, breaks))],
                },
            ],
        };
        (iso, plan)
    }

    #[test]
    fn puts_the_iso_back_together_over_broken_connections() {
        let folder = folder("whole");
        let (iso, plan) = sample(&folder.0, 2);
        let client = net::client().expect("client");
        let status = Status::default();
        let made = make(&client, &plan, &folder.0, &status).expect("an ISO");
        assert_eq!(made, folder.0.join("tessos.iso"));
        assert!(std::fs::read(&made).expect("ISO") == iso);
        assert!(!folder.0.join("tessos.iso.part").exists());
        // Making it again finds it.
        assert_eq!(
            make(&client, &plan, &folder.0, &Status::default()),
            Ok(made.clone())
        );
        std::fs::write(&made, "mine").expect("file");
        assert!(make(&client, &plan, &folder.0, &Status::default()).is_err());
        assert_eq!(std::fs::read(&made).expect("file"), b"mine");
    }

    #[test]
    fn takes_up_what_an_earlier_run_left() {
        let folder = folder("resume");
        let (iso, mut plan) = sample(&folder.0, 0);
        let mut part = iso.clone();
        part[..500_000].fill(0);
        std::fs::write(folder.0.join("tessos.iso.part"), part).expect("part");
        // The package is there, so nobody asks for it.
        plan.pieces[1].origins.clear();
        let client = net::client().expect("client");
        let made = make(&client, &plan, &folder.0, &Status::default()).expect("an ISO");
        assert!(std::fs::read(made).expect("ISO") == iso);
    }

    #[test]
    fn a_wrong_piece_makes_no_iso() {
        let folder = folder("wrong");
        let (_, mut plan) = sample(&folder.0, 0);
        std::fs::write(folder.0.join("other"), vec![1; 300_000]).expect("file");
        plan.pieces[1].origins = vec![Origin::File(folder.0.join("other"))];
        let client = net::client().expect("client");
        let status = Status::default();
        status.cancel.store(true, Ordering::Relaxed);
        assert_eq!(
            make(&client, &plan, &folder.0, &status),
            Err("Cancelled.".into())
        );
        let error = make(&client, &plan, &folder.0, &Status::default()).expect_err("damaged");
        assert_eq!(error, "Can't download package: it is damaged.");
        assert!(!folder.0.join("tessos.iso").exists());
    }
}
