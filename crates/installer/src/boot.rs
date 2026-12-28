//! GRUB loads the kernel from btrfs or, for partial encryption, from an EFI copy. systemd-boot starts
//! signed images, which `tess-boot` of `tess-setup` builds.

use crate::config::{Config, Encryption, Gpu, Loader};
use crate::plan::{Ids, MAPPING, Plan, TARGET};

const ESP_HOOK: &str = "/etc/initcpio/post/tessos-esp";
const IMAGE_HOOK: &str = "/etc/initcpio/post/tessos-image";

pub(crate) fn steps(plan: &mut Plan, config: &Config, ids: &Ids) {
    let hook = match (config.loader, config.encryption) {
        (Loader::Signed, _) => Some((IMAGE_HOOK, include_str!("../files/tessos-image"))),
        (Loader::Grub, Encryption::Partial) => {
            Some((ESP_HOOK, include_str!("../files/tessos-esp")))
        }
        (Loader::Grub, _) => None,
    };
    if let Some((path, script)) = hook {
        plan.run(&["mkdir", "-p", &format!("{TARGET}/etc/initcpio/post")]);
        plan.write(path, script);
        plan.run(&["chmod", "755", &format!("{TARGET}{path}")]);
    }
    let keymap = if config.encryption == Encryption::Full {
        ""
    } else {
        "keymap "
    };
    let prompt = match config.encryption {
        Encryption::Partial => "tess-unlock encrypt",
        Encryption::Full => "plymouth encrypt",
        Encryption::None => "plymouth",
    };
    // `kms` puts nouveau into the initramfs, where it would take the card before NVIDIA's driver
    // can. The boot screen then draws on the firmware's framebuffer.
    let kms = if config.gpus.contains(&Gpu::Nvidia) {
        ""
    } else {
        "kms "
    };
    // Each starts snapshots, before or after the root is mounted.
    let (choice, overlay) = match config.loader {
        Loader::Grub => ("", " grub-btrfs-overlayfs"),
        Loader::Signed => ("tess-snapshots ", ""),
    };
    plan.write(
        "/etc/mkinitcpio.conf.d/tessos.conf",
        format!(
            "HOOKS=(base udev autodetect microcode modconf {kms}keyboard {keymap}consolefont block \
             {prompt} {choice}filesystems fsck{overlay})\n"
        ),
    );
    plan.write(
        "/etc/plymouth/plymouthd.conf",
        "[Daemon]\nTheme=tessos\nShowDelay=0\n",
    );
    if config.loader == Loader::Signed {
        plan.write("/etc/tessos/boot.conf", signed(config, ids));
        plan.chroot(&["tess-boot", "keys"]);
    }
    plan.chroot(&["tess-boot-theme", &config.appearance.file()]);
    match config.loader {
        Loader::Grub => grub(plan, config, ids),
        Loader::Signed => plan.chroot(&["tess-boot", "install"]),
    }
}

/// The kernel's options up to the subvolume.
fn options(config: &Config, ids: &Ids) -> String {
    let root = if config.encryption.enabled() {
        format!(
            "cryptdevice=UUID={}:{MAPPING} root=/dev/mapper/{MAPPING}",
            ids.luks
        )
    } else {
        format!("root=UUID={}", ids.btrfs)
    };
    format!("{root} {}", config.kernel_params).trim_end().into()
}

/// The configuration of `tess-boot`.
fn signed(config: &Config, ids: &Ids) -> String {
    let luks = if config.encryption.enabled() {
        &ids.luks
    } else {
        ""
    };
    let tpm = if config.tpm { "on" } else { "off" };
    format!(
        "options={}\nluks={luks}\ntpm={tpm}\nsealed=no\n",
        options(config, ids)
    )
}

/// GRUB with its menu on the EFI partition. The menu is written here rather than by
/// `grub-mkconfig`, which only knows kernels inside the root.
fn grub(plan: &mut Plan, config: &Config, ids: &Ids) {
    let params = options(config, ids);
    // Read by grub-btrfs for the snapshot entries it writes.
    plan.write(
        "/etc/default/grub",
        format!("GRUB_DISTRIBUTOR=\"TessOS\"\nGRUB_CMDLINE_LINUX=\"{params}\"\n"),
    );
    let grub = [
        "grub-install",
        "--target=x86_64-efi",
        "--efi-directory=/efi",
        "--boot-directory=/efi",
    ];
    plan.chroot(&["tess-boot", "forget"]);
    plan.chroot(&[&grub[..], &["--bootloader-id=TessOS"]].concat());
    // The fallback path, for firmware that forgets its boot entries.
    plan.chroot(&[&grub[..], &["--removable"]].concat());
    plan.write("/efi/grub/grub.cfg", menu(config, ids, &params));
    // A snapshot boots read-only under an overlay, which fstab's btrfs options cannot remount.
    plan.chroot(&[
        "sed",
        "-i",
        "-e",
        "$a GRUB_BTRFS_SNAPSHOT_KERNEL_PARAMETERS=\"systemd.mask=systemd-remount-fs.service\"",
        "-e",
        "$a GRUB_BTRFS_GRUB_DIRNAME=\"/efi/grub\"",
        "/etc/default/grub-btrfs/config",
    ]);
}

/// `grub.cfg`. grub-btrfs keeps `grub-btrfs.cfg` beside it; its daemon rewrites this file with
/// `grub-mkconfig` unless it names `snapshots-btrfs`.
fn menu(config: &Config, ids: &Ids, params: &str) -> String {
    let mode = config.encryption;
    let (high, low) = ids.efi.split_at(4);
    let efi = format!("{}-{}", high.to_uppercase(), low.to_uppercase());
    let unlock = if mode.enabled() {
        let luks = ids.luks.replace('-', "");
        format!("    insmod cryptodisk\n    insmod luks2\n    cryptomount -u {luks}\n")
    } else {
        String::new()
    };
    let (open, uuid, path) = match mode {
        Encryption::Partial => ("", &efi, "/tessos"),
        Encryption::Full | Encryption::None => (unlock.as_str(), &ids.btrfs, "/@/boot"),
    };
    let windows = if config.esp.is_some() {
        format!(
            "\nmenuentry 'Windows' {{\n    search --no-floppy --fs-uuid --set=root {efi}\n    \
             chainloader /EFI/Microsoft/Boot/bootmgfw.efi\n}}\n"
        )
    } else {
        String::new()
    };
    format!(
        r#"# TessOS boot menu. The snapshot entries are written by grub-btrfs (41_snapshots-btrfs).
set default=0
set timeout=3
insmod all_video

menuentry 'TessOS' {{
    set gfxpayload=keep
{open}    search --no-floppy --fs-uuid --set=root {uuid}
    linux {path}/vmlinuz-linux {params} rootflags=subvol=@ rw quiet splash loglevel=3
    initrd {path}/initramfs-linux.img
}}

if [ -e "${{prefix}}/grub-btrfs.cfg" ]; then
submenu 'TessOS snapshots' {{
{unlock}    configfile "${{prefix}}/grub-btrfs.cfg"
}}
fi
{windows}"#
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    #[test]
    fn the_efi_copies_are_synced_before_they_are_used() {
        let dir = std::env::temp_dir().join(format!("tess-installer-esp-{}", std::process::id()));
        let (esp, bin) = (dir.join("esp"), dir.join("bin"));
        for folder in [&esp, &bin] {
            std::fs::create_dir_all(folder).expect("folder");
        }
        let path = |p: &Path| p.to_str().expect("path").to_owned();
        let script = include_str!("../files/tessos-esp").replace("/efi/tessos", &path(&esp));
        // `sync` notes what was in place when it ran.
        let log = path(&dir.join("log"));
        std::fs::write(
            bin.join("sync"),
            format!(
                "#!/bin/sh\necho \"$# $(cat {}/kernel) $(cat {}/image)\" >> {log}\n",
                path(&esp),
                path(&esp)
            ),
        )
        .expect("sync");
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(bin.join("sync"), mode).expect("mode");
        let write = |file: &Path, text: &str| std::fs::write(file, text).expect("write");
        let read = |file: &str| std::fs::read_to_string(esp.join(file)).expect("read");
        write(&esp.join("kernel"), "old-kernel");
        write(&esp.join("image"), "old-image");
        write(&dir.join("kernel"), "new-kernel");
        let run = || {
            let search = format!("{}:{}", path(&bin), std::env::var("PATH").expect("PATH"));
            Command::new("sh")
                .args(["-c", &script, "hook"])
                .args([dir.join("kernel"), dir.join("image")])
                .env("PATH", search)
                .status()
                .expect("sh")
        };

        // The second copy fails: nothing changes.
        assert!(!run().success());
        assert_eq!(
            (read("kernel"), read("image")),
            ("old-kernel".into(), "old-image".into())
        );
        assert_eq!(std::fs::read_dir(&esp).expect("esp").count(), 2);

        write(&dir.join("image"), "new-image");
        assert!(run().success());
        assert_eq!(
            (read("kernel"), read("image")),
            ("new-kernel".into(), "new-image".into())
        );
        assert_eq!(std::fs::read_dir(&esp).expect("esp").count(), 2);
        // First the two new copies, with the old files still in use, then the file system.
        let synced = std::fs::read_to_string(dir.join("log")).expect("log");
        assert_eq!(synced, "2 old-kernel old-image\n2 new-kernel new-image\n");
        std::fs::remove_dir_all(dir).expect("clean up");
    }
}
