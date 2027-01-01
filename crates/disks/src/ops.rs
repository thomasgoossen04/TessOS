//! The changes to drives, through udisks. Each looks at the drive again right before it starts and
//! refuses when that isn't the one the owner chose, or when the system needs it.

use std::time::Duration;

use g1::dbus::{Connection, Value};
use g1::uic::tr;
use tess_disks::udisks::{self, Objects, call, options};

use crate::model::{self, Disk, Holds, MIB, Real, Volume};

/// The file systems on offer, with what udisks and people call them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fs {
    Btrfs,
    Ext4,
    Exfat,
    Ntfs,
    Fat,
}

impl Fs {
    pub(crate) const ALL: [Fs; 5] = [Fs::Btrfs, Fs::Ext4, Fs::Exfat, Fs::Ntfs, Fs::Fat];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Fs::Btrfs => "btrfs",
            Fs::Ext4 => "ext4",
            Fs::Exfat => "exFAT",
            Fs::Ntfs => "NTFS",
            Fs::Fat => "FAT32",
        }
    }

    pub(crate) fn hint(self) -> String {
        match self {
            Fs::Btrfs => tr!("For Linux. Notices damaged files, as on the system drive."),
            Fs::Ext4 => tr!("For Linux. Simple and proven."),
            Fs::Exfat => tr!("For sticks and cards. Works on Windows, macOS, cameras and TVs."),
            Fs::Ntfs => tr!("For drives that Windows uses too."),
            Fs::Fat => tr!("For old devices. No file can be larger than 4 GB."),
        }
    }

    fn id(self) -> &'static str {
        match self {
            Fs::Btrfs => "btrfs",
            Fs::Ext4 => "ext4",
            Fs::Exfat => "exfat",
            Fs::Ntfs => "ntfs",
            Fs::Fat => "vfat",
        }
    }

    /// The smallest partition it fits on.
    pub(crate) fn least(self) -> u64 {
        match self {
            Fs::Btrfs => 128 * MIB,
            Fs::Fat => 40 * MIB,
            _ => 16 * MIB,
        }
    }

    fn of(id: &str) -> Option<Fs> {
        Fs::ALL.into_iter().find(|fs| fs.id() == id)
    }
}

/// Why a file system can't have this name.
pub(crate) fn label_problem(fs: &str, label: &str) -> Option<String> {
    let (most, length) = match Fs::of(fs) {
        Some(Fs::Fat) => (11, label.chars().count()),
        Some(Fs::Exfat) => (15, label.encode_utf16().count()),
        Some(Fs::Ntfs) => (32, label.encode_utf16().count()),
        Some(Fs::Ext4) => (16, label.len()),
        _ => (255, label.len()),
    };
    if length > most {
        return Some(tr!("The name can have {most} characters.", most = most));
    }
    let forbidden = |c: char| c.is_control() || "/\\\"*:<>?|".contains(c);
    if label.contains(forbidden) || fs == "vfat" && !label.is_ascii() {
        return Some(tr!("The name has a character that isn't allowed."));
    }
    None
}

/// What a new volume is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Format {
    pub fs: Fs,
    pub label: String,
    pub passphrase: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NewTable {
    Gpt,
    Dos,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Op {
    Mount(Volume),
    Unmount(Volume),
    Unlock(Volume, String),
    Lock(Volume),
    Swap(Volume, bool),
    Label(Volume, String),
    Check(Volume),
    Repair(Volume),
    Passphrase {
        volume: Volume,
        old: String,
        new: String,
    },
    /// Whether it is mounted each time the computer starts.
    AtStart(Volume, bool),
    Create {
        disk: Disk,
        offset: u64,
        size: u64,
        format: Format,
    },
    Format(Disk, Volume, Format),
    Delete(Disk, Volume),
    Resize {
        disk: Disk,
        volume: Volume,
        size: u64,
        passphrase: String,
    },
    /// A new partition table, with one volume over the whole drive if there is a format.
    Erase(Disk, NewTable, Option<Format>),
    Eject(Disk),
}

impl Op {
    /// What it is doing, while it runs.
    pub(crate) fn doing(&self) -> String {
        match self {
            Op::Mount(v) => tr!("Mounting {name}…", name = v.name()),
            Op::Unmount(v) => tr!("Unmounting {name}…", name = v.name()),
            Op::Unlock(v, _) => tr!("Unlocking {name}…", name = v.name()),
            Op::Lock(v) => tr!("Locking {name}…", name = v.name()),
            Op::Swap(v, _) => tr!("Switching {name}…", name = v.name()),
            Op::Label(v, _) => tr!("Renaming {name}…", name = v.name()),
            Op::Check(v) => tr!("Checking {name}…", name = v.name()),
            Op::Repair(v) => tr!("Repairing {name}…", name = v.name()),
            Op::Passphrase { volume, .. } => {
                tr!("Changing the passphrase of {name}…", name = volume.name())
            }
            Op::AtStart(v, _) => tr!("Changing when {name} is mounted…", name = v.name()),
            Op::Create { disk, .. } => tr!("Making a partition on {name}…", name = disk.name),
            Op::Format(_, v, _) => tr!("Formatting {name}…", name = v.name()),
            Op::Delete(_, v) => tr!("Deleting {name}…", name = v.name()),
            Op::Resize { volume, .. } => {
                tr!(
                    "Resizing {name}. Don't turn the computer off…",
                    name = volume.name()
                )
            }
            Op::Erase(disk, ..) => tr!("Erasing {name}…", name = disk.name),
            Op::Eject(disk) => tr!("Ejecting {name}…", name = disk.name),
        }
    }
}

fn s(text: &str) -> Value {
    Value::String(text.into())
}

fn none() -> Value {
    options(Vec::new())
}

fn objects() -> Result<Objects, String> {
    let mut bus = Connection::system().map_err(|e| e.to_string())?;
    udisks::read(&mut bus).map_err(|e| e.to_string())
}

fn disks() -> Result<Vec<Disk>, String> {
    Ok(model::disks(&objects()?, &Real))
}

fn changed() -> String {
    tr!("The drive has changed. Look at it again and retry.")
}

/// The drive as it is now, if it still is the one that was `seen`.
fn current_disk(seen: &Disk) -> Result<Disk, String> {
    disks()?
        .into_iter()
        .find(|d| {
            d.object == seen.object
                && d.drive == seen.drive
                && d.size == seen.size
                && d.table == seen.table
        })
        .ok_or_else(changed)
}

/// The volume as it is now, if it still is the one that was `seen`.
fn current(seen: &Volume) -> Result<Volume, String> {
    let disks = disks()?;
    let mut volumes = disks.iter().flat_map(Disk::volumes);
    volumes.find(|v| v.same(seen)).cloned().ok_or_else(changed)
}

/// The volume as it is now, if it may be taken away from the system.
fn free_to_change(seen: &Volume) -> Result<Volume, String> {
    let now = current(seen)?;
    if now.protected.is_empty() {
        Ok(now)
    } else {
        Err(now.protected)
    }
}

fn mount(object: &str) -> Result<String, String> {
    match call(object, "Filesystem", "Mount", &[none()])?.as_slice() {
        [Value::String(path)] => Ok(path.clone()),
        _ => Err(tr!("udisks gave no folder.")),
    }
}

/// udisks finds what is in a new or opened volume a moment after it is there.
fn mount_soon(object: &str) -> Result<String, String> {
    soon(|| mount(object))
}

fn soon<T>(mut job: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    let mut result = job();
    for _ in 0..30 {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
        result = job();
    }
    result
}

/// Unmounts every place it is mounted at.
fn unmount(volume: &Volume) -> Result<(), String> {
    for _ in &volume.mounts {
        call(&volume.object, "Filesystem", "Unmount", &[none()])?;
    }
    Ok(())
}

/// Unmounts it and closes an encrypted one, so that nothing uses it.
fn release(volume: &Volume) -> Result<(), String> {
    if let Some(inner) = &volume.inner {
        release(inner)?;
        call(&volume.object, "Encrypted", "Lock", &[none()])?;
    }
    unmount(volume)
}

/// Runs `job` while the volume isn't mounted, and mounts it again.
fn offline<T>(volume: &Volume, job: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let content = volume.content();
    if content.mounts.is_empty() {
        return job();
    }
    if !volume.protected.is_empty() {
        return Err(volume.protected.clone());
    }
    unmount(content)?;
    let done = job();
    let back = mount_soon(&content.object);
    done.and_then(|done| back.map(|_| done))
}

fn format_options(format: &Format) -> Vec<(&'static str, Value)> {
    let mut all = vec![
        ("take-ownership", Value::Bool(true)),
        ("update-partition-type", Value::Bool(true)),
    ];
    if !format.label.is_empty() {
        let label = if format.fs == Fs::Fat {
            format.label.to_uppercase()
        } else {
            format.label.clone()
        };
        all.push(("label", s(&label)));
    }
    if let Some(passphrase) = &format.passphrase {
        all.push(("encrypt.passphrase", s(passphrase)));
        all.push(("encrypt.type", s("luks2")));
    }
    all
}

/// Makes a partition with a file system and mounts it. A size of 0 takes all the space there is.
fn create(table: &str, offset: u64, size: u64, format: &Format) -> Result<String, String> {
    let body = [
        Value::U64(offset),
        Value::U64(size),
        s(""),
        s(""),
        none(),
        s(format.fs.id()),
        options(format_options(format)),
    ];
    let reply = call(table, "PartitionTable", "CreatePartitionAndFormat", &body)?;
    let [Value::Path(made)] = reply.as_slice() else {
        return Err(tr!("udisks gave no partition."));
    };
    Ok(match show(made) {
        Ok(at) => tr!("It is ready at {at}.", at = at),
        // The volume is there, and the owner can mount it.
        Err(_) => tr!("It is ready."),
    })
}

/// Mounts a new volume, or what is in it when it is encrypted.
fn show(object: &str) -> Result<String, String> {
    let inside = soon(|| {
        let all = objects()?;
        let made = all.get(object).ok_or_else(|| tr!("It isn't there."))?;
        if !made.contains_key("Encrypted") {
            return Ok(object.to_owned());
        }
        all.iter()
            .find(|(_, o)| {
                o.get("Block")
                    .is_some_and(|b| udisks::string(b, "CryptoBackingDevice") == object)
            })
            .map(|(path, _)| path.clone())
            .ok_or_else(|| tr!("It is locked."))
    })?;
    mount_soon(&inside)
}

/// How a file system can be resized: bits of libblockdev's `BDFSResizeFlags`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Modes(pub(crate) u64);

impl Modes {
    /// Whether it has to be mounted for this, or `None` when it can't be done.
    pub(crate) fn mounted(self, grow: bool, now: bool) -> Option<bool> {
        let (offline, online) = if grow { (4, 16) } else { (2, 8) };
        let can = |mounted: bool| self.0 & if mounted { online } else { offline } != 0;
        [now, !now].into_iter().find(|state| can(*state))
    }
}

fn modes(fs: &str) -> Result<Modes, String> {
    let manager = "/org/freedesktop/UDisks2/Manager";
    let cannot = || tr!("{fs} can't be resized.", fs = fs);
    let reply = call(manager, "Manager", "CanResize", &[s(fs)]).map_err(|_| cannot())?;
    match reply.as_slice() {
        [Value::Struct(can)] => match can.as_slice() {
            [Value::Bool(true), Value::U64(modes), _] => Ok(Modes(*modes)),
            [_, _, Value::String(tool)] if !tool.is_empty() => Err(tr!(
                "Resizing {fs} needs the program {tool}.",
                fs = fs,
                tool = tool
            )),
            _ => Err(cannot()),
        },
        _ => Err(cannot()),
    }
}

/// Whether the file systems of this kind can be made larger or smaller at all.
pub(crate) fn resizable(volume: &Volume) -> bool {
    let content = volume.content();
    content.holds == Holds::Files
        && matches!(
            content.fs.as_str(),
            "ext2" | "ext3" | "ext4" | "btrfs" | "xfs" | "ntfs" | "vfat" | "f2fs"
        )
        && !volume.locked()
}

/// XFS and F2FS only grow.
pub(crate) fn shrinkable(volume: &Volume) -> bool {
    resizable(volume)
        && volume.protected.is_empty()
        && !matches!(volume.content().fs.as_str(), "xfs" | "f2fs")
}

/// Resizes a partition with what is in it. Growing goes from the outside in, and shrinking from the
/// inside out, so that nothing is ever cut off.
fn resize(volume: &Volume, size: u64, passphrase: &str) -> Result<(), String> {
    let grow = size > volume.size;
    let content = volume.content();
    let now = !content.mounts.is_empty();
    let mounted = modes(&content.fs)?
        .mounted(grow, now)
        .ok_or_else(|| tr!("{fs} can only grow.", fs = content.fs))?;
    // Linux only mounts an NTFS that Windows left in order, so this keeps one that is damaged or
    // hibernated as it is.
    if content.fs == "ntfs" && !now {
        mount(&content.object).map_err(|_| {
            tr!("Windows has to check this drive first. Start Windows, and shut it down fully.")
        })?;
        call(&content.object, "Filesystem", "Unmount", &[none()])?;
    }
    if mounted != now {
        if mounted {
            mount(&content.object)?;
        } else if volume.protected.is_empty() {
            unmount(content)?;
        } else {
            return Err(volume.protected.clone());
        }
    }
    let done = resize_steps(volume, size, passphrase, grow, mounted);
    // It is left as it was found, also when the change failed.
    if mounted && !now {
        drop(call(&content.object, "Filesystem", "Unmount", &[none()]));
    } else if now && !mounted {
        let back = mount_soon(&content.object).map(drop);
        return done.and(back);
    }
    done
}

fn resize_steps(
    volume: &Volume,
    size: u64,
    passphrase: &str,
    grow: bool,
    mounted: bool,
) -> Result<(), String> {
    let content = volume.content();
    let files = |size: u64| {
        let body = [Value::U64(size), none()];
        call(&content.object, "Filesystem", "Resize", &body).map(drop)
    };
    let crypt = |size: u64| {
        if volume.inner.is_none() {
            return Ok(());
        }
        let body = [
            Value::U64(size),
            options(vec![("passphrase", s(passphrase))]),
        ];
        call(&volume.object, "Encrypted", "Resize", &body).map(drop)
    };
    let partition = |size: u64| {
        let body = [Value::U64(size), none()];
        call(&volume.object, "Partition", "Resize", &body).map(drop)
    };
    // The tools of ext want a check right before they move anything. Those of NTFS mark it for a check
    // by Windows after each change, and Linux doesn't mount it until that mark is gone. Those of FAT
    // leave the name out of the boot sector.
    let ntfs = content.fs == "ntfs";
    let tidy = ntfs || content.fs == "vfat";
    let ready = || {
        if tidy || !mounted && content.fs.starts_with("ext") {
            call(&content.object, "Filesystem", "Repair", &[none()])?;
        }
        Ok::<(), String>(())
    };
    ready()?;
    if grow {
        partition(size)?;
        crypt(0)?;
        files(0)?;
    } else {
        // The partition may end up slightly smaller to be aligned, so what is in it goes a little
        // further and then fills it again.
        let inside = size.saturating_sub(volume.overhead + 4 * MIB) / MIB * MIB;
        files(inside)?;
        crypt(inside + 2 * MIB)?;
        partition(size)?;
        crypt(0)?;
        if !ntfs {
            files(0)?;
        }
    }
    if tidy { ready() } else { Ok(()) }
}

/// The folder of `/mnt` that `fstab` doesn't use for another volume: after the volume's name, with
/// part of its id when another has that name.
fn free_folder(volume: &Volume, fstab: &str) -> String {
    let own = format!("UUID={}", volume.uuid);
    let taken: Vec<&str> = fstab
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let (source, dir) = (fields.next()?, fields.next()?);
            (!source.starts_with('#') && source != own).then(|| dir.trim_end_matches('/'))
        })
        .collect();
    let free = |folder: &str| !taken.contains(&format!("/mnt/{folder}").as_str());
    // Not in the owner's language, as the folder stays.
    let safe: String = volume
        .own_name()
        .unwrap_or("Volume")
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let name = match safe.trim_matches('-') {
        "" => volume.uuid.as_str(),
        name => name,
    };
    if free(name) {
        return name.to_owned();
    }
    let short: String = volume.uuid.chars().take(8).collect();
    [short.trim_end_matches('-'), volume.uuid.as_str()]
        .iter()
        .map(|id| format!("{name}-{id}"))
        .chain((2..).map(|n| format!("{name}-{}-{n}", volume.uuid)))
        .find(|folder| free(folder))
        .expect("a free folder")
}

/// The `fstab` line that mounts a volume at each start, in a folder that `fstab`, the lines there
/// are, leaves free. `nofail` lets the computer start without it.
fn fstab_line(volume: &Volume, fstab: &str) -> Value {
    let path = |text: String| Value::Bytes([text.as_bytes(), b"\0"].concat());
    let folder = free_folder(volume, fstab);
    // A file system without owners belongs to the person who set this up.
    let options_text = if matches!(volume.fs.as_str(), "vfat" | "exfat" | "ntfs") {
        let id = std::os::unix::fs::MetadataExt::uid;
        let owner = std::fs::metadata("/proc/self").map_or(1000, |m| id(&m));
        format!("defaults,nofail,uid={owner},gid={owner}")
    } else {
        "defaults,nofail".to_owned()
    };
    let fields = options(vec![
        ("fsname", path(format!("UUID={}", volume.uuid))),
        ("dir", path(format!("/mnt/{folder}"))),
        ("type", path("auto".into())),
        ("opts", path(options_text)),
        ("freq", Value::I32(0)),
        ("passno", Value::I32(0)),
    ]);
    Value::Struct(vec![s("fstab"), fields])
}

fn at_start(volume: &Volume, on: bool) -> Result<String, String> {
    if on {
        if volume.uuid.is_empty() {
            return Err(tr!("It has no id to find it by at the next start."));
        }
        let was = !volume.mounts.is_empty();
        // Drives that aren't plugged in have their lines there too.
        let fstab = std::fs::read_to_string("/etc/fstab")
            .map_err(|e| tr!("Can't read /etc/fstab: {e}", e = e))?;
        let body = [fstab_line(volume, &fstab), none()];
        call(&volume.object, "Block", "AddConfigurationItem", &body)?;
        // Mounted in its new place right away, if nothing uses the old one.
        if was && unmount(volume).is_err() {
            return Ok(tr!("It is mounted at each start from the next one on."));
        }
        let at = mount_soon(&volume.object)?;
        return Ok(tr!("It is mounted at {at} now and at each start.", at = at));
    }
    for line in &volume.configured {
        let body = [line.clone(), none()];
        call(&volume.object, "Block", "RemoveConfigurationItem", &body)?;
    }
    Ok(tr!("It is no longer mounted when the computer starts."))
}

fn erase(disk: &Disk, table: NewTable, format: Option<&Format>) -> Result<String, String> {
    let now = current_disk(disk)?;
    if let Some(volume) = now.volumes().find(|v| !v.protected.is_empty()) {
        return Err(volume.protected.clone());
    }
    for volume in now.volumes() {
        release(volume)?;
    }
    let kind = match table {
        NewTable::Gpt => "gpt",
        NewTable::Dos => "dos",
    };
    let tear_down = options(vec![("tear-down", Value::Bool(true))]);
    call(&now.object, "Block", "Format", &[s(kind), tear_down])?;
    let Some(format) = format else {
        return Ok(tr!("{name} is empty.", name = now.name));
    };
    soon(|| {
        let all = objects()?;
        let ready = all
            .get(&now.object)
            .is_some_and(|o| o.contains_key("PartitionTable"));
        ready
            .then_some(())
            .ok_or_else(|| tr!("The new partition table didn't appear."))
    })?;
    create(&now.object, MIB, 0, format)
}

fn eject(disk: &Disk) -> Result<String, String> {
    let now = current_disk(disk)?;
    if let Some(volume) = now.volumes().find(|v| !v.protected.is_empty()) {
        return Err(volume.protected.clone());
    }
    for volume in now.volumes() {
        release(volume)?;
    }
    // It is safe to pull out by now, so a drive that refuses these is no failure.
    if now.ejectable {
        drop(call(&now.drive, "Drive", "Eject", &[none()]));
    }
    if now.can_power_off {
        drop(call(&now.drive, "Drive", "PowerOff", &[none()]));
    }
    Ok(tr!("You can unplug {name} now.", name = now.name))
}

/// Does it, and says what came of it.
pub(crate) fn run(op: Op) -> Result<String, String> {
    match op {
        Op::Mount(volume) => {
            let now = current(&volume)?;
            mount(&now.content().object).map(|at| tr!("It is mounted at {at}.", at = at))
        }
        Op::Unmount(volume) => {
            let now = free_to_change(&volume)?;
            unmount(now.content())?;
            Ok(tr!("{name} is unmounted.", name = now.name()))
        }
        Op::Unlock(volume, passphrase) => {
            let body = [s(&passphrase), none()];
            match call(&current(&volume)?.object, "Encrypted", "Unlock", &body)?.as_slice() {
                [Value::Path(inside)] => Ok(match mount_soon(inside) {
                    Ok(at) => tr!("It is open at {at}.", at = at),
                    Err(_) => tr!("It is unlocked."),
                }),
                _ => Err(tr!("udisks gave no volume.")),
            }
        }
        Op::Lock(volume) => {
            let now = free_to_change(&volume)?;
            release(&now)?;
            Ok(tr!("{name} is locked.", name = now.name()))
        }
        Op::Swap(volume, on) => {
            let now = current(&volume)?;
            let member = if on { "Start" } else { "Stop" };
            call(&now.object, "Swapspace", member, &[none()])?;
            Ok(if on {
                tr!("It is in use as swap.")
            } else {
                tr!("It is no longer in use as swap.")
            })
        }
        Op::Label(volume, label) => {
            let now = current(&volume)?;
            let content = now.content();
            if let Some(problem) = label_problem(&content.fs, &label) {
                return Err(problem);
            }
            let label = if content.fs == "vfat" {
                label.to_uppercase()
            } else {
                label
            };
            let body = [s(&label), none()];
            let rename = || call(&content.object, "Filesystem", "SetLabel", &body);
            // The tools for the file systems of Windows only take an unmounted one.
            if matches!(content.fs.as_str(), "ntfs" | "vfat" | "exfat") {
                offline(&now, rename)?;
            } else {
                rename()?;
            }
            Ok(tr!("The name is changed."))
        }
        Op::Check(volume) => {
            let now = current(&volume)?;
            let check = || call(&now.content().object, "Filesystem", "Check", &[none()]);
            match offline(&now, check)?.as_slice() {
                [Value::Bool(true)] => Ok(tr!("There is nothing wrong with it.")),
                _ => Err(tr!(
                    "It is damaged. Copy what you need from it, then use Repair."
                )),
            }
        }
        Op::Repair(volume) => {
            let now = current(&volume)?;
            let repair = || call(&now.content().object, "Filesystem", "Repair", &[none()]);
            match offline(&now, repair)?.as_slice() {
                [Value::Bool(true)] => Ok(tr!("It is in order.")),
                _ => Err(tr!("It couldn't be repaired.")),
            }
        }
        Op::Passphrase { volume, old, new } => {
            let body = [s(&old), s(&new), none()];
            let now = current(&volume)?;
            call(&now.object, "Encrypted", "ChangePassphrase", &body)?;
            Ok(tr!("The passphrase is changed."))
        }
        Op::AtStart(volume, on) => at_start(&free_to_change(&volume)?, on),
        Op::Create {
            disk,
            offset,
            size,
            format,
        } => {
            let now = current_disk(&disk)?;
            let fits = now.parts.iter().any(|part| {
                part.kind == model::Kind::Free
                    && part.offset <= offset
                    && offset + size <= part.offset + part.size
            });
            if !fits {
                return Err(changed());
            }
            create(&now.object, offset, size, &format)
        }
        Op::Format(_, volume, format) => {
            let now = free_to_change(&volume)?;
            release(&now)?;
            let mut all = format_options(&format);
            all.push(("tear-down", Value::Bool(true)));
            let body = [s(format.fs.id()), options(all)];
            call(&now.object, "Block", "Format", &body)?;
            Ok(match show(&now.object) {
                Ok(at) => tr!("It is empty and ready at {at}.", at = at),
                Err(_) => tr!("It is empty and ready."),
            })
        }
        Op::Delete(_, volume) => {
            let now = free_to_change(&volume)?;
            release(&now)?;
            let tear_down = options(vec![("tear-down", Value::Bool(true))]);
            call(&now.object, "Partition", "Delete", &[tear_down])?;
            Ok(tr!("{name} is deleted.", name = now.name()))
        }
        Op::Resize {
            disk,
            volume,
            size,
            passphrase,
        } => {
            let now = current(&volume)?;
            let grow = size > now.size;
            if !grow && !now.protected.is_empty() {
                return Err(now.protected);
            }
            if grow && size - now.size > current_disk(&disk)?.room_behind(&now) {
                return Err(changed());
            }
            resize(&now, size, &passphrase)?;
            Ok(tr!("{name} has its new size.", name = now.name()))
        }
        Op::Erase(disk, table, format) => erase(&disk, table, format.as_ref()),
        Op::Eject(disk) => eject(&disk),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;

    #[test]
    fn names_have_to_fit_the_file_system() {
        assert!(label_problem("vfat", "HOLIDAY 24").is_none());
        assert!(label_problem("vfat", "TWELVE CHARS").is_some());
        assert!(label_problem("vfat", "Café").is_some());
        assert!(label_problem("ext4", "Café").is_none());
        assert!(label_problem("btrfs", "a/b").is_some());
        assert!(label_problem("ntfs", &"x".repeat(33)).is_some());
    }

    #[test]
    fn a_file_system_is_mounted_or_not_as_it_needs() {
        let (ext4, btrfs, ntfs, xfs) = (Modes(22), Modes(24), Modes(6), Modes(20));
        assert_eq!(ext4.mounted(true, true), Some(true));
        assert_eq!(ext4.mounted(false, true), Some(false));
        assert_eq!(btrfs.mounted(false, false), Some(true));
        assert_eq!(ntfs.mounted(true, true), Some(false));
        assert_eq!(xfs.mounted(false, true), None);
    }

    #[test]
    fn a_volume_is_mounted_at_start_by_its_id() {
        let volume = Volume {
            label: "My photos/2024".into(),
            uuid: "12-34".into(),
            fs: "exfat".into(),
            ..Volume::default()
        };
        let Value::Struct(line) = fstab_line(&volume, "") else {
            panic!("no line");
        };
        let fields = udisks::props(&line[1]);
        let text = |key: &str| {
            let bytes = fields.get(key).and_then(udisks::bytes).unwrap_or_default();
            String::from_utf8(bytes).expect("text")
        };
        assert_eq!(text("fsname"), "UUID=12-34");
        assert_eq!(text("dir"), "/mnt/My-photos-2024");
        assert!(text("opts").starts_with("defaults,nofail,uid="));
    }

    #[test]
    fn volumes_of_one_name_get_their_own_folders() {
        let volume = |uuid: &str, label: &str| Volume {
            label: label.into(),
            uuid: uuid.into(),
            ..Volume::default()
        };
        let first = volume("11111111-aaaa", "Data");
        let second = volume("22222222-bbbb", "Data?");
        let fstab = "# /mnt/Music\nUUID=11111111-aaaa /mnt/Data ext4 defaults 0 0\n";
        assert_eq!(free_folder(&first, fstab), "Data");
        assert_eq!(free_folder(&second, fstab), "Data-22222222");
        assert_eq!(free_folder(&volume("3", "Music"), fstab), "Music");
        let full = format!("{fstab}LABEL=x /mnt/Data-22222222/ ext4 defaults 0 0\n");
        assert_eq!(free_folder(&second, &full), "Data-22222222-bbbb");
    }

    /// Everything on a real drive, whose contents are lost. Run it in the VM as root:
    /// `TESS_DISKS_ERASE=/dev/vdb <the test program> --ignored --nocapture`.
    #[test]
    #[ignore = "erases the drive in TESS_DISKS_ERASE"]
    #[allow(clippy::print_stdout)]
    fn a_real_drive() {
        let device = std::env::var("TESS_DISKS_ERASE").expect("TESS_DISKS_ERASE");
        let disk = || {
            std::thread::sleep(Duration::from_millis(400));
            let all = disks().expect("drives");
            all.into_iter().find(|d| d.device == device).expect("it")
        };
        let step = |name: &str, op: Op| {
            let started = std::time::Instant::now();
            let said = run(op);
            println!("{name}: {said:?} in {:?}", started.elapsed());
            said.unwrap_or_else(|e| panic!("{name}: {e}"));
        };
        let first = |disk: &Disk| disk.volumes().next().cloned().expect("a volume");
        assert!(!disk().protected() && !disk().read_only);
        let form = |fs: Fs, secret: bool| Format {
            fs,
            label: "Test".into(),
            passphrase: secret.then(|| "one two three".into()),
        };
        step(
            "erase",
            Op::Erase(disk(), NewTable::Gpt, Some(form(Fs::Ext4, false))),
        );
        for (fs, secret) in [
            (Fs::Ext4, false),
            (Fs::Btrfs, false),
            (Fs::Ntfs, false),
            (Fs::Fat, false),
            (Fs::Ext4, true),
            (Fs::Btrfs, true),
        ] {
            let name = format!("{} secret {secret}", fs.name());
            let now = disk();
            step(
                &format!("{name}: format"),
                Op::Format(now.clone(), first(&now), form(fs, secret)),
            );
            let now = disk();
            let mount = first(&now).mounted().expect("mounted").to_owned();
            let file = mount.join("kept");
            let text = "kept ".repeat(1 << 20);
            std::fs::write(&file, &text).expect("a file");
            let whole = first(&now).size;
            for size in [whole / 2 / MIB * MIB, whole / MIB * MIB] {
                let now = disk();
                let resize = Op::Resize {
                    volume: first(&now),
                    disk: now,
                    size,
                    passphrase: "one two three".into(),
                };
                step(&format!("{name}: resize to {}", size / MIB), resize);
                let volume = first(&disk());
                assert!(volume.size.abs_diff(size) <= 2 * MIB, "{}", volume.size);
                let (_, all) = volume.content().space.expect("mounted");
                assert!(all > size / 10 * 8, "{name}: {all} of {size}");
                assert!(std::fs::read_to_string(&file).expect("it") == text);
            }
            // The check takes the volume offline and brings it back.
            step(&format!("{name}: check"), Op::Check(first(&disk())));
            step(&format!("{name}: label"), {
                Op::Label(first(&disk()), "New".into())
            });
            assert_eq!(first(&disk()).name().to_uppercase(), "NEW");
            if secret {
                let change = Op::Passphrase {
                    volume: first(&disk()),
                    old: "one two three".into(),
                    new: "four five six".into(),
                };
                step(&format!("{name}: passphrase"), change);
                step(&format!("{name}: lock"), Op::Lock(first(&disk())));
                assert!(first(&disk()).locked());
                let wrong = Op::Unlock(first(&disk()), "one two three".into());
                assert_eq!(run(wrong), Err("That passphrase is wrong.".into()));
                let right = Op::Unlock(first(&disk()), "four five six".into());
                step(&format!("{name}: unlock"), right);
            } else {
                step(
                    &format!("{name}: at start"),
                    Op::AtStart(first(&disk()), true),
                );
                let volume = first(&disk());
                assert_eq!(volume.configured.len(), 1);
                assert!(volume.mounted().expect("mounted").starts_with("/mnt"));
                step(&format!("{name}: not at start"), Op::AtStart(volume, false));
                assert!(first(&disk()).configured.is_empty());
                step(&format!("{name}: at start again"), {
                    Op::AtStart(first(&disk()), true)
                });
            }
        }
        let now = disk();
        let old = first(&now);
        step("delete", Op::Delete(now, old.clone()));
        let fstab = std::fs::read_to_string("/etc/fstab").expect("fstab");
        assert!(!fstab.contains("/mnt/"), "{fstab}");
        assert_eq!(run(Op::Mount(old)), Err(changed()));
        for fs in [Fs::Exfat, Fs::Btrfs] {
            let now = disk();
            let free = now
                .parts
                .iter()
                .find(|p| p.kind == Kind::Free)
                .expect("room");
            let create = Op::Create {
                offset: free.offset,
                size: 300 * MIB,
                format: form(fs, fs == Fs::Btrfs),
                disk: now.clone(),
            };
            step("create", create);
        }
        assert_eq!(disk().volumes().count(), 2);
        step(
            "erase as MBR",
            Op::Erase(disk(), NewTable::Dos, Some(form(Fs::Exfat, false))),
        );
        step("empty", Op::Erase(disk(), NewTable::Gpt, None));
        assert_eq!(disk().volumes().count(), 0);
        let system = disks()
            .expect("drives")
            .into_iter()
            .find(Disk::protected)
            .expect("the system's");
        assert!(run(Op::Erase(system.clone(), NewTable::Gpt, None)).is_err());
        for volume in system.volumes().filter(|v| !v.protected.is_empty()) {
            assert!(run(Op::Delete(system.clone(), volume.clone())).is_err());
            assert!(run(Op::Unmount(volume.clone())).is_err());
        }
    }
}
