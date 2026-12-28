//! What the owner chooses, and the checks that need no system.

use tess_ui::Appearance;

pub(crate) use tess_ui::keyboard::{KEYBOARDS, Keyboard};

pub(crate) use crate::packages::Gpu;

impl Gpu {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Gpu::Amd => "AMD",
            Gpu::Intel => "Intel",
            Gpu::Nvidia => "NVIDIA, GTX 16 and RTX 20 or newer",
            Gpu::Nouveau => "NVIDIA, older (nouveau)",
            Gpu::Virtio => "Virtual machine (virtio)",
        }
    }

    /// The kind of a PCI card, its ids written as in sysfs. NVIDIA numbers its cards by age, and
    /// Turing, the oldest its driver supports, starts at 0x1e00.
    pub(crate) fn from_pci(vendor: &str, device: &str) -> Option<Gpu> {
        let turing = device
            .trim()
            .strip_prefix("0x")
            .and_then(|id| u16::from_str_radix(id, 16).ok())
            .is_some_and(|id| id >= 0x1e00);
        match vendor.trim() {
            "0x1002" => Some(Gpu::Amd),
            "0x8086" => Some(Gpu::Intel),
            "0x10de" if turing => Some(Gpu::Nvidia),
            "0x10de" => Some(Gpu::Nouveau),
            "0x1af4" => Some(Gpu::Virtio),
            _ => None,
        }
    }
}

fn word(s: &str, extra: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
}

/// The users and groups of Arch's base system and of the packages that TessOS and its plugins
/// install. `useradd` refuses them, when the disk is erased already.
const TAKEN: &str = "adm alpm audio avahi bin clock daemon dbus disk empower floppy ftp gamemode games git \
     greeter http input kmem kvm libvirt libvirt-qemu lock log lp mail mem network nobody \
     nvidia-persistenced openvpn optical pcscd polkitd power proc qemu rdma render rfkill root \
     rtkit scanner seat sgx smmsp spice-webdavd storage sys systemd-coredump systemd-imds \
     systemd-journal systemd-journal-remote systemd-network systemd-oom systemd-resolve \
     systemd-timesync tss tty users utmp uucp uuidd video virtlogin wheel";

/// Whether `user` is a user or group that the new system has for something else. The system
/// accounts of the live system count too; its own login doesn't.
pub(crate) fn taken_user(user: &str) -> bool {
    let read = |file| std::fs::read_to_string(file).unwrap_or_default();
    TAKEN.split_whitespace().any(|name| name == user)
        || system_account(&read("/etc/passwd"), user)
        || system_account(&read("/etc/group"), user)
}

/// Whether `file`, in the form of passwd or group, has `name` with the id of a system account.
fn system_account(file: &str, name: &str) -> bool {
    file.lines().any(|line| {
        let mut fields = line.split(':');
        let id = |id: &str| id.parse().is_ok_and(|id: u32| !(1000..60000).contains(&id));
        fields.next() == Some(name) && fields.nth(1).is_some_and(id)
    })
}

/// Whether `user` can be written into commands and files; [`taken_user`] says whether it is free.
pub(crate) fn valid_user(user: &str) -> bool {
    user.starts_with(|c: char| c.is_ascii_lowercase())
        && user.len() <= 32
        && word(user, "_-")
        && !user.chars().any(|c| c.is_ascii_uppercase())
}

pub(crate) fn valid_hostname(hostname: &str) -> bool {
    hostname.len() <= 63 && word(hostname, "-")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Encryption {
    Full,
    #[default]
    Partial,
    None,
}

impl Encryption {
    pub(crate) fn enabled(self) -> bool {
        self != Self::None
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Full => "Full encryption",
            Self::Partial => "Partial encryption",
            Self::None => "No encryption",
        }
    }

    pub(crate) fn passphrase_problem(self, value: &str) -> Option<PassphraseProblem> {
        if !self.enabled() {
            return None;
        }
        if value.is_empty() {
            return Some(PassphraseProblem::Empty);
        }
        if !value.bytes().all(|b| b.is_ascii_graphic() || b == b' ') {
            return Some(PassphraseProblem::Unprintable);
        }
        None
    }
}

/// Why a disk passphrase can't be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PassphraseProblem {
    Empty,
    Unprintable,
}

impl PassphraseProblem {
    /// In English, for the command line.
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::Empty => "The disk passphrase is empty.",
            Self::Unprintable => "Use printable US characters, which every unlock prompt can type.",
        }
    }
}

/// What starts the system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Loader {
    #[default]
    Grub,
    /// systemd-boot with signed images, for Secure Boot and the TPM.
    Signed,
}

impl Loader {
    pub(crate) const ALL: [Loader; 2] = [Loader::Grub, Loader::Signed];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Grub => "GRUB",
            Self::Signed => "systemd-boot with Secure Boot",
        }
    }

    /// The free space its files need on an EFI partition that is kept.
    pub(crate) fn room(self) -> u64 {
        match self {
            Self::Grub => 300 << 20,
            Self::Signed => 700 << 20,
        }
    }
}

/// The builds of TessOS that the system gets with its updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Channel {
    #[default]
    Release,
    Nightly,
}

impl Channel {
    pub(crate) const ALL: [Channel; 2] = [Channel::Release, Channel::Nightly];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Release => "Release",
            Self::Nightly => "Nightly",
        }
    }
}

/// An EFI partition with the boot loader of a Windows on another disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Esp {
    pub number: u32,
    /// The volume id, eight lower case hex digits.
    pub volume: String,
    pub free: u64,
    /// The numbers of the other partitions of the disk.
    pub others: Vec<u32>,
}

/// One installation. [`Config::check`] must pass before it is planned.
#[derive(Debug, Clone)]
pub(crate) struct Config {
    pub loader: Loader,
    pub encryption: Encryption,
    /// Have the TPM unlock the disk once Secure Boot is on.
    pub tpm: bool,
    pub disk: String,
    /// The EFI partition to keep; the disk's other partitions are erased.
    pub esp: Option<Esp>,
    /// Erase a Windows, or the boot loader of one, with the disk.
    pub erase_windows: bool,
    pub user: String,
    pub hostname: String,
    pub timezone: String,
    pub locale: String,
    pub keymap: String,
    pub appearance: Appearance,
    /// Graphics drivers to install.
    pub gpus: Vec<Gpu>,
    pub channel: Channel,
    pub ai: Option<tess_agent::Strata>,
    /// The model Strata on the new system serves; `ai` then points there.
    pub local: Option<tess_strata::Choice>,
    /// The user's password is the disk passphrase, and the first session after a start needs no
    /// login.
    pub autologin: bool,
    /// Added to the kernel command line of the installed system.
    pub kernel_params: String,
    pub passphrase: String,
    pub password: String,
}

impl Config {
    /// Rejects values that would break the files and commands they are written into.
    pub(crate) fn check(&self) -> Result<(), String> {
        if let Some(ai) = &self.ai {
            ai.check()?;
        }
        if let Some(local) = &self.local {
            local.check()?;
        }
        if let Some(problem) = self.encryption.passphrase_problem(&self.passphrase) {
            return Err(problem.text().into());
        }
        let checks = [
            (
                self.disk.starts_with("/dev/"),
                "disk must be a path in /dev",
            ),
            (valid_user(&self.user), "user must be a lower case name"),
            (
                !taken_user(&self.user),
                "that user name is taken by the system; choose another",
            ),
            (
                valid_hostname(&self.hostname),
                "hostname may hold letters, digits and dashes",
            ),
            (
                word(&self.timezone, "/_+-") && !self.timezone.contains(".."),
                "timezone must be a name like Europe/Brussels",
            ),
            (
                word(&self.locale, "_.@-"),
                "locale must be a name like en_US.UTF-8",
            ),
            (word(&self.keymap, "_-"), "keymap must be a name like us"),
            (
                !self.kernel_params.contains(['"', '\\', '$', '`', '\n']),
                "kernel parameters may not hold quotes, `$` or `\\`",
            ),
            (
                self.loader == Loader::Grub || self.encryption != Encryption::Full,
                "full encryption needs GRUB",
            ),
            (
                !self.tpm
                    || self.loader == Loader::Signed && self.encryption == Encryption::Partial,
                "unlocking with the TPM needs systemd-boot and partial encryption",
            ),
            (
                self.esp
                    .as_ref()
                    .is_none_or(|esp| esp.free >= self.loader.room()),
                "the EFI partition that starts Windows has too little free space",
            ),
            (
                !self.autologin || self.encryption.enabled(),
                "--one-password requires disk encryption",
            ),
            (!self.password.is_empty(), "the user password is empty"),
            (
                !self.password.contains('\n') && !self.passphrase.contains('\n'),
                "a password may not hold a line break",
            ),
        ];
        match checks.iter().find(|(ok, _)| !ok) {
            Some((_, problem)) => Err((*problem).to_string()),
            None => Ok(()),
        }
    }

    /// The XKB layout of the console keymap, when it is one of [`KEYBOARDS`].
    pub(crate) fn keyboard(&self) -> Option<&'static Keyboard> {
        KEYBOARDS.iter().find(|k| k.keymap == self.keymap)
    }

    pub(crate) fn efi_partition(&self) -> String {
        self.partition(self.esp.as_ref().map_or(1, |esp| esp.number))
    }

    /// The number of the partition of the system.
    pub(crate) fn root_number(&self) -> u32 {
        match &self.esp {
            Some(esp) if esp.number != 1 => 1,
            _ => 2,
        }
    }

    /// The path of partition `n` of the disk.
    pub(crate) fn partition(&self, n: u32) -> String {
        let p = if self.disk.ends_with(|c: char| c.is_ascii_digit()) {
            "p"
        } else {
            ""
        };
        format!("{}{p}{n}", self.disk)
    }
}

#[cfg(test)]
pub(crate) fn example() -> Config {
    Config {
        loader: Loader::default(),
        encryption: Encryption::default(),
        tpm: false,
        disk: "/dev/vda".into(),
        esp: None,
        erase_windows: false,
        user: "tess".into(),
        hostname: "tessos".into(),
        timezone: "Europe/Brussels".into(),
        locale: "en_US.UTF-8".into(),
        keymap: "us".into(),
        appearance: Appearance::default(),
        gpus: Vec::new(),
        channel: Channel::default(),
        ai: None,
        local: None,
        autologin: false,
        kernel_params: String::new(),
        passphrase: "disk secret".into(),
        password: "user secret".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_the_example_and_rejects_injection() {
        assert_eq!(example().check(), Ok(()));
        let bad: [fn(&mut Config); 5] = [
            |c| c.user = "root".into(),
            |c| c.user = "-m".into(),
            |c| c.timezone = "../../etc/shadow".into(),
            |c| c.kernel_params = "a\" $(reboot)".into(),
            |c| c.passphrase.clear(),
        ];
        for change in bad {
            let mut config = example();
            change(&mut config);
            assert!(config.check().is_err(), "{config:?}");
        }
    }

    #[test]
    fn names_the_new_system_has_are_taken() {
        for name in [
            "root", "mail", "games", "video", "audio", "users", "http", "greeter",
        ] {
            let mut config = example();
            config.user = name.into();
            assert!(config.check().is_err_and(|e| e.contains("taken")), "{name}");
        }
        let passwd = "live:x:1000:1000::/home/live:/bin/sh\nodd:x:973:973::/:/bin/false\n";
        assert!(system_account(passwd, "odd"));
        assert!(!system_account(passwd, "live"));
        assert!(system_account("nobody:x:65534:\n", "nobody"));
        assert!(!taken_user("alex"));
    }

    #[test]
    fn the_tpm_needs_signed_boot_files() {
        let mut config = example();
        config.tpm = true;
        assert!(config.check().is_err());
        config.loader = Loader::Signed;
        assert_eq!(config.check(), Ok(()));
        config.encryption = Encryption::Full;
        assert!(config.check().is_err());
        config.tpm = false;
        assert!(config.check().is_err(), "systemd-boot can't open the disk");
    }

    #[test]
    fn a_kept_efi_partition_needs_room() {
        let mut config = example();
        config.esp = Some(Esp {
            number: 1,
            volume: "0123abcd".into(),
            free: 400 << 20,
            others: vec![2],
        });
        assert_eq!(config.check(), Ok(()));
        config.loader = Loader::Signed;
        assert!(config.check().is_err());
    }

    #[test]
    fn nvidia_cards_get_the_driver_that_knows_them() {
        let kind = |device| Gpu::from_pci("0x10de\n", device);
        assert_eq!(kind("0x2684\n"), Some(Gpu::Nvidia));
        assert_eq!(kind("0x1e04"), Some(Gpu::Nvidia));
        assert_eq!(kind("0x1b80"), Some(Gpu::Nouveau));
    }

    #[test]
    fn numbers_partitions_by_disk_name() {
        let mut config = example();
        assert_eq!(config.partition(2), "/dev/vda2");
        config.disk = "/dev/nvme0n1".into();
        assert_eq!(config.partition(1), "/dev/nvme0n1p1");
    }
}
