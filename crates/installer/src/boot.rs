//! Booting. The current kernel and initramfs are copied to the unencrypted EFI partition, so that
//! Plymouth can ask for the disk passphrase in the owner's theme. Snapshots are booted by GRUB
//! from inside the encrypted root, with the kernel they were taken with; GRUB asks for the
//! passphrase as text.

use g1::ui::Color;

use crate::config::{Config, Gpu};
use crate::plan::{Ids, MAPPING, Plan, TARGET};
use crate::png;

const THEME: &str = "/usr/share/plymouth/themes/tessos";
const ESP_HOOK: &str = "/etc/initcpio/post/tessos-esp";

pub(crate) fn steps(plan: &mut Plan, config: &Config, ids: &Ids) {
    splash(plan, config);
    plan.run(&["mkdir", "-p", &format!("{TARGET}/etc/initcpio/post")]);
    plan.write(ESP_HOOK, include_str!("../files/tessos-esp"));
    plan.run(&["chmod", "755", &format!("{TARGET}{ESP_HOOK}")]);
    // `kms` puts nouveau into the initramfs, where it would take the card before NVIDIA's driver
    // can. Plymouth then draws on the firmware's framebuffer.
    let kms = if config.gpus.contains(&Gpu::Nvidia) {
        ""
    } else {
        "kms "
    };
    plan.write(
        "/etc/mkinitcpio.conf.d/tessos.conf",
        format!(
            "HOOKS=(base udev autodetect microcode modconf {kms}keyboard consolefont block \
             plymouth encrypt filesystems fsck grub-btrfs-overlayfs)\n"
        ),
    );
    plan.chroot(&["mkinitcpio", "-P"]);
    grub(plan, config, ids);
}

/// The Plymouth theme, in the colors of the chosen theme. It is part of the initramfs.
fn splash(plan: &mut Plan, config: &Config) {
    let theme = config.appearance.theme();
    let colors = theme.colors();
    let words = |c: Color| format!("{:.3}, {:.3}, {:.3}", c.r, c.g, c.b);
    let bytes = |c: Color| [c.r, c.g, c.b].map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8);
    let script = include_str!("../files/tessos.script")
        .replace("@canvas", &words(colors.canvas))
        .replace("@muted", &words(colors.muted))
        .replace("@text", &words(colors.text));
    plan.run(&["mkdir", "-p", &format!("{TARGET}{THEME}")]);
    plan.write(
        &format!("{THEME}/tessos.plymouth"),
        include_str!("../files/tessos.plymouth"),
    );
    plan.write(&format!("{THEME}/tessos.script"), script);
    let radius = theme.style.radius.min(16.0);
    let panel = theme.style.panel_radius.min(20.0);
    for (name, picture) in [
        (
            "panel",
            png::rounded(420, 200, panel, bytes(colors.surface)),
        ),
        ("field", png::rounded(360, 40, radius, bytes(colors.field))),
        ("accent", png::rounded(360, 2, 1.0, bytes(colors.accent))),
    ] {
        plan.picture(&format!("{THEME}/{name}.png"), picture);
    }
    plan.write(
        "/etc/plymouth/plymouthd.conf",
        "[Daemon]\nTheme=tessos\nShowDelay=0\n",
    );
}

/// GRUB with its menu on the EFI partition. The menu is written here rather than by
/// `grub-mkconfig`, which only knows kernels inside the root.
fn grub(plan: &mut Plan, config: &Config, ids: &Ids) {
    let params = format!(
        "cryptdevice=UUID={}:{MAPPING} root=/dev/mapper/{MAPPING} {}",
        ids.luks, config.kernel_params
    );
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
    plan.write("/efi/grub/grub.cfg", menu(ids, params));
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
fn menu(ids: &Ids, params: &str) -> String {
    let (high, low) = ids.efi.split_at(4);
    let efi = format!("{}-{}", high.to_uppercase(), low.to_uppercase());
    let luks = ids.luks.replace('-', "");
    format!(
        r#"# TessOS boot menu. The snapshot entries are written by grub-btrfs (41_snapshots-btrfs).
set default=0
set timeout=3
insmod all_video

menuentry 'TessOS' {{
    set gfxpayload=keep
    search --no-floppy --fs-uuid --set=root {efi}
    linux /tessos/vmlinuz-linux {params} rootflags=subvol=@ rw quiet splash loglevel=3
    initrd /tessos/initramfs-linux.img
}}

if [ -e "${{prefix}}/grub-btrfs.cfg" ]; then
submenu 'TessOS snapshots' {{
    insmod cryptodisk
    insmod luks2
    cryptomount -u {luks}
    configfile "${{prefix}}/grub-btrfs.cfg"
}}
fi
"#
    )
}
