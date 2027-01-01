//! What is inside archives, and getting it out. `bsdtar` reads and writes most of them; `7z` opens
//! zip, 7z and rar, and is the only one used with a password, which it reads from its input so that
//! no other user sees it among the running programs.
//!
//! Nothing here writes outside the folder it is given: entries that would are refused, and links
//! that lead out are left out.

use g1::uic::tr;
use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::ops::Progress;
use crate::paths;

/// A password, which never shows in logs.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Secret(pub(crate) String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("…")
    }
}

/// How an archive is read, by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Type {
    Zip,
    SevenZip,
    Rar,
    /// A tar or cpio, compressed or not.
    Tar,
    /// One compressed file, and the program that unpacks it.
    Single(&'static str),
}

const ENDINGS: [(&str, Type); 20] = [
    (".tar.gz", Type::Tar),
    (".tar.xz", Type::Tar),
    (".tar.zst", Type::Tar),
    (".tar.bz2", Type::Tar),
    (".tar", Type::Tar),
    (".tgz", Type::Tar),
    (".txz", Type::Tar),
    (".tzst", Type::Tar),
    (".tbz2", Type::Tar),
    (".tbz", Type::Tar),
    (".cpio", Type::Tar),
    (".zip", Type::Zip),
    (".7z", Type::SevenZip),
    (".rar", Type::Rar),
    (".gz", Type::Single("gzip")),
    (".xz", Type::Single("xz")),
    (".zst", Type::Single("zstd")),
    (".bz2", Type::Single("bzip2")),
    (".lzma", Type::Single("xz")),
    (".lz4", Type::Single("lz4")),
];

fn ending(name: &str) -> Option<(usize, Type)> {
    let lower = name.to_ascii_lowercase();
    ENDINGS
        .iter()
        .find(|(end, _)| lower.len() > end.len() && lower.ends_with(end))
        .map(|(end, kind)| (end.len(), *kind))
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

pub(crate) fn kind(path: &Path) -> Option<Type> {
    ending(&name_of(path)).map(|(_, kind)| kind)
}

/// Whether it opens like a folder.
pub(crate) fn browsable(path: &Path) -> bool {
    !matches!(kind(path), None | Some(Type::Single(_)))
}

/// The archive's name without its ending, for the folder it goes into.
pub(crate) fn stem(path: &Path) -> String {
    let name = name_of(path);
    match ending(&name) {
        Some((end, _)) => name[..name.len() - end].to_owned(),
        None => paths::split_name(&name).0.to_owned(),
    }
}

/// Why an archive wasn't read.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Problem {
    /// It needs a password.
    Locked,
    /// The password given is wrong.
    Wrong,
    Stopped,
    Failed(String),
}

impl Problem {
    pub(crate) fn text(&self) -> String {
        match self {
            Problem::Locked => tr!("It needs a password."),
            Problem::Wrong => tr!("The password is wrong."),
            Problem::Stopped => tr!("Stopped."),
            Problem::Failed(why) => why.clone(),
        }
    }
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Problem {
        Problem::Failed(crate::ops::plain(&error))
    }
}

/// A file or folder in an archive.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Item {
    /// Where it is in the archive, with `/` between folders.
    pub(crate) path: String,
    pub(crate) dir: bool,
    pub(crate) link: bool,
    pub(crate) size: u64,
    /// Seconds since 1970.
    pub(crate) modified: i64,
    pub(crate) encrypted: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Listing {
    /// By path, with the folders that the archive only implies.
    pub(crate) items: BTreeMap<String, Item>,
    /// Whether an entry would go outside the folder it is extracted into.
    pub(crate) unsafe_names: bool,
}

impl Listing {
    fn add(&mut self, mut item: Item) {
        let mut parts = Vec::new();
        for part in item.path.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    self.unsafe_names = true;
                    return;
                }
                part => parts.push(part),
            }
        }
        if item.path.starts_with('/') {
            self.unsafe_names = true;
            return;
        }
        if parts.is_empty() {
            return;
        }
        let path = parts.join("/");
        for (end, _) in path.match_indices('/') {
            let above = path[..end].to_owned();
            self.items.entry(above.clone()).or_insert(Item {
                path: above,
                dir: true,
                link: false,
                size: 0,
                modified: item.modified,
                encrypted: false,
            });
        }
        item.path = path;
        self.items.insert(item.path.clone(), item);
    }

    /// What is in the folder `inside`, which is empty for the top.
    pub(crate) fn children<'a>(&'a self, inside: &'a str) -> impl Iterator<Item = &'a Item> {
        self.items.values().filter(move |item| {
            let above = item.path.rsplit_once('/').map_or("", |(above, _)| above);
            above == inside
        })
    }

    pub(crate) fn locked(&self) -> bool {
        self.items.values().any(|item| item.encrypted)
    }

    /// Whether an entry lies below a link, through which it could be written anywhere.
    fn through_link(&self) -> bool {
        self.items.keys().any(|path| {
            path.match_indices('/')
                .any(|(at, _)| self.items.get(&path[..at]).is_some_and(|i| i.link))
        })
    }
}

fn on_path(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|file| file.is_file())
}

/// `7z`, where it is installed.
pub(crate) fn seven_zip() -> Option<PathBuf> {
    on_path("7z").or_else(|| on_path("7zz"))
}

fn missing_7z() -> Problem {
    Problem::Failed(tr!("The 7zip package is needed for this archive."))
}

/// A program that reads or writes an archive, with what it is told on its input.
struct Job<'a> {
    command: Command,
    input: Option<String>,
    /// Where its output goes, if not into [`Said`].
    output: Option<File>,
    /// The file it reads as its input, instead of `input`.
    source: Option<File>,
    /// What to count the bytes it reads into, after what is counted already.
    progress: Option<(&'a Progress, u64)>,
}

struct Said {
    ok: bool,
    out: Vec<u8>,
    errors: String,
}

impl<'a> Job<'a> {
    fn new(program: impl AsRef<OsStr>) -> Job<'a> {
        let mut command = Command::new(program);
        // Names come out as they are, and times without a time zone.
        command.env("LC_ALL", "C.UTF-8").env("TZ", "UTC");
        Job {
            command,
            input: None,
            output: None,
            source: None,
            progress: None,
        }
    }

    fn run(mut self) -> Result<Said, Problem> {
        let program = self.command.get_program().to_string_lossy().into_owned();
        match self.source.take() {
            Some(file) => self.command.stdin(file),
            None => self.command.stdin(Stdio::piped()),
        };
        match self.output.take() {
            Some(file) => self.command.stdout(file),
            None => self.command.stdout(Stdio::piped()),
        };
        let mut child = self
            .command
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Problem::Failed(format!("{program}: {e}")))?;
        if let Some(mut input) = child.stdin.take()
            && let Some(text) = &self.input
        {
            // One that doesn't ask has gone or ignores it.
            let _ = input.write_all(text.as_bytes());
        }
        let out = drain(child.stdout.take());
        let errors = drain(child.stderr.take());
        let ok = wait(&mut child, self.progress)?;
        let out = out.join().unwrap_or_default();
        let errors = String::from_utf8_lossy(&errors.join().unwrap_or_default()).into_owned();
        Ok(Said { ok, out, errors })
    }
}

fn drain(from: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut from) = from {
            let _ = from.read_to_end(&mut bytes);
        }
        bytes
    })
}

/// The bytes the program has read so far.
fn read_by(child: &Child) -> Option<u64> {
    let io = fs::read_to_string(format!("/proc/{}/io", child.id())).ok()?;
    let line = io.lines().find_map(|l| l.strip_prefix("rchar: "))?;
    line.parse().ok()
}

fn wait(child: &mut Child, progress: Option<(&Progress, u64)>) -> Result<bool, Problem> {
    let mut pause = Duration::from_millis(2);
    loop {
        if let Some((progress, before)) = progress {
            if progress.stop.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Problem::Stopped);
            }
            if let Some(read) = read_by(child) {
                let total = progress.total.load(Ordering::Relaxed);
                progress
                    .done
                    .store((before + read).min(total), Ordering::Relaxed);
            }
        }
        if let Some(status) = child.try_wait()? {
            return Ok(status.success());
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(50));
    }
}

/// What went wrong, from what the program said.
fn problem(said: &Said, password: Option<&Secret>) -> Problem {
    let mut text = said.errors.clone();
    text.push_str(&String::from_utf8_lossy(&said.out));
    let locked = [
        "Wrong password",
        "encrypted archive",
        "passphrase",
        "header is encrypted",
    ];
    if locked.iter().any(|sign| text.contains(sign)) {
        return if password.is_some() {
            Problem::Wrong
        } else {
            Problem::Locked
        };
    }
    let line = said
        .errors
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && *l != "ERRORS:" && !l.starts_with("7-Zip"));
    Problem::Failed(line.map_or_else(
        || tr!("The archive is damaged."),
        |l| {
            let l = l.trim_start_matches("bsdtar: ");
            l.trim_start_matches("ERROR: ").to_owned()
        },
    ))
}

/// A `7z` that reads the password, or an empty one, from its input.
fn seven<'a>(program: &Path, password: Option<&Secret>) -> Job<'a> {
    let mut job = Job::new(program);
    let password = password.map_or("", |p| &p.0);
    job.input = Some(format!("{password}\n"));
    job.command.args(["-y", "-spd", "-bsp0", "-sccUTF-8"]);
    job
}

/// The program that reads this archive, `7z` or else `bsdtar`.
fn reader(archive: &Path, password: Option<&Secret>) -> Result<Option<PathBuf>, Problem> {
    let own = matches!(kind(archive), Some(Type::Zip | Type::SevenZip | Type::Rar));
    match seven_zip().filter(|_| own) {
        Some(program) => Ok(Some(program)),
        None if password.is_some() => Err(missing_7z()),
        None => Ok(None),
    }
}

/// An absolute path, which no program reads as an option.
fn full(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_owned())
}

pub(crate) fn list(archive: &Path, password: Option<&Secret>) -> Result<Listing, Problem> {
    fs::metadata(archive)?;
    let archive = &full(archive);
    if let Some(program) = reader(archive, password)? {
        let mut job = seven(&program, password);
        job.command.args(["l", "-slt", "--"]).arg(archive);
        let said = job.run()?;
        if !said.ok {
            return Err(problem(&said, password));
        }
        return Ok(parse_7z(&String::from_utf8_lossy(&said.out)));
    }
    let mut job = Job::new("bsdtar");
    let mut all = std::ffi::OsString::from("@");
    all.push(archive);
    job.command.args(["-cf", "-", "--format=mtree"]).arg(all);
    let said = job.run()?;
    if !said.ok {
        return Err(match problem(&said, None) {
            Problem::Locked if seven_zip().is_none() => missing_7z(),
            other => other,
        });
    }
    Ok(parse_mtree(&String::from_utf8_lossy(&said.out)))
}

fn parse_7z(text: &str) -> Listing {
    let mut listing = Listing::default();
    let Some((_, entries)) = text.split_once("\n----------\n") else {
        return listing;
    };
    for block in entries.split("\n\n") {
        let field = |key: &str| {
            block.lines().find_map(|line| {
                let value = line.strip_prefix(key)?;
                value.strip_prefix(" = ")
            })
        };
        let Some(path) = field("Path") else { continue };
        let attributes = field("Attributes").unwrap_or_default();
        let unix = attributes.split_whitespace().last().unwrap_or_default();
        listing.add(Item {
            path: path.to_owned(),
            dir: field("Folder") == Some("+") || attributes.starts_with('D'),
            link: unix.len() == 10 && unix.starts_with('l')
                || field("Symbolic Link").is_some_and(|l| !l.is_empty()),
            size: field("Size").and_then(|s| s.parse().ok()).unwrap_or(0),
            modified: field("Modified").and_then(seconds).unwrap_or(0),
            encrypted: field("Encrypted") == Some("+"),
        });
    }
    listing
}

/// Seconds since 1970 of `2027-01-31 12:30:00`, in UTC.
fn seconds(text: &str) -> Option<i64> {
    let mut parts = text
        .split(['-', ' ', ':', '.'])
        .map(|part| part.parse::<i64>().ok());
    let mut next = || parts.next().flatten();
    let (year, month, day) = (next()?, next()?, next()?);
    let (hour, minute, second) = (next()?, next()?, next()?);
    // Years that start in March end with the leap day.
    let year = if month <= 2 { year - 1 } else { year };
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = year.div_euclid(400) * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year
        - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second)
}

/// The bytes of a name in an mtree list, where unusual ones are written as `\ooo`.
fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'\\')
            .then(|| bytes.get(at + 1..at + 4))
            .flatten()
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        out.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 4 } else { 1 };
    }
    std::ffi::OsString::from_vec(out)
        .to_string_lossy()
        .into_owned()
}

fn parse_mtree(text: &str) -> Listing {
    let mut listing = Listing::default();
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let mut words = line.split(' ');
        let Some(name) = words.next() else { continue };
        let words: Vec<&str> = words.collect();
        let value = |key: &str| words.iter().find_map(|w| w.strip_prefix(key));
        let name = unescape(name);
        listing.add(Item {
            path: name.strip_prefix("./").unwrap_or(&name).to_owned(),
            dir: value("type=") == Some("dir"),
            link: value("type=") == Some("link"),
            size: value("size=").and_then(|s| s.parse().ok()).unwrap_or(0),
            modified: value("time=")
                .and_then(|t| t.split('.').next()?.parse().ok())
                .unwrap_or(0),
            encrypted: false,
        });
    }
    listing
}

/// Tries the password on the smallest file that is locked with it.
pub(crate) fn check(archive: &Path, listing: &Listing, password: &Secret) -> Result<(), Problem> {
    let smallest = listing
        .items
        .values()
        .filter(|item| item.encrypted && !item.dir)
        .min_by_key(|item| item.size);
    let (Some(item), Some(program)) = (smallest, seven_zip()) else {
        return Ok(());
    };
    let mut job = seven(&program, Some(password));
    job.command
        .args(["t", "-bso0", "--"])
        .arg(full(archive))
        .arg(&item.path);
    let said = job.run()?;
    if said.ok {
        Ok(())
    } else {
        Err(problem(&said, Some(password)))
    }
}

/// Unpacks `names`, or everything when there are none, into the empty folder `into`, and gives the
/// number of links left out because they lead elsewhere. The progress is counted after `before`,
/// in the bytes of the archive.
///
/// `bsdtar` unpacks everything whatever the names, so the caller takes what it wants from `into`.
pub(crate) fn extract(
    archive: &Path,
    password: Option<&Secret>,
    names: &[String],
    into: &Path,
    progress: &Progress,
    before: u64,
) -> Result<usize, Problem> {
    let archive = &full(archive);
    if let Some(Type::Single(tool)) = kind(archive) {
        let mut job = Job::new(tool);
        job.command.arg("-dc");
        job.source = Some(File::open(archive)?);
        job.output = Some(File::create_new(into.join(stem(archive)))?);
        job.progress = Some((progress, before));
        let said = job.run()?;
        return if said.ok {
            Ok(0)
        } else {
            Err(problem(&said, None))
        };
    }
    let mut job = match reader(archive, password)? {
        Some(program) => {
            let listing = list(archive, password)?;
            if listing.unsafe_names || listing.through_link() {
                return Err(Problem::Failed(tr!(
                    "It holds files that would go outside the folder."
                )));
            }
            let mut job = seven(&program, password);
            let mut out = std::ffi::OsString::from("-o");
            out.push(into);
            // Links within the archive may point upwards; those that lead out are removed after.
            job.command.args(["x", "-bso0", "-snld20"]).arg(out);
            job.command.arg("--").arg(archive);
            // Some archives keep their names after `./`.
            for name in names {
                job.command.arg(name).arg(format!("./{name}"));
            }
            job
        }
        None => {
            let mut job = Job::new("bsdtar");
            job.command.arg("-xf").arg(archive).arg("-C").arg(into);
            job
        }
    };
    job.progress = Some((progress, before));
    let said = job.run()?;
    if !said.ok {
        return Err(match problem(&said, password) {
            Problem::Locked if seven_zip().is_none() => missing_7z(),
            other => other,
        });
    }
    let root = into.canonicalize()?;
    Ok(tame(&root, &root))
}

/// Whether the link at `path` stays in `root`, also by way of other links.
fn stays(root: &Path, path: &Path) -> bool {
    let Ok(target) = fs::read_link(path) else {
        return false;
    };
    let above = path.parent().unwrap_or(root);
    let mut depth = above
        .strip_prefix(root)
        .map_or(0, |p| p.components().count());
    for part in target.components() {
        match part {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir if depth > 0 => depth -= 1,
            _ => return false,
        }
    }
    path.canonicalize()
        .map_or(true, |real| real.starts_with(root))
}

/// Removes the links that lead out of `root`, and keeps shortcuts from starting unasked.
fn tame(root: &Path, dir: &Path) -> usize {
    let mut removed = 0;
    for child in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = child.path();
        let Ok(data) = path.symlink_metadata() else {
            continue;
        };
        if data.is_symlink() {
            if !stays(root, &path) && fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        } else if data.is_dir() {
            removed += tame(root, &path);
        } else if crate::apps::is_shortcut(&name_of(&path)) {
            let mode = data.permissions().mode() & !0o111;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(mode));
        }
    }
    removed
}

/// Where files go that are taken out to be opened or copied.
fn temp_root() -> PathBuf {
    if cfg!(test) {
        std::env::temp_dir().join(format!("tess-unpacked-{}", std::process::id()))
    } else {
        paths::cache().join("tessos/archives")
    }
}

/// Whether the file was itself taken out of an archive.
pub(crate) fn is_temp(path: &Path) -> bool {
    path.starts_with(temp_root())
}

/// Unpacks the entries `names` to a private place of their own and gives their paths there. With
/// a progress of its own, which can stop it.
pub(crate) fn unpack_temp(
    archive: &Path,
    names: &[String],
    password: Option<&Secret>,
    progress: &Progress,
) -> Result<Vec<PathBuf>, Problem> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let root = temp_root();
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let into = root.join(format!("{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&into);
    let mut private = fs::DirBuilder::new();
    private.recursive(true).mode(0o700).create(&into)?;
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700))?;
    let size = fs::metadata(archive).map_or(0, |m| m.len());
    progress.total.store(size.max(1), Ordering::Relaxed);
    let done = extract(archive, password, names, &into, progress, 0).and_then(|_| {
        // A name must not lead through a link to somewhere else.
        let real = into.canonicalize()?;
        let files: Vec<PathBuf> = names
            .iter()
            .map(|name| into.join(name))
            .filter(|file| {
                let above = file.parent().and_then(|p| p.canonicalize().ok());
                paths::exists(file) && above.is_some_and(|p| p.starts_with(&real))
            })
            .collect();
        if files.is_empty() {
            return Err(Problem::Failed(tr!("It couldn't be taken out.")));
        }
        Ok(files)
    });
    if done.is_err() {
        let _ = fs::remove_dir_all(&into);
    }
    done
}

/// Removes what windows that are gone took out, but not what is in `kept`, such as the files on the
/// clipboard.
pub(crate) fn sweep(kept: &[PathBuf]) {
    sweep_in(&temp_root(), kept);
}

fn sweep_in(root: &Path, kept: &[PathBuf]) {
    let mut alive = HashSet::from([std::process::id()]);
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let pid = name
            .to_str()
            .and_then(|n| n.split_once('-')?.0.parse().ok());
        let Some(pid) = pid else { continue };
        if !alive.contains(&pid) && Path::new(&format!("/proc/{pid}")).exists() {
            alive.insert(pid);
        }
        let path = entry.path();
        if !alive.contains(&pid) && !kept.iter().any(|k| k.starts_with(&path)) {
            let _ = fs::remove_dir_all(path);
        }
    }
}

/// Packs `from`, which are in `dir`, into `to` as a zip or 7z locked with `password`, with the names
/// hidden too in a 7z.
pub(crate) fn pack_locked(
    dir: &Path,
    from: &[PathBuf],
    to: &Path,
    password: &Secret,
    progress: &Progress,
) -> Result<(), Problem> {
    let program = seven_zip().ok_or_else(missing_7z)?;
    let zip = to.extension().is_some_and(|e| e == "zip");
    let mut job = seven(&program, Some(password));
    job.command.args(["a", "-bso0", "-snl", "-p"]);
    if zip {
        job.command.args(["-tzip", "-mem=AES256"]);
    } else {
        job.command.args(["-t7z", "-mhe=on"]);
    }
    job.command.arg("--").arg(full(to)).current_dir(dir);
    for path in from {
        job.command
            .arg(Path::new(".").join(path.strip_prefix(dir).unwrap_or(path)));
    }
    job.progress = Some((progress, 0));
    let said = job.run()?;
    if said.ok {
        Ok(())
    } else {
        Err(problem(&said, None))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ops::{self, Clash, Format, Op, Unpack};

    pub(crate) struct Dir(pub(crate) PathBuf);

    impl Dir {
        pub(crate) fn new(name: &str) -> Dir {
            let id = std::process::id();
            let dir = std::env::temp_dir().join(format!("tess-archive-{name}-{id}"));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("src/deep")).expect("folder");
            fs::write(dir.join("src/one.txt"), "one").expect("file");
            fs::write(dir.join("src/deep/t [w]o *.txt"), "two").expect("file");
            Dir(dir)
        }

        pub(crate) fn at(&self, path: &str) -> PathBuf {
            self.0.join(path)
        }

        fn read(&self, path: &str) -> String {
            fs::read_to_string(self.at(path)).unwrap_or_else(|_| format!("no {path}"))
        }

        /// Packs `src` into `name`, with a password when one is given.
        pub(crate) fn pack(&self, name: &str, password: Option<&str>) -> PathBuf {
            let done = ops::run(
                Op::Compress {
                    from: vec![self.at("src/one.txt"), self.at("src/deep")],
                    to: self.at(name),
                    password: password.map(|p| Secret(p.into())),
                },
                &Progress::default(),
            );
            assert!(done.failed.is_empty(), "{:?}", done.failed);
            self.at(name)
        }

        /// What is in the folder, for a test that nothing was left behind.
        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.0)
                .expect("list")
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Removes what was taken out, and the folder for it once no other test uses it.
    fn discard(taken: &Path) {
        let root = temp_root();
        let own = taken.ancestors().find(|p| p.parent() == Some(&root));
        let _ = fs::remove_dir_all(own.expect("it is below"));
        let _ = fs::remove_dir(root);
    }

    /// Removes what the test threw away from the trash it went to.
    fn empty_trash(dir: &Dir) {
        let real = dir.0.canonicalize().expect("folder");
        for item in crate::trash::list() {
            if item.origin.starts_with(&real) {
                crate::trash::erase(&item).expect("erased");
            }
        }
    }

    /// For tests that need `7z`, which say so when they are left out.
    #[allow(clippy::print_stderr)]
    pub(crate) fn no_7z() -> bool {
        let missing = seven_zip().is_none();
        if missing {
            eprintln!("skipped: 7z isn't installed");
        }
        missing
    }

    fn here(archive: PathBuf, password: Option<&str>) -> ops::Done {
        let unpack = Unpack {
            archive,
            password: password.map(|p| Secret(p.into())),
            to: None,
        };
        ops::run(
            Op::Extract(vec![unpack], Clash::KeepBoth),
            &Progress::default(),
        )
    }

    #[test]
    fn endings_say_how_to_read() {
        let of = |name: &str| (kind(Path::new(name)), stem(Path::new(name)));
        assert_eq!(of("a.TAR.gz"), (Some(Type::Tar), "a".into()));
        assert_eq!(of("a.tgz"), (Some(Type::Tar), "a".into()));
        assert_eq!(of("a.log.gz"), (Some(Type::Single("gzip")), "a.log".into()));
        assert_eq!(of("a.b.zip"), (Some(Type::Zip), "a.b".into()));
        assert_eq!(of("a.txt"), (None, "a".into()));
        assert_eq!(kind(Path::new(".zip")), None);
        assert!(browsable(Path::new("x.rar")) && !browsable(Path::new("x.xz")));
        assert_eq!(seconds("1970-01-01 00:00:00"), Some(0));
        assert_eq!(seconds("2024-03-01 12:00:05.5"), Some(1_709_294_405));
        assert_eq!(format!("{:?}", Secret("hunter2".into())), "…");
    }

    #[test]
    fn what_is_inside_is_listed() {
        let dir = Dir::new("list");
        for name in ["a.zip", "a.tar.gz", "a.7z"] {
            let listing = list(&dir.pack(name, None), None).expect(name);
            let top: Vec<&str> = listing.children("").map(|i| i.path.as_str()).collect();
            assert_eq!(top, ["deep", "one.txt"], "{name}");
            let deep: Vec<&Item> = listing.children("deep").collect();
            assert_eq!(deep[0].path, "deep/t [w]o *.txt", "{name}");
            assert_eq!(deep[0].size, 3, "{name}");
            assert!(deep[0].modified > 1_700_000_000, "{name}");
            assert!(!listing.locked() && !listing.unsafe_names);
        }
    }

    #[test]
    fn chosen_entries_are_taken_out() {
        let dir = Dir::new("take");
        for name in ["a.zip", "a.tar.gz"] {
            let archive = dir.pack(name, None);
            let names = ["deep".to_owned()];
            let taken = unpack_temp(&archive, &names, None, &Progress::default()).expect(name);
            assert_eq!(taken.len(), 1);
            let inside = taken[0].join("t [w]o *.txt");
            assert_eq!(fs::read_to_string(inside).expect(name), "two", "{name}");
            discard(&taken[0]);
            let names = ["deep/t [w]o *.txt".to_owned()];
            let taken = unpack_temp(&archive, &names, None, &Progress::default()).expect(name);
            assert_eq!(fs::read_to_string(&taken[0]).expect(name), "two", "{name}");
            discard(&taken[0]);
        }
    }

    #[test]
    fn tarballs_and_single_files_come_out_in_one_step() {
        let dir = Dir::new("tars");
        for ending in ["tar.gz", "tgz", "tar.xz", "tar.zst", "tar.bz2"] {
            let archive = dir.at(&format!("t.{ending}"));
            let packed = Command::new("bsdtar")
                .arg("-acf")
                .arg(&archive)
                .arg("-C")
                .arg(dir.at("src"))
                .args(["one.txt", "deep"])
                .status();
            assert!(packed.expect("bsdtar").success(), "{ending}");
            let done = here(archive.clone(), None);
            assert_eq!(done.made, [dir.at("t")], "{ending}: {:?}", done.failed);
            assert_eq!(dir.read("t/one.txt"), "one", "{ending}");
            fs::remove_dir_all(dir.at("t")).expect("clean up");
            fs::remove_file(archive).expect("clean up");
        }
        for (tool, ending) in [
            ("gzip", "gz"),
            ("xz", "xz"),
            ("zstd", "zst"),
            ("bzip2", "bz2"),
        ] {
            let archive = dir.at(&format!("notes.txt.{ending}"));
            let packed = Command::new(tool)
                .arg("-c")
                .arg(dir.at("src/one.txt"))
                .stdout(File::create(&archive).expect("file"))
                .status();
            assert!(packed.expect(tool).success());
            let done = here(archive.clone(), None);
            assert_eq!(
                done.made,
                [dir.at("notes.txt")],
                "{tool}: {:?}",
                done.failed
            );
            assert_eq!(dir.read("notes.txt"), "one", "{tool}");
            fs::remove_file(dir.at("notes.txt")).expect("clean up");
            fs::remove_file(archive).expect("clean up");
        }
        assert_eq!(dir.names(), ["src"]);
        fs::write(dir.at("bad.gz"), "no archive").expect("file");
        assert_eq!(here(dir.at("bad.gz"), None).failed.len(), 1);
        assert_eq!(dir.names(), ["bad.gz", "src"]);
    }

    #[test]
    fn passwords_open_and_a_wrong_one_leaves_nothing() {
        if no_7z() {
            return;
        }
        let dir = Dir::new("locked");
        let zip = dir.pack("aes.zip", Some("pa ss"));
        let seven = dir.pack("names.7z", Some("pa ss"));
        let right = Secret("pa ss".into());
        let wrong = Secret("nope".into());
        // A zip shows its names, a 7z doesn't.
        let listing = list(&zip, None).expect("names");
        assert!(listing.locked());
        assert_eq!(check(&zip, &listing, &wrong), Err(Problem::Wrong));
        assert_eq!(check(&zip, &listing, &right), Ok(()));
        assert_eq!(list(&seven, None).expect_err("hidden"), Problem::Locked);
        assert_eq!(
            list(&seven, Some(&wrong)).expect_err("hidden"),
            Problem::Wrong
        );
        assert!(list(&seven, Some(&right)).expect("names").locked());
        for archive in [zip, seven] {
            for password in [None, Some("nope")] {
                let done = here(archive.clone(), password);
                assert_eq!(done.failed.len(), 1, "{done:?}");
                assert_eq!(dir.names(), ["aes.zip", "names.7z", "src"]);
            }
            let done = here(archive, Some("pa ss"));
            assert!(done.failed.is_empty(), "{:?}", done.failed);
            assert_eq!(dir.read(&format!("{}/one.txt", stem(&done.made[0]))), "one");
            fs::remove_dir_all(&done.made[0]).expect("clean up");
        }
    }

    #[test]
    fn the_old_zip_lock_opens_too() {
        if no_7z() {
            return;
        }
        let dir = Dir::new("zipcrypto");
        let mut job = seven(&seven_zip().expect("7z"), Some(&Secret("old".into())));
        job.command
            .args(["a", "-bso0", "-p", "-tzip", "--"])
            .arg(dir.at("old.zip"))
            .current_dir(dir.at("src"))
            .arg("./one.txt");
        assert!(job.run().expect("7z").ok);
        let done = here(dir.at("old.zip"), Some("old"));
        assert_eq!(done.made, [dir.at("one.txt")], "{:?}", done.failed);
        assert_eq!(dir.read("one.txt"), "one");
    }

    /// A tar with one entry of each kind of trick, written by hand since `bsdtar` won't.
    fn evil_tar(to: &Path, outside: &Path) {
        let mut tar = Vec::new();
        let mut add = |name: &str, kind: u8, link: &str, data: &[u8]| {
            let mut head = [0u8; 512];
            let put = |head: &mut [u8; 512], at: usize, text: &[u8]| {
                head[at..at + text.len()].copy_from_slice(text);
            };
            put(&mut head, 0, name.as_bytes());
            put(&mut head, 100, b"0000644\0");
            put(&mut head, 108, b"0000000\0");
            put(&mut head, 116, b"0000000\0");
            put(&mut head, 124, format!("{:011o}\0", data.len()).as_bytes());
            put(&mut head, 136, b"00000000000\0");
            put(&mut head, 148, b"        ");
            head[156] = kind;
            put(&mut head, 157, link.as_bytes());
            put(&mut head, 257, b"ustar\x0000");
            let sum: u32 = head.iter().map(|b| u32::from(*b)).sum();
            put(&mut head, 148, format!("{sum:06o}\0 ").as_bytes());
            tar.extend_from_slice(&head);
            tar.extend_from_slice(data);
            tar.resize(tar.len().div_ceil(512) * 512, 0);
        };
        let outside = outside.display().to_string();
        add("../up.txt", b'0', "", b"bad");
        add(&format!("{outside}/absolute.txt"), b'0', "", b"bad");
        add("out", b'2', &outside, b"");
        add("out/through.txt", b'0', "", b"bad");
        add("here", b'2', ".", b"");
        add("climb", b'2', "here/..", b"");
        add("good.txt", b'0', "", b"good");
        tar.resize(tar.len() + 1024, 0);
        fs::write(to, tar).expect("tar");
    }

    #[test]
    fn a_malicious_archive_writes_nothing_outside() {
        let dir = Dir::new("evil");
        let outside = dir.at("outside");
        fs::create_dir_all(dir.at("work")).expect("folder");
        fs::create_dir_all(&outside).expect("folder");
        let archive = dir.at("work/evil.tar");
        evil_tar(&archive, &outside);
        let done = here(archive.clone(), None);
        assert!(!done.failed.is_empty());
        assert_eq!(fs::read_dir(&outside).expect("list").count(), 0);
        assert!(!dir.at("up.txt").exists() && !dir.at("work/up.txt").exists());
        let left: Vec<_> = fs::read_dir(dir.at("work"))
            .expect("list")
            .flatten()
            .collect();
        assert_eq!(left.len(), 1, "{left:?}");
        assert!(unpack_temp(&archive, &["good.txt".into()], None, &Progress::default()).is_err());
    }

    /// A zip of stored entries with whatever names, and links where the mode says so.
    fn evil_zip(to: &Path, entries: &[(&str, u32, &[u8])]) {
        let crc = |data: &[u8]| {
            !data.iter().fold(!0u32, |crc, byte| {
                (0..8).fold(crc ^ u32::from(*byte), |c, _| {
                    (c >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(c & 1))
                })
            })
        };
        let (mut zip, mut central) = (Vec::new(), Vec::new());
        for (name, mode, data) in entries {
            let mut same = Vec::new();
            // Version, flags, method, time and date, then CRC, sizes and name length.
            for field in [20u16, 0, 0, 0, 0x21] {
                same.extend_from_slice(&field.to_le_bytes());
            }
            for field in [crc(data), data.len() as u32, data.len() as u32] {
                same.extend_from_slice(&field.to_le_bytes());
            }
            same.extend_from_slice(&(name.len() as u16).to_le_bytes());
            same.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(b"PK\x01\x02");
            // Made on Unix, so that the mode counts.
            central.extend_from_slice(&0x0314u16.to_le_bytes());
            central.extend_from_slice(&same);
            central.extend_from_slice(&[0; 6]);
            central.extend_from_slice(&(mode << 16).to_le_bytes());
            central.extend_from_slice(&(zip.len() as u32).to_le_bytes());
            central.extend_from_slice(name.as_bytes());
            zip.extend_from_slice(b"PK\x03\x04");
            zip.extend_from_slice(&same);
            zip.extend_from_slice(name.as_bytes());
            zip.extend_from_slice(data);
        }
        let (at, size) = (zip.len() as u32, central.len() as u32);
        let count = (entries.len() as u16).to_le_bytes();
        zip.extend_from_slice(&central);
        zip.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        zip.extend_from_slice(&count);
        zip.extend_from_slice(&count);
        zip.extend_from_slice(&size.to_le_bytes());
        zip.extend_from_slice(&at.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        fs::write(to, zip).expect("zip");
    }

    #[test]
    fn a_malicious_zip_writes_nothing_outside() {
        let dir = Dir::new("evil-zip");
        let outside = dir.at("outside");
        fs::create_dir_all(dir.at("work")).expect("folder");
        fs::create_dir_all(&outside).expect("folder");
        let absolute = format!("{}/absolute.txt", outside.display());
        let target = outside.display().to_string();
        let tricks: [&[(&str, u32, &[u8])]; 3] = [
            &[("../up.txt", 0o100_644, b"bad")],
            &[(&absolute, 0o100_644, b"bad")],
            &[
                ("out", 0o120_777, target.as_bytes()),
                ("out/through.txt", 0o100_644, b"bad"),
            ],
        ];
        for (n, trick) in tricks.iter().enumerate() {
            let archive = dir.at(&format!("work/{n}.zip"));
            evil_zip(&archive, trick);
            let done = here(archive, None);
            assert_eq!(fs::read_dir(&outside).expect("list").count(), 0, "{n}");
            assert!(!dir.at("up.txt").exists(), "{n}: {done:?}");
            assert!(!dir.at("work/up.txt").exists(), "{n}: {done:?}");
        }
        // A link out on its own is left out, and the rest arrives.
        let archive = dir.at("work/link.zip");
        evil_zip(
            &archive,
            &[
                ("d/ok.txt", 0o100_644, b"ok"),
                ("d/away", 0o120_777, target.as_bytes()),
            ],
        );
        let done = here(archive, None);
        assert!(!paths::exists(&dir.at("work/d/away")), "{done:?}");
        assert_eq!(dir.read("work/d/ok.txt"), "ok", "{done:?}");
    }

    #[test]
    fn listings_show_what_would_go_outside() {
        let entry = |path: &str, attributes: &str| {
            format!("Path = {path}\nSize = 1\nAttributes = {attributes}\n\n")
        };
        let parse = |entries: &[String]| parse_7z(&format!("x\n----------\n{}", entries.concat()));
        let up = parse(&[entry("../a", " -rw-r--r--")]);
        assert!(up.unsafe_names && up.items.is_empty());
        assert!(parse(&[entry("/etc/a", " -rw-r--r--")]).unsafe_names);
        let through = parse(&[entry("l", " lrwxrwxrwx"), entry("l/a", " -rw-r--r--")]);
        assert!(through.through_link() && !through.unsafe_names);
        let fine = parse(&[entry("./d/l", " lrwxrwxrwx"), entry("./d/a", " -rw-r--r--")]);
        assert!(!fine.through_link());
        assert!(fine.items.contains_key("d") && fine.items.contains_key("d/a"));
    }

    #[test]
    fn links_that_lead_out_are_left_out() {
        let dir = Dir::new("links");
        let root = dir.at("src").canonicalize().expect("src");
        let link = |to: &str, name: &str| {
            std::os::unix::fs::symlink(to, root.join(name)).expect("link");
        };
        link("one.txt", "fine");
        link("../one.txt", "deep/back");
        link("/etc", "away");
        link("../..", "up");
        link(".", "here");
        link("here/..", "climb");
        assert_eq!(tame(&root, &root), 3);
        assert!(paths::exists(&root.join("fine")) && paths::exists(&root.join("deep/back")));
        for gone in ["away", "up", "climb"] {
            assert!(!paths::exists(&root.join(gone)), "{gone}");
        }
    }

    #[test]
    fn a_stopped_extraction_leaves_nothing() {
        let dir = Dir::new("stopped");
        let archive = dir.pack("a.zip", None);
        let progress = Progress::default();
        progress.stop.store(true, Ordering::Relaxed);
        let unpack = Unpack {
            archive,
            password: None,
            to: Some(dir.at("out")),
        };
        let done = ops::run(Op::Extract(vec![unpack], Clash::KeepBoth), &progress);
        assert!(done.stopped && done.failed.is_empty(), "{done:?}");
        assert_eq!(dir.names(), ["a.zip", "src"]);
    }

    #[test]
    fn extract_all_merges_as_chosen_and_is_undone() {
        let dir = Dir::new("merge");
        let archive = dir.pack("a.zip", None);
        fs::create_dir_all(dir.at("out/deep")).expect("folder");
        fs::write(dir.at("out/one.txt"), "mine").expect("file");
        let all = |clash| {
            let unpack = Unpack {
                archive: archive.clone(),
                password: None,
                to: Some(dir.at("out")),
            };
            let done = ops::run(Op::Extract(vec![unpack], clash), &Progress::default());
            assert!(done.failed.is_empty(), "{:?}", done.failed);
            done
        };
        all(Clash::Skip);
        assert_eq!(dir.read("out/one.txt"), "mine");
        let kept = all(Clash::KeepBoth);
        assert_eq!(dir.read("out/one (2).txt"), "one");
        ops::run(Op::Undo(kept.undo), &Progress::default());
        assert_eq!(dir.read("out/one (2).txt"), "no out/one (2).txt");
        let replaced = all(Clash::Replace);
        assert_eq!(dir.read("out/one.txt"), "one");
        assert_eq!(dir.read("out/deep/t [w]o *.txt"), "two");
        ops::run(Op::Undo(replaced.undo), &Progress::default());
        assert_eq!(
            dir.read("out/deep/t [w]o *.txt"),
            "no out/deep/t [w]o *.txt"
        );
        empty_trash(&dir);
        assert_eq!(dir.names(), ["a.zip", "out", "src"]);
    }

    #[test]
    fn old_files_taken_out_are_swept() {
        let dir = Dir::new("sweep");
        // No process has this number.
        for name in ["999999999-0", "999999999-1"] {
            fs::create_dir(dir.at(name)).expect("folder");
        }
        let own = format!("{}-0", std::process::id());
        fs::create_dir(dir.at(&own)).expect("folder");
        sweep_in(&dir.0, &[dir.at("999999999-1/file")]);
        let mut left = vec![own, "999999999-1".into(), "src".into()];
        left.sort();
        assert_eq!(dir.names(), left);
    }

    #[test]
    fn locked_packing_needs_a_zip_or_7z() {
        assert!(Format::Zip.locks() && Format::SevenZip.locks());
        assert!(!Format::TarGz.locks() && !Format::TarZst.locks());
    }
}
