//! `cargo xtask vm`: boots QEMU with KVM, UEFI and virtio devices, the graphics accelerated by the
//! host's GPU, from the disk in `work/vm/`, or
//! from the newest ISO in `out/` while that disk holds nothing bootable. The disk and the firmware
//! variables are kept across runs unless `--fresh` is given. The firmware knows Secure Boot and starts
//! without keys, in Setup Mode, and `swtpm` gives the machine a TPM 2.0. The guest's serial console is the
//! terminal. `--gpu` instead passes the host's NVIDIA card through (see `gpu`).

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;

pub(crate) const OVMF_CODE: &str = "/usr/share/edk2/x64/OVMF_CODE.4m.fd";
/// The firmware with Secure Boot, which keeps its variables where only itself can write them.
const OVMF_SECURE: &str = "/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd";
const OVMF_VARS: &str = "/usr/share/edk2/x64/OVMF_VARS.4m.fd";
const DISK_SIZE: &str = "200G";

/// Makes the disk and firmware variables of `dir`, unless `keep` is set and both are there.
pub(crate) fn prepare(dir: &Path, keep: bool) -> Result<(), String> {
    let disk = dir.join("disk.qcow2");
    let vars = dir.join("OVMF_VARS.4m.fd");
    if keep && disk.exists() && vars.exists() {
        return Ok(());
    }
    // Removed first: libvirt may have left them to another owner.
    let _ = std::fs::remove_file(&vars);
    let _ = std::fs::remove_file(&disk);
    let _ = std::fs::remove_dir_all(dir.join("tpm"));
    std::fs::copy(OVMF_VARS, &vars).map_err(|e| format!("can't copy {OVMF_VARS}: {e}"))?;
    let create = ["qemu-img", "create", "-q", "-f", "qcow2"];
    let mut create: Vec<String> = create.iter().map(|s| s.to_string()).collect();
    create.extend([disk.display().to_string(), DISK_SIZE.to_string()]);
    crate::run(&create)
}

/// Boots the VM; `args` other than `--fresh`, `--keep`, `--two-monitors` and `--gl` are appended
/// to the QEMU command line.
pub(crate) fn boot(root: &Path, args: &[&str]) -> Result<(), String> {
    let keep = !args.contains(&"--fresh");
    let two = args.contains(&"--two-monitors");
    let gl_only = args.contains(&"--gl");
    let extra = args
        .iter()
        .filter(|arg| !["--fresh", "--keep", "--two-monitors", "--gl"].contains(arg));
    let iso = newest_iso(&root.join("out"))?;
    if args.contains(&"--gpu") {
        if args
            .iter()
            .any(|arg| !["--gpu", "--fresh", "--keep"].contains(arg))
        {
            return Err("--gpu takes only --fresh or --keep beside it".into());
        }
        return crate::gpu::boot(&iso, keep);
    }
    let dir = root.join("work").join("vm");
    std::fs::create_dir_all(&dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    prepare(&dir, keep)?;
    let disk = dir.join("disk.qcow2");
    let vars = dir.join("OVMF_VARS.4m.fd");

    let tpm = dir.join("tpm.sock");
    let mut swtpm = start_tpm(&dir.join("tpm"), &tpm)?;
    let mut qemu = qemu(&iso, &disk, &vars, &tpm, !gl_only);
    if two {
        second_monitor(&mut qemu);
    }
    qemu.extend(extra.map(|s| s.to_string()));
    if !args.contains(&"-display") {
        qemu.extend([
            "-display".to_string(),
            "gtk,gl=on,grab-on-hover=on".to_string(),
        ]);
    }
    println!("booting {} (Ctrl-A X quits)", iso.display());
    let result = crate::run(&qemu);
    // It ends with the machine, but not when that failed to start.
    let _ = swtpm.kill();
    let _ = swtpm.wait();
    result
}

/// A TPM 2.0 that keeps its state in `state` and answers on `socket`.
fn start_tpm(state: &Path, socket: &Path) -> Result<Child, String> {
    std::fs::create_dir_all(state).map_err(|e| format!("can't create {}: {e}", state.display()))?;
    let _ = std::fs::remove_file(socket);
    let child = Command::new("swtpm")
        .args(["socket", "--tpm2", "--terminate", "--tpmstate"])
        .arg(format!("dir={}", state.display()))
        .arg("--ctrl")
        .arg(format!("type=unixio,path={}", socket.display()))
        .spawn()
        .map_err(|e| format!("can't run swtpm: {e}"))?;
    for _ in 0..50 {
        if socket.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(child)
}

fn second_monitor(qemu: &mut [String]) {
    for arg in qemu
        .iter_mut()
        .filter(|arg| arg.starts_with("virtio-vga-gl"))
    {
        arg.push_str(",max_outputs=2");
    }
}

/// The ISO with the highest name in `out`; the names carry the build date.
fn newest_iso(out: &Path) -> Result<PathBuf, String> {
    std::fs::read_dir(out)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.starts_with("tessos-") && name.ends_with(".iso")
        })
        .max()
        .ok_or_else(|| format!("no ISO in {}; run `cargo xtask iso` first", out.display()))
}

fn qemu(iso: &Path, disk: &Path, vars: &Path, tpm: &Path, venus: bool) -> Vec<String> {
    // QEMU reads a doubled comma in an option value as a literal one.
    let file = |path: &Path| path.display().to_string().replace(',', ",,");
    let (machine, vga) = if venus {
        (
            "q35,smm=on,memory-backend=mem1",
            "virtio-vga-gl,hostmem=2G,blob=true,venus=true",
        )
    } else {
        ("q35,smm=on", "virtio-vga-gl")
    };
    let mut args = vec![
        "qemu-system-x86_64".to_string(),
        "-name".into(),
        "tessos".into(),
        "-machine".into(),
        machine.into(),
        "-enable-kvm".into(),
        "-cpu".into(),
        "host".into(),
        "-smp".into(),
        "4".into(),
        "-m".into(),
        "4G".into(),
    ];
    if venus {
        args.extend([
            "-object".into(),
            "memory-backend-memfd,id=mem1,size=4G,share=on".into(),
        ]);
    }
    args.extend([
        "-global".into(),
        "driver=cfi.pflash01,property=secure,value=on".into(),
        "-chardev".into(),
        format!("socket,id=tpm,path={}", file(tpm)),
        "-tpmdev".into(),
        "emulator,id=tpm0,chardev=tpm".into(),
        "-device".into(),
        "tpm-crb,tpmdev=tpm0".into(),
        "-drive".into(),
        format!("if=pflash,format=raw,unit=0,readonly=on,file={OVMF_SECURE}"),
        "-drive".into(),
        format!("if=pflash,format=raw,unit=1,file={}", file(vars)),
        "-drive".into(),
        format!(
            "if=none,id=cd,media=cdrom,readonly=on,format=raw,file={}",
            file(iso)
        ),
        "-device".into(),
        "virtio-scsi-pci".into(),
        "-device".into(),
        "scsi-cd,drive=cd,bootindex=1".into(),
        "-drive".into(),
        format!("if=none,id=disk,format=qcow2,file={}", file(disk)),
        "-device".into(),
        "virtio-blk-pci,drive=disk,bootindex=0".into(),
        "-device".into(),
        vga.into(),
        // An absolute pointer (no grab needed), plus a relative mouse so Ctrl+Alt+G doesn't freeze it.
        "-device".into(),
        "virtio-tablet-pci".into(),
        "-device".into(),
        "virtio-mouse-pci".into(),
        "-nic".into(),
        "user,model=virtio-net-pci,hostfwd=tcp::2222-:22".into(),
        "-device".into(),
        "virtio-rng-pci".into(),
        "-serial".into(),
        "mon:stdio".into(),
    ]);
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_monitor_is_on_the_graphics_device() {
        let path = Path::new("x");
        let mut args = qemu(path, path, path, path, true);
        second_monitor(&mut args);
        assert!(
            args.contains(
                &"virtio-vga-gl,hostmem=2G,blob=true,venus=true,max_outputs=2".to_string()
            )
        );
    }

    #[test]
    fn picks_the_latest_iso() {
        let dir = std::env::temp_dir().join(format!("xtask-vm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        assert!(newest_iso(&dir).is_err());
        for name in [
            "tessos-2026.01.02-x86_64.iso",
            "tessos-2025.12.31-x86_64.iso",
            "z.iso",
        ] {
            std::fs::write(dir.join(name), "").expect("temp file");
        }
        let newest = newest_iso(&dir);
        std::fs::remove_dir_all(&dir).expect("cleanup");
        assert_eq!(newest, Ok(dir.join("tessos-2026.01.02-x86_64.iso")));
    }
}
