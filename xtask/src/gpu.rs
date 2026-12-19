//! `cargo xtask vm --gpu`: the test VM with the host's NVIDIA card passed through.
//!
//! Binding a card to VFIO needs root, so libvirt runs this VM and its hook for the domain
//! [`NAME`] moves the card from the host's driver and back. The files are kept in
//! `/var/tmp/tessos-vm` (or `$TESSOS_VM_DIR`), which libvirt's user can reach.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The domain name the host's hook has to act on.
const NAME: &str = "tessos-gpu";
const HOOK: &str = "/etc/libvirt/hooks/qemu";
const DEVICES: &str = "/sys/bus/pci/devices";
const MEMORY_GIB: u32 = 16;

/// Power and clock limits the guest puts on the card before a model loads: host limits do not reach
/// a passed-through card, and this one drops off the bus under sudden load without them.
const WATTS: u32 = 270;
const CLOCK_MHZ: u32 = 2800;

struct Card {
    /// Every function of the card, such as its sound device, the graphics first.
    functions: Vec<String>,
    /// The render node of another GPU, to draw the VM's window with.
    render: Option<PathBuf>,
}

fn read(path: PathBuf) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// The NVIDIA graphics card among the PCI devices in `devices`.
fn find(devices: &Path) -> Result<Card, String> {
    let mut all: Vec<String> = std::fs::read_dir(devices)
        .map_err(|e| format!("can't list {}: {e}", devices.display()))?
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    all.sort();
    let display = |a: &&String| read(devices.join(a).join("class")).starts_with("0x03");
    let nvidia = |a: &&String| read(devices.join(a).join("vendor")) == "0x10de";
    let card = all
        .iter()
        .filter(display)
        .find(nvidia)
        .ok_or("there is no NVIDIA card to pass through")?;
    let slot = card
        .rsplit_once('.')
        .map_or(card.as_str(), |(slot, _)| slot);
    let functions = all
        .iter()
        .filter(|a| a.rsplit_once('.').is_some_and(|(s, _)| s == slot))
        .cloned()
        .collect();
    let render = all
        .iter()
        .filter(display)
        .filter(|a| *a != card)
        .map(|a| PathBuf::from(format!("/dev/dri/by-path/pci-{a}-render")))
        .find(|p| p.exists());
    Ok(Card { functions, render })
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let mut group = [0u8; 4];
        group[1..=chunk.len()].copy_from_slice(chunk);
        let group = u32::from_be_bytes(group);
        for i in 0..4 {
            if i <= chunk.len() {
                text.push(char::from(DIGITS[(group >> (18 - 6 * i) & 63) as usize]));
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// Units handed to the guest's systemd as SMBIOS credentials, so that the limits are set at every
/// boot of an installed guest, and Strata waits for them, without TessOS knowing about this VM.
fn credentials() -> Vec<String> {
    let units = [
        (
            "systemd.extra-unit.gpu-cap.service".to_string(),
            format!(
                "[Unit]\nConditionPathExists=/usr/bin/nvidia-smi\n\n[Service]\nType=oneshot\n\
                 RemainAfterExit=yes\nExecStart=/usr/bin/nvidia-smi -pl {WATTS}\n\
                 ExecStart=/usr/bin/nvidia-smi -lgc 0,{CLOCK_MHZ}\n\
                 Restart=on-failure\nRestartSec=5\n"
            ),
        ),
        (
            "systemd.unit-dropin.multi-user.target~gpu-cap".to_string(),
            "[Unit]\nWants=gpu-cap.service\n".to_string(),
        ),
        (
            "systemd.unit-dropin.tess-strata@.service~gpu-cap".to_string(),
            "[Unit]\nRequires=gpu-cap.service\nAfter=gpu-cap.service\n".to_string(),
        ),
    ];
    units
        .into_iter()
        .map(|(name, unit)| {
            format!(
                "io.systemd.credential.binary:{name}={}",
                base64(unit.as_bytes())
            )
        })
        .collect()
}

fn escape(path: &Path) -> String {
    path.display()
        .to_string()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('\'', "&apos;")
}

/// The libvirt domain, with the files of `dir`.
fn domain(card: &Card, dir: &Path) -> Result<String, String> {
    let mut hostdevs = String::new();
    for function in &card.functions {
        let parts: Vec<&str> = function.split([':', '.']).collect();
        let [domain, bus, slot, number] = parts[..] else {
            return Err(format!("`{function}` is not a PCI address"));
        };
        hostdevs += &format!(
            "    <hostdev mode='subsystem' type='pci' managed='no'>\n      <source>\n        \
             <address domain='0x{domain}' bus='0x{bus}' slot='0x{slot}' function='0x{number}'/>\n      \
             </source>\n    </hostdev>\n"
        );
    }
    let entries: String = credentials()
        .into_iter()
        // Read by the live ISO's systemd-boot. There the card is left without a driver: nouveau
        // has apps render on it for a screen it does not drive, and may leave it unable to reset.
        // The installed system boots with GRUB, which ignores this.
        .chain(["io.systemd.boot.kernel-cmdline-extra=module_blacklist=nouveau".to_string()])
        .map(|c| format!("      <entry>{c}</entry>\n"))
        .collect();
    let (gl, accel) = match &card.render {
        Some(node) => (
            format!("<gl enable='yes' rendernode='{}'/>", escape(node)),
            "<acceleration accel3d='yes'/>",
        ),
        None => (String::new(), ""),
    };
    let file = |name: &str| escape(&dir.join(name));
    Ok(format!(
        "<domain type='kvm'>
  <name>{NAME}</name>
  <memory unit='GiB'>{MEMORY_GIB}</memory>
  <vcpu>8</vcpu>
  <sysinfo type='smbios'>
    <oemStrings>
{entries}    </oemStrings>
  </sysinfo>
  <os>
    <type arch='x86_64' machine='q35'>hvm</type>
    <loader readonly='yes' type='pflash' format='raw'>{OVMF_CODE}</loader>
    <nvram format='raw'>{vars}</nvram>
    <smbios mode='sysinfo'/>
  </os>
  <features><acpi/><apic/></features>
  <cpu mode='host-passthrough'/>
  <devices>
    <disk type='file' device='disk'>
      <driver name='qemu' type='qcow2'/>
      <source file='{disk}'/>
      <target dev='vda' bus='virtio'/>
      <boot order='1'/>
    </disk>
    <disk type='file' device='cdrom'>
      <driver name='qemu' type='raw'/>
      <source file='{iso}'/>
      <target dev='sda' bus='scsi'/>
      <readonly/>
      <boot order='2'/>
    </disk>
    <controller type='scsi' model='virtio-scsi'/>
    <interface type='user'><model type='virtio'/></interface>
    <serial type='pty'/>
    <console type='pty'/>
    <input type='tablet' bus='virtio'/>
    <graphics type='spice'><listen type='none'/>{gl}</graphics>
    <video><model type='virtio'>{accel}</model></video>
    <rng model='virtio'><backend model='random'>/dev/urandom</backend></rng>
{hostdevs}  </devices>
</domain>
",
        OVMF_CODE = crate::vm::OVMF_CODE,
        vars = file("OVMF_VARS.4m.fd"),
        disk = file("disk.qcow2"),
        iso = file("tessos.iso"),
    ))
}

/// Refuses to start where it would fail, or take the card from a VM that is using it.
fn check(card: &Card) -> Result<(), String> {
    let hook = std::fs::read_to_string(HOOK).unwrap_or_default();
    if !hook.contains(NAME) {
        return Err(format!(
            "{HOOK} does not act on the VM `{NAME}`, so nothing would hand it the card. In the \
             hook, replace the test for your VM's name with one that also accepts it, such as\n  \
             [[ \"$GUEST_NAME\" == win11 || \"$GUEST_NAME\" == {NAME} ]] || exit 0"
        ));
    }
    for function in &card.functions {
        let driver = std::fs::read_link(Path::new(DEVICES).join(function).join("driver"));
        if driver.is_ok_and(|d| d.ends_with("vfio-pci")) {
            return Err(format!(
                "{function} is already with a VM; shut that one down first"
            ));
        }
    }
    Ok(())
}

pub(crate) fn boot(iso: &Path, keep: bool) -> Result<(), String> {
    let card = find(Path::new(DEVICES))?;
    check(&card)?;
    let dir = std::env::var_os("TESSOS_VM_DIR")
        .map_or_else(|| PathBuf::from("/var/tmp/tessos-vm"), PathBuf::from);
    std::fs::create_dir_all(&dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    crate::vm::prepare(&dir, keep)?;
    let copy = dir.join("tessos.iso");
    // Removed first: libvirt owns the old copy until it has put ownership back.
    let _ = std::fs::remove_file(&copy);
    std::fs::copy(iso, &copy).map_err(|e| format!("can't copy the ISO: {e}"))?;
    let xml = dir.join("domain.xml");
    std::fs::write(&xml, domain(&card, &dir)?).map_err(|e| format!("can't write: {e}"))?;

    let mut window = Command::new("virt-viewer")
        .args(["-c", "qemu:///system", "--attach", "--wait", NAME])
        .spawn()
        .map_err(|e| format!("can't run virt-viewer: {e}"))?;
    println!(
        "booting {} with the card (Ctrl-] shuts it down)",
        iso.display()
    );
    let xml = xml.display().to_string();
    let args = ["virsh", "-c", "qemu:///system", "create", &xml, "--console"];
    let result = crate::run(&args.map(String::from));
    stop();
    let _ = window.kill();
    let _ = window.wait();
    result
}

fn virsh(command: &str) -> bool {
    Command::new("virsh")
        .args(["-c", "qemu:///system", command, NAME])
        .output()
        .is_ok_and(|out| out.status.success())
}

/// Shuts the guest down, so that its driver lets go of the card: a card cut off while in use may
/// not answer its reset, and then only a reboot of the host brings it back. The domain is gone once
/// it is off.
fn stop() {
    if !virsh("domstate") {
        return;
    }
    println!("shutting the VM down");
    for second in 0..90 {
        // Asked again now and then: a guest that is still booting misses the first request.
        if second % 15 == 0 {
            virsh("shutdown");
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
        if !virsh("domstate") {
            return;
        }
    }
    println!("the guest ignored the request, so it is powered off");
    virsh("destroy");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_base64() {
        for (plain, encoded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(plain.as_bytes()), encoded);
        }
    }

    #[test]
    fn passes_every_function_of_the_nvidia_card_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("xtask-gpu-{}", std::process::id()));
        for (address, vendor, class) in [
            ("0000:01:00.0", "0x10de", "0x030000"),
            ("0000:01:00.1", "0x10de", "0x040300"),
            ("0000:10:00.0", "0x1002", "0x030000"),
        ] {
            let device = dir.join(address);
            std::fs::create_dir_all(&device).expect("device");
            std::fs::write(device.join("vendor"), vendor).expect("vendor");
            std::fs::write(device.join("class"), class).expect("class");
        }
        let card = find(&dir).expect("card");
        std::fs::remove_dir_all(&dir).expect("clean up");
        assert_eq!(card.functions, ["0000:01:00.0", "0000:01:00.1"]);
        let xml = domain(&card, Path::new("/var/tmp/a&b")).expect("domain");
        assert!(xml.contains("bus='0x01' slot='0x00' function='0x1'"));
        assert!(!xml.contains("bus='0x10'"));
        assert!(xml.contains("/var/tmp/a&amp;b/disk.qcow2"));
        assert!(
            xml.contains("credential.binary:systemd.unit-dropin.tess-strata@.service~gpu-cap=")
        );
        assert!(
            xml.contains("<entry>io.systemd.boot.kernel-cmdline-extra=module_blacklist=nouveau<")
        );
    }
}
