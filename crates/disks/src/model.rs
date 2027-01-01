//! The drives of the computer and what is on them, as the window shows them: read from the objects
//! of udisks into plain data, with what the system needs marked as protected.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use g1::dbus::Value;
use g1::uic::tr;
use tess_disks::udisks::{Object, Objects, Props, bytes, flag, number, paths, string};

pub(crate) const MIB: u64 = 1 << 20;
/// A gap smaller than this is only alignment.
const LEAST_GAP: u64 = 4 * MIB;
/// Where the system itself lives. What is mounted there is never unmounted or erased.
const SYSTEM: [&str; 13] = [
    "/boot",
    "/efi",
    "/home",
    "/usr",
    "/var",
    "/etc",
    "/opt",
    "/srv",
    "/root",
    "/nix",
    "/tmp",
    "/.snapshots",
    "/gnu",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Medium {
    Ssd,
    HardDisk,
    Usb,
    Card,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Table {
    None,
    Gpt,
    /// The older table, called MBR.
    Dos,
    Other(String),
}

/// What the drive says about its own health.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Health {
    /// The drive expects to fail.
    pub failing: bool,
    pub bad_sectors: u64,
    /// In degrees Celsius, 0 if unknown.
    pub celsius: u64,
    pub hours: u64,
    /// How much of its life is used, in percent.
    pub worn: Option<u64>,
    pub written: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Disk {
    /// Its block device on the bus.
    pub object: String,
    /// The hardware on the bus, or empty.
    pub drive: String,
    pub device: String,
    pub name: String,
    pub size: u64,
    pub medium: Medium,
    pub bus: String,
    pub removable: bool,
    pub ejectable: bool,
    pub can_power_off: bool,
    pub read_only: bool,
    pub table: Table,
    pub health: Option<Health>,
    /// In the order they are on the drive. One without a table is a single volume or free.
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Part {
    pub offset: u64,
    pub size: u64,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Kind {
    Free,
    Volume(Box<Volume>),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Holds {
    #[default]
    Nothing,
    Files,
    /// An encrypted volume, whether open or not.
    Secret,
    Swap,
    /// Something this app doesn't manage, such as LVM or RAID.
    Other,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Volume {
    pub object: String,
    pub device: String,
    /// It is a partition, not a whole drive or the inside of an encrypted volume.
    pub partition: bool,
    pub size: u64,
    pub offset: u64,
    pub holds: Holds,
    /// The file system, as udisks names it.
    pub fs: String,
    pub label: String,
    /// The name in the partition table.
    pub title: String,
    pub uuid: String,
    pub kind: String,
    pub mounts: Vec<PathBuf>,
    /// Bytes free and in all, while it is mounted.
    pub space: Option<(u64, u64)>,
    /// What an open encrypted volume holds.
    pub inner: Option<Box<Volume>>,
    /// Bytes an encrypted volume keeps for itself.
    pub overhead: u64,
    pub swap_on: bool,
    /// The `fstab` lines about it, as udisks gave them.
    pub configured: Vec<Value>,
    /// Why it can't be erased, unmounted or shrunk, or empty.
    pub protected: String,
}

impl Volume {
    /// The volume with the files: itself, or what is in it when it is encrypted.
    pub(crate) fn content(&self) -> &Volume {
        self.inner.as_deref().unwrap_or(self)
    }

    pub(crate) fn mounted(&self) -> Option<&Path> {
        self.content().mounts.first().map(PathBuf::as_path)
    }

    pub(crate) fn locked(&self) -> bool {
        self.holds == Holds::Secret && self.inner.is_none()
    }

    /// The name it was given, if any.
    pub(crate) fn own_name(&self) -> Option<&str> {
        [&self.content().label, &self.label, &self.title]
            .into_iter()
            .map(String::as_str)
            .find(|name| !name.trim().is_empty())
    }

    pub(crate) fn name(&self) -> String {
        let content = self.content();
        if content.mounts.iter().any(|m| m == Path::new("/")) {
            return "TessOS".into();
        }
        self.own_name()
            .map(str::to_owned)
            .unwrap_or_else(|| match self.holds {
                Holds::Secret => tr!("Encrypted volume"),
                Holds::Swap => tr!("Swap"),
                Holds::Files => tr!("Volume"),
                Holds::Other => tr!("Used by the system"),
                Holds::Nothing => tr!("Unformatted"),
            })
    }

    pub(crate) fn fs_name(&self) -> String {
        let content = self.content();
        let name = match (content.holds, content.fs.as_str()) {
            (Holds::Nothing, "") => tr!("Unformatted"),
            (Holds::Secret, _) => tr!("Encrypted"),
            (Holds::Swap, _) => tr!("Swap"),
            (_, "vfat") => "FAT32".into(),
            (_, "ntfs") => "NTFS".into(),
            (_, "exfat") => "exFAT".into(),
            (_, "LVM2_member") => "LVM".into(),
            (_, "linux_raid_member") => "RAID".into(),
            (_, "") => tr!("Unknown"),
            (_, fs) => fs.to_owned(),
        };
        if self.inner.is_some() {
            tr!("{name}, encrypted", name = name)
        } else {
            name
        }
    }

    /// It is still the volume `seen` was: device names are given out again when another drive is
    /// plugged in.
    pub(crate) fn same(&self, seen: &Volume) -> bool {
        self.object == seen.object
            && self.uuid == seen.uuid
            && self.size == seen.size
            && self.offset == seen.offset
            && self.fs == seen.fs
    }
}

impl Disk {
    pub(crate) fn volumes(&self) -> impl Iterator<Item = &Volume> {
        self.parts.iter().filter_map(|part| match &part.kind {
            Kind::Volume(volume) => Some(&**volume),
            Kind::Free => None,
        })
    }

    pub(crate) fn protected(&self) -> bool {
        self.volumes().any(|v| !v.protected.is_empty())
    }

    /// Bytes in use and in all of what is mounted.
    pub(crate) fn used(&self) -> Option<(u64, u64)> {
        let known = self.volumes().filter_map(|v| v.content().space);
        let (used, all) = known.fold((0, 0), |(used, all), (free, size)| {
            (used + size.saturating_sub(free), all + size)
        });
        (all > 0).then_some((used, all))
    }

    /// The free space right behind a partition, which it can grow into.
    pub(crate) fn room_behind(&self, volume: &Volume) -> u64 {
        let at = self
            .parts
            .iter()
            .position(|part| matches!(&part.kind, Kind::Volume(v) if v.object == volume.object));
        match at.and_then(|at| self.parts.get(at + 1)) {
            Some(part) if part.kind == Kind::Free => part.size,
            _ => 0,
        }
    }
}

/// What is read outside of udisks, so that tests can give their own.
pub(crate) trait Machine {
    /// Bytes free and in all where a drive is mounted.
    fn space(&self, mount: &Path) -> Option<(u64, u64)>;
    /// The kernel's devices on top of one, such as `dm-0` on `sda2`.
    fn holders(&self, device: &str) -> Vec<String>;
    /// The serial number of an NVMe drive, or nothing.
    fn serial(&self, device: &str) -> String;
}

pub(crate) struct Real;

impl Machine for Real {
    fn space(&self, mount: &Path) -> Option<(u64, u64)> {
        tess_disks::space(mount)
    }

    fn holders(&self, device: &str) -> Vec<String> {
        std::fs::read_dir(format!("/sys/class/block/{device}/holders"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect()
    }

    fn serial(&self, device: &str) -> String {
        std::fs::read_to_string(format!("/sys/class/block/{device}/device/serial"))
            .map(|serial| serial.trim().to_owned())
            .unwrap_or_default()
    }
}

fn device(block: &Props) -> String {
    let device = block.get("Device").and_then(bytes).unwrap_or_default();
    String::from_utf8_lossy(&device).into_owned()
}

/// The name of a device below `/dev`.
fn short(device: &str) -> &str {
    device.rsplit('/').next().unwrap_or(device)
}

fn is_system(mount: &Path) -> bool {
    mount == Path::new("/") || SYSTEM.iter().any(|dir| mount.starts_with(dir))
}

struct Reader<'a> {
    all: &'a Objects,
    machine: &'a dyn Machine,
    /// The mounts of each btrfs by its id. One can span drives, and the kernel names only the first.
    btrfs: BTreeMap<String, (usize, Vec<PathBuf>)>,
}

impl Reader<'_> {
    fn volume(&self, path: &str) -> Option<Volume> {
        let object = self.all.get(path)?;
        let block = object.get("Block")?;
        let fs = string(block, "IdType");
        let partition = object.get("Partition");
        let holds = match string(block, "IdUsage").as_str() {
            "filesystem" => Holds::Files,
            "crypto" => Holds::Secret,
            "other" if fs == "swap" => Holds::Swap,
            "" if object.contains_key("Encrypted") => Holds::Secret,
            "" if object.contains_key("Filesystem") => Holds::Files,
            "" => Holds::Nothing,
            _ => Holds::Other,
        };
        let mut mounts = paths(object.get("Filesystem").and_then(|f| f.get("MountPoints")));
        let uuid = string(block, "IdUUID");
        let mut protected = String::new();
        if let Some((drives, all)) = self.btrfs.get(&uuid).filter(|_| fs == "btrfs")
            && *drives > 1
        {
            protected = tr!("It is part of a volume that is on several drives.");
            mounts.clone_from(all);
        }
        // The shortest is the one that stands for the volume, such as / beside /home.
        mounts.sort_by_key(|m| (m.as_os_str().len(), m.clone()));
        let inner = self
            .all
            .iter()
            .find(|(_, o)| {
                o.get("Block")
                    .is_some_and(|b| string(b, "CryptoBackingDevice") == path)
            })
            .and_then(|(inside, _)| self.volume(inside));
        let device = device(block);
        let swap_on = object.get("Swapspace").is_some_and(|s| flag(s, "Active"));
        let known = inner.as_ref().map(|i| short(&i.device));
        let foreign = self
            .machine
            .holders(short(&device))
            .iter()
            .any(|holder| Some(holder.as_str()) != known);
        if mounts.iter().any(|m| is_system(m)) {
            protected = tr!("TessOS runs from it.");
        } else if swap_on {
            protected = tr!("It is in use as swap.");
        } else if foreign {
            protected = tr!("Another volume is built on it, such as LVM or RAID.");
        }
        if let Some(inner) = inner.as_ref().filter(|i| !i.protected.is_empty()) {
            protected.clone_from(&inner.protected);
        }
        let empty = Props::new();
        let part = partition.unwrap_or(&empty);
        Some(Volume {
            object: path.to_owned(),
            partition: partition.is_some(),
            size: number(block, "Size"),
            offset: number(part, "Offset"),
            holds,
            fs,
            label: string(block, "IdLabel"),
            title: string(part, "Name"),
            uuid,
            kind: string(part, "Type"),
            space: mounts.first().and_then(|m| self.machine.space(m)),
            mounts,
            inner: inner.map(Box::new),
            overhead: object
                .get("Encrypted")
                .map_or(0, |e| number(e, "MetadataSize")),
            swap_on,
            configured: configured(block),
            protected,
            device,
        })
    }

    fn disk(&self, path: &str) -> Option<Disk> {
        let object = self.all.get(path)?;
        let block = object.get("Block")?;
        let device = device(block);
        let size = number(block, "Size");
        let hidden = ["loop", "zram", "ram", "dm-", "sr", "fd", "nbd"]
            .iter()
            .any(|kind| short(&device).starts_with(kind));
        if object.contains_key("Partition")
            || string(block, "CryptoBackingDevice").len() > 1
            || flag(block, "HintIgnore")
            || size == 0
            || hidden
        {
            return None;
        }
        let mut drive = string(block, "Drive");
        // udisks sometimes leaves out which hardware an NVMe drive is.
        if !self.all.contains_key(&drive) {
            let serial = self.machine.serial(short(&device));
            let same = |o: &Object| {
                o.get("Drive")
                    .is_some_and(|d| string(d, "Serial") == serial)
            };
            let found = self.all.iter().find(|(_, o)| !serial.is_empty() && same(o));
            drive = found.map_or(drive, |(path, _)| path.clone());
        }
        let empty = Props::new();
        let hardware = self.all.get(&drive);
        let facts = hardware.and_then(|h| h.get("Drive")).unwrap_or(&empty);
        let bus = string(facts, "ConnectionBus");
        let media = string(facts, "Media");
        let medium = if media.starts_with("flash") && media != "flash" {
            Medium::Card
        } else if bus == "usb" {
            Medium::Usb
        } else {
            match facts.get("RotationRate") {
                Some(Value::I32(0)) => Medium::Ssd,
                Some(_) => Medium::HardDisk,
                None => Medium::Other,
            }
        };
        let name = [string(facts, "Vendor"), string(facts, "Model")].join(" ");
        let table = match object.get("PartitionTable").map(|t| string(t, "Type")) {
            None => Table::None,
            Some(kind) if kind == "gpt" => Table::Gpt,
            Some(kind) if kind == "dos" => Table::Dos,
            Some(kind) => Table::Other(kind),
        };
        let parts = if table == Table::None {
            let whole = self.volume(path)?;
            let kind = if whole.holds == Holds::Nothing && whole.protected.is_empty() {
                Kind::Free
            } else {
                Kind::Volume(Box::new(whole))
            };
            vec![Part {
                offset: 0,
                size,
                kind,
            }]
        } else {
            self.parts(path, size, &table)
        };
        Some(Disk {
            object: path.to_owned(),
            drive: if hardware.is_some() {
                drive
            } else {
                String::new()
            },
            name: if name.trim().is_empty() {
                format!("{} drive", tess_disks::size_text(size))
            } else {
                name.trim().to_owned()
            },
            device,
            size,
            medium,
            bus,
            removable: flag(facts, "Removable") || !flag(block, "HintSystem"),
            ejectable: flag(facts, "Ejectable"),
            can_power_off: flag(facts, "CanPowerOff"),
            read_only: flag(block, "ReadOnly"),
            table,
            health: hardware.and_then(health),
            parts,
        })
    }

    /// The partitions of a table, with the free space between them.
    fn parts(&self, table: &str, size: u64, kind: &Table) -> Vec<Part> {
        let mut volumes = Vec::new();
        // An extended partition only holds others, so it is a place for them and not one of them.
        let mut extended = Vec::new();
        for (path, object) in self.all {
            let Some(part) = object.get("Partition") else {
                continue;
            };
            if string(part, "Table") != table {
                continue;
            }
            if flag(part, "IsContainer") {
                let offset = number(part, "Offset");
                extended.push((offset, offset + number(part, "Size")));
            } else {
                volumes.extend(self.volume(path));
            }
        }
        // A GPT has a copy of itself at the end.
        let end = if *kind == Table::Gpt {
            size.saturating_sub(MIB)
        } else {
            size
        };
        fill(volumes, &extended, end)
    }
}

/// Puts the free space between volumes. The edges of an extended partition divide it.
fn fill(mut volumes: Vec<Volume>, extended: &[(u64, u64)], end: u64) -> Vec<Part> {
    volumes.sort_by_key(|v| v.offset);
    let mut parts = Vec::new();
    let mut free = |from: u64, to: u64| {
        let mut cuts = vec![from];
        for (start, stop) in extended {
            cuts.extend([*start, *stop].into_iter().filter(|c| *c > from && *c < to));
        }
        cuts.push(to);
        cuts.sort_unstable();
        for pair in cuts.windows(2) {
            let start = pair[0].next_multiple_of(MIB);
            let stop = pair[1] / MIB * MIB;
            if stop >= start + LEAST_GAP {
                parts.push(Part {
                    offset: start,
                    size: stop - start,
                    kind: Kind::Free,
                });
            }
        }
    };
    let mut at = MIB;
    for volume in &volumes {
        if volume.offset > at {
            free(at, volume.offset);
        }
        at = at.max(volume.offset + volume.size);
    }
    if end > at {
        free(at, end);
    }
    parts.extend(volumes.into_iter().map(|volume| Part {
        offset: volume.offset,
        size: volume.size,
        kind: Kind::Volume(Box::new(volume)),
    }));
    parts.sort_by_key(|part| part.offset);
    parts
}

/// The `fstab` lines in the configuration of a block device.
fn configured(block: &Props) -> Vec<Value> {
    let Some(Value::Array(_, items)) = block.get("Configuration") else {
        return Vec::new();
    };
    let fstab = |item: &&Value| matches!(item, Value::Struct(f) if matches!(f.first(), Some(Value::String(kind)) if kind == "fstab"));
    items.iter().filter(fstab).cloned().collect()
}

fn health(hardware: &Object) -> Option<Health> {
    let celsius = |kelvin: u64| kelvin.saturating_sub(273);
    if let Some(ata) = hardware.get("Ata") {
        if !flag(ata, "SmartEnabled") || number(ata, "SmartUpdated") == 0 {
            return None;
        }
        return Some(Health {
            failing: flag(ata, "SmartFailing"),
            bad_sectors: number(ata, "SmartNumBadSectors"),
            celsius: celsius(number(ata, "SmartTemperature")),
            hours: number(ata, "SmartPowerOnSeconds") / 3600,
            worn: None,
            written: None,
        });
    }
    let nvme = hardware.get("Controller")?;
    if number(nvme, "SmartUpdated") == 0 {
        return None;
    }
    Some(Health {
        failing: matches!(nvme.get("SmartCriticalWarning"), Some(Value::Array(_, w)) if !w.is_empty()),
        bad_sectors: 0,
        celsius: celsius(number(nvme, "SmartTemperature")),
        hours: number(nvme, "SmartPowerOnHours"),
        worn: None,
        written: None,
    })
}

/// The drives in the objects of udisks, those of the system first.
pub(crate) fn disks(all: &Objects, machine: &dyn Machine) -> Vec<Disk> {
    let mut btrfs: BTreeMap<String, (usize, Vec<PathBuf>)> = BTreeMap::new();
    for object in all.values() {
        let Some(block) = object.get("Block") else {
            continue;
        };
        if string(block, "IdType") == "btrfs" {
            let of = btrfs.entry(string(block, "IdUUID")).or_default();
            of.0 += 1;
            let mounts = object.get("Filesystem").and_then(|f| f.get("MountPoints"));
            of.1.extend(paths(mounts));
        }
    }
    let reader = Reader {
        all,
        machine,
        btrfs,
    };
    let mut disks: Vec<Disk> = all.keys().filter_map(|path| reader.disk(path)).collect();
    disks.sort_by_key(|d| (!d.protected(), d.removable, d.device.clone()));
    disks
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    #[derive(Default)]
    pub(crate) struct Fake(pub(crate) Vec<(&'static str, &'static str)>);

    impl Machine for Fake {
        fn space(&self, _: &Path) -> Option<(u64, u64)> {
            Some((30, 100))
        }

        fn holders(&self, device: &str) -> Vec<String> {
            let on = self.0.iter().filter(|(below, _)| *below == device);
            on.map(|(_, holder)| (*holder).to_owned()).collect()
        }

        fn serial(&self, device: &str) -> String {
            format!("serial-{device}")
        }
    }

    fn s(text: &str) -> Value {
        Value::String(text.into())
    }

    fn props(items: Vec<(&str, Value)>) -> Props {
        items.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
    }

    fn at(mounts: &[&str]) -> Value {
        let mounts = mounts
            .iter()
            .map(|m| Value::Bytes([m.as_bytes(), b"\0"].concat()));
        Value::Array("ay".into(), mounts.collect())
    }

    fn block(device: &str, size: u64, usage: &str, fs: &str) -> Object {
        let block = props(vec![
            (
                "Device",
                Value::Bytes(format!("/dev/{device}\0").into_bytes()),
            ),
            ("Size", Value::U64(size)),
            ("IdUsage", s(usage)),
            ("IdType", s(fs)),
            ("IdUUID", s(&format!("id-{device}"))),
            ("HintSystem", Value::Bool(true)),
            ("Drive", Value::Path("/drives/one".into())),
        ]);
        Object::from([("Block".to_owned(), block)])
    }

    fn part(mut object: Object, table: &str, offset: u64, mounts: &[&str]) -> Object {
        let size = object["Block"]["Size"].clone();
        let partition = props(vec![
            ("Table", Value::Path(table.into())),
            ("Offset", Value::U64(offset)),
            ("Size", size),
        ]);
        object.insert("Partition".into(), partition);
        if string(&object["Block"], "IdUsage") == "filesystem" {
            let files = props(vec![("MountPoints", at(mounts))]);
            object.insert("Filesystem".into(), files);
        }
        object
    }

    fn table(device: &str, size: u64, kind: &str) -> Object {
        let mut object = block(device, size, "", "");
        object.insert("PartitionTable".into(), props(vec![("Type", s(kind))]));
        object
    }

    fn computer() -> Objects {
        let mut inside = block("dm-0", 60 * GB, "filesystem", "btrfs");
        let fs = props(vec![("MountPoints", at(&["/home", "/"]))]);
        inside.insert("Filesystem".into(), fs);
        let backing = Value::Path("/sda2".into());
        let inner = inside.get_mut("Block").expect("block");
        inner.insert("CryptoBackingDevice".into(), backing);
        let mut crypt = part(
            block("sda2", 60 * GB, "crypto", "crypto_LUKS"),
            "/sda",
            GB + MIB,
            &[],
        );
        crypt.insert("Encrypted".into(), Props::new());
        Objects::from([
            ("/sda".into(), table("sda", 100 * GB, "gpt")),
            (
                "/sda1".into(),
                part(block("sda1", GB, "filesystem", "vfat"), "/sda", MIB, &[]),
            ),
            ("/sda2".into(), crypt),
            ("/dm0".into(), inside),
            ("/sdb".into(), block("sdb", 8 * GB, "", "")),
            ("/loop0".into(), block("loop0", GB, "filesystem", "ext4")),
        ])
    }

    #[test]
    fn drives_have_their_partitions_and_the_space_between() {
        let disks = disks(&computer(), &Fake(vec![("sda2", "dm-0")]));
        let names: Vec<&str> = disks.iter().map(|d| d.device.as_str()).collect();
        assert_eq!(names, ["/dev/sda", "/dev/sdb"]);
        let system = &disks[0];
        assert_eq!(system.table, Table::Gpt);
        let kinds: Vec<bool> = system.parts.iter().map(|p| p.kind == Kind::Free).collect();
        assert_eq!(kinds, [false, false, true]);
        let root = system.volumes().nth(1).expect("the root");
        assert_eq!(root.mounted(), Some(Path::new("/")));
        assert_eq!(root.name(), "TessOS");
        assert_eq!(root.fs_name(), "btrfs, encrypted");
        assert_eq!(root.protected, "TessOS runs from it.");
        assert!(system.protected());
        let free = system.room_behind(root);
        assert!(free > 38 * GB && free < 39 * GB && free.is_multiple_of(MIB));
        assert_eq!(system.used(), Some((70, 100)));
        // The EFI partition isn't mounted here.
        let efi = system.volumes().next().expect("the EFI partition");
        assert_eq!((system.room_behind(efi), efi.protected.as_str()), (0, ""));
        assert_eq!(disks[1].parts[0].kind, Kind::Free);
    }

    #[test]
    fn hardware_that_udisks_leaves_out_is_found_by_its_serial() {
        let mut all = computer();
        let facts = props(vec![
            ("Model", s("Fast")),
            ("Serial", s("serial-sdb")),
            ("RotationRate", Value::I32(0)),
        ]);
        let hardware = Object::from([("Drive".to_owned(), facts)]);
        all.insert("/drives/fast".into(), hardware);
        let disks = disks(&all, &Fake(vec![("sda2", "dm-0")]));
        let fast = &disks[1];
        assert_eq!((fast.name.as_str(), fast.medium), ("Fast", Medium::Ssd));
        assert_eq!(fast.drive, "/drives/fast");
        assert!(disks[0].drive.is_empty());
    }

    #[test]
    fn what_carries_something_else_is_protected() {
        // The holder isn't the encrypted volume that udisks knows.
        let machine = Fake(vec![("sda2", "dm-0"), ("sdb", "dm-7"), ("sda1", "md0")]);
        let disks = disks(&computer(), &machine);
        assert!(disks.iter().all(Disk::protected));
        assert!(matches!(disks[1].parts[0].kind, Kind::Volume(_)));

        let mut all = computer();
        let mut swap = part(block("sdb1", GB, "other", "swap"), "/sdb", MIB, &[]);
        swap.insert(
            "Swapspace".into(),
            props(vec![("Active", Value::Bool(true))]),
        );
        all.insert("/sdb".into(), table("sdb", 8 * GB, "dos"));
        all.insert("/sdb1".into(), swap);
        let disks = super::disks(&all, &Fake(vec![("sda2", "dm-0")]));
        assert!(disks[1].protected() && disks[1].table == Table::Dos);
    }

    #[test]
    fn a_btrfs_over_drives_is_protected_on_each() {
        let mut all = computer();
        for (device, mounts) in [("sdb", &["/mnt/pool"][..]), ("sdc", &[])] {
            let mut object = block(device, 8 * GB, "filesystem", "btrfs");
            let fs = props(vec![("MountPoints", at(mounts))]);
            object.insert("Filesystem".into(), fs);
            let block = object.get_mut("Block").expect("block");
            block.insert("IdUUID".into(), s("pool"));
            all.insert(format!("/{device}"), object);
        }
        let disks = disks(&all, &Fake(vec![("sda2", "dm-0")]));
        for disk in &disks[1..] {
            let volume = disk.volumes().next().expect("a volume");
            assert_eq!(volume.mounted(), Some(Path::new("/mnt/pool")));
            assert!(!volume.protected.is_empty());
        }
    }

    #[test]
    fn an_extended_partition_divides_the_free_space() {
        let volume = |offset: u64, size: u64| Volume {
            offset,
            size,
            ..Volume::default()
        };
        let volumes = vec![volume(60 * MIB, 20 * MIB), volume(MIB, 9 * MIB)];
        let parts = fill(volumes, &[(50 * MIB, 100 * MIB)], 200 * MIB);
        let all: Vec<(u64, u64, bool)> = parts
            .iter()
            .map(|p| (p.offset / MIB, p.size / MIB, p.kind == Kind::Free))
            .collect();
        assert_eq!(
            all,
            [
                (1, 9, false),
                (10, 40, true),
                (50, 10, true),
                (60, 20, false),
                (80, 20, true),
                (100, 100, true)
            ]
        );
    }

    #[test]
    fn another_drive_under_the_same_name_is_not_the_same() {
        let all = computer();
        let reader = |all: &Objects| disks(all, &Fake(vec![("sda2", "dm-0")]));
        let seen = reader(&all)[0].volumes().next().cloned().expect("volume");
        let mut other = computer();
        let efi = other.get_mut("/sda1").expect("it");
        let block = efi.get_mut("Block").expect("block");
        block.insert("IdUUID".into(), s("another"));
        let now = reader(&other)[0].volumes().next().cloned().expect("volume");
        assert!(seen.same(&seen) && !now.same(&seen));
    }
}
