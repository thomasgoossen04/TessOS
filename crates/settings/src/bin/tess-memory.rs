//! `tess-memory`: the compressed memory, the page file and the protection against running out of
//! memory. The Memory page of Settings reads its report and has it make the changes. See
//! `docs/settings/memory.md`.

#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::Duration;

use g1::cli::{Args, Commands};

const ZRAM: &str = "/etc/systemd/zram-generator.conf";
const ZRAM_RESET: &str = "/sys/block/zram0/reset";
const SYSCTL: &str = "/etc/sysctl.d/90-tessos-swap.conf";
/// What the drop-in of `earlyoom.service` reads.
const LIMITS: &str = "/etc/tessos/memory.conf";
const PROTECTED: &str = "/etc/systemd/system/multi-user.target.wants/earlyoom.service";
/// The page file is on a subvolume of its own, because btrfs takes no snapshot of a subvolume that
/// holds a file in use as swap.
const SUBVOLUME: &str = "@swap";
const DIR: &str = "/var/swap";
const FILE: &str = "/var/swap/pagefile";
const MOUNT_UNIT: &str = "/etc/systemd/system/var-swap.mount";
const SWAP_UNIT: &str = "/etc/systemd/system/var-swap-pagefile.swap";
/// Where the whole btrfs is shown while the subvolume is made or removed.
const TOP: &str = "/run/tess-memory";
/// Exists in a system started from a snapshot, where nothing written to `/etc` stays.
const IN_SNAPSHOT: &str = "/run/tessos-snapshot";
const GIB: u64 = 1 << 30;
/// What a page file leaves free on the disk.
const SPARE: u64 = 5 * GIB;

/// The compressed memory by name, with its size for `zram-generator`.
const COMPRESSED: [(&str, &str); 3] = [
    ("auto", "min(ram / 2, 8192)"),
    ("half", "ram / 2"),
    ("full", "ram"),
];

/// Compressed memory, the page file and what happens when memory runs out.
#[derive(Args)]
struct Cli {
    #[command]
    command: Action,
}

#[derive(Commands)]
enum Action {
    /// Print the state for the apps.
    Report,
    /// Set the compressed memory: off, auto (half, 8 GB at most), half or full.
    Compressed {
        #[arg(positional)]
        size: String,
    },
    /// Set the size of the page file in GB, or 0 for none.
    PageFile {
        #[arg(positional)]
        gb: u64,
    },
    /// Close the largest program when memory runs out: on or off.
    Protection {
        #[arg(positional)]
        state: String,
    },
}

fn run(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| format!("can't run {program}: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned());
    }
    let said = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    Err(if said.is_empty() {
        format!("{program} {} failed", args.join(" "))
    } else {
        said
    })
}

fn systemctl(args: &[&str]) -> Result<(), String> {
    run("/usr/bin/systemctl", args).map(drop)
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn write(path: &str, text: &str) -> Result<(), String> {
    if let Some(dir) = Path::new(path).parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
    }
    g1::fs::write_atomic(Path::new(path), text.as_bytes())
        .map_err(|e| format!("can't write {path}: {e}"))
}

fn remove(path: &str) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("can't remove {path}: {e}"))
        }
        _ => Ok(()),
    }
}

/// The name of the compressed memory that the text of [`ZRAM`] sets; `custom` for a size of the
/// owner's own.
fn compressed(conf: &str) -> &'static str {
    let mut lines = conf.lines().map(str::trim);
    if !lines.any(|line| line == "[zram0]") {
        return "off";
    }
    let size = lines
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .find(|(key, _)| key.trim() == "zram-size")
        .map_or("", |(_, size)| size.trim());
    COMPRESSED
        .iter()
        .find(|(_, known)| *known == size)
        .map_or("custom", |(name, _)| name)
}

/// The text of [`ZRAM`] for a name; `None` for an unknown one.
fn zram_conf(name: &str) -> Option<String> {
    if name == "off" {
        return Some("# Compressed memory is off.\n".into());
    }
    let (_, size) = COMPRESSED.iter().find(|(known, _)| *known == name)?;
    Some(format!(
        "[zram0]\nzram-size = {size}\ncompression-algorithm = zstd\n"
    ))
}

/// How eagerly the kernel swaps. To memory that is cheap, so it starts early; to a disk it isn't.
/// Neither gains from reading neighbouring pages along.
fn sysctl_conf(compressed: bool) -> String {
    let swappiness = if compressed { 180 } else { 60 };
    format!("vm.swappiness = {swappiness}\nvm.page-cluster = 0\n")
}

/// The size and use of a swap, in bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Swap {
    size: u64,
    used: u64,
}

/// The compressed memory and the page file in the text of `/proc/swaps`, then all swap.
fn swaps(text: &str) -> (Swap, Swap, u64) {
    let (mut zram, mut file, mut all) = (Swap::default(), Swap::default(), 0);
    for line in text.lines().skip(1) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let [name, _, size, used, ..] = words[..] else {
            continue;
        };
        let bytes = |kib: &str| kib.parse::<u64>().unwrap_or(0) << 10;
        let swap = Swap {
            size: bytes(size),
            used: bytes(used),
        };
        all += swap.size;
        if name.starts_with("/dev/zram") {
            zram = swap;
        } else if name == FILE {
            file = swap;
        }
    }
    (zram, file, all)
}

fn meminfo(text: &str, key: &str) -> u64 {
    text.lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
        .and_then(|rest| rest.split_whitespace().next()?.parse::<u64>().ok())
        .unwrap_or(0)
        << 10
}

/// How much of the swap may still be free, in percent, when programs are closed. Working from the
/// disk is what makes a computer freeze, so that starts when half of the page file is in use.
fn swap_limit(page_file: u64, all: u64) -> u64 {
    if all == 0 {
        return 10;
    }
    (page_file * 50).div_ceil(all).clamp(10, 50)
}

fn mount_unit(uuid: &str) -> String {
    format!(
        "[Unit]\nDescription=The folder of the page file\n\n[Mount]\n\
         What=/dev/disk/by-uuid/{uuid}\nWhere={DIR}\nType=btrfs\n\
         Options=subvol={SUBVOLUME},noatime\n"
    )
}

/// Compressed memory has priority 100, so the page file is used once that is full.
fn swap_unit() -> String {
    format!(
        "[Unit]\nDescription=The page file\nRequiresMountsFor={DIR}\n\n[Swap]\nWhat={FILE}\n\
         Priority=10\n\n[Install]\nWantedBy=swap.target\n"
    )
}

/// The bytes free for programs on the file system of `path`.
fn free(path: &str) -> u64 {
    run("/usr/bin/df", &["-B1", "--output=avail", path])
        .ok()
        .and_then(|out| out.lines().last()?.trim().parse().ok())
        .unwrap_or(0)
}

/// Whether what is in `swap` fits in memory, since turning it off brings all of it back.
fn fits(swap: Swap, available: u64) -> Result<(), String> {
    if swap.used + GIB / 2 > available && swap.used > 0 {
        return Err("Too much of it is in use now. Close some programs and try again.".into());
    }
    Ok(())
}

fn now() -> (Swap, Swap, u64, u64) {
    let (zram, file, all) = swaps(&read("/proc/swaps"));
    let available = meminfo(&read("/proc/meminfo"), "MemAvailable");
    (zram, file, all, available)
}

/// Tells the protection how much swap there is now.
fn limits() -> Result<(), String> {
    let (_, file, all, _) = now();
    write(
        LIMITS,
        &format!("SWAP_PERCENT={}\n", swap_limit(file.size, all)),
    )?;
    if Path::new(PROTECTED).exists() {
        // Several changes in a row would reach the limit on restarts and leave it off.
        drop(systemctl(&["reset-failed", "earlyoom.service"]));
        systemctl(&["restart", "earlyoom.service"])?;
    }
    Ok(())
}

/// Frees the device of the compressed memory. Turning the swap off has udev open it for a moment,
/// and then the reset by its service fails.
fn reset_zram() -> Result<(), String> {
    let mut tries = 50;
    while Path::new(ZRAM_RESET).exists() {
        match std::fs::write(ZRAM_RESET, "1") {
            Ok(()) => break,
            Err(e) if tries == 0 => return Err(format!("can't free the compressed memory: {e}")),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
        tries -= 1;
    }
    Ok(())
}

fn change_zram(name: &str, conf: &str) -> Result<(), String> {
    let (zram, _, _, available) = now();
    if zram.size > 0 {
        fits(zram, available)?;
        systemctl(&["stop", "dev-zram0.swap"])?;
    }
    systemctl(&["stop", "systemd-zram-setup@zram0.service"])?;
    reset_zram()?;
    write(ZRAM, conf)?;
    write(SYSCTL, &sysctl_conf(name != "off"))?;
    run("/usr/bin/sysctl", &["-q", "-p", SYSCTL])?;
    systemctl(&["daemon-reload"])?;
    if name != "off" {
        systemctl(&["start", "dev-zram0.swap"])?;
    }
    Ok(())
}

fn set_compressed(name: &str) -> Result<(), String> {
    let conf = zram_conf(name).ok_or("the size is off, auto, half or full")?;
    let done = change_zram(name, &conf);
    done.and(limits())
}

/// Runs `job` with the whole btrfs of the system at [`TOP`].
fn with_top(uuid: &str, job: impl FnOnce(&str) -> Result<(), String>) -> Result<(), String> {
    std::fs::create_dir_all(TOP).map_err(|e| format!("can't make {TOP}: {e}"))?;
    let device = format!("/dev/disk/by-uuid/{uuid}");
    run("/usr/bin/mount", &["-o", "subvolid=5", &device, TOP])?;
    let done = job(&format!("{TOP}/{SUBVOLUME}"));
    let left = run("/usr/bin/umount", &[TOP]).map(drop);
    drop(std::fs::remove_dir(TOP));
    done.and(left)
}

/// Turns the page file off and deletes it with its subvolume.
fn remove_page_file(uuid: &str) -> Result<(), String> {
    let (_, file, _, available) = now();
    if file.size > 0 {
        fits(file, available)?;
        run("/usr/bin/swapoff", &[FILE])?;
    }
    if Path::new(SWAP_UNIT).exists() {
        systemctl(&["disable", "--now", "var-swap-pagefile.swap"])?;
        systemctl(&["stop", "var-swap.mount"])?;
    }
    remove(SWAP_UNIT)?;
    remove(MOUNT_UNIT)?;
    systemctl(&["daemon-reload"])?;
    with_top(uuid, |subvolume| {
        if !Path::new(subvolume).exists() {
            return Ok(());
        }
        remove(&format!("{subvolume}/pagefile"))?;
        run("/usr/bin/btrfs", &["subvolume", "delete", subvolume]).map(drop)
    })?;
    drop(std::fs::remove_dir(DIR));
    Ok(())
}

fn add_page_file(uuid: &str, gb: u64) -> Result<(), String> {
    with_top(uuid, |subvolume| {
        run("/usr/bin/btrfs", &["subvolume", "create", subvolume]).map(drop)
    })?;
    write(MOUNT_UNIT, &mount_unit(uuid))?;
    write(SWAP_UNIT, &swap_unit())?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["start", "var-swap.mount"])?;
    let size = format!("{gb}g");
    run(
        "/usr/bin/btrfs",
        &["filesystem", "mkswapfile", "--size", &size, FILE],
    )?;
    systemctl(&["enable", "--now", "var-swap-pagefile.swap"])
}

fn set_page_file(gb: u64) -> Result<(), String> {
    let root = |what| run("/usr/bin/findmnt", &["-no", what, "/"]);
    if root("FSTYPE")? != "btrfs" {
        return Err("A page file needs the system on btrfs.".into());
    }
    let uuid = root("UUID")?;
    let there = std::fs::metadata(FILE).map_or(0, |file| file.len());
    if gb > 0 && gb.saturating_mul(GIB).saturating_add(SPARE) > free("/") + there {
        return Err(format!("The disk has no room for {gb} GB."));
    }
    remove_page_file(&uuid)?;
    if gb > 0
        && let Err(error) = add_page_file(&uuid, gb)
    {
        // Half a page file would fail at each start.
        drop(remove_page_file(&uuid));
        drop(limits());
        return Err(error);
    }
    limits()
}

fn set_protection(on: bool) -> Result<(), String> {
    limits()?;
    let action = if on { "enable" } else { "disable" };
    systemctl(&[action, "--now", "earlyoom.service"])
}

fn report() -> String {
    let (zram, file, _, available) = now();
    let configured = Path::new(SWAP_UNIT).exists();
    let page_file = if configured && file.size == 0 {
        std::fs::metadata(FILE).map_or(0, |file| file.len())
    } else {
        file.size
    };
    let protected = Path::new(PROTECTED).exists();
    [
        (
            "total",
            meminfo(&read("/proc/meminfo"), "MemTotal").to_string(),
        ),
        ("available", available.to_string()),
        ("compressed", compressed(&read(ZRAM)).into()),
        ("compressed-size", zram.size.to_string()),
        ("compressed-used", zram.used.to_string()),
        ("page-file-size", page_file.to_string()),
        ("page-file-used", file.used.to_string()),
        ("room", free("/").saturating_sub(SPARE).to_string()),
        ("protection", if protected { "yes" } else { "no" }.into()),
    ]
    .map(|(key, value)| format!("{key}\t{value}\n"))
    .concat()
}

fn act(action: Action) -> Result<(), String> {
    if matches!(action, Action::Report) {
        print!("{}", report());
        return Ok(());
    }
    if run("/usr/bin/id", &["-u"])? != "0" {
        return Err("this needs root".into());
    }
    if Path::new(IN_SNAPSHOT).exists() {
        return Err("This system was started from a snapshot, where changes don't stay.".into());
    }
    match action {
        Action::Report => Ok(()),
        Action::Compressed { size } => set_compressed(&size),
        Action::PageFile { gb } => set_page_file(gb),
        Action::Protection { state } => match state.as_str() {
            "on" => set_protection(true),
            "off" => set_protection(false),
            _ => Err("the protection is on or off".into()),
        },
    }
}

fn main() -> ExitCode {
    match act(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_size_is_read_back() {
        for name in ["off", "auto", "half", "full"] {
            assert_eq!(compressed(&zram_conf(name).expect("known")), name);
        }
        assert_eq!(zram_conf("8"), None);
        assert_eq!(compressed("[zram0]\nzram-size = 4096\n"), "custom");
        assert_eq!(compressed("[zram1]\nzram-size = ram\n"), "off");
        assert_eq!(compressed(""), "off");
    }

    #[test]
    fn the_installer_sets_the_automatic_size() {
        let plan = include_str!("../../../installer/src/plan.rs");
        let quoted = |text: String| text.replace('\n', "\\n");
        assert!(plan.contains(&quoted(zram_conf("auto").expect("known"))));
        assert!(plan.contains(&quoted(sysctl_conf(true))));
    }

    #[test]
    fn swaps_are_told_apart() {
        let text = "Filename\tType\tSize\tUsed\tPriority\n\
                    /dev/zram0  partition 4194300 1024 100\n\
                    /var/swap/pagefile file 8388604 0 10\n/dev/sda2 partition 1024 0 -2\n";
        let (zram, file, all) = swaps(text);
        assert_eq!((zram.size, zram.used), (4_194_300 << 10, 1 << 20));
        assert_eq!((file.size, file.used), (8_388_604 << 10, 0));
        assert_eq!(all, (4_194_300 + 8_388_604 + 1024) << 10);
        assert_eq!(swaps("").2, 0);
    }

    #[test]
    fn programs_close_before_the_page_file_is_full() {
        assert_eq!(swap_limit(0, 0), 10);
        assert_eq!(swap_limit(0, 8 * GIB), 10);
        assert_eq!(swap_limit(8 * GIB, 16 * GIB), 25);
        assert_eq!(swap_limit(8 * GIB, 8 * GIB), 50);
    }

    #[test]
    fn swap_in_use_is_only_emptied_into_free_memory() {
        let swap = |used| Swap {
            size: 8 * GIB,
            used,
        };
        assert!(fits(swap(0), 0).is_ok());
        assert!(fits(swap(GIB), 2 * GIB).is_ok());
        assert!(fits(swap(2 * GIB), 2 * GIB).is_err());
        assert_eq!(
            meminfo("MemTotal:  16 kB\nMemAvailable: 8 kB\n", "MemAvailable"),
            8 << 10
        );
    }
}
