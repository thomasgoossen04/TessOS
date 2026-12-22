//! The machines, as commands of libvirt's own tools. They run in the owner's session, so nothing
//! here needs root.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const CONNECT: &str = "qemu:///session";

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

/// A machine to create.
#[derive(Debug, Clone)]
pub(crate) struct NewVm {
    pub name: String,
    pub iso: PathBuf,
    pub system: System,
    pub memory_gb: u32,
    pub cpus: u32,
    pub disk_gb: u32,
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
    pub(crate) fn arguments(&self) -> Result<Vec<String>, String> {
        if !valid_name(&self.name) {
            return Err("Name it with letters, numbers, - and _.".into());
        }
        let iso = self
            .iso
            .to_str()
            .filter(|_| self.iso.is_absolute())
            .ok_or("Enter the whole path of the ISO, from /.")?;
        let mut arguments: Vec<String> = [
            "--connect",
            CONNECT,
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
            // The empty disk doesn't boot, so the first start falls through to the ISO, and every
            // restart of the installer finds the disk.
            "--import",
            "--disk",
            &format!("size={},format=qcow2,boot.order=1", self.disk_gb),
            "--disk",
            // A comma ends an option of virt-install unless it is doubled.
            &format!("path={},device=cdrom,boot.order=2", iso.replace(',', ",,")),
            "--network",
            "user",
            "--graphics",
            "spice",
        ]
        .map(str::to_owned)
        .to_vec();
        if self.system == System::Windows11 {
            arguments.extend(["--tpm".into(), "emulator,model=tpm-crb,version=2.0".into()]);
        }
        Ok(arguments)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Vm {
    pub name: String,
    pub running: bool,
}

fn output(program: &str, arguments: &[String]) -> Result<String, String> {
    let out = Command::new(program)
        .args(arguments)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("can't run {program}: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let last = said.lines().rev().find(|line| !line.trim().is_empty());
    Err(last.unwrap_or("The command failed.").trim().to_owned())
}

fn virsh(arguments: &[&str]) -> Result<String, String> {
    let mut all = vec!["--connect".to_owned(), CONNECT.to_owned()];
    all.extend(arguments.iter().map(|a| (*a).to_owned()));
    output("/usr/bin/virsh", &all)
}

/// The machines in the output of `virsh list --name`, for all of them and for the running ones.
fn parse_list(all: &str, running: &str) -> Vec<Vm> {
    let names = |text: &str| -> Vec<String> {
        text.lines()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let running = names(running);
    let mut vms: Vec<Vm> = names(all)
        .into_iter()
        .map(|name| Vm {
            running: running.contains(&name),
            name,
        })
        .collect();
    vms.sort_by(|a, b| a.name.cmp(&b.name));
    vms
}

pub(crate) fn list() -> Result<Vec<Vm>, String> {
    let running = virsh(&["list", "--name"])?;
    Ok(parse_list(&virsh(&["list", "--all", "--name"])?, &running))
}

/// Creates the machine and starts it from its ISO.
pub(crate) fn create(new: &NewVm) -> Result<(), String> {
    let arguments = new.arguments()?;
    if !new.iso.is_file() {
        return Err(format!("There is no file {}.", new.iso.display()));
    }
    output("/usr/bin/virt-install", &arguments).map(drop)
}

pub(crate) fn start(name: &str) -> Result<(), String> {
    virsh(&["start", "--domain", name]).map(drop)
}

/// Asks the system in the machine to shut down.
pub(crate) fn shut_down(name: &str) -> Result<(), String> {
    virsh(&["shutdown", "--domain", name]).map(drop)
}

pub(crate) fn force_off(name: &str) -> Result<(), String> {
    virsh(&["destroy", "--domain", name]).map(drop)
}

/// Shows the machine in a window of its own.
pub(crate) fn open(name: &str) -> Result<(), String> {
    let mut viewer = Command::new("/usr/bin/virt-viewer")
        .args(["--connect", CONNECT, "--wait", "--", name])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("can't run virt-viewer: {e}"))?;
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

/// Deletes the machine and its own disks, and leaves the ISO.
pub(crate) fn delete(name: &str) -> Result<(), String> {
    let disks = parse_disks(&virsh(&["domblklist", "--details", "--domain", name])?).join(",");
    let mut arguments = vec!["undefine", "--nvram", "--tpm", "--domain", name];
    if !disks.is_empty() {
        arguments.extend(["--storage", &disks]);
    }
    virsh(&arguments).map(drop)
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
            iso: "/home/alex/Downloads/Win11, x64.iso".into(),
            system: System::Windows11,
            memory_gb: 8,
            cpus: 4,
            disk_gb: 128,
        }
    }

    #[test]
    fn a_new_machine_boots_its_disk_before_the_iso() {
        let arguments = windows().arguments().expect("arguments");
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
        assert!(!linux.arguments().expect("linux").contains(&"--tpm".into()));
        for name in ["", "--help", "a b", "a,b"] {
            let bad = NewVm {
                name: name.into(),
                ..windows()
            };
            assert!(bad.arguments().is_err(), "{name}");
        }
        let relative = NewVm {
            iso: "win.iso".into(),
            ..windows()
        };
        assert!(relative.arguments().is_err());
    }

    #[test]
    fn virsh_output_is_read() {
        assert_eq!(
            parse_list("work\narch\n\n", "work\n\n"),
            [
                Vm {
                    name: "arch".into(),
                    running: false
                },
                Vm {
                    name: "work".into(),
                    running: true
                },
            ]
        );
        let details = " Type   Device   Target   Source\n------------------------------\n \
                       file   disk     sda      /home/alex/.local/share/libvirt/images/work.qcow2\n \
                       file   cdrom    sdb      /home/alex/Downloads/Win11.iso\n";
        assert_eq!(parse_disks(details), ["sda"]);
    }

    #[test]
    fn the_iso_name_tells_the_system() {
        assert_eq!(System::guess("Win11_25H2_x64.iso"), System::Windows11);
        assert_eq!(System::guess("Windows10.iso"), System::Windows10);
        assert_eq!(System::guess("archlinux-2026.12.01.iso"), System::Linux);
    }
}
