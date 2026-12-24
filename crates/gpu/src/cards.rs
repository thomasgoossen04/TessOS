//! The graphics cards, read from `/sys` without waking one that sleeps.

use std::path::{Path, PathBuf};

/// Where the kernel lists the PCI devices.
pub const DEVICES: &str = "/sys/bus/pci/devices";
const PCI_IDS: &str = "/usr/share/hwdata/pci.ids";

/// Where a card sits: on the processor or as a card of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Integrated,
    Dedicated,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    /// The PCI address, such as `0000:01:00.0`.
    pub slot: String,
    /// The vendor's PCI id, four hex digits.
    pub vendor: String,
    pub device: String,
    /// The kernel driver that runs it.
    pub driver: String,
    pub kind: Kind,
}

impl Card {
    pub fn nvidia_driver(&self) -> bool {
        self.driver == "nvidia"
    }

    /// The name it is sold under, or its ids.
    pub fn name(&self) -> String {
        let ids = std::fs::read_to_string(PCI_IDS).unwrap_or_default();
        name_in(&ids, &self.vendor, &self.device)
            .unwrap_or_else(|| format!("{}:{}", self.vendor, self.device))
    }

    /// Whether it has power: `Some(false)` while it sleeps. `None` where the kernel doesn't say.
    pub fn awake(&self) -> Option<bool> {
        let status = read(
            &Path::new(DEVICES)
                .join(&self.slot)
                .join("power/runtime_status"),
        );
        match status.as_str() {
            "active" | "resuming" => Some(true),
            "suspended" | "suspending" => Some(false),
            _ => None,
        }
    }
}

impl Card {
    /// The names of the programs that have the card open, which keeps it from sleeping. Only the
    /// owner's own programs can be seen.
    pub fn users(&self) -> Vec<String> {
        let mut nodes: Vec<String> =
            std::fs::read_dir(Path::new(DEVICES).join(&self.slot).join("drm"))
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| entry.file_name().into_string().ok())
                .filter(|name| name.starts_with("card") || name.starts_with("renderD"))
                .map(|name| format!("/dev/dri/{name}"))
                .collect();
        // A program that has only `/dev/nvidiactl` open holds NVIDIA's driver too.
        if self.nvidia_driver() {
            nodes.push("/dev/nvidia".into());
        }
        users_of(Path::new("/proc"), &nodes)
    }
}

fn users_of(proc: &Path, nodes: &[String]) -> Vec<String> {
    let holds = |target: PathBuf| {
        target.to_str().is_some_and(|target| {
            nodes
                .iter()
                .any(|node| target == node || node == "/dev/nvidia" && target.starts_with(node))
        })
    };
    let mut names: Vec<String> = std::fs::read_dir(proc)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|process| {
            std::fs::read_dir(process.path().join("fd"))
                .into_iter()
                .flatten()
                .flatten()
                .any(|fd| std::fs::read_link(fd.path()).is_ok_and(holds))
        })
        .map(|process| read(&process.path().join("comm")))
        .filter(|name| !name.is_empty())
        .collect();
    names.sort();
    names.dedup();
    names
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// The cards in `devices` that a driver for drawing runs, by address. One given to a virtual
/// machine (`vfio-pci`) is not the desktop's to use.
pub fn cards_in(devices: &Path) -> Vec<Card> {
    let mut cards: Vec<Card> = std::fs::read_dir(devices)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !read(&path.join("class")).starts_with("0x03") {
                return None;
            }
            let driver = std::fs::read_link(path.join("driver")).ok()?;
            let driver = driver.file_name()?.to_str()?.to_owned();
            if !matches!(
                driver.as_str(),
                "amdgpu" | "i915" | "xe" | "nvidia" | "nouveau"
            ) {
                return None;
            }
            let id = |name: &str| read(&path.join(name)).trim_start_matches("0x").to_owned();
            let slot = entry.file_name().into_string().ok()?;
            let vendor = id("vendor");
            let kind = kind(&path, &slot, &vendor);
            Some(Card {
                slot,
                vendor,
                device: id("device"),
                driver,
                kind,
            })
        })
        .collect();
    cards.sort_by(|a, b| a.slot.cmp(&b.slot));
    cards
}

/// Intel's graphics on the processor are on the first bus. AMD's have a sensor for the voltage of
/// the chip's north bridge (`vddnb`), which its cards don't. NVIDIA makes only cards.
fn kind(path: &Path, slot: &str, vendor: &str) -> Kind {
    let integrated = match vendor {
        "8086" => slot.split(':').nth(1) == Some("00"),
        "1002" => hwmon_labels(path).any(|label| label == "vddnb"),
        _ => false,
    };
    if integrated {
        Kind::Integrated
    } else {
        Kind::Dedicated
    }
}

fn hwmon_labels(device: &Path) -> impl Iterator<Item = String> {
    let files = |dir: PathBuf| -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect()
    };
    files(device.join("hwmon"))
        .into_iter()
        .flat_map(files)
        .filter(|file| {
            file.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("in") && name.ends_with("_label"))
        })
        .map(|file| read(&file))
}

/// Looks a device up in the text of `pci.ids`, where it follows its vendor indented with a tab.
/// Graphics chips have the name they are sold under in brackets behind their own.
fn name_in(ids: &str, vendor: &str, device: &str) -> Option<String> {
    let mut maker = None;
    for line in ids.lines().filter(|line| !line.starts_with('#')) {
        if let Some(rest) = line.strip_prefix('\t') {
            if let (Some(maker), Some((id, name))) = (maker, rest.split_once("  "))
                && id == device
            {
                let sold = name
                    .split_once('[')
                    .and_then(|(_, rest)| rest.strip_suffix(']'))
                    .unwrap_or(name);
                return Some(format!("{maker} {sold}"));
            }
        } else if maker.is_some() {
            break;
        } else if let Some((id, name)) = line.split_once("  ")
            && id == vendor
        {
            maker = Some(match vendor {
                "1002" => "AMD",
                "8086" => "Intel",
                "10de" => "NVIDIA",
                _ => name,
            });
        }
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn card(slot: &str, vendor: &str, driver: &str, kind: Kind) -> Card {
        Card {
            slot: slot.into(),
            vendor: vendor.into(),
            device: "13c0".into(),
            driver: driver.into(),
            kind,
        }
    }

    #[test]
    fn integrated_graphics_are_told_from_cards() {
        let root = std::env::temp_dir().join(format!("tess-gpu-cards-{}", std::process::id()));
        let device = |slot: &str, vendor: &str, driver: &str, label: &str| {
            let dir = root.join(slot);
            std::fs::create_dir_all(dir.join("hwmon/hwmon3")).expect("scratch");
            std::fs::write(dir.join("class"), "0x030000\n").expect("class");
            std::fs::write(dir.join("vendor"), format!("0x{vendor}\n")).expect("vendor");
            std::fs::write(dir.join("device"), "0x13c0\n").expect("device");
            std::fs::write(dir.join("hwmon/hwmon3/in1_label"), label).expect("label");
            std::os::unix::fs::symlink(format!("../drivers/{driver}"), dir.join("driver"))
                .expect("driver");
        };
        device("0000:00:02.0", "8086", "i915", "");
        device("0000:01:00.0", "10de", "nvidia", "");
        device("0000:03:00.0", "8086", "xe", "");
        device("0000:0b:00.0", "1002", "amdgpu", "vddgfx\n");
        device("0000:65:00.0", "1002", "amdgpu", "vddnb\n");
        device("0000:66:00.0", "10de", "vfio-pci", "");
        let kinds: Vec<(String, Kind)> = cards_in(&root)
            .into_iter()
            .map(|card| (card.slot, card.kind))
            .collect();
        let expected = [
            ("0000:00:02.0", Kind::Integrated),
            ("0000:01:00.0", Kind::Dedicated),
            ("0000:03:00.0", Kind::Dedicated),
            ("0000:0b:00.0", Kind::Dedicated),
            ("0000:65:00.0", Kind::Integrated),
        ];
        assert_eq!(kinds, expected.map(|(slot, kind)| (slot.to_owned(), kind)));
        std::fs::remove_dir_all(root).expect("remove scratch");
    }

    #[test]
    fn the_programs_that_hold_a_card_are_found() {
        let root = std::env::temp_dir().join(format!("tess-gpu-users-{}", std::process::id()));
        let process = |pid: &str, name: &str, target: &str| {
            let dir = root.join(pid);
            std::fs::create_dir_all(dir.join("fd")).expect("scratch");
            std::fs::write(dir.join("comm"), format!("{name}\n")).expect("comm");
            std::os::unix::fs::symlink(target, dir.join("fd/3")).expect("fd");
        };
        process("1", "game", "/dev/dri/renderD128");
        process("2", "monitor", "/dev/nvidiactl");
        process("3", "editor", "/dev/dri/renderD129");
        let nodes = ["/dev/dri/renderD128".to_owned(), "/dev/nvidia".to_owned()];
        assert_eq!(users_of(&root, &nodes), ["game", "monitor"]);
        std::fs::remove_dir_all(root).expect("remove scratch");
    }

    #[test]
    fn cards_have_the_names_they_are_sold_under() {
        let ids = "1002  AMD/ATI\n\t13c0  Wrong\n10de  NVIDIA Corporation\n\
                   \t13c0  GM204 [GeForce GTX 980]\n\t\t1043 1  Sub\n8086  Intel Corporation\n";
        assert_eq!(
            name_in(ids, "10de", "13c0").as_deref(),
            Some("NVIDIA GeForce GTX 980")
        );
        assert_eq!(name_in(ids, "1002", "13c0").as_deref(), Some("AMD Wrong"));
        assert_eq!(name_in(ids, "8086", "13c0"), None);
    }
}
