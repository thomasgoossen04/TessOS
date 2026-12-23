//! Drives and folders for the simulation and the tests.

use std::path::PathBuf;

use crate::model::{Disk, Health, Holds, Kind, MIB, Medium, Part, Table, Volume};
use crate::usage::{Dir, Tree};

const GB: u64 = 1_000_000_000;

fn volume(name: &str, device: &str, fs: &str, at: Option<&str>, space: (u64, u64)) -> Volume {
    Volume {
        object: format!("/sample/{device}"),
        device: format!("/dev/{device}"),
        partition: true,
        holds: Holds::Files,
        fs: fs.into(),
        label: name.into(),
        uuid: format!("sample-{device}"),
        mounts: at.map(PathBuf::from).into_iter().collect(),
        space: at.map(|_| (space.0 * GB, space.1 * GB)),
        ..Volume::default()
    }
}

/// Puts volumes of the given sizes in GB behind each other; `None` is free space.
fn parts(list: Vec<(u64, Option<Volume>)>) -> Vec<Part> {
    let mut offset = MIB;
    list.into_iter()
        .map(|(size, volume)| {
            let size = size * GB / MIB * MIB;
            let part = Part {
                offset,
                size,
                kind: volume.map_or(Kind::Free, |volume| {
                    Kind::Volume(Box::new(Volume {
                        offset,
                        size,
                        ..volume
                    }))
                }),
            };
            offset += size;
            part
        })
        .collect()
}

fn disk(name: &str, device: &str, size: u64, medium: Medium, parts: Vec<Part>) -> Disk {
    Disk {
        object: format!("/sample/{device}"),
        drive: format!("/sample/drive/{device}"),
        device: format!("/dev/{device}"),
        name: name.into(),
        size: size * GB,
        medium,
        bus: String::new(),
        removable: false,
        ejectable: false,
        can_power_off: false,
        read_only: false,
        table: Table::Gpt,
        health: None,
        parts,
    }
}

pub(crate) fn disks() -> Vec<Disk> {
    let protected = "TessOS runs from it.";
    let mut efi = volume("", "nvme0n1p1", "vfat", Some("/efi"), (1, 1));
    efi.title = "EFI".into();
    efi.protected = protected.into();
    let mut inside = volume("", "dm-0", "btrfs", Some("/"), (412, 930));
    inside.protected = protected.into();
    let root = Volume {
        holds: Holds::Secret,
        fs: "crypto_LUKS".into(),
        inner: Some(Box::new(inside)),
        overhead: 16 * MIB,
        protected: protected.into(),
        ..volume("", "nvme0n1p2", "", None, (0, 0))
    };
    let mut system = disk(
        "Samsung SSD 980 1TB",
        "nvme0n1",
        1000,
        Medium::Ssd,
        parts(vec![(1, Some(efi)), (930, Some(root)), (68, None)]),
    );
    system.health = Some(Health {
        celsius: 45,
        hours: 9705,
        worn: Some(10),
        written: Some(79_964 * GB),
        ..Health::default()
    });

    let games = volume("Games", "sda1", "ext4", Some("/mnt/Games"), (640, 2900));
    let windows = volume("Windows data", "sda2", "ntfs", None, (0, 0));
    let mut data = disk(
        "CT4000MX500SSD1",
        "sda",
        4000,
        Medium::HardDisk,
        parts(vec![(2900, Some(games)), (600, Some(windows)), (500, None)]),
    );
    data.health = Some(Health {
        bad_sectors: 8,
        celsius: 31,
        hours: 21_592,
        ..Health::default()
    });

    let secret = Volume {
        holds: Holds::Secret,
        fs: "crypto_LUKS".into(),
        title: "Backup".into(),
        ..volume("", "sdb2", "", None, (0, 0))
    };
    let holiday = volume(
        "HOLIDAY",
        "sdb1",
        "exfat",
        Some("/run/media/me/HOLIDAY"),
        (9, 40),
    );
    let mut stick = disk(
        "SanDisk Ultra",
        "sdb",
        64,
        Medium::Usb,
        parts(vec![(40, Some(holiday)), (23, Some(secret))]),
    );
    stick.removable = true;
    stick.bus = "usb".into();
    stick.can_power_off = true;

    let mut blank = disk(
        "Kingston DataTraveler",
        "sdc",
        32,
        Medium::Usb,
        parts(vec![(32, None)]),
    );
    blank.table = Table::None;
    blank.removable = true;
    blank.parts[0].offset = 0;
    vec![system, data, stick, blank]
}

pub(crate) fn tree(root: &str) -> Tree {
    let mut tree = Tree::default();
    let mut add = |path: &str, parent: usize, gb: u64, files: u64| {
        let at = tree.dirs.len();
        tree.dirs.push(Dir {
            path: PathBuf::from(root).join(path),
            parent,
            bytes: gb * GB,
            files,
            ..Dir::default()
        });
        if at > 0 {
            tree.dirs[parent].dirs.push(at);
        }
        at
    };
    let top = add("", 0, 500, 1_240_000);
    let home = add("home", top, 320, 610_000);
    let me = add("home/me", home, 320, 610_000);
    add("home/me/Videos", me, 180, 212);
    add("home/me/Pictures", me, 74, 31_000);
    add("home/me/.cache", me, 26, 402_000);
    let var = add("var", top, 121, 90_000);
    add("var/lib", var, 88, 60_000);
    add("var/cache", var, 33, 30_000);
    add("usr", top, 58, 540_000);
    add("root", top, 0, 0);
    tree.dirs[10].closed = true;
    let film = PathBuf::from(root).join("home/me/film.mkv");
    tree.dirs[me].large.push((film, 38 * GB));
    tree.dirs[me].small = (4_100, 2 * GB);
    tree.dirs[top].small = (12, GB);
    tree
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_add_up() {
        let tree = tree("/");
        for at in 0..3 {
            let sum: u64 = tree.items(at).iter().map(|(_, bytes)| bytes).sum();
            assert_eq!(sum, tree.dirs[at].bytes, "{:?}", tree.dirs[at].path);
        }
    }
}
