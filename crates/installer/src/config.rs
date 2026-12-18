//! What the owner chooses, and the checks that need no system.

use g1::uic::{Mode, Seed, ThemePreset, UicTheme};

/// The g1-uic theme of the desktop.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Appearance {
    pub preset: ThemePreset,
    pub mode: Mode,
    pub seed: Seed,
}

impl Appearance {
    pub(crate) fn theme(self) -> UicTheme {
        UicTheme::preset(self.preset, self.mode, self.seed)
    }

    /// The contents of the installed system's `/etc/tessos/theme.conf`.
    pub(crate) fn file(self) -> String {
        let mode = match self.mode {
            Mode::Light => "light",
            Mode::Dark => "dark",
        };
        format!(
            "theme={}\nmode={mode}\nseed={}\n",
            self.preset.name(),
            self.seed.name()
        )
    }
}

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

/// A kind of graphics hardware and the Vulkan driver it needs beside Mesa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Gpu {
    Amd,
    Intel,
    Nvidia,
    Virtio,
}

impl Gpu {
    pub(crate) const ALL: [Gpu; 4] = [Gpu::Amd, Gpu::Intel, Gpu::Nvidia, Gpu::Virtio];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Gpu::Amd => "AMD",
            Gpu::Intel => "Intel",
            Gpu::Nvidia => "NVIDIA (open driver)",
            Gpu::Virtio => "Virtual machine (virtio)",
        }
    }

    pub(crate) fn packages(self) -> &'static [&'static str] {
        match self {
            Gpu::Amd => &["vulkan-radeon"],
            Gpu::Intel => &["vulkan-intel"],
            Gpu::Nvidia => &["vulkan-nouveau"],
            // Without Vulkan on the host, a virtual machine renders in software.
            Gpu::Virtio => &["vulkan-virtio", "vulkan-swrast"],
        }
    }

    /// The kind of the PCI vendor `id`, written as in sysfs.
    pub(crate) fn from_vendor(id: &str) -> Option<Gpu> {
        match id.trim() {
            "0x1002" => Some(Gpu::Amd),
            "0x8086" => Some(Gpu::Intel),
            "0x10de" => Some(Gpu::Nvidia),
            "0x1af4" => Some(Gpu::Virtio),
            _ => None,
        }
    }
}

/// Who runs the AI on the installed system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ai {
    Claude,
    Antigravity,
    Local,
    /// An OpenAI-compatible server at this URL.
    Endpoint(String),
}

impl Ai {
    /// The contents of the installed system's `/etc/tessos/ai.conf`.
    pub(crate) fn file(&self) -> String {
        match self {
            Ai::Claude => "provider=claude\n".into(),
            Ai::Antigravity => "provider=antigravity\n".into(),
            Ai::Local => "provider=local\n".into(),
            Ai::Endpoint(url) => format!("provider=openai\nendpoint={url}\n"),
        }
    }
}

pub(crate) fn valid_endpoint(url: &str) -> bool {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"));
    rest.is_some_and(|r| !r.is_empty() && !r.starts_with('/'))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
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

/// One installation. [`Config::check`] must pass before it is planned.
#[derive(Debug, Clone)]
pub(crate) struct Config {
    pub disk: String,
    pub user: String,
    pub hostname: String,
    pub timezone: String,
    pub locale: String,
    pub keymap: String,
    pub appearance: Appearance,
    /// Graphics drivers to install.
    pub gpus: Vec<Gpu>,
    pub ai: Option<Ai>,
    /// Added to the kernel command line of the installed system.
    pub kernel_params: String,
    pub passphrase: String,
    pub password: String,
}

impl Config {
    /// Rejects values that would break the files and commands they are written into.
    pub(crate) fn check(&self) -> Result<(), String> {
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
                !matches!(&self.ai, Some(Ai::Endpoint(url)) if !valid_endpoint(url)),
                "the AI endpoint must be an http or https URL",
            ),
            (!self.passphrase.is_empty(), "the disk passphrase is empty"),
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
        disk: "/dev/vda".into(),
        user: "tess".into(),
        hostname: "tessos".into(),
        timezone: "Europe/Brussels".into(),
        locale: "en_US.UTF-8".into(),
        keymap: "us".into(),
        appearance: Appearance::default(),
        gpus: Vec::new(),
        ai: None,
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
    fn endpoints_are_web_addresses() {
        assert!(valid_endpoint("http://localhost:8080/v1"));
        for bad in [
            "",
            "https://",
            "ftp://x",
            "http://a b",
            "http://a\nprovider=x",
        ] {
            assert!(!valid_endpoint(bad), "{bad}");
        }
    }

    #[test]
    fn numbers_partitions_by_disk_name() {
        let mut config = example();
        assert_eq!(config.partition(2), "/dev/vda2");
        config.disk = "/dev/nvme0n1".into();
        assert_eq!(config.partition(1), "/dev/nvme0n1p1");
    }
}
