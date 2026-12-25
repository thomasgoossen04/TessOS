//! The libvirt hook of `tess-vm`, `/etc/libvirt/hooks/qemu.d/tess-vm`. libvirt runs it as root when
//! a machine starts and stops, with the machine's XML on stdin. It frees a graphics card that
//! libvirt is about to hand over (`managed='yes'`), and gives its driver back afterwards. Moving
//! the card between drivers is libvirt's part. It also keeps the disk of an installed Windows from
//! being used here and in its machine at once, which would destroy what is on it. A hook must not call libvirt, which waits for it.

#![allow(clippy::print_stderr)]

use std::io::Read;
use std::os::unix::fs::{OpenOptionsExt, chown};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

/// NVIDIA's modules in the order they can go. Its driver doesn't let go of a card in use, and
/// unloading it leaves the card reset for the machine.
const NVIDIA: [&str; 4] = ["nvidia_drm", "nvidia_modeset", "nvidia_uvm", "nvidia"];
/// The units that keep a card open and can do without it for a while.
const SERVICES: [&str; 3] = [
    "tess-strata@*.service",
    "nvidia-persistenced.service",
    "nvidia-powerd.service",
];
/// The names of the shared memory of Looking Glass that this hook makes start with this.
const MEMORY: &str = "tess-vm-";
/// The description of the machines that run a Windows from a disk of this computer.
const INSTALLED: &str = "<description>tess-vm-installed</description>";
const RULES: &str = "/run/udev/rules.d";
const STATE: &str = "/run/tess-vm";
/// How often a card in use is looked at again, half a second apart.
const TRIES: u32 = 10;

/// The value of `name` in the first `<tag ...>` of `xml`.
fn attribute<'a>(xml: &'a str, tag: &str, name: &str) -> Option<&'a str> {
    let element = xml.split_once(&format!("<{tag} "))?.1.split_once('>')?.0;
    let value = element.split_once(&format!("{name}="))?.1;
    let quote = value.chars().next().filter(|c| "'\"".contains(*c))?;
    Some(value[1..].split_once(quote)?.0)
}

/// The addresses of the PCI devices that libvirt moves for the machine.
fn devices(xml: &str) -> Vec<String> {
    let number = |address: &str, name: &str| {
        let value = attribute(address, "address", name)?;
        u32::from_str_radix(value.trim_start_matches("0x"), 16).ok()
    };
    xml.split("<hostdev ")
        .skip(1)
        .filter_map(|rest| {
            let whole = format!("<hostdev {}", rest.split_once("</hostdev>")?.0);
            let managed = attribute(&whole, "hostdev", "managed") == Some("yes");
            let pci = attribute(&whole, "hostdev", "type") == Some("pci");
            let source = whole.split_once("<source")?.1.split_once("</source>")?.0;
            let at = |name| number(source, name);
            (managed && pci).then_some(())?;
            Some(format!(
                "{:04x}:{:02x}:{:02x}.{:x}",
                at("domain").unwrap_or(0),
                at("bus")?,
                at("slot")?,
                at("function")?
            ))
        })
        .collect()
}

/// The shared memory of Looking Glass in a machine that `tess-vm` made.
fn memory(xml: &str) -> Option<&str> {
    attribute(xml, "shmem", "name")
        .filter(|name| name.starts_with(MEMORY) && !name.contains(['/', '&']))
}

/// The disk of this computer that a machine of `tess-vm` runs Windows from.
fn disk(xml: &str) -> Option<&str> {
    let source = xml
        .split_once("<source dev='")
        .filter(|_| xml.contains(INSTALLED));
    let (disk, _) = source?.1.split_once('\'')?;
    disk.starts_with("/dev/disk/by-id/").then_some(disk)
}

/// The kernel's name of the disk and those of its partitions.
fn blocks(sys: &Path, disk: &str) -> Vec<String> {
    let entries = std::fs::read_dir(sys.join("class/block").join(disk));
    let mut names: Vec<String> = entries
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().join("partition").exists())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names.insert(0, disk.to_owned());
    names
}

/// Why this system still uses one of `blocks`, by the text of `/proc/self/mountinfo`.
fn used(sys: &Path, mounts: &str, blocks: &[String]) -> Result<(), String> {
    for block in blocks {
        let folder = sys.join("class/block").join(block);
        let number = read(&folder.join("dev"));
        let node = format!("/dev/{block}");
        let mount = mounts.lines().find_map(|line| {
            let (mount, source) = line.split_once(" - ")?;
            let mut fields = mount.split(' ').skip(2);
            let same = fields.next() == Some(&number) || source.split(' ').nth(1) == Some(&node);
            fields.nth(1).filter(|_| same)
        });
        if let Some(at) = mount {
            return Err(format!(
                "The disk of Windows is open here at {}. Eject it in Files and start the machine again.",
                at.replace("\\040", " ")
            ));
        }
        let holders = std::fs::read_dir(folder.join("holders"));
        if holders.is_ok_and(|mut holders| holders.next().is_some()) {
            return Err(format!("This system uses {node} of the disk of Windows."));
        }
    }
    Ok(())
}

/// The udev rule that has udisks, and with it Files and Disks, leave the disk alone.
fn hiding(disk: &str) -> String {
    let p = if disk.ends_with(|c: char| c.is_ascii_digit()) {
        "p"
    } else {
        ""
    };
    format!(
        "SUBSYSTEM==\"block\", KERNEL==\"{disk}|{disk}{p}[0-9]*\", ENV{{UDISKS_IGNORE}}=\"1\"\n"
    )
}

fn rule(machine: &str) -> PathBuf {
    Path::new(RULES).join(format!("99-tess-vm-{}.rules", machine.replace('/', "_")))
}

/// Has udev look at the disk again, and waits for it: it also resets who may open the disk, which
/// libvirt changes next.
fn apply_rules(blocks: &[String]) -> Result<(), String> {
    run("/usr/bin/udevadm", &["control", "--reload"])?;
    let paths: Vec<String> = blocks
        .iter()
        .map(|b| format!("/sys/class/block/{b}"))
        .collect();
    let mut arguments = vec!["trigger", "--settle"];
    arguments.extend(paths.iter().map(String::as_str));
    run("/usr/bin/udevadm", &arguments).map(drop)
}

/// Hides the disk from the desktop, then makes sure that nothing here uses it.
fn take_disk(machine: &str, link: &str) -> Result<(), String> {
    let device = std::fs::canonicalize(link)
        .map_err(|_| "The disk of Windows isn't in this computer.".to_owned())?;
    let name = device.file_name().unwrap_or_default().to_string_lossy();
    let sys = Path::new("/sys");
    let blocks = blocks(sys, &name);
    std::fs::create_dir_all(RULES)
        .and_then(|()| std::fs::write(rule(machine), hiding(&name)))
        .map_err(|e| format!("can't write to {RULES}: {e}"))?;
    apply_rules(&blocks)?;
    let mounts = std::fs::read_to_string("/proc/self/mountinfo")
        .map_err(|e| format!("can't see what is mounted: {e}"))?;
    used(sys, &mounts, &blocks)
}

fn give_disk_back(machine: &str, link: &str) {
    if std::fs::remove_file(rule(machine)).is_err() {
        return;
    }
    let device = std::fs::canonicalize(link).unwrap_or_default();
    let name = device.file_name().unwrap_or_default().to_string_lossy();
    if let Err(error) = apply_rules(&blocks(Path::new("/sys"), &name)) {
        eprintln!("tess-vm: {error}");
    }
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// What programs open to use the card.
fn nodes(sys: &Path, card: &str) -> Vec<String> {
    let device = sys.join("bus/pci/devices").join(card);
    let mut nodes: Vec<String> = std::fs::read_dir(device.join("drm"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| format!("/dev/dri/{}", entry.file_name().to_string_lossy()))
        .collect();
    if read(&device.join("vendor")) == "0x10de" {
        nodes.push("/dev/nvidia".into());
    }
    nodes
}

/// The names of the programs that have one of `nodes` open. NVIDIA's go by how they start: a
/// program that has only `/dev/nvidiactl` open holds its driver too.
fn holders(proc: &Path, nodes: &[String]) -> Vec<String> {
    let holds = |target: &Path| {
        let target = target.to_string_lossy();
        nodes.iter().any(|node| {
            target == node.as_str() || node == "/dev/nvidia" && target.starts_with(node.as_str())
        })
    };
    let mut names: Vec<String> = std::fs::read_dir(proc)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            name.to_string_lossy().bytes().all(|b| b.is_ascii_digit())
                && std::fs::read_dir(entry.path().join("fd"))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .any(|fd| std::fs::read_link(fd.path()).is_ok_and(|to| holds(&to)))
        })
        .map(|entry| read(&entry.path().join("comm")))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// `a, b and c`.
fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

fn run(program: &str, arguments: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(arguments)
        .output()
        .map_err(|e| format!("can't run {program}: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    Err(said.trim().replace('\n', " "))
}

/// Stops the services that hold cards and returns the ones that ran.
fn stop_services() -> Vec<String> {
    let mut arguments = vec!["list-units", "--state=active,activating", "--plain"];
    arguments.extend(["--no-legend", "--"]);
    arguments.extend(SERVICES);
    let running: Vec<String> = run("/usr/bin/systemctl", &arguments)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.split_whitespace().next().map(str::to_owned))
        .collect();
    systemctl("stop", &running);
    running
}

fn systemctl(action: &str, units: &[String]) {
    if units.is_empty() {
        return;
    }
    let mut arguments = vec![action, "--"];
    arguments.extend(units.iter().map(String::as_str));
    if let Err(error) = run("/usr/bin/systemctl", &arguments) {
        eprintln!("tess-vm: {error}");
    }
}

fn loaded(module: &str) -> bool {
    Path::new("/sys/module").join(module).exists()
}

fn load_nvidia() {
    for module in NVIDIA.iter().rev() {
        if let Err(error) = run("/usr/bin/modprobe", &[module]) {
            eprintln!("tess-vm: {error}");
        }
    }
}

/// Tries until it works or the time is up.
fn insist<T>(mut attempt: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    let mut result = attempt();
    for _ in 1..TRIES {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
        result = attempt();
    }
    result
}

fn free(card: &str) -> Result<(), String> {
    let nodes = nodes(Path::new("/sys"), card);
    insist(|| match holders(Path::new("/proc"), &nodes) {
        names if names.is_empty() => Ok(()),
        names => Err(format!(
            "The graphics card is in use by {}. Close that and start the machine again.",
            listed(&names)
        )),
    })?;
    if nodes.iter().any(|node| node == "/dev/nvidia") {
        for module in NVIDIA.iter().filter(|module| loaded(module)) {
            insist(|| run("/usr/bin/modprobe", &["-r", module])).map_err(|e| {
                format!("The driver of the graphics card doesn't let go of it: {e}")
            })?;
        }
    }
    run("/usr/bin/modprobe", &["vfio-pci"]).map(drop)
}

/// Makes the memory Looking Glass shares with the machine, for QEMU and the group that may use the
/// system's machines. QEMU would make it for itself alone.
fn make_memory(name: &str) -> Result<(), String> {
    let path = Path::new("/dev/shm").join(name);
    drop(std::fs::remove_file(&path));
    let id = |file: &str, name: &str| {
        read(Path::new(file)).lines().find_map(|line| {
            let mut fields = line.split(':');
            (fields.next()? == name).then(|| fields.nth(1)?.parse::<u32>().ok())?
        })
    };
    let made = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .and_then(|file| {
            let (user, group) = (
                id("/etc/passwd", "libvirt-qemu"),
                id("/etc/group", "libvirt"),
            );
            chown(&path, user, group)?;
            file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o660))
        });
    made.map_err(|e| format!("can't make {}: {e}", path.display()))
}

fn state(machine: &str) -> PathBuf {
    Path::new(STATE).join(machine.replace('/', "_"))
}

/// The card of the machine that has to be freed.
fn card(xml: &str) -> Option<String> {
    devices(xml).into_iter().find(|address| {
        let class = Path::new("/sys/bus/pci/devices")
            .join(address)
            .join("class");
        read(&class).starts_with("0x03")
    })
}

fn prepare(machine: &str, xml: &str) -> Result<(), String> {
    if let Some(disk) = disk(xml)
        && let Err(error) = take_disk(machine, disk)
    {
        give_disk_back(machine, disk);
        return Err(error);
    }
    if let Some(name) = memory(xml) {
        make_memory(name).inspect_err(|_| release(machine, xml))?;
    }
    let Some(card) = card(xml) else {
        return Ok(());
    };
    let nvidia = loaded("nvidia");
    let services = stop_services();
    let mut saved = services.join("\n");
    if nvidia {
        saved += "\nnvidia";
    }
    let done = std::fs::create_dir_all(STATE)
        .and_then(|()| std::fs::write(state(machine), saved))
        .map_err(|e| format!("can't write to {STATE}: {e}"))
        .and_then(|()| free(&card));
    if done.is_err() {
        release(machine, xml);
    }
    done
}

/// Puts back what [`prepare`] took away. libvirt also calls it after a start that failed.
fn release(machine: &str, xml: &str) {
    if let Some(disk) = disk(xml) {
        give_disk_back(machine, disk);
    }
    if let Some(name) = memory(xml) {
        drop(std::fs::remove_file(Path::new("/dev/shm").join(name)));
    }
    let Ok(saved) = std::fs::read_to_string(state(machine)) else {
        return;
    };
    drop(std::fs::remove_file(state(machine)));
    if saved.lines().any(|line| line == "nvidia") {
        load_nvidia();
    }
    let services: Vec<String> = saved
        .lines()
        .filter(|line| line.contains('.'))
        .map(str::to_owned)
        .collect();
    systemctl("start", &services);
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let mut xml = String::new();
    if std::io::stdin().read_to_string(&mut xml).is_err() {
        return ExitCode::SUCCESS;
    }
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match words[..] {
        [machine, "prepare", "begin", ..] => {
            if let Err(error) = prepare(machine, &xml) {
                eprintln!("tess-vm: {error}");
                return ExitCode::FAILURE;
            }
        }
        [machine, "release", "end", ..] => release(machine, &xml),
        _ => {}
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = "<domain type='kvm'><name>work</name><devices>
  <hostdev mode='subsystem' type='pci' managed='yes'>
    <driver name='vfio'/>
    <source>
      <address domain='0x0000' bus='0x0a' slot='0x00' function='0x1'/>
    </source>
    <address type='pci' domain='0x0000' bus='0x05' slot='0x00' function='0x0'/>
  </hostdev>
  <hostdev mode='subsystem' type='pci' managed='no'>
    <source><address domain='0x0000' bus='0x02' slot='0x00' function='0x0'/></source>
  </hostdev>
  <hostdev mode='subsystem' type='usb' managed='yes'>
    <source><address bus='1' device='3'/></source>
  </hostdev>
  <shmem name='tess-vm-work'><model type='ivshmem-plain'/></shmem>
</devices></domain>";

    #[test]
    fn only_devices_that_libvirt_moves_are_freed() {
        assert_eq!(devices(XML), ["0000:0a:00.1"]);
        assert!(devices("<domain><devices/></domain>").is_empty());
        assert_eq!(memory(XML), Some("tess-vm-work"));
        assert_eq!(memory(&XML.replace("tess-vm-", "../")), None);
        assert_eq!(memory(&XML.replace("tess-vm-", "tess-vm-/")), None);
    }

    #[test]
    fn programs_that_hold_the_card_are_named() {
        let root = std::env::temp_dir().join(format!("tess-vm-hook-{}", std::process::id()));
        let (sys, proc) = (root.join("sys"), root.join("proc"));
        let device = sys.join("bus/pci/devices/0000:01:00.0");
        for node in ["card0", "renderD129"] {
            std::fs::create_dir_all(device.join("drm").join(node)).expect("node");
        }
        std::fs::write(device.join("vendor"), "0x10de\n").expect("vendor");
        let mut found = nodes(&sys, "0000:01:00.0");
        found.sort();
        assert_eq!(
            found,
            ["/dev/dri/card0", "/dev/dri/renderD129", "/dev/nvidia"]
        );
        for (pid, name, open) in [
            ("10", "firefox", "/dev/nvidiactl"),
            ("11", "firefox", "/dev/dri/renderD129"),
            ("12", "Hyprland", "/dev/dri/card0"),
            ("13", "ghostty", "/dev/dri/renderD128"),
            ("14", "tess-files", "/dev/dri/card01"),
        ] {
            let fd = proc.join(pid).join("fd");
            std::fs::create_dir_all(&fd).expect("fd");
            std::fs::write(proc.join(pid).join("comm"), format!("{name}\n")).expect("comm");
            std::os::unix::fs::symlink(open, fd.join("7")).expect("open file");
        }
        let names = holders(&proc, &found);
        assert_eq!(names, ["Hyprland", "firefox"]);
        assert_eq!(listed(&names), "Hyprland and firefox");
        std::fs::remove_dir_all(root).expect("remove scratch");
    }

    #[test]
    fn only_the_disk_of_an_installed_windows_is_taken() {
        let xml = format!(
            "{INSTALLED}<source file='/a-boot.img'/><source dev='/dev/disk/by-id/ata-A' index='1'/>"
        );
        assert_eq!(disk(&xml), Some("/dev/disk/by-id/ata-A"));
        assert_eq!(disk(&xml.replace(INSTALLED, "")), None);
        assert_eq!(disk(&xml.replace("by-id/", "")), None);
        assert!(hiding("sda").contains("\"sda|sda[0-9]*\""));
        assert!(hiding("nvme0n1").contains("\"nvme0n1|nvme0n1p[0-9]*\""));
    }

    #[test]
    fn a_disk_in_use_here_stays_here() {
        let sys = std::env::temp_dir().join(format!("tess-vm-disk-{}", std::process::id()));
        let part = sys.join("class/block/sda/sda2");
        std::fs::create_dir_all(&part).expect("partition");
        std::fs::create_dir_all(sys.join("class/block/sda/queue")).expect("queue");
        std::fs::write(part.join("partition"), "2\n").expect("partition");
        let names = blocks(&sys, "sda");
        assert_eq!(names, ["sda", "sda2"]);
        let block = sys.join("class/block/sda2");
        std::fs::create_dir_all(block.join("holders")).expect("holders");
        std::fs::write(block.join("dev"), "8:2\n").expect("dev");
        std::fs::write(sys.join("class/block/sda/dev"), "8:0\n").expect("dev");
        let other = "30 1 8:18 / /mnt/files rw - ntfs3 /dev/sdb2 rw\n";
        assert_eq!(used(&sys, other, &names), Ok(()));
        let open = format!("{other}31 1 8:2 / /run/media/My\\040Disk rw - ntfs3 /dev/sda2 rw\n");
        let why = used(&sys, &open, &names).expect_err("mounted");
        assert!(why.contains("/run/media/My Disk"), "{why}");
        std::fs::create_dir(block.join("holders/dm-1")).expect("holder");
        assert!(used(&sys, other, &names).is_err());
        std::fs::remove_dir_all(sys).expect("remove scratch");
    }
}
