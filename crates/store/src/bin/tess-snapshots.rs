//! `tess-snapshots`: lists the root snapshots and rolls the system back to one. Runs as root, from
//! the app store and Settings or by hand. See `docs/store/snapshots.md`.
//!
//! TessOS boots the subvolume `@` by name, so going back puts a writable copy of a snapshot in its
//! place. The kernel that partial encryption keeps on the EFI partition, or the signed image that
//! systemd-boot starts, goes back with it.

#![allow(clippy::print_stdout, clippy::print_stderr)]

use g1::cli::{Args, Commands};
use std::fs::File;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use tess_store::snapshots::{Listing, Packages, Snapshot, State, changes};

const SNAPSHOTS: &str = "/.snapshots";
/// The kernel and initramfs that partial encryption boots.
const EFI: &str = "/efi/tessos";
/// The signed image that systemd-boot starts, and the program that makes it.
const IMAGE: &str = "/efi/EFI/Linux/tessos.efi";
const IMAGE_BUILDER: &str = "/usr/bin/tess-boot";
const BOOT_CONFIG: &str = "etc/tessos/boot.conf";
/// The number of the snapshot that the initramfs of a signed image started.
const CHOSEN: &str = "/run/tessos-snapshot";
/// Where the whole filesystem is mounted while subvolumes are swapped.
const TOP: &str = "/run/tess-snapshots";
/// Made by a rollback and gone after the restart. A system started from a snapshot has no other sign
/// of one.
const DONE: &str = "/run/tess-snapshots.done";
const PACMAN: &str = "var/lib/pacman";
/// The new root while it is prepared, and for a moment the old one.
const NEXT: &str = "@rollback";
/// The start of the names of roots the system was rolled back from.
const OLD: &str = "@old-";

/// List the snapshots of the system and roll back to one.
#[derive(Args)]
struct Cli {
    #[command]
    command: Action,
}

#[derive(Commands)]
enum Action {
    /// Show the snapshots and what changed after each.
    List,
    /// Print the list for the apps.
    Report,
    /// Go back to a snapshot when the computer restarts.
    Rollback {
        #[arg(positional)]
        number: u32,
    },
    /// Remove what a rollback left behind.
    Clean,
}

/// One line of `/proc/self/mountinfo`.
struct Mount {
    /// The path in the filesystem that is mounted.
    root: String,
    kind: String,
    device: String,
}

/// What is mounted at `point`; the last one covers the others.
fn mount_at(mountinfo: &str, point: &str) -> Option<Mount> {
    mountinfo.lines().rev().find_map(|line| {
        let (left, right) = line.split_once(" - ")?;
        let left: Vec<&str> = left.split(' ').collect();
        let mut right = right.split(' ');
        (left.get(4) == Some(&point)).then_some(())?;
        Some(Mount {
            root: left.get(3)?.to_string(),
            kind: right.next()?.into(),
            device: right.next()?.into(),
        })
    })
}

/// The snapshot named in the kernel's `rootflags`.
fn booted(cmdline: &str) -> Option<u32> {
    let (_, rest) = cmdline.split_once("@snapshots/")?;
    rest.split('/').next()?.parse().ok()
}

fn state(mountinfo: &str, cmdline: &str) -> State {
    match (mount_at(mountinfo, "/"), booted(cmdline)) {
        (_, Some(number)) => State::Booted(number),
        (Some(root), None) if root.kind == "btrfs" && root.root != "/@" => State::Restart,
        _ => State::Normal,
    }
}

fn now_state() -> Result<State, String> {
    if Path::new(DONE).exists() {
        return Ok(State::Restart);
    }
    if let Ok(number) = std::fs::read_to_string(CHOSEN) {
        let number = number.trim().parse();
        return Ok(State::Booted(number.map_err(|_| "unknown snapshot")?));
    }
    Ok(state(
        &read("/proc/self/mountinfo")?,
        &read("/proc/cmdline")?,
    ))
}

fn read(path: impl AsRef<Path>) -> Result<String, String> {
    let path = path.as_ref();
    std::fs::read_to_string(path).map_err(|e| format!("can't read {}: {e}", path.display()))
}

/// Snapper's record of a snapshot.
#[derive(Debug, Default, PartialEq, Eq)]
struct Info {
    number: u32,
    /// UTC.
    date: String,
    description: String,
    /// The snapshot from before the transaction this one was taken after.
    pre: Option<u32>,
}

fn info(xml: &str) -> Option<Info> {
    let field = |name: &str| {
        let (_, rest) = xml.split_once(&format!("<{name}>"))?;
        let (text, _) = rest.split_once(&format!("</{name}>"))?;
        Some(
            text.trim()
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&quot;", "\"")
                .replace("&apos;", "'")
                .replace("&amp;", "&"),
        )
    };
    Some(Info {
        number: field("num")?.parse().ok()?,
        date: field("date")?,
        description: field("description").unwrap_or_default(),
        pre: field("pre_num").and_then(|n| n.parse().ok()),
    })
}

/// The installed packages of the system at `root`, from the folder names of pacman's database.
fn packages(root: &Path) -> Packages {
    let Ok(entries) = std::fs::read_dir(root.join(PACMAN).join("local")) else {
        return Packages::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let folder = entry.file_name().into_string().ok()?;
            let (rest, release) = folder.rsplit_once('-')?;
            let (name, version) = rest.rsplit_once('-')?;
            Some((name.to_string(), format!("{version}-{release}")))
        })
        .collect()
}

/// `dates` in the local time zone, without seconds.
fn local_times(dates: &[String]) -> Vec<String> {
    let convert = |date: &String| {
        let out = Command::new("/usr/bin/date")
            .args(["-d", &format!("{date} UTC"), "+%F %H:%M"])
            .output()
            .ok()
            .filter(|out| out.status.success())?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    dates
        .iter()
        .map(|date| convert(date).unwrap_or_else(|| date.clone()))
        .collect()
}

/// The states to go back to in `folder`, compared with the system at `root`. The snapshot after a
/// transaction says what the one before it was for, and is listed only without that one.
fn listing(folder: &Path, root: &Path, state: State) -> Result<Listing, String> {
    let entries =
        std::fs::read_dir(folder).map_err(|e| format!("can't list {}: {e}", folder.display()))?;
    let mut infos: Vec<Info> = entries
        .flatten()
        .filter(|entry| entry.path().join("snapshot").is_dir())
        .filter_map(|entry| info(&read(entry.path().join("info.xml")).ok()?))
        .collect();
    infos.sort_by_key(|info| std::cmp::Reverse(info.number));
    let dates: Vec<String> = infos.iter().map(|info| info.date.clone()).collect();
    let installed = |number: u32| packages(&folder.join(number.to_string()).join("snapshot"));
    let now = packages(root);
    let mut snapshots = Vec::new();
    for (info, date) in infos.iter().zip(local_times(&dates)) {
        let running = state == State::Booted(info.number);
        let paired = infos.iter().any(|other| info.pre == Some(other.number));
        if paired && !running {
            continue;
        }
        let then = infos.iter().find(|other| other.pre == Some(info.number));
        let own = installed(info.number);
        snapshots.push(Snapshot {
            number: info.number,
            date,
            description: info.description.clone(),
            then: then.map_or(Vec::new(), |post| changes(&own, &installed(post.number))),
            back: changes(&now, &own),
        });
    }
    Ok(Listing { state, snapshots })
}

/// Runs a program without its output, which only matters when it fails.
fn run(command: &[&str]) -> Result<(), String> {
    let out = Command::new(command[0])
        .args(&command[1..])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("can't run {}: {e}", command[0]))?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(format!("{} failed: {said}", command[0]))
}

/// The whole filesystem, mounted while this lives.
struct Top(PathBuf);

impl Top {
    fn mount() -> Result<Top, String> {
        let mounted = mount_at(&read("/proc/self/mountinfo")?, SNAPSHOTS)
            .filter(|m| m.kind == "btrfs" && m.root == "/@snapshots")
            .ok_or("this system doesn't have the subvolumes of TessOS")?;
        let made = std::fs::DirBuilder::new().mode(0o700).create(TOP);
        if let Err(e) = made
            && e.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(format!("can't create {TOP}: {e}"));
        }
        run(&[
            "/usr/bin/mount",
            "-t",
            "btrfs",
            "-o",
            "subvolid=5",
            &mounted.device,
            TOP,
        ])?;
        Ok(Top(TOP.into()))
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for Top {
    fn drop(&mut self) {
        if let Err(e) = run(&["/usr/bin/umount", TOP]) {
            eprintln!("tess-snapshots: {e}");
        }
        drop(std::fs::remove_dir(TOP));
    }
}

/// Only one of these changes subvolumes at a time.
fn lock() -> Result<File, String> {
    let file = File::create("/run/tess-snapshots.lock").map_err(|e| format!("can't lock: {e}"))?;
    file.try_lock()
        .map_err(|_| "another rollback is running".to_string())?;
    Ok(file)
}

/// Removes the roots of earlier rollbacks. One that holds subvolumes with content, such as the
/// containers of `systemd-machined`, stays. Returns whether there were any.
fn clean(top: &Top) -> bool {
    let entries = std::fs::read_dir(&top.0).into_iter().flatten().flatten();
    let names: Vec<String> = entries
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name == NEXT || name.starts_with(OLD))
        .collect();
    for name in &names {
        let root = top.0.join(name);
        // systemd makes these as subvolumes. Only empty ones go.
        for nested in ["var/lib/machines", "var/lib/portables", "var/tmp", "tmp"] {
            drop(std::fs::remove_dir(root.join(nested)));
        }
        if let Err(e) = run(&["/usr/bin/btrfs", "subvolume", "delete", &top.path(name)]) {
            eprintln!("tess-snapshots: {name} stays: {e}");
        }
    }
    !names.is_empty()
}

/// Keeps the root as it is now as a snapshot, which Snapper lists and cleans up like its own.
fn keep(top: &Top, description: &str) -> Result<(), String> {
    let folder = top.0.join("@snapshots");
    let numbers = std::fs::read_dir(&folder)
        .map_err(|e| format!("can't list {}: {e}", folder.display()))?
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok());
    let mut number = numbers.max().unwrap_or(0) + 1;
    // Snapper may take one at the same moment.
    let own = loop {
        let own = folder.join(number.to_string());
        match std::fs::create_dir(&own) {
            Ok(()) => break own,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => number += 1,
            Err(e) => return Err(format!("can't create {}: {e}", own.display())),
        }
    };
    let result = write_snapshot(top, &own, number, description);
    if result.is_err() {
        drop(std::fs::remove_file(own.join("info.xml")));
        drop(std::fs::remove_dir(&own));
    }
    result
}

fn write_snapshot(top: &Top, own: &Path, number: u32, description: &str) -> Result<(), String> {
    let out = Command::new("/usr/bin/date")
        .args(["-u", "+%F %T"])
        .output()
        .map_err(|e| format!("can't run date: {e}"))?;
    let date = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let info = own.join("info.xml");
    std::fs::write(&info, snapper_info(number, &date, description))
        .map_err(|e| format!("can't write {}: {e}", info.display()))?;
    run(&[
        "/usr/bin/btrfs",
        "subvolume",
        "snapshot",
        "-r",
        &top.path("@"),
        &own.join("snapshot").to_string_lossy(),
    ])
}

fn snapper_info(number: u32, date: &str, description: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?>\n<snapshot>\n  <type>single</type>\n  <num>{number}</num>\n  \
         <date>{date}</date>\n  <description>{description}</description>\n  \
         <cleanup>number</cleanup>\n  <userdata>\n    <key>important</key>\n    \
         <value>yes</value>\n  </userdata>\n</snapshot>\n"
    )
}

/// Copies the kernel files of `boot` beside the ones that partial encryption boots, and returns
/// what to rename them to. Nothing is there with the other encryption modes.
fn boot_files(efi: &Path, boot: &Path) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut files = Vec::new();
    let Ok(entries) = std::fs::read_dir(efi) else {
        return Ok(files);
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".new") || name.ends_with(".back") {
            continue;
        }
        let new = efi.join(format!("{name}.back"));
        std::fs::copy(boot.join(&name), &new)
            .and_then(|_| File::open(&new)?.sync_all())
            .map_err(|e| format!("can't copy {name} of the snapshot: {e}"))?;
        files.push((new, efi.join(name)));
    }
    Ok(files)
}

/// The files on the EFI partition that start the system at `root`, beside the ones in use, with what
/// to rename them to.
/// `old`, the boot config of a snapshot, with what `now` says about the TPM. The TPM's key is on the
/// disk itself, so going back doesn't change it.
fn with_tpm_of(old: &str, now: &str) -> String {
    let tpm = |line: &&str| line.starts_with("tpm=") || line.starts_with("sealed=");
    let lines = old.lines().filter(|line| !tpm(line));
    lines
        .chain(now.lines().filter(tpm))
        .map(|line| format!("{line}\n"))
        .collect()
}

fn keep_tpm(current: &Path, next: &Path) -> Result<(), String> {
    let to = next.join(BOOT_CONFIG);
    if !to.exists() || !current.join(BOOT_CONFIG).exists() {
        return Ok(());
    }
    let text = with_tpm_of(&read(&to)?, &read(current.join(BOOT_CONFIG))?);
    std::fs::write(&to, text).map_err(|e| format!("can't write {}: {e}", to.display()))
}

fn prepare_boot(root: &Path) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut files = boot_files(Path::new(EFI), &root.join("boot"))?;
    if Path::new(IMAGE).exists() && Path::new(IMAGE_BUILDER).exists() {
        let new = format!("{IMAGE}.back");
        run(&[
            IMAGE_BUILDER,
            "build",
            "--root",
            &root.to_string_lossy(),
            "--to",
            &new,
        ])?;
        files.push((new.into(), IMAGE.into()));
    }
    Ok(files)
}

fn remove_prepared() {
    remove_copies(Path::new(EFI));
    drop(std::fs::remove_file(format!("{IMAGE}.back")));
}

fn roll_back(number: u32) -> Result<(), String> {
    let _lock = lock()?;
    let state = now_state()?;
    if state == State::Restart {
        return Err("the system was rolled back already: restart first".into());
    }
    if state == State::Normal && Path::new("/").join(PACMAN).join("db.lck").exists() {
        return Err("packages are being changed: wait for that to finish".into());
    }
    let top = Top::mount()?;
    let from = top.0.join(format!("@snapshots/{number}/snapshot"));
    if !from.join(PACMAN).join("local").is_dir() || !from.join("boot/vmlinuz-linux").is_file() {
        return Err(format!("snapshot {number} holds no system to start"));
    }
    clean(&top);
    let next = top.0.join(NEXT);
    if next.exists() {
        std::fs::rename(&next, old_name(&top)).map_err(|e| format!("can't move {NEXT}: {e}"))?;
    }
    keep(&top, &format!("Before going back to snapshot {number}"))?;
    let next = top.path(NEXT);
    run(&[
        "/usr/bin/btrfs",
        "subvolume",
        "snapshot",
        &from.to_string_lossy(),
        &next,
    ])?;
    match switch(&top, &next) {
        Ok(()) => {
            finish(&top, &next);
            Ok(())
        }
        Err(failed) => {
            if failed.swapped {
                // The running system is where the copy was prepared.
                mark_done();
            } else {
                clean(&top);
            }
            Err(failed.message)
        }
    }
}

/// A free name for a root that is no longer used.
fn old_name(top: &Top) -> PathBuf {
    let mut names = (1..).map(|n| top.0.join(format!("{OLD}{n}")));
    names.find(|path| !path.exists()).expect("a free number")
}

/// Why a rollback failed.
#[derive(Debug)]
struct Failed {
    message: String,
    /// The roots stay exchanged: the copy is now `@` and what runs is where the copy was. Nothing
    /// there may be removed.
    swapped: bool,
}

impl From<String> for Failed {
    fn from(message: String) -> Failed {
        Failed {
            message,
            swapped: false,
        }
    }
}

/// Puts the prepared root in the place of `@`.
fn switch(top: &Top, next: &str) -> Result<(), Failed> {
    // A snapshot from the start of a transaction holds pacman's lock.
    let lock = Path::new(next).join(PACMAN).join("db.lck");
    match std::fs::remove_file(&lock) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(format!("can't remove {}: {e}", lock.display()).into());
        }
        _ => {}
    }
    let kept = keep_tpm(&top.0.join("@"), Path::new(next));
    let files = kept.and_then(|()| prepare_boot(Path::new(next)));
    let exchange = || {
        run(&[
            "/usr/bin/mv",
            "--exchange",
            "--no-target-directory",
            next,
            &top.path("@"),
        ])
    };
    let swapped = files.and_then(|files| exchange().map(|()| files));
    let files = match swapped {
        Ok(files) => files,
        Err(e) => {
            remove_prepared();
            return Err(e.into());
        }
    };
    place(&files, exchange, || {
        prepare_boot(&top.0.join("@"))?
            .iter()
            .try_for_each(|(new, file)| std::fs::rename(new, file))
            .map_err(|e| e.to_string())
    })
}

/// Renames the kernel files of the new root into place. The kernel has to fit the modules of the
/// root, so when that fails `exchange` brings the old root back and `restore` its kernel.
fn place(
    files: &[(PathBuf, PathBuf)],
    exchange: impl FnOnce() -> Result<(), String>,
    restore: impl FnOnce() -> Result<(), String>,
) -> Result<(), Failed> {
    for (new, file) in files {
        if let Err(e) = std::fs::rename(new, file) {
            let failed = format!("can't replace {}: {e}", file.display());
            exchange().map_err(|e| Failed {
                message: format!(
                    "{failed}, and the old system can't be put back: {e}. The next start uses the \
                     system you went back to; if it doesn't start, choose a snapshot in the boot menu"
                ),
                swapped: true,
            })?;
            restore().map_err(|e| format!("{failed}; can't restore the kernel: {e}"))?;
            return Err(failed.into());
        }
    }
    Ok(())
}

fn mark_done() {
    if let Err(e) = File::create(DONE) {
        eprintln!("tess-snapshots: can't create {DONE}: {e}");
    }
}

/// What follows a rollback that is made. Failing here does not undo it, so it is only said.
fn finish(top: &Top, next: &str) {
    // The system still runs on it until the restart.
    let old = std::fs::rename(next, old_name(top));
    mark_done();
    if let Err(e) = run(&["/usr/bin/sync"]) {
        eprintln!("tess-snapshots: rolled back, but {e}");
    }
    if let Err(e) = old {
        eprintln!("tess-snapshots: can't rename the old root: {e}");
    }
}

fn remove_copies(efi: &Path) {
    for entry in std::fs::read_dir(efi).into_iter().flatten().flatten() {
        if entry.path().extension().is_some_and(|e| e == "back") {
            drop(std::fs::remove_file(entry.path()));
        }
    }
}

fn show(listing: &Listing) {
    match listing.state {
        State::Normal => {}
        State::Restart => println!("Rolled back. Restart to use the system you went back to.\n"),
        State::Booted(number) => println!("Started from snapshot {number}.\n"),
    }
    for s in &listing.snapshots {
        println!("{:>5}  {}  {}", s.number, s.date, s.title());
    }
    if listing.snapshots.is_empty() {
        println!("No snapshots. One is taken each time packages change.");
    } else {
        println!("\nGo back to one with: sudo tess-snapshots rollback <number>");
    }
}

fn act(action: Action) -> Result<(), String> {
    let uid = std::fs::metadata("/proc/self")
        .map_err(|e| e.to_string())?
        .uid();
    if uid != 0 {
        return Err("run it with sudo".into());
    }
    let list = || listing(Path::new(SNAPSHOTS), Path::new("/"), now_state()?);
    match action {
        Action::List => show(&list()?),
        Action::Report => print!("{}", list()?.text()),
        Action::Rollback { number } => {
            roll_back(number)?;
            println!("Rolled back to snapshot {number}. Restart to use it.");
        }
        Action::Clean => {
            let _lock = lock()?;
            // The old root is in use until the restart.
            // The system from before the rollback is a snapshot now, whose kernel may need an image.
            if now_state()? != State::Restart && clean(&Top::mount()?) && Path::new(IMAGE).exists()
            {
                run(&[IMAGE_BUILDER, "build"])?;
            }
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match act(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tess-snapshots: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUNTS: &str = "\
22 1 0:20 / /proc rw,nosuid - proc proc rw
28 1 0:25 /@ / rw,noatime shared:1 - btrfs /dev/mapper/root rw,subvol=/@
40 28 0:25 /@snapshots /.snapshots rw,noatime shared:9 - btrfs /dev/mapper/root rw,subvol=/@snapshots
";

    #[test]
    fn the_state_follows_from_what_is_mounted() {
        let snapshots = mount_at(MOUNTS, SNAPSHOTS).expect("mounted");
        assert_eq!(snapshots.device, "/dev/mapper/root");
        assert_eq!(snapshots.root, "/@snapshots");
        assert_eq!(state(MOUNTS, "rootflags=subvol=@ rw"), State::Normal);
        let moved = MOUNTS.replace("/@ / ", "/@old-1 / ");
        assert_eq!(state(&moved, "rootflags=subvol=@ rw"), State::Restart);
        let overlay = "28 1 0:30 / / rw - overlay overlay rw\n";
        assert_eq!(
            state(overlay, "rootflags=subvol=\"@snapshots/12/snapshot\" quiet"),
            State::Booted(12)
        );
    }

    #[test]
    fn our_records_read_like_those_of_snapper() {
        let xml = snapper_info(7, "2026-12-22 13:00:00", "Before going back");
        let read = info(&xml).expect("a record");
        assert_eq!((read.number, read.pre), (7, None));
        assert_eq!(read.date, "2026-12-22 13:00:00");
        let post = "<snapshot><type>post</type><num>3</num><date>2026-12-22 13:00:00</date>\
                    <pre_num>2</pre_num><description>a &amp;&lt; b</description></snapshot>";
        let read = info(post).expect("a record");
        assert_eq!(read.pre, Some(2));
        assert_eq!(read.description, "a &< b");
    }

    #[test]
    fn a_transaction_is_one_entry_with_what_it_did() {
        let base = std::env::temp_dir().join(format!("tess-snapshots-{}", std::process::id()));
        let make = |root: &Path, packages: &[&str]| {
            for package in packages {
                std::fs::create_dir_all(root.join(PACMAN).join("local").join(package))
                    .expect("a package");
            }
        };
        let folder = base.join("snapshots");
        for (number, pre, packages) in [
            (1, "", &["gtk4-1:4.1-2"][..]),
            (2, "<pre_num>1</pre_num>", &["gtk4-1:4.2-1"][..]),
        ] {
            let own = folder.join(number.to_string());
            make(&own.join("snapshot"), packages);
            let xml = format!("<num>{number}</num><date>2026-12-22 13:00:00</date>{pre}");
            std::fs::write(own.join("info.xml"), xml).expect("a record");
        }
        make(&base.join("root"), &["gtk4-1:4.2-1", "yay-bin-12.0-1"]);

        let list = |state| listing(&folder, &base.join("root"), state).expect("a list");
        let one = list(State::Normal).snapshots;
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].title(), "Before updating gtk4");
        assert_eq!(one[0].then[0].to, "1:4.2-1");
        let back: Vec<&str> = one[0].back.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(back, ["gtk4", "yay-bin"]);
        // The one that is running is always there.
        assert_eq!(list(State::Booted(2)).snapshots.len(), 2);
        std::fs::remove_dir_all(&base).expect("clean");
    }

    #[test]
    fn going_back_keeps_the_choice_for_the_tpm() {
        let old = "options=a b=c\nluks=1\ntpm=on\nsealed=no\n";
        let now = "options=x\nluks=1\ntpm=pin\nsealed=yes\n";
        let kept = with_tpm_of(old, now);
        assert_eq!(kept, "options=a b=c\nluks=1\ntpm=pin\nsealed=yes\n");
    }

    #[test]
    fn a_swap_that_stands_is_said_to() {
        let base = std::env::temp_dir().join(format!("tess-place-{}", std::process::id()));
        std::fs::create_dir_all(&base).expect("a folder");
        let missing = [(base.join("none.back"), base.join("vmlinuz-linux"))];
        let done = || Ok(());
        let fails = || Err("busy".to_string());
        assert!(place(&[], fails, fails).is_ok());
        let swapped = |result: Result<(), Failed>| result.expect_err("no kernel").swapped;
        // Exchanged back: the prepared copy is not in use.
        assert!(!swapped(place(&missing, done, done)));
        assert!(!swapped(place(&missing, done, fails)));
        // Exchanging back failed: what runs is where the copy was.
        assert!(swapped(place(&missing, fails, done)));
        std::fs::remove_dir_all(&base).expect("clean");
    }

    #[test]
    fn boot_files_are_copied_beside_the_ones_in_use() {
        let base = std::env::temp_dir().join(format!("tess-boot-{}", std::process::id()));
        let (efi, boot) = (base.join("efi"), base.join("boot"));
        for folder in [&efi, &boot] {
            std::fs::create_dir_all(folder).expect("a folder");
        }
        std::fs::write(efi.join("vmlinuz-linux"), "new").expect("a kernel");
        assert!(boot_files(&efi, &boot).is_err(), "the snapshot has none");
        std::fs::write(boot.join("vmlinuz-linux"), "old").expect("a kernel");
        let files = boot_files(&efi, &boot).expect("copied");
        assert_eq!(files.len(), 1);
        assert_eq!(read(&files[0].0).expect("the copy"), "old");
        assert_eq!(read(&files[0].1).expect("the one in use"), "new");
        remove_copies(&efi);
        assert!(!files[0].0.exists() && files[0].1.exists());
        assert!(boot_files(&base.join("none"), &boot).is_ok_and(|f| f.is_empty()));
        std::fs::remove_dir_all(&base).expect("clean");
    }
}
