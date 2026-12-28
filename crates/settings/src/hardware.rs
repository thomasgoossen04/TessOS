//! The computer's hardware for the About page, in words. Everything is read from `/sys`, `/proc`,
//! udev's data and `lsblk`, which need no root.

use g1::uic::tr;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Command;

/// The names of PCI vendors and devices, from the package `hwdata`.
const PCI_IDS: &str = "/usr/share/hwdata/pci.ids";
const GIB: f64 = (1u64 << 30) as f64;

/// A titled part of the computer with its `(name, value)` rows.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Part {
    pub(crate) title: String,
    pub(crate) rows: Vec<(String, String)>,
}

/// Every part this computer has; what can't be read is left out.
pub(crate) fn read() -> Vec<Part> {
    let pci = pci_devices();
    let names = fs::read(PCI_IDS).unwrap_or_default();
    let names = PciNames::parse(&String::from_utf8_lossy(&names), &pci);
    [
        (tr!("Motherboard"), board(Path::new("/sys/class/dmi/id"))),
        (tr!("Processor"), processor()),
        (
            tr!("Memory"),
            memory(
                &text(Path::new("/proc/meminfo")),
                &text(Path::new("/run/udev/data/+dmi:id")),
            ),
        ),
        (tr!("Graphics"), graphics(&pci, &names)),
        (tr!("Storage"), lsblk()),
        (tr!("Displays"), displays(Path::new("/sys/class/drm"))),
        (tr!("Network"), network(Path::new("/sys/class/net"), &names)),
        (
            tr!("Battery"),
            batteries(Path::new("/sys/class/power_supply")),
        ),
    ]
    .into_iter()
    .filter(|(_, rows)| !rows.is_empty())
    .map(|(title, rows)| Part { title, rows })
    .collect()
}

pub(crate) fn sample() -> Vec<Part> {
    let part = |title, rows: &[(&str, &str)]| Part {
        title,
        rows: rows.iter().map(|(k, v)| row(k, *v)).collect(),
    };
    vec![
        part(
            tr!("Motherboard"),
            &[
                ("Board", "Gigabyte B850M EAGLE WIFI6E"),
                ("Version", "1.0"),
                ("BIOS", "American Megatrends F10 · 10/19/2026"),
            ],
        ),
        part(
            tr!("Processor"),
            &[
                ("Model", "AMD Ryzen 7 9700X 8-Core Processor"),
                ("Cores", "8 cores, 16 threads"),
                ("Highest speed", "5.58 GHz"),
                ("L3 cache", "32 MB"),
            ],
        ),
        part(
            tr!("Memory"),
            &[
                ("Installed", "32 GB, 30.6 GiB usable"),
                ("Slots", "2 of 4 used, up to 128 GB"),
                ("Module 1", "16 GB DDR5 · 6000 MT/s · Predator BL.9BWWR.379"),
                ("Module 2", "16 GB DDR5 · 6000 MT/s · Predator BL.9BWWR.379"),
            ],
        ),
        part(
            tr!("Graphics"),
            &[
                ("Card 1", "NVIDIA GeForce RTX 5070 Ti"),
                ("Memory", "16 GB"),
                ("Driver", "nvidia 620.85.02"),
                ("Card 2", "AMD Radeon 610M"),
                ("Memory", "2 GB"),
                ("Driver", "amdgpu"),
            ],
        ),
        part(
            tr!("Storage"),
            &[("nvme0n1", "Samsung SSD 980 1TB · 1 TB NVMe SSD")],
        ),
        part(
            tr!("Displays"),
            &[("DP-1", "MO27Q2A · 2560x1440 · 27 inch")],
        ),
        part(
            tr!("Network"),
            &[(
                "Wi-Fi",
                "Realtek RTL8852CE PCIe 802.11ax Wireless Network Controller",
            )],
        ),
    ]
}

fn row(name: &str, value: impl Into<String>) -> (String, String) {
    (name.to_owned(), value.into())
}

fn text(path: &Path) -> String {
    let bytes = fs::read(path).unwrap_or_default();
    String::from_utf8_lossy(&bytes).trim().to_owned()
}

fn number(path: &Path) -> Option<u64> {
    text(path).parse().ok()
}

/// The entries of a folder in `/sys`, by name.
fn entries(folder: &Path) -> Vec<(String, std::path::PathBuf)> {
    let mut found: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| {
            (
                entry.file_name().to_string_lossy().into_owned(),
                entry.path(),
            )
        })
        .collect();
    found.sort();
    found
}

/// What a maker wrote into the firmware, unless it is one of the texts left there unfilled.
fn filled(value: &str) -> Option<&str> {
    let value = value.trim();
    let lower = value.to_ascii_lowercase();
    let junk = value.chars().all(|c| !c.is_alphanumeric())
        || lower.starts_with("default string")
        || lower.starts_with("to be filled")
        || matches!(
            lower.as_str(),
            "x.x"
                | "unknown"
                | "none"
                | "n/a"
                | "not specified"
                | "not applicable"
                | "system manufacturer"
                | "system product name"
                | "system version"
                | "undefined"
        );
    (!junk).then_some(value)
}

/// A maker's name without its legal form: "Gigabyte Technology Co., Ltd." is "Gigabyte".
fn maker(name: &str) -> &str {
    match name {
        "Advanced Micro Devices, Inc. [AMD/ATI]" | "Advanced Micro Devices, Inc. [AMD]" => {
            return "AMD";
        }
        _ => {}
    }
    let end = [
        " Technology",
        " Technologies",
        " Semiconductor",
        " International",
        " Corporation",
        " Corp",
        " COMPUTER",
        " Computer",
        " Co.",
        ", Inc",
        " Inc",
        ", Ltd",
        " Ltd",
        ", LLC",
        " LLC",
        " Limited",
        " Electronics",
        " GmbH",
    ]
    .into_iter()
    .filter_map(|word| name.find(word))
    .min()
    .unwrap_or(name.len());
    name[..end].trim_end_matches(',')
}

/// `maker` before `name`, unless the name starts with it already.
fn named(maker: &str, name: &str) -> String {
    if name.to_lowercase().starts_with(&maker.to_lowercase()) {
        name.to_owned()
    } else {
        format!("{maker} {name}")
    }
}

fn board(dmi: &Path) -> Vec<(String, String)> {
    let get = |name: &str| {
        let value = text(&dmi.join(name));
        filled(&value).map(str::to_owned)
    };
    let with_maker = |vendor: &str, name: &str| {
        let name = get(name)?;
        Some(match get(vendor) {
            Some(vendor) => named(maker(&vendor), &name),
            None => name,
        })
    };
    let mut rows = Vec::new();
    let board = with_maker("board_vendor", "board_name");
    let model = with_maker("sys_vendor", "product_name").map(|model| {
        // Lenovo has the name people know in the version.
        match get("product_version").filter(|version| version.contains(' ')) {
            Some(version) => format!("{model} ({version})"),
            None => model,
        }
    });
    // A computer built from parts has the board's name as its own.
    if let Some(model) = model
        && Some(&model) != board.as_ref()
    {
        rows.push(row(&tr!("Computer model"), model));
    }
    if let Some(board) = board {
        rows.push(row(&tr!("Board"), board));
    }
    if let Some(version) = get("board_version") {
        rows.push(row(&tr!("Version"), version));
    }
    if let Some(version) = with_maker("bios_vendor", "bios_version") {
        rows.push(row(
            "BIOS",
            match get("bios_date") {
                Some(date) => format!("{version} · {date}"),
                None => version,
            },
        ));
    }
    rows
}

fn processor() -> Vec<(String, String)> {
    let mut rows = cpu(&text(Path::new("/proc/cpuinfo")));
    let mut khz = 0;
    let mut caches = BTreeSet::new();
    for (name, path) in entries(Path::new("/sys/devices/system/cpu")) {
        if !name.starts_with("cpu") {
            continue;
        }
        khz = khz.max(number(&path.join("cpufreq/cpuinfo_max_freq")).unwrap_or(0));
        let cache = path.join("cache/index3");
        if let Some(kib) = text(&cache.join("size"))
            .strip_suffix('K')
            .and_then(|kib| kib.parse::<u64>().ok())
        {
            // Processors that share a cache each list it.
            caches.insert((text(&cache.join("shared_cpu_list")), kib));
        }
    }
    if khz > 0 {
        rows.push(row(
            &tr!("Highest speed"),
            tr!("{e6} GHz", e6 = format!("{:.2}", khz as f64 / 1e6)),
        ));
    }
    let kib: u64 = caches.iter().map(|(_, kib)| kib).sum();
    if kib > 0 {
        rows.push(row(&tr!("L3 cache"), tr!("{kib} MB", kib = kib / 1024)));
    }
    rows
}

/// The model, cores and threads of `/proc/cpuinfo`.
fn cpu(info: &str) -> Vec<(String, String)> {
    let mut model = None;
    let mut threads = 0;
    let mut package = "0";
    // Each package's number of cores.
    let mut cores = BTreeMap::new();
    for (key, value) in info.lines().filter_map(|line| line.split_once(':')) {
        let value = value.trim();
        match key.trim() {
            "processor" => threads += 1,
            "model name" => model = Some(value),
            "physical id" => package = value,
            "cpu cores" => {
                cores.insert(package, value.parse::<u32>().unwrap_or(0));
            }
            _ => {}
        }
    }
    let mut rows = Vec::new();
    if let Some(model) = model {
        rows.push(row(&tr!("Model"), model));
    }
    let cores: u32 = cores.values().sum();
    if cores > 0 {
        rows.push(row(
            &tr!("Cores"),
            tr!(
                "{cores} cores, {threads} threads",
                cores = cores,
                threads = threads
            ),
        ));
    } else if threads > 0 {
        rows.push(row(&tr!("Threads"), threads.to_string()));
    }
    rows
}

/// The memory in `/proc/meminfo`, and the modules udev read from the firmware's tables.
fn memory(meminfo: &str, udev: &str) -> Vec<(String, String)> {
    let usable = meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))
        .and_then(|rest| rest.split_whitespace().next()?.parse::<f64>().ok())
        .map(|kib| kib * 1024.0 / GIB);
    let mut limit = None;
    let mut slots: BTreeMap<u32, BTreeMap<&str, &str>> = BTreeMap::new();
    for (key, value) in udev.lines().filter_map(|line| line.split_once('=')) {
        if key == "E:MEMORY_ARRAY_MAX_CAPACITY" {
            limit = value.parse::<f64>().ok();
        } else if let Some((slot, key)) = key
            .strip_prefix("E:MEMORY_DEVICE_")
            .and_then(|rest| rest.split_once('_'))
            && let Ok(slot) = slot.parse()
        {
            slots.entry(slot).or_default().insert(key, value);
        }
    }
    let size = |slot: &BTreeMap<&str, &str>| -> Option<f64> {
        slot.get("SIZE")?.parse().ok().filter(|size| *size > 0.0)
    };
    let modules: Vec<_> = slots
        .values()
        .filter_map(|slot| Some((slot, size(slot)?)))
        .collect();
    let mut rows = Vec::new();
    let installed: f64 = modules.iter().map(|(_, size)| size / GIB).sum();
    match usable {
        Some(usable) if installed > 0.0 => rows.push(row(
            &tr!("Installed"),
            tr!(
                "{installed} GB, {usable} GiB usable",
                installed = format!("{:.0}", installed),
                usable = format!("{:.1}", usable)
            ),
        )),
        Some(usable) => rows.push(row(
            &tr!("Usable"),
            tr!("{usable} GiB", usable = format!("{:.1}", usable)),
        )),
        None => {}
    }
    if !modules.is_empty() {
        let limit = limit.map_or_else(String::new, |max| format!(", up to {:.0} GB", max / GIB));
        rows.push(row(
            &tr!("Slots"),
            tr!(
                "{n} of {n2} used{limit}",
                n = modules.len(),
                n2 = slots.len(),
                limit = limit
            ),
        ));
    }
    for (i, (slot, size)) in modules.iter().enumerate() {
        let get = |key: &str| slot.get(key).and_then(|value| filled(value));
        let mut value = tr!("{gib} GB", gib = format!("{:.0}", size / GIB));
        if let Some(kind) = get("TYPE") {
            value += &format!(" {kind}");
        }
        if let Some(speed) = get("CONFIGURED_SPEED_MTS").or(get("SPEED_MTS")) {
            value += &format!(" · {speed} MT/s");
        }
        let model: Vec<&str> = [get("MANUFACTURER"), get("PART_NUMBER")]
            .into_iter()
            .flatten()
            .collect();
        if !model.is_empty() {
            value += &format!(" · {}", model.join(" "));
        }
        rows.push(row(&tr!("Module {i}", i = i + 1), value));
    }
    rows
}

#[derive(Debug, Clone, PartialEq)]
struct Pci {
    /// Its place, such as `0000:01:00.0`.
    slot: String,
    class: String,
    vendor: String,
    device: String,
    driver: String,
    /// Bytes of graphics memory, which only AMD's driver shows here.
    vram: Option<u64>,
}

fn pci_devices() -> Vec<Pci> {
    let id = |path: &Path| text(path).trim_start_matches("0x").to_owned();
    entries(Path::new("/sys/bus/pci/devices"))
        .into_iter()
        .map(|(slot, path)| Pci {
            slot,
            class: id(&path.join("class")),
            vendor: id(&path.join("vendor")),
            device: id(&path.join("device")),
            driver: fs::read_link(path.join("driver"))
                .ok()
                .and_then(|link| Some(link.file_name()?.to_string_lossy().into_owned()))
                .unwrap_or_default(),
            vram: number(&path.join("mem_info_vram_total")),
        })
        .collect()
}

/// The names of this computer's PCI devices, by slot.
struct PciNames(BTreeMap<String, String>);

impl PciNames {
    /// Looks `devices` up in the text of [`PCI_IDS`], where a device follows its vendor indented
    /// with a tab.
    fn parse(ids: &str, devices: &[Pci]) -> PciNames {
        let mut names = BTreeMap::new();
        let mut vendor = ("", "");
        for line in ids.lines() {
            // The classes at the end look like vendors.
            if line.starts_with("C ") {
                break;
            }
            if line.starts_with('#') || line.starts_with("\t\t") {
                continue;
            }
            if let Some((id, name)) = line.strip_prefix('\t').and_then(|l| l.split_once("  ")) {
                for pci in devices {
                    if pci.vendor == vendor.0 && pci.device == id {
                        let name = named(maker(vendor.1), &product(pci, name));
                        names.insert(pci.slot.clone(), name);
                    }
                }
            } else if let Some(found) = line.split_once("  ") {
                vendor = found;
                for pci in devices.iter().filter(|pci| pci.vendor == found.0) {
                    names.insert(
                        pci.slot.clone(),
                        format!("{} {}", maker(found.1), pci.device),
                    );
                }
            }
        }
        PciNames(names)
    }

    fn of(&self, slot: &str) -> Option<&str> {
        self.0.get(slot).map(String::as_str)
    }
}

/// The name a device is sold under. Graphics chips have it in brackets behind the chip's own:
/// `GB203 [GeForce RTX 5070 Ti]`.
fn product(pci: &Pci, name: &str) -> String {
    let sold = name
        .split_once('[')
        .and_then(|(_, rest)| rest.strip_suffix(']'));
    match sold {
        Some(sold) if pci.class.starts_with("03") => sold.to_owned(),
        _ => name.to_owned(),
    }
}

fn graphics(pci: &[Pci], names: &PciNames) -> Vec<(String, String)> {
    let cards: Vec<&Pci> = pci
        .iter()
        .filter(|pci| pci.class.starts_with("03"))
        .collect();
    let nvidia = if cards.iter().any(|card| card.driver == "nvidia") {
        Command::new("nvidia-smi")
            .args([
                "--query-gpu=pci.bus_id,name,memory.total",
                "--format=csv,noheader,nounits",
            ])
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
            .unwrap_or_default()
    } else {
        String::new()
    };
    let mut rows = Vec::new();
    for (i, card) in cards.iter().enumerate() {
        let told = nvidia_card(&nvidia, &card.slot);
        let name = told
            .as_ref()
            .map(|(name, _)| name.clone())
            .or_else(|| names.of(&card.slot).map(str::to_owned))
            .unwrap_or_else(|| format!("{}:{}", card.vendor, card.device));
        let title = if cards.len() > 1 {
            tr!("Card {i}", i = i + 1)
        } else {
            tr!("Card")
        };
        rows.push(row(&title, name));
        if let Some(bytes) = told.map(|(_, bytes)| bytes).or(card.vram)
            && bytes > 0
        {
            let gib = bytes as f64 / GIB;
            rows.push(row(
                &tr!("Memory"),
                if gib < 1.0 {
                    tr!("{bytes} MB", bytes = bytes >> 20)
                } else {
                    tr!("{gib} GB", gib = format!("{:.0}", gib))
                },
            ));
        }
        if !card.driver.is_empty() {
            // Only drivers from outside the kernel have a version of their own.
            let version = text(&Path::new("/sys/module").join(&card.driver).join("version"));
            rows.push(row(
                &tr!("Driver"),
                format!("{} {version}", card.driver).trim(),
            ));
        }
    }
    rows
}

/// The name and bytes of memory `nvidia-smi` lists for the card in `slot`. It writes the slot with
/// a longer first part.
fn nvidia_card(list: &str, slot: &str) -> Option<(String, u64)> {
    list.lines().find_map(|line| {
        let mut fields = line.split(',').map(str::trim);
        let bus = fields.next()?.to_lowercase();
        if !bus.ends_with(slot) {
            return None;
        }
        let name = fields.next()?.to_owned();
        let mib: u64 = fields.next()?.parse().unwrap_or(0);
        Some((name, mib << 20))
    })
}

fn lsblk() -> Vec<(String, String)> {
    Command::new("lsblk")
        .args(["-bdnP", "-o", "NAME,MODEL,SIZE,ROTA,TRAN,TYPE,RM"])
        .output()
        .map(|out| drives(&String::from_utf8_lossy(&out.stdout)))
        .unwrap_or_default()
}

/// The built-in drives in the `KEY="value"` lines of `lsblk`.
fn drives(list: &str) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    for line in list.lines() {
        let get = |key: &str| {
            let (_, rest) = format!(" {line}")
                .split_once(&format!(" {key}=\""))
                .map(|(a, b)| (a.to_owned(), b.to_owned()))?;
            Some(rest.split_once('"')?.0.trim().to_owned())
        };
        let field = |key: &str| get(key).unwrap_or_default();
        let bytes: f64 = field("SIZE").parse().unwrap_or(0.0);
        let name = field("NAME");
        if field("TYPE") != "disk" || field("RM") == "1" || bytes == 0.0 || name.starts_with("zram")
        {
            continue;
        }
        let kind = match (field("TRAN").as_str(), field("ROTA").as_str()) {
            ("usb", _) => tr!("USB drive"),
            ("nvme", _) => tr!("NVMe SSD"),
            (_, "1") => tr!("hard disk"),
            ("sata", _) => tr!("SATA SSD"),
            _ => tr!("drive"),
        };
        let size = if bytes >= 1e12 {
            // One digit, unless it is a zero.
            tr!("{round} TB", round = (bytes / 1e11).round() / 10.0)
        } else {
            tr!("{size} GB", size = format!("{:.0}", bytes / 1e9))
        };
        let model = field("MODEL");
        rows.push(row(
            &name,
            if model.is_empty() {
                format!("{size} {kind}")
            } else {
                format!("{model} · {size} {kind}")
            },
        ));
    }
    rows
}

/// The connected monitors, by connector.
fn displays(drm: &Path) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    for (name, path) in entries(drm) {
        let Some((_, connector)) = name.split_once('-') else {
            continue;
        };
        if text(&path.join("status")) != "connected" {
            continue;
        }
        let edid = fs::read(path.join("edid")).unwrap_or_default();
        let (model, inches) = monitor(&edid);
        let mut parts = vec![model.unwrap_or_else(|| {
            if connector.starts_with("eDP") {
                tr!("Built-in display")
            } else {
                tr!("Display")
            }
        })];
        // The first is the monitor's own.
        parts.extend(text(&path.join("modes")).lines().next().map(str::to_owned));
        parts.extend(inches.map(|inches| tr!("{inches} inch", inches = format!("{:.0}", inches))));
        rows.push(row(connector, parts.join(" · ")));
    }
    rows
}

/// The name and diagonal in inches a monitor gives in its EDID.
fn monitor(edid: &[u8]) -> (Option<String>, Option<f64>) {
    if edid.len() < 128 {
        return (None, None);
    }
    let name = edid[54..126]
        .chunks(18)
        .find(|block| block.starts_with(&[0, 0, 0, 0xfc]))
        .map(|block| {
            let text = String::from_utf8_lossy(&block[5..]);
            text.split('\n')
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned()
        })
        .filter(|name| !name.is_empty());
    // With one of them zero the other is an aspect ratio.
    let (width, height) = (f64::from(edid[21]), f64::from(edid[22]));
    let inches = (width > 0.0 && height > 0.0).then(|| width.hypot(height) / 2.54);
    (name, inches)
}

/// The network adapters that are hardware.
fn network(net: &Path, names: &PciNames) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    for (name, path) in entries(net) {
        let Ok(device) = path.join("device").canonicalize() else {
            continue;
        };
        let slot = device
            .file_name()
            .map(|slot| slot.to_string_lossy().into_owned())
            .unwrap_or_default();
        // A USB adapter's names are at the device its interface belongs to.
        let usb = device.parent().map(|usb| text(&usb.join("product")));
        let adapter = names
            .of(&slot)
            .map(str::to_owned)
            .or(usb.filter(|product| !product.is_empty()))
            .unwrap_or_else(|| name.clone());
        let kind = if path.join("wireless").exists() || path.join("phy80211").exists() {
            "Wi-Fi"
        } else {
            &tr!("Ethernet")
        };
        rows.push(row(kind, adapter));
    }
    rows
}

/// The computer's own batteries, without those of mice and headphones.
fn batteries(supplies: &Path) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    for (name, path) in entries(supplies) {
        if text(&path.join("type")) != "Battery" || text(&path.join("scope")) == "Device" {
            continue;
        }
        let model = [
            text(&path.join("manufacturer")),
            text(&path.join("model_name")),
        ];
        let model: Vec<&str> = model.iter().filter_map(|text| filled(text)).collect();
        if !model.is_empty() {
            rows.push(row(&name, model.join(" ")));
        }
        // In µWh, or µAh for the batteries that count charge.
        let capacity = |kind: &str| {
            let full = number(&path.join(format!("{kind}_full")))?;
            let new = number(&path.join(format!("{kind}_full_design"))).filter(|new| *new > 0)?;
            Some((full as f64, new as f64))
        };
        if let Some((full, new)) = capacity("energy").or_else(|| capacity("charge")) {
            rows.push(row(
                &tr!("Health"),
                tr!(
                    "Holds {new}% of what it did when new",
                    new = format!("{:.0}", full / new * 100.0)
                ),
            ));
        }
        if let Some(cycles) = number(&path.join("cycle_count")).filter(|cycles| *cycles > 0) {
            rows.push(row(&tr!("Charge cycles"), cycles.to_string()));
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(rows: &[(&str, &str)]) -> Vec<(String, String)> {
        rows.iter().map(|(k, v)| row(k, *v)).collect()
    }

    /// A folder with `files`, for the readers of `/sys`.
    fn folder(name: &str, files: &[(&str, &[u8])]) -> std::path::PathBuf {
        let root =
            std::env::temp_dir().join(format!("tess-settings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (file, content) in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().expect("parent")).expect("folder");
            fs::write(path, content).expect("file");
        }
        root
    }

    #[test]
    fn the_board_leaves_out_what_was_never_filled_in() {
        let dmi = folder(
            "dmi",
            &[
                ("sys_vendor", b"Gigabyte Technology Co., Ltd.\n"),
                ("product_name", b"B850M EAGLE\n"),
                ("product_version", b"Default string-ADO\n"),
                ("board_vendor", b"Gigabyte Technology Co., Ltd.\n"),
                ("board_name", b"B850M EAGLE\n"),
                ("board_version", b"x.x\n"),
                ("bios_vendor", b"American Megatrends International, LLC.\n"),
                ("bios_version", b"F10e\n"),
                ("bios_date", b"10/19/2026\n"),
            ],
        );
        assert_eq!(
            board(&dmi),
            rows(&[
                ("Board", "Gigabyte B850M EAGLE"),
                ("BIOS", "American Megatrends F10e · 10/19/2026"),
            ])
        );
        fs::write(dmi.join("sys_vendor"), "LENOVO\n").expect("vendor");
        fs::write(dmi.join("product_name"), "21K5\n").expect("name");
        fs::write(dmi.join("product_version"), "ThinkPad P14s\n").expect("version");
        fs::write(dmi.join("board_version"), "1.2\n").expect("board");
        let laptop = board(&dmi);
        assert_eq!(
            laptop[0],
            row("Computer model", "LENOVO 21K5 (ThinkPad P14s)")
        );
        assert_eq!(laptop[2], row("Version", "1.2"));
        let _ = fs::remove_dir_all(&dmi);
    }

    #[test]
    fn the_processors_cores_are_counted() {
        let thread = |n: u32, package: u32| {
            format!(
                "processor\t: {n}\nmodel name\t: AMD Ryzen 7\nphysical id\t: {package}\ncpu cores\t: 1\n\n"
            )
        };
        let two = [thread(0, 0), thread(1, 0), thread(2, 1), thread(3, 1)].concat();
        assert_eq!(
            cpu(&two),
            rows(&[("Model", "AMD Ryzen 7"), ("Cores", "2 cores, 4 threads")])
        );
    }

    #[test]
    fn the_memory_modules_are_listed_with_the_empty_slots() {
        let udev = "E:MEMORY_ARRAY_MAX_CAPACITY=137438953472\nE:MEMORY_DEVICE_0_PRESENT=0\n\
                    E:MEMORY_DEVICE_0_TYPE=Unknown\nE:MEMORY_DEVICE_1_SIZE=17179869184\n\
                    E:MEMORY_DEVICE_1_TYPE=DDR5\nE:MEMORY_DEVICE_1_TYPE_DETAIL=Synchronous\n\
                    E:MEMORY_DEVICE_1_CONFIGURED_SPEED_MTS=6000\n\
                    E:MEMORY_DEVICE_1_MANUFACTURER=Predator\nE:MEMORY_DEVICE_1_PART_NUMBER=BL.9";
        assert_eq!(
            memory("MemTotal:       16048640 kB\n", udev),
            rows(&[
                ("Installed", "16 GB, 15.3 GiB usable"),
                ("Slots", "1 of 2 used, up to 128 GB"),
                ("Module 1", "16 GB DDR5 · 6000 MT/s · Predator BL.9"),
            ])
        );
        assert_eq!(
            memory("MemTotal:       16048640 kB\n", ""),
            rows(&[("Usable", "15.3 GiB")])
        );
    }

    #[test]
    fn pci_devices_have_the_names_they_are_sold_under() {
        let pci = |slot: &str, class: &str, vendor: &str, device: &str| Pci {
            slot: slot.into(),
            class: class.into(),
            vendor: vendor.into(),
            device: device.into(),
            driver: "amdgpu-test".into(),
            vram: Some(2 << 30),
        };
        let devices = [
            pci("0000:01:00.0", "030000", "10de", "2c05"),
            pci("0000:07:00.0", "028000", "10ec", "c852"),
            pci("0000:10:00.0", "030000", "1002", "13c0"),
            pci("0000:11:00.0", "030000", "1002", "ffff"),
        ];
        let ids = "# list\n1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\
                   \t13c0  Granite Ridge [Radeon 610M]\n\t\t1458 d000  Board\n\
                   10de  NVIDIA Corporation\n\t13c0  GM204 [GeForce GTX 980]\n\
                   \t2c05  GB203 [GeForce RTX 5070 Ti]\n\
                   10ec  Realtek Semiconductor Co., Ltd.\n\tc852  RTL8852CE Controller [1T1R]\n\
                   C 03  Display controller\n";
        let names = PciNames::parse(ids, &devices);
        assert_eq!(names.of("0000:01:00.0"), Some("NVIDIA GeForce RTX 5070 Ti"));
        assert_eq!(
            names.of("0000:07:00.0"),
            Some("Realtek RTL8852CE Controller [1T1R]")
        );
        assert_eq!(names.of("0000:11:00.0"), Some("AMD ffff"));
        assert_eq!(
            graphics(&devices[2..3], &names),
            rows(&[
                ("Card", "AMD Radeon 610M"),
                ("Memory", "2 GB"),
                ("Driver", "amdgpu-test"),
            ])
        );
        assert_eq!(
            nvidia_card("00000000:0A:00.0, NVIDIA RTX, 16303\n", "0000:0a:00.0"),
            Some(("NVIDIA RTX".into(), 16303 << 20))
        );
    }

    #[test]
    fn drives_are_named_without_the_removable_ones() {
        let list = "NAME=\"sda\" MODEL=\"CT4000MX500SSD1\" SIZE=\"4000787030016\" ROTA=\"0\" TRAN=\"sata\" TYPE=\"disk\" RM=\"0\"\n\
                    NAME=\"nvme0n1\" MODEL=\"Samsung 980\" SIZE=\"500107862016\" ROTA=\"0\" TRAN=\"nvme\" TYPE=\"disk\" RM=\"0\"\n\
                    NAME=\"sdb\" MODEL=\"Stick\" SIZE=\"8000000000\" ROTA=\"1\" TRAN=\"usb\" TYPE=\"disk\" RM=\"1\"\n\
                    NAME=\"zram0\" MODEL=\"\" SIZE=\"8000000000\" ROTA=\"0\" TRAN=\"\" TYPE=\"disk\" RM=\"0\"\n\
                    NAME=\"vda\" MODEL=\"\" SIZE=\"1500000000000\" ROTA=\"1\" TRAN=\"virtio\" TYPE=\"disk\" RM=\"0\"\n";
        assert_eq!(
            drives(list),
            rows(&[
                ("sda", "CT4000MX500SSD1 · 4 TB SATA SSD"),
                ("nvme0n1", "Samsung 980 · 500 GB NVMe SSD"),
                ("vda", "1.5 TB hard disk"),
            ])
        );
    }

    #[test]
    fn a_monitor_tells_its_name_and_size() {
        let mut edid = [0; 128];
        (edid[21], edid[22]) = (60, 34);
        edid[90..95].copy_from_slice(&[0, 0, 0, 0xfc, 0]);
        edid[95..108].copy_from_slice(b"MO27Q2A\n     ");
        let drm = folder(
            "drm",
            &[
                ("card1/dev", b"226:1"),
                ("card1-DP-1/status", b"disconnected\n"),
                ("card1-DP-2/status", b"connected\n"),
                ("card1-DP-2/modes", b"2560x1440\n1920x1080\n"),
                ("card1-DP-2/edid", &edid),
                ("card1-eDP-1/status", b"connected\n"),
            ],
        );
        assert_eq!(
            displays(&drm),
            rows(&[
                ("DP-2", "MO27Q2A · 2560x1440 · 27 inch"),
                ("eDP-1", "Built-in display"),
            ])
        );
        let _ = fs::remove_dir_all(&drm);
    }

    #[test]
    fn a_battery_shows_its_health_and_a_mouse_is_left_out() {
        let supplies = folder(
            "power",
            &[
                ("BAT0/type", b"Battery\n"),
                ("BAT0/manufacturer", b"SMP\n"),
                ("BAT0/model_name", b"5B10\n"),
                ("BAT0/energy_full", b"45000000\n"),
                ("BAT0/energy_full_design", b"50000000\n"),
                ("BAT0/cycle_count", b"0\n"),
                ("hidpp_battery_0/type", b"Battery\n"),
                ("hidpp_battery_0/scope", b"Device\n"),
                ("hidpp_battery_0/model_name", b"Mouse\n"),
            ],
        );
        assert_eq!(
            batteries(&supplies),
            rows(&[
                ("BAT0", "SMP 5B10"),
                ("Health", "Holds 90% of what it did when new"),
            ])
        );
        let _ = fs::remove_dir_all(&supplies);
    }
}
