//! What the owner chooses, and the checks that need no system.

use tess_ui::Appearance;

/// A keyboard layout: what the console calls it and what Wayland (XKB) calls it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Keyboard {
    pub name: &'static str,
    pub keymap: &'static str,
    pub layout: &'static str,
    pub variant: &'static str,
}

/// The layouts offered. All type Latin letters, so a user name and a passphrase can be typed.
pub(crate) const KEYBOARDS: &[Keyboard] = &[
    keyboard("English (US)", "us", "us", ""),
    keyboard("English (US, international)", "us-acentos", "us", "intl"),
    keyboard("English (UK)", "uk", "gb", ""),
    keyboard("English (Dvorak)", "dvorak", "us", "dvorak"),
    keyboard("English (Colemak)", "colemak", "us", "colemak"),
    keyboard("Belgian", "be-latin1", "be", ""),
    keyboard("Danish", "dk-latin1", "dk", ""),
    keyboard("Dutch", "nl", "nl", ""),
    keyboard("Finnish", "fi", "fi", ""),
    keyboard("French", "fr-latin1", "fr", ""),
    keyboard("French (Switzerland)", "fr_CH-latin1", "ch", "fr"),
    keyboard("German", "de-latin1", "de", ""),
    keyboard("German (Switzerland)", "de_CH-latin1", "ch", ""),
    keyboard("Italian", "it", "it", ""),
    keyboard("Norwegian", "no-latin1", "no", ""),
    keyboard("Polish", "pl", "pl", ""),
    keyboard("Portuguese", "pt-latin1", "pt", ""),
    keyboard("Portuguese (Brazil)", "br-abnt2", "br", ""),
    keyboard("Spanish", "es", "es", ""),
    keyboard("Swedish", "sv-latin1", "se", ""),
];

const fn keyboard(
    name: &'static str,
    keymap: &'static str,
    layout: &'static str,
    variant: &'static str,
) -> Keyboard {
    Keyboard {
        name,
        keymap,
        layout,
        variant,
    }
}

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

pub(crate) fn valid_user(user: &str) -> bool {
    user.starts_with(|c: char| c.is_ascii_lowercase())
        && user.len() <= 32
        && word(user, "_-")
        && !user.chars().any(|c| c.is_ascii_uppercase())
        && user != "root"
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

    pub(crate) fn passphrase_problem(self, value: &str) -> Option<&'static str> {
        if !self.enabled() {
            return None;
        }
        if value.is_empty() {
            return Some("The disk passphrase is empty.");
        }
        if !value.bytes().all(|b| b.is_ascii_graphic() || b == b' ') {
            return Some("Use printable US characters for GRUB snapshot boots.");
        }
        None
    }
}

/// One installation. [`Config::check`] must pass before it is planned.
#[derive(Debug, Clone)]
pub(crate) struct Config {
    pub encryption: Encryption,
    pub disk: String,
    pub user: String,
    pub hostname: String,
    pub timezone: String,
    pub locale: String,
    pub keymap: String,
    pub appearance: Appearance,
    /// Graphics drivers to install.
    pub gpus: Vec<Gpu>,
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
            return Err(problem.into());
        }
        let checks = [
            (
                self.disk.starts_with("/dev/"),
                "disk must be a path in /dev",
            ),
            (
                valid_user(&self.user),
                "user must be a lower case name other than root",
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
        encryption: Encryption::default(),
        disk: "/dev/vda".into(),
        user: "tess".into(),
        hostname: "tessos".into(),
        timezone: "Europe/Brussels".into(),
        locale: "en_US.UTF-8".into(),
        keymap: "us".into(),
        appearance: Appearance::default(),
        gpus: Vec::new(),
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
