//! The machines, as commands of libvirt's own tools. They run in the owner's session, except the
//! ones with a graphics card or a disk of this computer, which only the system's libvirt can hand
//! over.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use g1::uic::tr;

use crate::windows::{self, Installed};

const SESSION: &str = "qemu:///session";
const SYSTEM: &str = "qemu:///system";
/// The user the system's machines run as.
const QEMU_USER: &str = "libvirt-qemu";
/// Two frames of 4K fit in it.
const SHARED_MB: u32 = 128;

/// The description of the machines that run a [`Installed`] Windows. The hook knows them by it.
const INSTALLED: &str = "tess-vm-installed";

/// The memory through which Looking Glass gets a machine's screen. The hook knows it by its start.
fn shared_memory(name: &str) -> String {
    format!("tess-vm-{name}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum System {
    Windows11,
    Windows10,
    Linux,
}

impl System {
    pub(crate) const ALL: [System; 3] = [System::Windows11, System::Windows10, System::Linux];
    pub(crate) const NAMES: [&str; 3] = ["Windows 11", "Windows 10", "Linux"];

    /// What an ISO's file name says it installs.
    pub(crate) fn guess(iso: &str) -> System {
        let name = iso.to_ascii_lowercase();
        if !name.contains("win") {
            System::Linux
        } else if name.contains("10") && !name.contains("11") {
            System::Windows10
        } else {
            System::Windows11
        }
    }

    /// The name in libosinfo's database, from which virt-install picks devices the installer of
    /// the system has drivers for.
    fn osinfo(self) -> &'static str {
        match self {
            System::Windows11 => "win11",
            System::Windows10 => "win10",
            System::Linux => "linux2024",
        }
    }
}

/// What a new machine runs.
#[derive(Debug, Clone)]
pub(crate) enum Source {
    /// An ISO, which installs to a new disk that can grow to so many GB.
    Iso(PathBuf, u32),
    Installed(Installed),
}

/// A machine to create.
#[derive(Debug, Clone)]
pub(crate) struct NewVm {
    pub name: String,
    pub source: Source,
    pub system: System,
    pub memory_gb: u32,
    pub cpus: u32,
    /// The PCI functions of the graphics card it gets, if any.
    pub card: Vec<String>,
}

/// Where the disks of the owner's machines are.
fn images(home: &Path) -> PathBuf {
    home.join(".local/share/libvirt/images")
}

fn disk(home: &Path, name: &str) -> PathBuf {
    images(home).join(format!("{name}.qcow2"))
}

/// The disk with the boot loader for an installed Windows.
fn loader(home: &Path, name: &str) -> PathBuf {
    images(home).join(format!("{name}-boot.img"))
}

/// A comma ends an option of virt-install unless it is doubled.
fn escaped(path: &str) -> String {
    path.replace(',', ",,")
}

fn valid_name(name: &str) -> bool {
    name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

impl NewVm {
    /// The arguments of virt-install.
    pub(crate) fn arguments(&self, home: &Path) -> Result<Vec<String>, String> {
        if !valid_name(&self.name) {
            return Err(tr!("Name it with letters, numbers, - and _."));
        }
        let system = !self.card.is_empty() || matches!(self.source, Source::Installed(_));
        // Looking Glass can't connect to a machine that listens nowhere.
        let (connect, graphics) = if system {
            (SYSTEM, "spice,listen=127.0.0.1")
        } else {
            (SESSION, "spice")
        };
        let mut arguments: Vec<String> = [
            "--connect",
            connect,
            "--noautoconsole",
            "--name",
            &self.name,
            "--osinfo",
            self.system.osinfo(),
            "--memory",
            &(self.memory_gb * 1024).to_string(),
            "--vcpus",
            &self.cpus.to_string(),
            "--cpu",
            "host-passthrough",
            "--boot",
            "uefi",
            "--import",
            "--network",
            "user",
            "--graphics",
            graphics,
        ]
        .map(str::to_owned)
        .to_vec();
        for disk in self.disks(home)? {
            arguments.extend(["--disk".into(), disk]);
        }
        if let Source::Installed(_) = self.source {
            arguments.extend(["--metadata".into(), format!("description={INSTALLED}")]);
        }
        if self.system == System::Windows11 {
            arguments.extend(["--tpm".into(), "emulator,model=tpm-crb,version=2.0".into()]);
        }
        if !self.card.is_empty() {
            for function in &self.card {
                arguments.extend(["--hostdev".into(), function.clone()]);
            }
            let memory = shared_memory(&self.name);
            arguments.extend([
                "--shmem".into(),
                format!("name={memory},model.type=ivshmem-plain,size={SHARED_MB},size.unit=M"),
                // The card reaches all of the machine's memory, so none can be taken back.
                "--memballoon".into(),
                "none".into(),
            ]);
        }
        Ok(arguments)
    }

    /// The disks as virt-install's options, in the order they boot.
    fn disks(&self, home: &Path) -> Result<Vec<String>, String> {
        let odd = || tr!("The home folder has an odd name.");
        match &self.source {
            Source::Iso(iso, size) => {
                let iso = iso
                    .to_str()
                    .filter(|_| iso.is_absolute())
                    .ok_or_else(|| tr!("Enter the whole path of the ISO, from /."))?;
                let disk = if self.card.is_empty() {
                    format!("size={size}")
                } else {
                    let path = disk(home, &self.name);
                    format!("path={}", escaped(path.to_str().ok_or_else(odd)?))
                };
                // The empty disk doesn't boot, so the first start falls through to the ISO, and
                // every restart of the installer finds the disk.
                Ok(vec![
                    format!("{disk},format=qcow2,boot.order=1"),
                    format!("path={},device=cdrom,boot.order=2", escaped(iso)),
                ])
            }
            Source::Installed(windows) => {
                let mut disks = Vec::new();
                if !windows.own_loader {
                    let path = loader(home, &self.name);
                    let path = escaped(path.to_str().ok_or_else(odd)?);
                    disks.push(format!("path={path},format=raw,bus=sata,boot.order=1"));
                }
                // The kind of disk it is, for which Windows loads a driver at its start.
                let bus = if windows.nvme {
                    "bus=nvme,target.dev=nvme0n1,serial=tess-vm"
                } else {
                    "bus=sata"
                };
                disks.push(format!(
                    "path={},format=raw,{bus},cache=none,driver.discard=unmap,boot.order={}",
                    escaped(&windows.device.to_string_lossy()),
                    disks.len() + 1
                ));
                Ok(disks)
            }
        }
    }
}

/// How a machine is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Screen {
    /// The window of a machine without a card.
    Window,
    /// The same for a machine with a card, beside the screen of the card.
    Setup,
    /// The screen of the card, through Looking Glass.
    LookingGlass,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Vm {
    pub name: String,
    pub running: bool,
    pub screen: Screen,
    /// The disk of this computer whose Windows it runs.
    pub installed: Option<PathBuf>,
}

impl Vm {
    pub(crate) fn has_card(&self) -> bool {
        self.screen != Screen::Window
    }

    fn in_system(&self) -> bool {
        self.has_card() || self.installed.is_some()
    }

    fn connect(&self) -> &'static str {
        if self.in_system() { SYSTEM } else { SESSION }
    }

    fn virsh(&self, arguments: &[&str]) -> Result<String, String> {
        virsh(self.connect(), arguments)
    }
}

/// What went wrong, from everything a command said.
fn explain(said: &str) -> String {
    // The hook's own words, which libvirt passes on behind a long command line.
    if let Some((_, reason)) = said.rsplit_once("tess-vm: ") {
        return reason.lines().next().unwrap_or_default().trim().to_owned();
    }
    if said.contains("failed to setup container") {
        return tr!(
            "The firmware keeps the graphics card for itself. Turn off \"Kernel DMA Protection\" in the firmware settings and try again."
        );
    }
    let mut lines = said.lines().map(str::trim).filter(|line| !line.is_empty());
    let error = lines
        .clone()
        .find_map(|l| l.strip_prefix("ERROR").or_else(|| l.strip_prefix("error:")));
    error
        .or_else(|| lines.next_back())
        .map_or_else(|| tr!("The command failed."), |s| s.trim().to_owned())
}

fn output(program: &str, arguments: &[String]) -> Result<String, String> {
    let out = Command::new(program)
        .args(arguments)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| tr!("can't run {program}: {error}", program = program, error = e))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    Err(explain(&String::from_utf8_lossy(&out.stderr)))
}

fn virsh(connect: &str, arguments: &[&str]) -> Result<String, String> {
    let mut all = vec!["--connect".to_owned(), connect.to_owned()];
    all.extend(arguments.iter().map(|a| (*a).to_owned()));
    output("/usr/bin/virsh", &all)
}

/// The names in the output of `virsh list --name`.
fn names(list: &str) -> Vec<String> {
    list.lines()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The machine `name` of the system, stopped, by its XML. `None` for one that this app didn't make,
/// which is left to whatever did.
fn of_system(name: &str, xml: &str) -> Option<Vm> {
    let described = xml.contains(&format!("<description>{INSTALLED}</description>"));
    let disk = xml.split_once("<source dev='").filter(|_| described);
    let installed = disk.and_then(|(_, rest)| Some(rest.split_once('\'')?.0.into()));
    let screen = if xml.contains(&format!("'{}'", shared_memory(name))) {
        let video = xml.split_once("<video>")?.1.split_once("</video>")?.0;
        if video.contains("type='none'") {
            Screen::LookingGlass
        } else {
            Screen::Setup
        }
    } else {
        installed.as_ref()?;
        Screen::Window
    };
    Some(Vm {
        name: name.to_owned(),
        running: false,
        screen,
        installed,
    })
}

/// The machines of the session, and those of the system if this program may see them.
pub(crate) fn list(system: bool) -> Result<Vec<Vm>, String> {
    let both = |connect| -> Result<(Vec<String>, Vec<String>), String> {
        let running = names(&virsh(connect, &["list", "--name"])?);
        Ok((
            names(&virsh(connect, &["list", "--all", "--name"])?),
            running,
        ))
    };
    let (all, running) = both(SESSION)?;
    let mut vms: Vec<Vm> = all
        .into_iter()
        .map(|name| Vm {
            running: running.contains(&name),
            name,
            screen: Screen::Window,
            installed: None,
        })
        .collect();
    if system {
        let (all, running) = both(SYSTEM)?;
        for name in all {
            let xml = virsh(SYSTEM, &["dumpxml", "--domain", &name])?;
            if let Some(vm) = of_system(&name, &xml) {
                vms.push(Vm {
                    running: running.contains(&name),
                    ..vm
                });
            }
        }
    }
    vms.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(vms)
}

/// The folders on the way to `path` that belong to `owner` and that others can't pass through.
fn closed_folders(path: &Path, owner: u32) -> Vec<PathBuf> {
    path.ancestors()
        .skip(1)
        .filter(|dir| {
            std::fs::metadata(dir).is_ok_and(|m| m.uid() == owner && m.mode() & 0o001 == 0)
        })
        .map(Path::to_owned)
        .collect()
}

/// Lets the system's machines pass through the folders to `path`, without seeing what is in them.
fn let_through(path: &Path) -> Result<(), String> {
    let me = std::fs::metadata("/proc/self").map_err(|e| e.to_string())?;
    let entry = format!("u:{QEMU_USER}:x");
    for dir in closed_folders(path, me.uid()) {
        let dir = dir.to_string_lossy().into_owned();
        let arguments = ["-m".into(), entry.clone(), "--".into(), dir];
        output("/usr/bin/setfacl", &arguments)?;
    }
    Ok(())
}

/// Creates the machine and starts it.
pub(crate) fn create(new: &NewVm, home: &Path) -> Result<Vm, String> {
    let arguments = new.arguments(home)?;
    if let Source::Iso(iso, _) = &new.source
        && !iso.is_file()
    {
        return Err(tr!("There is no file {path}.", path = iso.display()));
    }
    let vm = Vm {
        name: new.name.clone(),
        running: true,
        screen: if new.card.is_empty() {
            Screen::Window
        } else {
            Screen::Setup
        },
        installed: match &new.source {
            Source::Iso(..) => None,
            Source::Installed(windows) => Some(windows.device.clone()),
        },
    };
    if !vm.in_system() {
        output("/usr/bin/virt-install", &arguments)?;
        return Ok(vm);
    }
    if vm.virsh(&["dominfo", "--domain", &vm.name]).is_ok() {
        return Err(tr!(
            "There is a machine called {name} already.",
            name = vm.name
        ));
    }
    let file = own_file(&vm, home);
    if file.exists() {
        return Err(tr!(
            "There is a disk {path} already.",
            path = file.display()
        ));
    }
    std::fs::create_dir_all(images(home))
        .map_err(|e| tr!("can't make a folder: {error}", error = e))?;
    let_through(&file)?;
    match &new.source {
        Source::Iso(iso, size) => {
            let_through(iso)?;
            let (path, size) = (file.to_string_lossy(), format!("{size}G"));
            let made = ["create", "-q", "-f", "qcow2", &path, &size].map(str::to_owned);
            output("/usr/bin/qemu-img", &made)?;
        }
        Source::Installed(windows) if !windows.own_loader => windows::make_loader(&file)?,
        Source::Installed(_) => {}
    }
    if let Err(error) = output("/usr/bin/virt-install", &arguments) {
        // A start that failed may leave the machine behind. Nothing of worth is in its file.
        drop(vm.virsh(&["undefine", "--nvram", "--tpm", "--domain", &vm.name]));
        drop(std::fs::remove_file(&file));
        return Err(error);
    }
    Ok(vm)
}

/// The file of a machine of the system that goes with it: its disk, or only the one with the boot
/// loader when it runs an installed Windows.
fn own_file(vm: &Vm, home: &Path) -> PathBuf {
    if vm.installed.is_some() {
        loader(home, &vm.name)
    } else {
        disk(home, &vm.name)
    }
}

pub(crate) fn start(vm: &Vm) -> Result<(), String> {
    vm.virsh(&["start", "--domain", &vm.name]).map(drop)
}

/// Asks the system in the machine to shut down.
pub(crate) fn shut_down(vm: &Vm) -> Result<(), String> {
    vm.virsh(&["shutdown", "--domain", &vm.name]).map(drop)
}

pub(crate) fn force_off(vm: &Vm) -> Result<(), String> {
    vm.virsh(&["destroy", "--domain", &vm.name]).map(drop)
}

/// Changes how a machine with a card is shown from its next start. Windows draws on the screen of
/// the card alone once the other one is gone.
pub(crate) fn set_screen(vm: &Vm, screen: Screen) -> Result<(), String> {
    let video = match screen {
        Screen::LookingGlass => "none",
        _ => "qxl",
    };
    let video = format!("clearxml=yes,model.type={video}");
    let arguments = ["--connect", SYSTEM, &vm.name, "--edit", "--video", &video];
    output("/usr/bin/virt-xml", &arguments.map(str::to_owned)).map(drop)
}

/// The program that shows the machine. `address` is what `virsh domdisplay` says.
fn viewer(vm: &Vm, address: &str) -> Result<Vec<String>, String> {
    if vm.screen != Screen::LookingGlass {
        let connect = vm.connect();
        let words = ["/usr/bin/virt-viewer", "--connect", connect, "--wait", "--"];
        let mut command = words.map(str::to_owned).to_vec();
        command.push(vm.name.clone());
        return Ok(command);
    }
    let (host, port) = address
        .trim()
        .strip_prefix("spice://")
        .and_then(|rest| rest.split_once(':'))
        .ok_or_else(|| tr!("The machine has no keyboard and mouse to connect to."))?;
    Ok(vec![
        "/usr/bin/looking-glass-client".into(),
        format!("app:shmFile=/dev/shm/{}", shared_memory(&vm.name)),
        format!("win:title={}", vm.name),
        format!("spice:host={host}"),
        format!("spice:port={port}"),
        // Keys such as Super go to the machine while its window has the keyboard.
        "input:grabKeyboardOnFocus=yes".into(),
    ])
}

/// Shows the machine in a window of its own.
pub(crate) fn open(vm: &Vm) -> Result<(), String> {
    let address = if vm.screen == Screen::LookingGlass {
        vm.virsh(&["domdisplay", "--type", "spice", "--domain", &vm.name])?
    } else {
        String::new()
    };
    let command = viewer(vm, &address)?;
    let mut viewer = Command::new(&command[0])
        .args(&command[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            tr!(
                "can't run {program}: {error}",
                program = command[0],
                error = e
            )
        })?;
    std::thread::spawn(move || drop(viewer.wait()));
    Ok(())
}

/// The targets of the disks in the output of `virsh domblklist --details`. The ISO is a `cdrom`
/// and never one of them.
fn parse_disks(details: &str) -> Vec<String> {
    details
        .lines()
        .filter_map(|line| {
            let mut columns = line.split_whitespace();
            let (_, device, target) = (columns.next()?, columns.next()?, columns.next()?);
            (device == "disk").then(|| target.to_owned())
        })
        .collect()
}

/// Deletes the machine and its own disks, and leaves the ISO and an installed Windows.
pub(crate) fn delete(vm: &Vm, home: &Path) -> Result<(), String> {
    let mut arguments = vec!["undefine", "--nvram", "--tpm", "--domain", &vm.name];
    if vm.in_system() {
        vm.virsh(&arguments)?;
        let file = own_file(vm, home);
        if vm.installed.is_some() && !file.exists() {
            return Ok(());
        }
        return std::fs::remove_file(&file).map_err(|e| {
            tr!(
                "can't delete {path}: {error}",
                path = file.display(),
                error = e
            )
        });
    }
    let details = vm.virsh(&["domblklist", "--details", "--domain", &vm.name])?;
    let disks = parse_disks(&details).join(",");
    if !disks.is_empty() {
        arguments.extend(["--storage", &disks]);
    }
    vm.virsh(&arguments).map(drop)
}

/// The ISO files in the owner's downloads.
pub(crate) fn isos(downloads: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(downloads)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("iso"))
        })
        .collect();
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn windows() -> NewVm {
        NewVm {
            name: "work".into(),
            source: Source::Iso("/home/alex/Downloads/Win11, x64.iso".into(), 128),
            system: System::Windows11,
            memory_gb: 8,
            cpus: 4,
            card: Vec::new(),
        }
    }

    fn home() -> &'static Path {
        Path::new("/home/alex")
    }

    #[test]
    fn a_new_machine_boots_its_disk_before_the_iso() {
        let arguments = windows().arguments(home()).expect("arguments");
        let has = |text: &str| arguments.iter().any(|a| a == text);
        assert!(has("size=128,format=qcow2,boot.order=1"));
        assert!(has(
            "path=/home/alex/Downloads/Win11,, x64.iso,device=cdrom,boot.order=2"
        ));
        assert!(has("8192") && has("--tpm") && has("win11"));
        let linux = NewVm {
            system: System::Linux,
            ..windows()
        };
        assert!(
            !linux
                .arguments(home())
                .expect("linux")
                .contains(&"--tpm".into())
        );
        for name in ["", "--help", "a b", "a,b"] {
            let bad = NewVm {
                name: name.into(),
                ..windows()
            };
            assert!(bad.arguments(home()).is_err(), "{name}");
        }
        let relative = NewVm {
            source: Source::Iso("win.iso".into(), 128),
            ..windows()
        };
        assert!(relative.arguments(home()).is_err());
    }

    #[test]
    fn virsh_output_is_read() {
        assert_eq!(names("work\narch linux\n\n"), ["work", "arch linux"]);
        let details = " Type   Device   Target   Source\n------------------------------\n \
                       file   disk     sda      /home/alex/.local/share/libvirt/images/work.qcow2\n \
                       file   cdrom    sdb      /home/alex/Downloads/Win11.iso\n";
        assert_eq!(parse_disks(details), ["sda"]);
    }

    #[test]
    fn a_machine_with_a_card_is_the_systems() {
        let new = NewVm {
            card: vec!["0000:01:00.0".into(), "0000:01:00.1".into()],
            ..windows()
        };
        let arguments = new.arguments(home()).expect("arguments");
        let text = arguments.join(" ");
        assert!(text.starts_with("--connect qemu:///system "));
        assert!(text.contains("--hostdev 0000:01:00.0 --hostdev 0000:01:00.1"));
        assert!(text.contains("path=/home/alex/.local/share/libvirt/images/work.qcow2,format"));
        assert!(text.contains("--shmem name=tess-vm-work,"));
        let plain = windows().arguments(home()).expect("arguments").join(" ");
        assert!(plain.starts_with("--connect qemu:///session "));
        assert!(!plain.contains("--hostdev") && !plain.contains("--shmem"));
    }

    #[test]
    fn a_machine_of_the_system_is_known_by_its_memory() {
        let xml = |video: &str| {
            format!(
                "<video>\n<model type='{video}'/></video><shmem name='tess-vm-work'>\
                 <model type='ivshmem-plain'/></shmem>"
            )
        };
        let screen = |name, video| of_system(name, &xml(video)).map(|vm| vm.screen);
        assert_eq!(screen("work", "qxl"), Some(Screen::Setup));
        assert_eq!(screen("work", "none"), Some(Screen::LookingGlass));
        assert_eq!(screen("win11", "none"), None);
    }

    fn installed(nvme: bool, own_loader: bool) -> NewVm {
        NewVm {
            source: Source::Installed(Installed {
                device: "/dev/disk/by-id/ata-Disk_1".into(),
                name: "Disk".into(),
                nvme,
                own_loader,
            }),
            ..windows()
        }
    }

    #[test]
    fn an_installed_windows_starts_from_its_own_disk_or_a_copy_of_its_loader() {
        let text = |new: NewVm| new.arguments(home()).expect("arguments").join(" ");
        let copied = text(installed(false, false));
        assert!(copied.starts_with("--connect qemu:///system "));
        assert!(copied.contains("--metadata description=tess-vm-installed"));
        assert!(copied.contains("images/work-boot.img,format=raw,bus=sata,boot.order=1"));
        assert!(copied.contains("path=/dev/disk/by-id/ata-Disk_1,format=raw,bus=sata,"));
        assert!(copied.contains("unmap,boot.order=2"));
        let own = text(installed(true, true));
        assert!(!own.contains("boot.img") && own.contains("bus=nvme,"));
        assert!(own.contains("unmap,boot.order=1"));
    }

    #[test]
    fn deleting_an_installed_windows_spares_its_disk() {
        let xml = "<description>tess-vm-installed</description><disk type='file'>\
                   <source file='/a/work-boot.img'/></disk><disk type='block'>\
                   <source dev='/dev/disk/by-id/ata-Disk_1' index='1'/></disk>";
        let vm = of_system("work", xml).expect("ours");
        assert_eq!(vm.installed, Some("/dev/disk/by-id/ata-Disk_1".into()));
        assert_eq!((vm.screen, vm.connect()), (Screen::Window, SYSTEM));
        let file = own_file(&vm, home());
        assert!(file.ends_with("images/work-boot.img"));
        assert_eq!(of_system("work", &xml.replace("tess-vm-", "")), None);
    }

    #[test]
    fn looking_glass_connects_to_the_machine() {
        let vm = Vm {
            name: "work".into(),
            running: true,
            screen: Screen::LookingGlass,
            installed: None,
        };
        let command = viewer(&vm, "spice://127.0.0.1:5901\n").expect("viewer");
        assert!(command.contains(&"app:shmFile=/dev/shm/tess-vm-work".into()));
        assert!(command.contains(&"spice:port=5901".into()));
        assert!(viewer(&vm, "").is_err());
        let vm = Vm {
            screen: Screen::Setup,
            ..vm
        };
        let command = viewer(&vm, "").expect("viewer").join(" ");
        assert_eq!(
            command,
            "/usr/bin/virt-viewer --connect qemu:///system --wait -- work"
        );
    }

    #[test]
    fn the_hook_explains_a_failed_start() {
        let said = "ERROR    Hook script execution failed: internal error: Child process \
                    (LC_ALL=C /etc/libvirt/hooks/qemu.d/tess-vm work prepare begin -) unexpected \
                    exit status 1: tess-vm: The card is in use by firefox.\n\n\
                    Domain installation does not appear to have been successful.\n";
        assert_eq!(explain(said), "The card is in use by firefox.");
        assert_eq!(explain("ERROR    No space\nTry again\n"), "No space");
        assert_eq!(explain("error: a\nerror: \n"), "a");
        assert_eq!(explain("one\ntwo\n\n"), "two");
        assert!(explain("vfio 1: failed to setup container for group 12").contains("firmware"));
    }

    #[test]
    fn only_closed_folders_are_opened() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("tess-vm-acl-{}", std::process::id()));
        let inner = root.join("closed/open");
        std::fs::create_dir_all(&inner).expect("scratch");
        let mode = |dir: &Path, mode| {
            std::fs::set_permissions(dir, PermissionsExt::from_mode(mode)).expect("mode");
        };
        mode(&root, 0o755);
        mode(&root.join("closed"), 0o700);
        mode(&inner, 0o755);
        let me = std::fs::metadata(&root).expect("root").uid();
        let found = closed_folders(&inner.join("disk"), me);
        assert_eq!(found, [root.join("closed")]);
        std::fs::remove_dir_all(root).expect("remove scratch");
    }

    #[test]
    fn the_iso_name_tells_the_system() {
        assert_eq!(System::guess("Win11_25H2_x64.iso"), System::Windows11);
        assert_eq!(System::guess("Windows10.iso"), System::Windows10);
        assert_eq!(System::guess("archlinux-2026.12.01.iso"), System::Linux);
    }
}
