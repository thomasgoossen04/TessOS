//! The graphics card a machine can have for itself: finding one, and keeping the desktop off it.
//!
//! Setting a card aside takes two things. udev puts it on a seat of its own, so that Hyprland can't
//! open it, not even when it comes back from a machine. And a file in the owner's config has the
//! plugin's `hyprland.lua` hide the card's drivers from the programs of the session, which would
//! otherwise open every card they find.

use std::path::{Path, PathBuf};
use std::process::Command;

use g1::uic::tr;

const DEVICES: &str = "/sys/bus/pci/devices";
/// The names of PCI vendors and devices, from the package `hwdata`.
const PCI_IDS: &str = "/usr/share/hwdata/pci.ids";
/// Set by `hyprland.lua` to the address of the card that the session leaves alone.
pub(crate) const VARIABLE: &str = "TESSOS_VM_CARD";
/// What `hyprland.lua` sets to hide the card, which a program that wants it has to lose.
const HIDING: [&str; 3] = [
    VARIABLE,
    "VK_LOADER_DRIVERS_DISABLE",
    "__EGL_VENDOR_LIBRARY_FILENAMES",
];
const SEAT: &str = "seat-tessvm";
const GROUP: &str = "libvirt";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Card {
    /// The PCI address of the graphics, `0000:01:00.0`.
    pub address: String,
    pub vendor: String,
    pub name: String,
    /// Every function of the card, such as its sound, the graphics among them.
    pub functions: Vec<String>,
}

/// How far a card is on its way to a machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    /// The desktop uses it.
    Desktop,
    /// Set aside, which this session doesn't know of.
    NextLogin,
    Ready,
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn slot(address: &str) -> &str {
    address.rsplit_once('.').map_or(address, |(slot, _)| slot)
}

/// The second graphics card, or why it can't go to a machine. `None` with only one card.
pub(crate) fn find() -> Option<Result<Card, String>> {
    let found = find_in(Path::new(DEVICES))?;
    Some(found.map(|mut card| {
        let device = read(&Path::new(DEVICES).join(&card.address).join("device"));
        let ids = std::fs::read(PCI_IDS).unwrap_or_default();
        if let Some(name) = name(&String::from_utf8_lossy(&ids), &card.vendor, &device) {
            card.name = name;
        }
        card
    }))
}

fn find_in(devices: &Path) -> Option<Result<Card, String>> {
    let mut all: Vec<String> = std::fs::read_dir(devices)
        .ok()?
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    all.sort();
    let of = |address: &str, file: &str| read(&devices.join(address).join(file));
    let cards: Vec<&String> = all
        .iter()
        .filter(|address| of(address, "class").starts_with("0x03"))
        .collect();
    if cards.len() < 2 {
        return None;
    }
    let Some(card) = cards.iter().find(|a| of(a, "boot_vga") != "1") else {
        return Some(Err(tr!("The firmware starts on every card.")));
    };
    let vendor = of(card, "vendor");
    // The programs of the desktop open every card their driver runs.
    if cards.iter().any(|a| a != card && of(a, "vendor") == vendor) {
        return Some(Err(tr!(
            "Both cards are of the same make, so the desktop can't leave one of them alone."
        )));
    }
    let Ok(group) = std::fs::read_dir(devices.join(card.as_str()).join("iommu_group/devices"))
    else {
        return Some(Err(tr!(
            "Turn on the IOMMU in the firmware settings (AMD) or start with intel_iommu=on (Intel) to give a machine the second card."
        )));
    };
    let shared = group
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .any(|a| slot(&a) != slot(card) && !of(&a, "class").starts_with("0x0604"));
    if shared {
        return Some(Err(tr!(
            "The second card shares its IOMMU group with other devices, so it can't leave without them. Another slot may help."
        )));
    }
    Some(Ok(Card {
        address: (*card).clone(),
        name: match vendor.as_str() {
            "0x10de" => tr!("NVIDIA card"),
            "0x1002" => tr!("AMD card"),
            "0x8086" => tr!("Intel card"),
            _ => tr!("Second card"),
        },
        functions: all
            .iter()
            .filter(|a| slot(a) == slot(card))
            .cloned()
            .collect(),
        vendor,
    }))
}

/// The name a card is sold under, which the text of [`PCI_IDS`] has in brackets behind the chip's.
fn name(ids: &str, vendor: &str, device: &str) -> Option<String> {
    let (vendor, device) = (vendor.strip_prefix("0x")?, device.strip_prefix("0x")?);
    let line = ids
        .lines()
        .skip_while(|line| !line.starts_with(vendor))
        .skip(1)
        .take_while(|line| line.starts_with('\t') || line.starts_with('#'))
        .find_map(|line| line.strip_prefix('\t')?.strip_prefix(device))?
        .trim();
    let sold = line.split_once('[').and_then(|(_, s)| s.strip_suffix(']'));
    Some(sold.unwrap_or(line).to_owned())
}

fn config(home: &Path) -> PathBuf {
    home.join(".config/tessos/vm-card.conf")
}

pub(crate) fn stage(home: &Path, card: &Card) -> Stage {
    let saved = std::fs::read_to_string(config(home)).unwrap_or_default();
    let in_session = std::env::var(VARIABLE).ok();
    stage_of(&saved, in_session.as_deref(), in_group(), card)
}

fn stage_of(saved: &str, in_session: Option<&str>, in_group: bool, card: &Card) -> Stage {
    if !saved
        .lines()
        .any(|line| line == format!("address={}", card.address))
    {
        Stage::Desktop
    } else if in_group && in_session == Some(&card.address) {
        Stage::Ready
    } else {
        Stage::NextLogin
    }
}

/// Whether this program may use the system's libvirt. Without the group, asking it anything brings
/// up a password dialog.
pub(crate) fn in_group() -> bool {
    let groups = std::fs::read_to_string("/etc/group").unwrap_or_default();
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    has_group(&groups, &status)
}

fn has_group(groups: &str, status: &str) -> bool {
    let id = groups.lines().find_map(|line| {
        let mut fields = line.split(':');
        (fields.next()? == GROUP).then(|| fields.nth(1))?
    });
    let mine = status.lines().find_map(|line| line.strip_prefix("Groups:"));
    id.zip(mine)
        .is_some_and(|(id, mine)| mine.split_whitespace().any(|group| group == id))
}

/// Has udev put the card on `seat` for good. The dialog for the password comes from polkit.
fn attach(address: &str, seat: &str) -> Result<(), String> {
    let nodes = std::fs::read_dir(Path::new(DEVICES).join(address).join("drm"));
    let node = nodes
        .into_iter()
        .flatten()
        .flatten()
        .find(|entry| entry.file_name().to_string_lossy().starts_with("card"))
        .ok_or_else(|| tr!("The card has no driver here. Shut down the machine that has it."))?;
    let out = Command::new("/usr/bin/loginctl")
        .args(["attach", seat])
        .arg(node.path())
        .output()
        .map_err(|e| tr!("can't run loginctl: {error}", error = e))?;
    if out.status.success() {
        return Ok(());
    }
    Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
}

/// Keeps the desktop off the card from the next login.
pub(crate) fn set_aside(home: &Path, card: &Card) -> Result<(), String> {
    attach(&card.address, SEAT)?;
    let path = config(home);
    let text = format!("address={}\nvendor={}\n", card.address, card.vendor);
    std::fs::create_dir_all(home.join(".config/tessos"))
        .and_then(|()| std::fs::write(&path, text))
        .map_err(|e| {
            tr!(
                "can't write {path}: {error}",
                path = path.display(),
                error = e
            )
        })
}

/// Lets the desktop use the card again from the next login.
pub(crate) fn give_back(home: &Path) -> Result<(), String> {
    let path = config(home);
    let Ok(saved) = std::fs::read_to_string(&path) else {
        return Ok(());
    };
    let address = saved.lines().find_map(|l| l.strip_prefix("address="));
    // A card that is no longer in the computer has no seat to leave.
    if let Some(address) = address
        && Path::new(DEVICES).join(address).exists()
    {
        attach(address, "seat0")?;
    }
    std::fs::remove_file(&path).map_err(|e| {
        tr!(
            "can't remove {path}: {error}",
            path = path.display(),
            error = e
        )
    })
}

/// The command that runs `program` with the card in sight, where the session hides it.
pub(crate) fn with_card(program: &[String]) -> Result<Command, String> {
    let (name, arguments) = program.split_first().ok_or("Name a program to run.")?;
    let mut command = Command::new(name);
    command.args(arguments);
    if std::env::var_os(VARIABLE).is_some() {
        for variable in HIDING {
            command.env_remove(variable);
        }
    }
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Devices(PathBuf);

    impl Devices {
        fn new(name: &str) -> Devices {
            let dir = std::env::temp_dir().join(format!("tess-vm-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("scratch");
            Devices(dir)
        }

        fn add(&self, address: &str, vendor: &str, class: &str, boot: &str, group: &[&str]) {
            let dir = self.0.join(address);
            std::fs::create_dir_all(&dir).expect("device");
            for (file, text) in [("vendor", vendor), ("class", class), ("boot_vga", boot)] {
                std::fs::write(dir.join(file), format!("{text}\n")).expect("file");
            }
            for other in group {
                std::fs::create_dir_all(dir.join("iommu_group/devices").join(other))
                    .expect("group");
            }
        }
    }

    impl Drop for Devices {
        fn drop(&mut self) {
            drop(std::fs::remove_dir_all(&self.0));
        }
    }

    const GROUP_OF_CARD: [&str; 3] = ["0000:00:01.0", "0000:01:00.0", "0000:01:00.1"];

    #[test]
    fn a_second_card_goes_with_all_its_functions() {
        let devices = Devices::new("second");
        devices.add("0000:10:00.0", "0x1002", "0x030000", "1", &[]);
        assert_eq!(find_in(&devices.0), None);
        devices.add("0000:00:01.0", "0x1022", "0x060400", "", &[]);
        devices.add("0000:01:00.1", "0x10de", "0x040300", "", &[]);
        devices.add("0000:01:00.0", "0x10de", "0x030000", "0", &GROUP_OF_CARD);
        let card = find_in(&devices.0).expect("two cards").expect("card");
        assert_eq!(card.address, "0000:01:00.0");
        assert_eq!(card.functions, ["0000:01:00.0", "0000:01:00.1"]);
    }

    #[test]
    fn a_card_that_cannot_leave_alone_says_why() {
        let devices = Devices::new("stuck");
        let why = || find_in(&devices.0).expect("two cards").expect_err("stuck");
        devices.add("0000:10:00.0", "0x1002", "0x030000", "1", &[]);
        devices.add("0000:01:00.0", "0x10de", "0x030000", "0", &[]);
        assert!(why().contains("IOMMU in the firmware"));
        devices.add("0000:02:00.0", "0x144d", "0x010802", "", &[]);
        let group = ["0000:01:00.0", "0000:02:00.0"];
        devices.add("0000:01:00.0", "0x10de", "0x030000", "0", &group);
        assert!(why().contains("shares its IOMMU group"));
        devices.add("0000:01:00.0", "0x1002", "0x030000", "0", &GROUP_OF_CARD);
        assert!(why().contains("same make"));
    }

    #[test]
    fn a_card_is_called_what_it_is_sold_as() {
        let ids = "1002  AMD\n\t2c05  Wrong [Wrong]\n10de  NVIDIA Corporation\n\
                   \t2c05  GB203 [GeForce RTX 5070 Ti]\n\t\t1043 2c05  Sub\n\t2c06  GB203\n";
        let of = |device| name(ids, "0x10de", device);
        assert_eq!(of("0x2c05").as_deref(), Some("GeForce RTX 5070 Ti"));
        assert_eq!(of("0x2c06").as_deref(), Some("GB203"));
        assert_eq!(of("0xffff"), None);
    }

    #[test]
    fn a_card_is_ready_once_the_session_leaves_it_alone() {
        let card = Card {
            address: "0000:01:00.0".into(),
            vendor: "0x10de".into(),
            name: "RTX".into(),
            functions: Vec::new(),
        };
        let saved = "address=0000:01:00.0\nvendor=0x10de\n";
        let here = Some("0000:01:00.0");
        assert_eq!(stage_of("", here, true, &card), Stage::Desktop);
        assert_eq!(stage_of(saved, None, true, &card), Stage::NextLogin);
        assert_eq!(stage_of(saved, here, false, &card), Stage::NextLogin);
        assert_eq!(stage_of(saved, here, true, &card), Stage::Ready);
        let groups = "kvm:x:99:alex\nlibvirt:x:954:alex\n";
        assert!(has_group(groups, "Name:\tx\nGroups:\t10 954 \n"));
        assert!(!has_group(groups, "Groups:\t10 9540\n"));
        assert!(!has_group("kvm:x:99:\n", "Groups:\t99\n"));
    }
}
