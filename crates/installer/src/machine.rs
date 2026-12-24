//! The machine the wizard sets up: the live system, or made-up hardware for trying the wizard out.
//! Every call that reads or changes hardware goes through [`Machine`], so a simulated one touches
//! nothing.

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;

use crate::config::{Channel, Config, Esp, Gpu, KEYBOARDS, Keyboard};
use crate::install::{self, Progress};
use crate::plan::{self, Ids, LIVE_REPO, Step};

/// The smallest disk offered.
pub(crate) const MIN_DISK: u64 = 16 << 30;
const IWD: &str = "/var/lib/iwd";

#[derive(Debug, Clone)]
pub(crate) enum Machine {
    Real,
    Simulated(Sim),
}

/// Made-up hardware. Clones share the network connection.
#[derive(Debug, Clone)]
pub(crate) struct Sim {
    fail: bool,
    online: Arc<AtomicBool>,
    /// The length of one simulated step.
    pub(crate) pace: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Disk {
    pub path: String,
    pub size: u64,
    pub model: String,
    pub transport: String,
    /// Mounted, such as the stick the live system started from.
    pub in_use: bool,
    pub windows: Windows,
}

/// What erasing a disk does to a Windows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum Windows {
    #[default]
    None,
    /// Its files are on the disk.
    Installed,
    /// It is on another disk and starts from this one's EFI partition, which can be kept.
    StartsHere(Esp),
}

impl Windows {
    /// Why `config` would break it without the owner having said so, if it would.
    fn problem(&self, config: &Config) -> Option<String> {
        let disk = &config.disk;
        match self {
            _ if config.erase_windows && config.esp.is_none() => None,
            Windows::None | Windows::Installed if config.esp.is_some() => {
                Some(format!("{disk} has no EFI partition to keep"))
            }
            Windows::None => None,
            Windows::Installed => Some(format!(
                "Windows partitions on {disk} would be erased (--erase-windows allows it)"
            )),
            Windows::StartsHere(esp) if config.esp.as_ref() == Some(esp) => None,
            Windows::StartsHere(_) => Some(format!(
                "a Windows on another disk starts from {disk} and no longer would"
            )),
        }
    }
}

/// How the firmware is set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Firmware {
    /// It has no Secure Boot keys and takes those of the new system.
    pub setup_mode: bool,
    /// A TPM 2.0 is there and on.
    pub tpm: bool,
}

impl Disk {
    pub(crate) fn usable(&self) -> bool {
        !self.in_use && self.size >= MIN_DISK
    }

    pub(crate) fn capacity(&self) -> String {
        let gb = self.size as f64 / 1e9;
        if gb >= 1000.0 {
            format!("{:.1} TB", gb / 1000.0)
        } else {
            format!("{gb:.0} GB")
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Security {
    Open,
    Psk,
    /// Needs more than a password, which the wizard does not ask for.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wifi {
    pub name: String,
    pub security: Security,
    /// Bars of signal, up to four.
    pub strength: u8,
}

/// USB HID 1.11, section 6.2.1. Linux exposes bCountryCode in hexadecimal.
fn keyboard_country(country: &str) -> Option<usize> {
    let keymap = match u8::from_str_radix(country.trim(), 16).ok()? {
        2 => "be-latin1",
        6 => "dk-latin1",
        7 => "fi",
        8 => "fr-latin1",
        9 => "de-latin1",
        14 => "it",
        18 => "nl",
        19 => "no-latin1",
        21 => "pl",
        22 => "pt-latin1",
        25 => "es",
        26 => "sv-latin1",
        27 => "fr_CH-latin1",
        28 => "de_CH-latin1",
        32 => "uk",
        33 => "us",
        _ => return None,
    };
    KEYBOARDS.iter().position(|k| k.keymap == keymap)
}

impl Machine {
    pub(crate) fn keyboard(&self) -> Option<usize> {
        if self.is_simulated() {
            return None;
        }
        let devices = std::fs::read_dir("/dev/input/by-id").ok()?;
        let mut layouts = devices.flatten().filter_map(|entry| {
            if !entry.file_name().to_str()?.ends_with("-event-kbd") {
                return None;
            }
            let event = entry.path().canonicalize().ok()?;
            let path = Path::new("/sys/class/input")
                .join(event.file_name()?)
                .join("device/device/country");
            keyboard_country(&std::fs::read_to_string(path).ok()?)
        });
        let first = layouts.next()?;
        layouts.all(|k| k == first).then_some(first)
    }

    pub(crate) fn simulated(fail: bool) -> Machine {
        Machine::Simulated(Sim {
            fail,
            online: Arc::default(),
            pace: Duration::from_millis(200),
        })
    }

    pub(crate) fn is_simulated(&self) -> bool {
        matches!(self, Machine::Simulated(_))
    }

    pub(crate) fn disks(&self) -> Result<Vec<Disk>, String> {
        match self {
            Machine::Real => real_disks(),
            Machine::Simulated(_) => Ok(simulated_disks()),
        }
    }

    pub(crate) fn firmware(&self) -> Firmware {
        match self {
            Machine::Real => firmware(),
            Machine::Simulated(_) => Firmware {
                setup_mode: false,
                tpm: true,
            },
        }
    }

    pub(crate) fn gpus(&self) -> Vec<Gpu> {
        match self {
            Machine::Real => gpus(),
            Machine::Simulated(_) => vec![Gpu::Amd],
        }
    }

    /// The channel the live system was built for, by the server its repository names.
    pub(crate) fn channel(&self) -> Channel {
        match self {
            Machine::Real => channel(),
            Machine::Simulated(_) => Channel::Release,
        }
    }

    pub(crate) fn online(&self) -> bool {
        match self {
            Machine::Real => std::fs::read_to_string("/proc/net/route")
                .is_ok_and(|routes| has_default_route(&routes)),
            Machine::Simulated(sim) => sim.online.load(Ordering::Relaxed),
        }
    }

    /// The Wi-Fi networks in reach; takes a few seconds. Empty without a Wi-Fi adapter.
    pub(crate) fn scan(&self) -> Result<Vec<Wifi>, String> {
        match self {
            Machine::Real => real_scan(),
            Machine::Simulated(sim) => {
                std::thread::sleep(sim.pace * 4);
                Ok(simulated_networks())
            }
        }
    }

    /// Joins a network; returns once the machine is online.
    pub(crate) fn connect(&self, network: &Wifi, password: &str) -> Result<(), String> {
        match self {
            Machine::Real => real_connect(network, password),
            Machine::Simulated(sim) => {
                std::thread::sleep(sim.pace * 4);
                if network.security == Security::Psk && password == "wrong" {
                    return Err(format!("{} did not accept the password", network.name));
                }
                sim.online.store(true, Ordering::Relaxed);
                Ok(())
            }
        }
    }

    /// Sets the layout the wizard itself is typed with.
    pub(crate) fn set_keyboard(&self, keyboard: &Keyboard) -> Result<(), String> {
        match self {
            Machine::Real => {
                // Both values come from `KEYBOARDS`, so neither can leave the Lua strings.
                let lua = format!(
                    "hl.config({{ input = {{ kb_layout = \"{}\", kb_variant = \"{}\" }} }})",
                    keyboard.layout, keyboard.variant
                );
                output(&["hyprctl", "eval", &lua]).map(drop)
            }
            Machine::Simulated(_) => Ok(()),
        }
    }

    /// Installs `config`, reporting what happens; takes many minutes on a real machine.
    pub(crate) fn install(&self, config: &Config, report: &Sender<Progress>) -> Result<(), String> {
        match self {
            Machine::Real => {
                config.check()?;
                check_system(config)?;
                install::install(config, Some(report))
            }
            Machine::Simulated(sim) => {
                config.check()?;
                sim.install(config, report)
            }
        }
    }

    /// Opens a terminal of the live system beside the wizard; the simulation has none.
    pub(crate) fn open_terminal(&self) -> Result<(), String> {
        match self {
            Machine::Real => {
                let mut terminal = Command::new("tess-terminal")
                    .spawn()
                    .map_err(|e| format!("can't open a terminal: {e}"))?;
                // Waited for, so that a closed terminal does not stay behind as a process.
                std::thread::spawn(move || drop(terminal.wait()));
                Ok(())
            }
            Machine::Simulated(_) => Ok(()),
        }
    }

    pub(crate) fn restart(&self) -> Result<(), String> {
        match self {
            Machine::Real => output(&["systemctl", "reboot"]).map(drop),
            Machine::Simulated(_) => Ok(()),
        }
    }
}

impl Sim {
    /// Walks the real plan, saying what each step would do.
    fn install(&self, config: &Config, report: &Sender<Progress>) -> Result<(), String> {
        let ids = Ids {
            luks: "simulated-luks".into(),
            btrfs: "simulated-btrfs".into(),
            efi: config
                .esp
                .as_ref()
                .map_or_else(|| "0123abcd".into(), |esp| esp.volume.clone()),
        };
        let say = |line: String| drop(report.send(Progress::Line(line)));
        for step in plan::steps(config, &ids) {
            match step {
                Step::Stage { name, percent } => {
                    drop(report.send(Progress::Stage { name, percent }));
                }
                Step::Run { argv, .. } if argv.first().is_some_and(|a| a == "pacstrap") => {
                    say(format!("> {}", argv.join(" ")));
                    let packages: Vec<&String> = argv.iter().skip(5).collect();
                    say(format!("Packages ({}) ...", packages.len()));
                    for package in &packages {
                        std::thread::sleep(self.pace);
                        say(format!(" {package}-1-any downloading..."));
                    }
                    for package in &packages {
                        std::thread::sleep(self.pace);
                        say(format!("installing {package}..."));
                    }
                    if self.fail {
                        say("error: failed retrieving file 'core.db' (simulated)".into());
                        return Err("`pacstrap` failed: exit status: 1".into());
                    }
                }
                Step::Run { argv, .. } => {
                    std::thread::sleep(self.pace / 2);
                    say(format!("> {}", argv.join(" ")));
                }
                Step::Write { path, .. } => {
                    say(format!("> write {path}"));
                }
                Step::Link { path, to } => say(format!("> link {path} -> {to}")),
            }
        }
        Ok(())
    }
}

/// Checks the choices against the running system.
pub(crate) fn check_system(config: &Config) -> Result<(), String> {
    let kind = output(&["lsblk", "-dno", "TYPE", &config.disk])?;
    if kind.trim() != "disk" {
        return Err(format!("{} is not a whole disk", config.disk));
    }
    if in_use(&config.disk)? {
        return Err(format!("{} is in use", config.disk));
    }
    if let Some(problem) = windows(&config.disk)?.problem(config) {
        return Err(problem);
    }
    if !Path::new("/usr/share/zoneinfo")
        .join(&config.timezone)
        .is_file()
    {
        return Err(format!("unknown time zone {}", config.timezone));
    }
    Ok(())
}

fn in_use(disk: &str) -> Result<bool, String> {
    let mounts = output(&["lsblk", "-no", "MOUNTPOINTS", disk])?;
    Ok(!mounts.trim().is_empty())
}

fn firmware() -> Firmware {
    // A variable starts with four bytes of attributes.
    let mode = "/sys/firmware/efi/efivars/SetupMode-8be4df61-93ca-11d2-aa0d-00e098032b8c";
    Firmware {
        setup_mode: std::fs::read(mode).is_ok_and(|bytes| bytes.get(4) == Some(&1)),
        tpm: std::fs::read_to_string("/sys/class/tpm/tpm0/tpm_version_major")
            .is_ok_and(|version| version.trim() == "2"),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Partition {
    path: String,
    number: u32,
    kind: String,
    filesystem: String,
    uuid: String,
    size: u64,
}

/// The partitions in the `KEY="value"` output of `lsblk -P`.
fn parse_partitions(list: &str) -> Vec<Partition> {
    list.lines()
        .filter_map(|line| {
            Some(Partition {
                path: value(line, "PATH")?,
                number: value(line, "PARTN")?.parse().ok()?,
                kind: value(line, "PARTTYPE")?.to_lowercase(),
                filesystem: value(line, "FSTYPE")?,
                uuid: value(line, "UUID")?,
                size: value(line, "SIZE")?.parse().ok()?,
            })
        })
        .collect()
}

/// What of Windows is on a disk with these partitions. `starts` gives the free space of an EFI
/// partition with its boot loader.
fn find_windows(partitions: &[Partition], starts: impl Fn(&Partition) -> Option<u64>) -> Windows {
    const EFI: &str = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";
    // Smaller ones are recovery partitions.
    let files = partitions.iter().any(|partition| {
        ["ntfs", "BitLocker"].contains(&partition.filesystem.as_str()) && partition.size >= MIN_DISK
    });
    if files {
        return Windows::Installed;
    }
    let found = partitions
        .iter()
        .filter(|partition| partition.kind == EFI && partition.filesystem == "vfat")
        .find_map(|partition| Some((partition, starts(partition)?)));
    let Some((partition, free)) = found else {
        return Windows::None;
    };
    Windows::StartsHere(Esp {
        number: partition.number,
        volume: partition.uuid.replace('-', "").to_lowercase(),
        free,
        others: partitions
            .iter()
            .map(|other| other.number)
            .filter(|number| *number != partition.number)
            .collect(),
    })
}

pub(crate) fn windows(disk: &str) -> Result<Windows, String> {
    let columns = "PATH,PARTN,PARTTYPE,FSTYPE,UUID,SIZE";
    let list = output(&["lsblk", "-nbP", "-o", columns, disk])?;
    Ok(find_windows(&parse_partitions(&list), windows_loader))
}

/// The free space of the EFI partition if Windows starts from it. A partition that can't be read
/// counts as one without room, so that nobody erases it unknowingly.
fn windows_loader(partition: &Partition) -> Option<u64> {
    let folder = std::env::temp_dir().join(format!("tess-esp-{}", std::process::id()));
    let at = folder.to_string_lossy();
    let mounted = std::fs::create_dir_all(&folder).is_ok()
        && output(&["mount", "-t", "vfat", "-o", "ro", &partition.path, &at]).is_ok();
    if !mounted {
        drop(std::fs::remove_dir(&folder));
        return Some(0);
    }
    let there = folder.join("EFI/Microsoft/Boot/bootmgfw.efi").exists();
    let free = output(&["df", "--output=avail", "-B1", &at])
        .ok()
        .and_then(|text| text.lines().nth(1)?.trim().parse().ok())
        .unwrap_or(0);
    drop(output(&["umount", &at]));
    drop(std::fs::remove_dir(&folder));
    there.then_some(free)
}

/// `cargo xtask release --nightly` writes the file.
pub(crate) fn channel() -> Channel {
    let server = std::fs::read_to_string(format!("{LIVE_REPO}/server")).unwrap_or_default();
    if server.trim().ends_with("/nightly") {
        Channel::Nightly
    } else {
        Channel::Release
    }
}

/// Runs a command and returns what it printed.
pub(crate) fn output(argv: &[&str]) -> Result<String, String> {
    let (program, args) = argv.split_first().ok_or("empty command")?;
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("can't run {program}: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The graphics hardware of the running system.
pub(crate) fn gpus() -> Vec<Gpu> {
    pci_gpus(Path::new("/sys/bus/pci/devices"))
}

/// Read from the PCI devices, so that a card no driver has taken is found too.
fn pci_gpus(devices: &Path) -> Vec<Gpu> {
    let mut found: Vec<Gpu> = std::fs::read_dir(devices)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|device| {
            let read = |file| std::fs::read_to_string(device.path().join(file)).ok();
            // Display controllers; a card's sound device has its vendor too.
            read("class")?.starts_with("0x03").then_some(())?;
            Gpu::from_pci(&read("vendor")?, &read("device")?)
        })
        .collect();
    found.sort_by_key(|gpu| gpu.name());
    found.dedup();
    // NVIDIA's driver keeps nouveau out, so an older card beside a newer one goes without.
    if found.contains(&Gpu::Nvidia) {
        found.retain(|gpu| *gpu != Gpu::Nouveau);
    }
    found
}

fn real_disks() -> Result<Vec<Disk>, String> {
    let list = output(&["lsblk", "-dnbP", "-o", "PATH,SIZE,TYPE,MODEL,TRAN,RO"])?;
    let mut disks = parse_disks(&list);
    for disk in &mut disks {
        disk.in_use = in_use(&disk.path)?;
        if disk.usable() {
            disk.windows = windows(&disk.path)?;
        }
    }
    Ok(disks)
}

/// The value of `key` in a line of `lsblk -P`.
fn value(line: &str, key: &str) -> Option<String> {
    let start = format!("{key}=\"");
    let from = if line.starts_with(&start) {
        start.len()
    } else {
        let spaced = format!(" {start}");
        line.find(&spaced)? + spaced.len()
    };
    let rest = line.get(from..)?;
    Some(rest.get(..rest.find('"')?)?.trim().to_string())
}

/// The writable whole disks in the `KEY="value"` output of `lsblk -P`.
fn parse_disks(list: &str) -> Vec<Disk> {
    let field = value;
    list.lines()
        .filter_map(|line| {
            let path = field(line, "PATH")?;
            let whole = field(line, "TYPE")? == "disk"
                && field(line, "RO")? == "0"
                && !path.starts_with("/dev/zram");
            whole.then(|| Disk {
                size: field(line, "SIZE")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0),
                model: field(line, "MODEL").unwrap_or_default(),
                transport: field(line, "TRAN").unwrap_or_default(),
                in_use: false,
                windows: Windows::None,
                path,
            })
        })
        .collect()
}

fn has_default_route(routes: &str) -> bool {
    routes
        .lines()
        .any(|line| line.split_whitespace().nth(1) == Some("00000000"))
}

/// The name of the Wi-Fi adapter, if there is one.
fn station() -> Option<String> {
    std::fs::read_dir("/sys/class/net")
        .ok()?
        .flatten()
        .find(|net| net.path().join("phy80211").exists())
        .map(|net| net.file_name().to_string_lossy().into_owned())
}

fn real_scan() -> Result<Vec<Wifi>, String> {
    let Some(station) = station() else {
        return Ok(Vec::new());
    };
    // A scan already running is refused, and its results are as good.
    let _ = output(&["iwctl", "station", &station, "scan"]);
    std::thread::sleep(Duration::from_secs(4));
    output(&["iwctl", "station", &station, "get-networks"]).map(|list| parse_networks(&list))
}

/// Reads the table `iwctl station <name> get-networks` prints, with its terminal colors.
fn parse_networks(table: &str) -> Vec<Wifi> {
    // Missing bars of signal are printed too, in gray.
    const GRAY: &str = "\x1b[1;90m";
    let plain = |line: &str| {
        let mut text = String::new();
        let mut escape = false;
        for c in line.chars() {
            match c {
                '\x1b' => escape = true,
                _ if escape => escape = !c.is_ascii_alphabetic(),
                _ => text.push(c),
            }
        }
        text
    };
    table
        .lines()
        .filter_map(|line| {
            let shown = plain(line);
            let shown = shown.trim();
            let shown = shown.strip_prefix('>').unwrap_or(shown).trim();
            let (rest, signal) = shown.rsplit_once(char::is_whitespace)?;
            if !signal.chars().all(|c| c == '*') {
                return None;
            }
            let (name, kind) = rest.trim_end().rsplit_once(char::is_whitespace)?;
            let security = match kind {
                "open" => Security::Open,
                "psk" => Security::Psk,
                _ => Security::Other,
            };
            let tail = line.get(line.rfind(kind)? + kind.len()..)?;
            let stars = tail.get(tail.find('*')?..)?;
            let lit = stars.split(GRAY).next().unwrap_or(stars);
            Some(Wifi {
                name: name.trim().to_string(),
                security,
                strength: lit.matches('*').count().min(4) as u8,
            })
        })
        .collect()
}

/// The file iwd keeps the password of `network` in.
fn profile_name(network: &str) -> String {
    let plain = network
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || " _-".contains(c));
    if plain {
        format!("{network}.psk")
    } else {
        let hex: String = network.bytes().map(|b| format!("{b:02x}")).collect();
        format!("={hex}.psk")
    }
}

/// An iwd profile holding `password`, escaped as iwd reads it.
fn profile(password: &str) -> String {
    let escaped = password.replace('\\', "\\\\");
    let spaces = escaped.len() - escaped.trim_start_matches(' ').len();
    let escaped = "\\s".repeat(spaces) + escaped.trim_start_matches(' ');
    format!("[Security]\nPassphrase={escaped}\n")
}

/// Stores the password where the installer copies it from, and keeps it out of command lines.
fn real_connect(network: &Wifi, password: &str) -> Result<(), String> {
    let station = station().ok_or("no Wi-Fi adapter")?;
    let file = Path::new(IWD).join(profile_name(&network.name));
    if network.security == Security::Psk {
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&file)
            .and_then(|mut f| f.write_all(profile(password).as_bytes()))
            .map_err(|e| format!("can't save the Wi-Fi password: {e}"))?;
        // iwd notices the new file on its own.
        std::thread::sleep(Duration::from_secs(1));
    }
    let joined = output(&["iwctl", "station", &station, "connect", &network.name]).and_then(|_| {
        for _ in 0..40 {
            if Machine::Real.online() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        Err("no address was assigned".into())
    });
    joined.map_err(|e| {
        // A wrong password must not be tried again, nor be copied to the installed system.
        let _ = std::fs::remove_file(&file);
        format!("can't join {}: {e}", network.name)
    })
}

fn simulated_disks() -> Vec<Disk> {
    let disk = |path: &str, gb: u64, model: &str, transport: &str, in_use| Disk {
        path: path.into(),
        size: gb * 1_000_000_000,
        model: model.into(),
        transport: transport.into(),
        in_use,
        windows: Windows::None,
    };
    let starts_windows = Windows::StartsHere(Esp {
        number: 1,
        volume: "5a1ec0de".into(),
        free: 1_800_000_000,
        others: vec![2, 3],
    });
    vec![
        Disk {
            windows: starts_windows,
            ..disk("/dev/nvme1n1", 2000, "WD_BLACK SN850X 2TB", "nvme", false)
        },
        Disk {
            windows: Windows::Installed,
            ..disk("/dev/sdc", 500, "Crucial MX500", "sata", false)
        },
        disk(
            "/dev/nvme0n1",
            1000,
            "Samsung SSD 990 PRO 1TB",
            "nvme",
            false,
        ),
        disk("/dev/sda", 2000, "WDC WD20EZBX-00A", "sata", false),
        disk("/dev/sdb", 32, "SanDisk Ultra", "usb", true),
    ]
}

fn simulated_networks() -> Vec<Wifi> {
    let wifi = |name: &str, security, strength| Wifi {
        name: name.into(),
        security,
        strength,
    };
    vec![
        wifi("Tessellate", Security::Psk, 4),
        wifi("FRITZ!Box 7590", Security::Psk, 3),
        wifi("Café Free WiFi", Security::Open, 2),
        wifi("eduroam", Security::Other, 1),
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn hid_keyboard_country_is_hex_and_can_be_unspecified() {
        let layout = |code| super::keyboard_country(code).map(|i| super::KEYBOARDS[i].keymap);
        assert_eq!(layout("00"), None);
        assert_eq!(layout("ff"), None);
        assert_eq!(layout("12\n"), Some("nl"));
        assert_eq!(layout("20"), Some("uk"));
        assert_eq!(layout("1b"), Some("fr_CH-latin1"));
    }

    use super::*;

    #[test]
    fn finds_graphics_cards_without_a_driver() {
        let dir = std::env::temp_dir().join(format!("tess-gpus-{}", std::process::id()));
        for (name, class, vendor) in [
            ("a", "0x030000", "0x10de"),
            ("b", "0x040300", "0x8086"),
            ("c", "0x038000", "0x1002"),
        ] {
            let device = dir.join(name);
            std::fs::create_dir_all(&device).expect("device");
            for (file, value) in [("class", class), ("vendor", vendor), ("device", "0x2c05")] {
                std::fs::write(device.join(file), value).expect(file);
            }
        }
        let found = pci_gpus(&dir);
        std::fs::remove_dir_all(&dir).expect("clean up");
        assert_eq!(found, [Gpu::Amd, Gpu::Nvidia]);
    }

    #[test]
    fn lists_only_writable_disks() {
        let list = concat!(
            "PATH=\"/dev/sda\" SIZE=\"2000\" TYPE=\"disk\" MODEL=\"WD Blue\" TRAN=\"sata\" RO=\"0\"\n",
            "PATH=\"/dev/sr0\" SIZE=\"9\" TYPE=\"rom\" MODEL=\"\" TRAN=\"\" RO=\"0\"\n",
            "PATH=\"/dev/zram0\" SIZE=\"9\" TYPE=\"disk\" MODEL=\"\" TRAN=\"\" RO=\"0\"\n",
            "PATH=\"/dev/loop0\" SIZE=\"9\" TYPE=\"loop\" MODEL=\"\" TRAN=\"\" RO=\"1\"\n",
        );
        let disks = parse_disks(list);
        assert_eq!(disks.len(), 1);
        assert_eq!(disks[0].path, "/dev/sda");
        assert_eq!(disks[0].model, "WD Blue");
        assert_eq!(disks[0].size, 2000);
    }

    const EFI_LINE: &str = "PATH=\"/dev/nvme0n1p1\" PARTN=\"1\" \
        PARTTYPE=\"c12a7328-f81f-11d2-ba4b-00a0c93ec93b\" FSTYPE=\"vfat\" UUID=\"7F2A-19C4\" \
        SIZE=\"2147483648\"\n";

    #[test]
    fn windows_on_another_disk_is_found_by_its_boot_loader() {
        let list = format!(
            "PATH=\"/dev/nvme0n1\" PARTN=\"\" PARTTYPE=\"\" FSTYPE=\"\" UUID=\"\" SIZE=\"9\"\n\
             {EFI_LINE}\
             PATH=\"/dev/nvme0n1p2\" PARTN=\"2\" PARTTYPE=\"x\" FSTYPE=\"btrfs\" UUID=\"a\" \
             SIZE=\"900000000000\"\n"
        );
        let partitions = parse_partitions(&list);
        assert_eq!(partitions.len(), 2);
        let esp = Esp {
            number: 1,
            volume: "7f2a19c4".into(),
            free: 1 << 30,
            others: vec![2],
        };
        let found = find_windows(&partitions, |_| Some(1 << 30));
        assert_eq!(found, Windows::StartsHere(esp.clone()));
        assert_eq!(find_windows(&partitions, |_| None), Windows::None);

        let mut config = crate::config::example();
        assert!(found.problem(&config).is_some(), "it would be erased");
        config.esp = Some(esp.clone());
        assert_eq!(found.problem(&config), None);
        assert!(Windows::None.problem(&config).is_some());
        // The disk changed since it was looked at.
        config.esp = Some(Esp { number: 4, ..esp });
        assert!(found.problem(&config).is_some());
        config.esp = None;
        config.erase_windows = true;
        assert_eq!(found.problem(&config), None);
    }

    #[test]
    fn windows_on_the_disk_itself_is_erased_only_when_told() {
        let list = format!(
            "{EFI_LINE}PATH=\"/dev/nvme0n1p3\" PARTN=\"3\" PARTTYPE=\"y\" FSTYPE=\"ntfs\" \
             UUID=\"b\" SIZE=\"500000000000\"\n"
        );
        let found = find_windows(&parse_partitions(&list), |_| Some(0));
        assert_eq!(found, Windows::Installed);
        let mut config = crate::config::example();
        assert!(found.problem(&config).is_some());
        config.erase_windows = true;
        assert_eq!(found.problem(&config), None);
    }

    #[test]
    fn reads_the_network_table() {
        let table = "                Available networks\n\
             ------------------------------------------\n\
             \x20     Network name        Security   Signal\n\
             ------------------------------------------\n\
             \x20 \x1b[1;90m> \x1b[0m  My Home psk   psk   ****\n\
             \x20     Cafe                open   **\x1b[1;90m**\x1b[0m\n";
        let networks = parse_networks(table);
        assert_eq!(networks.len(), 2, "{networks:?}");
        assert_eq!(networks[0].name, "My Home psk");
        assert_eq!(networks[0].security, Security::Psk);
        assert_eq!(networks[0].strength, 4);
        assert_eq!(networks[1].security, Security::Open);
        assert_eq!(networks[1].strength, 2);
    }

    #[test]
    fn finds_the_default_route() {
        assert!(has_default_route(
            "Iface\tDestination\neth0\t00000000\t01\n"
        ));
        assert!(!has_default_route(
            "Iface\tDestination\neth0\t0000A8C0\t00\n"
        ));
    }

    #[test]
    fn names_and_fills_iwd_profiles() {
        assert_eq!(profile_name("My Home"), "My Home.psk");
        assert_eq!(profile_name("a/b"), "=612f62.psk");
        assert_eq!(profile(" p\\w"), "[Security]\nPassphrase=\\sp\\\\w\n");
    }
}
