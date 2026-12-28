//! The Windows that is installed on a disk of this computer: finding it, and making the small disk
//! a machine starts it from when its boot loader is on the disk of TessOS.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use g1::uic::tr;

const BY_ID: &str = "/dev/disk/by-id";
const EFI: &str = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";
const RESERVED: &str = "e3c9e316-0b5c-4db8-817d-f92df00215ae";
const RECOVERY: &str = "de94bba4-06d1-4d40-a16a-bfd50179d6ac";
const DATA: &str = "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7";
/// Where the EFI partition of a running Linux is.
const ESPS: [&str; 3] = ["/efi", "/boot/efi", "/boot"];
const LOADER_MB: u64 = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Installed {
    /// The whole disk, by a name that stays with it. `/dev/sda` can be another one after a restart.
    pub device: PathBuf,
    pub name: String,
    pub nvme: bool,
    /// Whether the disk has an EFI partition of its own to start from.
    pub own_loader: bool,
}

#[derive(Debug, Default)]
struct Block {
    name: String,
    parent: String,
    kind: String,
    partition: String,
    filesystem: String,
    mounted: bool,
    model: String,
}

/// The output of `lsblk -P`, lines of `KEY="value"`.
fn parse(list: &str) -> Vec<Block> {
    let value = |line: &str, key: &str| {
        let line = format!(" {line}");
        let rest = line.split_once(&format!(" {key}=\""));
        let value = rest.and_then(|(_, rest)| rest.split_once('"'));
        value.map_or_else(String::new, |(value, _)| value.trim().to_owned())
    };
    list.lines()
        .map(|line| Block {
            name: value(line, "KNAME"),
            parent: value(line, "PKNAME"),
            kind: value(line, "TYPE"),
            partition: value(line, "PARTTYPE").to_ascii_lowercase(),
            filesystem: value(line, "FSTYPE"),
            mounted: !value(line, "MOUNTPOINT").is_empty(),
            model: value(line, "MODEL"),
        })
        .collect()
}

/// Every disk with a Windows, or why a machine can't have it. `id` names the link to a disk.
fn find_in(
    blocks: &[Block],
    id: impl Fn(&str) -> Option<PathBuf>,
) -> Vec<Result<Installed, String>> {
    let disks = blocks.iter().filter(|block| block.kind == "disk");
    disks
        .filter_map(|disk| {
            let parts: Vec<&Block> = blocks
                .iter()
                .filter(|block| block.kind == "part" && block.parent == disk.name)
                .collect();
            let has = |kind: &str| parts.iter().any(|part| part.partition == kind);
            // A disk for files alone has neither of the first two.
            if !(has(RESERVED) || has(RECOVERY)) || !has(DATA) {
                return None;
            }
            let name = if disk.model.is_empty() {
                disk.name.clone()
            } else {
                disk.model.clone()
            };
            let ours = |part: &&Block| {
                ![EFI, RESERVED, RECOVERY, DATA].contains(&part.partition.as_str())
                    || part.partition == EFI && part.mounted
            };
            if parts.iter().any(ours) {
                return Some(Err(tr!(
                    "The Windows on {name} shares the disk with another system, so a machine can't have it.",
                    name = name
                )));
            }
            if parts.iter().any(|part| part.filesystem == "BitLocker") {
                return Some(Err(tr!(
                    "The Windows on {name} is encrypted with BitLocker, which would ask for its recovery key in a machine. Turn BitLocker off in Windows to run it here.",
                    name = name
                )));
            }
            Some(Ok(Installed {
                device: id(&disk.name)?,
                name,
                nvme: disk.name.starts_with("nvme"),
                own_loader: has(EFI),
            }))
        })
        .collect()
}

/// The link in [`BY_ID`] that is named after the disk's model and serial number.
fn by_id(disk: &str) -> Option<PathBuf> {
    let device = Path::new("/dev").join(disk);
    let mut links: Vec<PathBuf> = std::fs::read_dir(BY_ID)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|link| {
            let name = link.file_name().unwrap_or_default().to_string_lossy();
            !name.starts_with("wwn-")
                && !name.starts_with("nvme-eui.")
                && std::fs::canonicalize(link).is_ok_and(|to| to == device)
        })
        .collect();
    links.sort();
    links.into_iter().next()
}

pub(crate) fn find() -> Vec<Result<Installed, String>> {
    let columns = "KNAME,PKNAME,TYPE,PARTTYPE,FSTYPE,MOUNTPOINT,MODEL";
    let out = Command::new("/usr/bin/lsblk")
        .args(["-nP", "-o", columns])
        .output();
    let list = out.map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
    find_in(&parse(&list.unwrap_or_default()), by_id)
}

/// The EFI partition of this system, by the text of `/proc/self/mounts`.
fn esp(mounts: &str) -> Option<&'static str> {
    ESPS.into_iter().find(|esp| {
        mounts.lines().any(|line| {
            let mut fields = line.split(' ').skip(1);
            fields.next() == Some(esp) && fields.next() == Some("vfat")
        })
    })
}

fn run(program: &str, arguments: &[&str], input: Stdio, output: Stdio) -> Result<(), String> {
    let out = Command::new(program)
        .args(arguments)
        .env("LC_ALL", "C")
        .stdin(input)
        .stdout(output)
        .stderr(Stdio::piped())
        .spawn()
        .and_then(std::process::Child::wait_with_output)
        .map_err(|e| tr!("can't run {program}: {error}", program = program, error = e))?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    Err(format!("{program}: {}", said.trim()))
}

/// Makes the disk `image` with a copy of Windows' boot files. They name the partition of Windows by
/// its ID, so they find it from any disk. Only root can read the originals.
pub(crate) fn make_loader(image: &Path) -> Result<(), String> {
    let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let esp = esp(&mounts).ok_or_else(|| tr!("This system's EFI partition isn't mounted."))?;
    let scratch = image.with_extension("files");
    drop(std::fs::remove_dir_all(&scratch));
    let done = std::fs::create_dir_all(&scratch)
        .map_err(|e| {
            tr!(
                "can't make {path}: {error}",
                path = scratch.display(),
                error = e
            )
        })
        .and_then(|()| copy_loader(esp, &scratch))
        .and_then(|()| write_loader(&scratch, image));
    drop(std::fs::remove_dir_all(&scratch));
    if done.is_err() {
        drop(std::fs::remove_file(image));
    }
    done
}

fn copy_loader(esp: &str, scratch: &Path) -> Result<(), String> {
    let archive = scratch.join("loader.tar");
    let to =
        File::create(&archive).map_err(|e| tr!("can't write boot files: {error}", error = e))?;
    let read = ["/usr/bin/tar", "-cC", esp, "EFI/Microsoft"];
    run("/usr/bin/pkexec", &read, Stdio::null(), to.into())
        .map_err(|e| tr!("can't copy the boot files of Windows: {error}", error = e))?;
    let (archive, into) = (archive.to_string_lossy(), scratch.to_string_lossy());
    let unpack = ["-xf", &archive, "-C", &into];
    run("/usr/bin/tar", &unpack, Stdio::null(), Stdio::null())
}

/// Turns the `EFI/Microsoft` in `scratch` into a disk that firmware starts without being told to.
fn write_loader(scratch: &Path, image: &Path) -> Result<(), String> {
    let loader = scratch.join("EFI/Microsoft/Boot/bootmgfw.efi");
    if !loader.is_file() {
        return Err(tr!(
            "This system's EFI partition has no boot loader of Windows."
        ));
    }
    let failed = |e: std::io::Error| {
        tr!(
            "can't make {path}: {error}",
            path = image.display(),
            error = e
        )
    };
    let fallback = scratch.join("EFI/Boot");
    std::fs::create_dir_all(&fallback).map_err(failed)?;
    std::fs::copy(&loader, fallback.join("bootx64.efi")).map_err(failed)?;
    let table = scratch.join("table");
    std::fs::write(&table, "start=2048, type=uefi\n").map_err(failed)?;
    let file = File::create_new(image).map_err(failed)?;
    file.set_len(LOADER_MB << 20).map_err(failed)?;
    drop(file);
    let path = image.to_string_lossy();
    let table = File::open(&table).map_err(failed)?;
    let label = ["-q", "--label", "gpt", &path];
    run("/usr/bin/sfdisk", &label, table.into(), Stdio::null())?;
    // The first MiB is before the partition, and the table's copy is in the last one.
    let size = ((LOADER_MB - 2) << 10).to_string();
    let format = ["-F", "32", "--offset", "2048", &path, &size];
    run("/usr/bin/mkfs.fat", &format, Stdio::null(), Stdio::null())?;
    let (at, files) = (format!("{path}@@1M"), scratch.join("EFI"));
    let copy = ["-s", "-Q", "-i", &at, &files.to_string_lossy(), "::/"];
    run("/usr/bin/mcopy", &copy, Stdio::null(), Stdio::null())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(name: &str, model: &str) -> String {
        format!(
            "KNAME=\"{name}\" PKNAME=\"\" TYPE=\"disk\" PARTTYPE=\"\" FSTYPE=\"\" MOUNTPOINT=\"\" MODEL=\"{model}\"\n"
        )
    }

    fn part(disk: &str, number: u32, kind: &str, filesystem: &str, at: &str) -> String {
        format!(
            "KNAME=\"{disk}{number}\" PKNAME=\"{disk}\" TYPE=\"part\" PARTTYPE=\"{kind}\" FSTYPE=\"{filesystem}\" MOUNTPOINT=\"{at}\" MODEL=\"\"\n"
        )
    }

    fn found(list: &str) -> Vec<Result<Installed, String>> {
        find_in(&parse(list), |disk| Some(Path::new(BY_ID).join(disk)))
    }

    #[test]
    fn a_windows_is_told_from_a_disk_with_files() {
        let windows = disk("sda", "Samsung SSD 870")
            + &part("sda", 1, RESERVED, "", "")
            + &part("sda", 2, DATA, "ntfs", "");
        let files = disk("sdb", "CT4000") + &part("sdb", 1, DATA, "ntfs", "");
        let all = found(&(windows + &files));
        assert_eq!(
            all,
            [Ok(Installed {
                device: "/dev/disk/by-id/sda".into(),
                name: "Samsung SSD 870".into(),
                nvme: false,
                own_loader: false,
            })]
        );
    }

    #[test]
    fn a_disk_that_a_machine_must_not_have_says_why() {
        let windows = |filesystem: &str| {
            disk("sda", "")
                + &part("sda", 1, RESERVED, "", "")
                + &part("sda", 2, DATA, filesystem, "")
        };
        let why = |list: String| found(&list)[0].clone().expect_err("refused");
        assert!(why(windows("BitLocker")).contains("BitLocker"));
        let linux = part(
            "sda",
            3,
            "0fc63daf-8483-4772-8e79-3d69d8477de4",
            "btrfs",
            "",
        );
        assert!(why(windows("ntfs") + &linux).contains("shares the disk"));
        let shared = part("sda", 3, EFI, "vfat", "/efi");
        assert!(why(windows("ntfs") + &shared).contains("shares the disk"));
        let own = part("sda", 3, EFI, "vfat", "");
        let own = found(&(windows("ntfs") + &own));
        assert!(own[0].as_ref().expect("usable").own_loader);
    }

    #[test]
    fn the_efi_partition_is_where_one_is_mounted() {
        let mounts = "/dev/sdc1 /run/media/stick vfat rw 0 0\n/dev/sda1 /efi vfat rw 0 0\n";
        assert_eq!(esp(mounts), Some("/efi"));
        assert_eq!(esp("/dev/sda1 /boot ext4 rw 0 0\n"), None);
    }
}
