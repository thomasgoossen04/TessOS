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

use tess_strata::Catalog;

use crate::config::{Config, Gpu, Keyboard};
use crate::install::{self, Progress};
use crate::plan::{self, Ids, Step};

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

impl Machine {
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

    pub(crate) fn test_strata(&self, settings: &tess_agent::Strata) -> Result<(), &'static str> {
        match self {
            Machine::Real => settings.test_connection(),
            Machine::Simulated(sim) if sim.fail => Err("The simulated server did not answer."),
            Machine::Simulated(_) => Ok(()),
        }
    }

    /// The models Strata offers for this machine. Downloads Strata the first time.
    pub(crate) fn catalog(&self) -> Result<Catalog, String> {
        match self {
            Machine::Real => tess_strata::live_catalog(Path::new("/tmp/tess-strata")),
            Machine::Simulated(sim) => {
                std::thread::sleep(sim.pace * 4);
                if sim.fail {
                    Err("Simulated: could not download Strata.".into())
                } else {
                    Ok(simulated_catalog())
                }
            }
        }
    }

    /// The memory of the machine in GB, as Strata counts it.
    pub(crate) fn ram_gb(&self) -> f64 {
        match self {
            Machine::Real => std::fs::read_to_string("/proc/meminfo")
                .ok()
                .and_then(|info| memory_gb(&info))
                .unwrap_or_default(),
            Machine::Simulated(_) => 32.0,
        }
    }

    pub(crate) fn disks(&self) -> Result<Vec<Disk>, String> {
        match self {
            Machine::Real => real_disks(),
            Machine::Simulated(_) => Ok(simulated_disks()),
        }
    }

    pub(crate) fn gpus(&self) -> Vec<Gpu> {
        match self {
            Machine::Real => gpus(),
            Machine::Simulated(_) => vec![Gpu::Amd],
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
            efi: "0123abcd".into(),
        };
        let say = |line: String| drop(report.send(Progress::Line(line)));
        for step in plan::steps(config, &ids) {
            match step {
                Step::Stage { name, percent } => {
                    drop(report.send(Progress::Stage { name, percent }));
                }
                Step::Run { argv, .. } if argv.first().is_some_and(|a| a == "pacstrap") => {
                    say(format!("> {}", argv.join(" ")));
                    let packages: Vec<&String> = argv.iter().skip(3).collect();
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
                Step::Write { path, .. } | Step::Picture { path, .. } => {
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
    }
    Ok(disks)
}

/// The writable whole disks in the `KEY="value"` output of `lsblk -P`.
fn parse_disks(list: &str) -> Vec<Disk> {
    let field = |line: &str, key: &str| {
        let start = format!("{key}=\"");
        let from = if line.starts_with(&start) {
            start.len()
        } else {
            let spaced = format!(" {start}");
            line.find(&spaced)? + spaced.len()
        };
        let rest = line.get(from..)?;
        Some(rest.get(..rest.find('"')?)?.trim().to_string())
    };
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
                path,
            })
        })
        .collect()
}

fn memory_gb(meminfo: &str) -> Option<f64> {
    let line = meminfo.lines().find_map(|l| l.strip_prefix("MemTotal:"))?;
    let kib: f64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kib / f64::from(1 << 20))
}

fn simulated_catalog() -> Catalog {
    let model = |title: &str, family: &str, model: &str, download_gb, ram_gb, recommended| {
        tess_strata::Model {
            family: family.into(),
            title: title.into(),
            model: model.into(),
            name: format!("{family}-{}", model.to_ascii_lowercase()),
            about: "A made-up entry".into(),
            download_gb,
            ram_gb,
            words: "fits".into(),
            recommended,
        }
    };
    Catalog {
        gpu: true,
        models: vec![
            model("Swift 1.5", "swift", "IQ2_XS", 68.0, 19.0, true),
            model("Qwen4 35B", "qwen4-35b-a3b", "Balanced", 25.2, 19.0, false),
            model("Qwen 3.8", "unsloth", "Q8_0", 4000.0, 136.0, false),
        ],
    }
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
    };
    vec![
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
