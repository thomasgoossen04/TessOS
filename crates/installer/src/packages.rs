//! Package choices shared by the installer and the ISO build.

/// Every package of an installed system.
pub(crate) const PACKAGES: &[&str] = &[
    "amd-ucode",
    "base",
    "base-devel",
    "bluez",
    "btrfs-progs",
    "cryptsetup",
    "dosfstools",
    "e2fsprogs",
    "earlyoom",
    "efibootmgr",
    "file-roller",
    "ghostty",
    "git",
    "gnome-keyring",
    "gnome-text-editor",
    "greetd",
    "grub",
    "grub-btrfs",
    "hyprland",
    "imagemagick",
    "inotify-tools",
    "intel-ucode",
    "iwd",
    "less",
    "linux",
    "linux-firmware",
    "loupe",
    "mesa",
    "mkinitcpio",
    "mpv",
    "nano",
    "noto-fonts",
    "noto-fonts-cjk",
    "noto-fonts-emoji",
    "openssh",
    "papers",
    "pipewire-alsa",
    "pipewire-jack",
    "pipewire-pulse",
    "plymouth",
    "power-profiles-daemon",
    "rtkit",
    "rust",
    "slurp",
    "snap-pac",
    "snapper",
    "sof-firmware",
    "sudo",
    "systembus-notify",
    "tess-agent",
    "tess-appimage",
    "tess-aur",
    "tess-auth",
    "tess-bar",
    "tess-chat",
    "tess-cli",
    "tess-clipboard",
    "tess-clock",
    "tess-disks",
    "tess-files",
    "tess-gpu",
    "tess-greeter",
    "tess-hello",
    "tess-models",
    "tess-notifications",
    "tess-plugins",
    "tess-preview",
    "tess-search",
    "tess-settings",
    "tess-setup",
    "tess-shell",
    "tess-snip",
    "tess-store",
    "tess-strata",
    "tess-switch",
    "tess-tasks",
    "tess-wallpaper",
    "tessos-keyring",
    "ttf-dejavu",
    "vulkan-icd-loader",
    "wireless-regdb",
    "yay",
    "zram-generator",
];

/// What signed boot files, Secure Boot and the TPM need.
pub(crate) const SIGNED: &[&str] = &["sbctl", "systemd-ukify", "tpm2-tss"];

pub(crate) const SERVER: &[&str] = &["llama-cpp", "ggml-vulkan"];

/// A kind of graphics hardware and the driver it needs beside Mesa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Gpu {
    Amd,
    Intel,
    /// NVIDIA's driver: its open kernel module and its userspace, which CUDA needs.
    Nvidia,
    /// NVIDIA cards older than that driver supports.
    Nouveau,
    Virtio,
}

impl Gpu {
    pub(crate) const ALL: [Gpu; 5] = [Gpu::Amd, Gpu::Intel, Gpu::Nvidia, Gpu::Nouveau, Gpu::Virtio];

    pub(crate) fn packages(self) -> &'static [&'static str] {
        match self {
            Gpu::Amd => &["vulkan-radeon"],
            Gpu::Intel => &["vulkan-intel"],
            Gpu::Nvidia => &["linux-headers", "nvidia-open-dkms", "nvidia-utils"],
            Gpu::Nouveau => &["vulkan-nouveau"],
            Gpu::Virtio => &["vulkan-virtio"],
        }
    }
}
