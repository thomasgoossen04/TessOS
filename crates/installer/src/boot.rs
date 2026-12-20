//! GRUB loads the kernel from btrfs or, for partial encryption, from an EFI copy.

use crate::config::{Config, Encryption, Gpu};
use crate::plan::{Ids, MAPPING, Plan, TARGET};

const ESP_HOOK: &str = "/etc/initcpio/post/tessos-esp";

pub(crate) fn steps(plan: &mut Plan, config: &Config, ids: &Ids) {
    if config.encryption == Encryption::Partial {
        plan.run(&["mkdir", "-p", &format!("{TARGET}/etc/initcpio/post")]);
        plan.write(ESP_HOOK, include_str!("../files/tessos-esp"));
        plan.run(&["chmod", "755", &format!("{TARGET}{ESP_HOOK}")]);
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
    plan.write(
        "/etc/mkinitcpio.conf.d/tessos.conf",
        format!(
            "HOOKS=(base udev autodetect microcode modconf {kms}keyboard {keymap}consolefont block \
             {prompt} filesystems fsck grub-btrfs-overlayfs)\n"
        ),
    );
    plan.write(
        "/etc/plymouth/plymouthd.conf",
        "[Daemon]\nTheme=tessos\nShowDelay=0\n",
    );
    plan.chroot(&["tess-boot-theme", &config.appearance.file()]);
    grub(plan, config, ids);
}

/// GRUB with its menu on the EFI partition. The menu is written here rather than by
/// `grub-mkconfig`, which only knows kernels inside the root.
fn grub(plan: &mut Plan, config: &Config, ids: &Ids) {
    let root = if config.encryption.enabled() {
        format!(
            "cryptdevice=UUID={}:{MAPPING} root=/dev/mapper/{MAPPING}",
            ids.luks
        )
    } else {
        format!("root=UUID={}", ids.btrfs)
    };
    let params = format!("{root} {}", config.kernel_params);
    let params = params.trim_end();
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
    plan.chroot(&[&grub[..], &["--bootloader-id=TessOS"]].concat());
    // The fallback path, for firmware that forgets its boot entries.
    plan.chroot(&[&grub[..], &["--removable"]].concat());
    plan.write("/efi/grub/grub.cfg", menu(config.encryption, ids, params));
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
fn menu(mode: Encryption, ids: &Ids, params: &str) -> String {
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
"#
    )
}
