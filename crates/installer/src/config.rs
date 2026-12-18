//! What the owner chooses, and the checks that need no system.

/// One installation. [`Config::check`] must pass before it is planned.
#[derive(Debug, Clone)]
pub(crate) struct Config {
    pub disk: String,
    pub user: String,
    pub hostname: String,
    pub timezone: String,
    pub locale: String,
    pub keymap: String,
    /// Added to the kernel command line of the installed system.
    pub kernel_params: String,
    pub passphrase: String,
    pub password: String,
}

impl Config {
    /// Rejects values that would break the files and commands they are written into.
    pub(crate) fn check(&self) -> Result<(), String> {
        let word = |s: &str, extra: &str| {
            !s.is_empty()
                && !s.starts_with('-')
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
        };
        let user = self.user.starts_with(|c: char| c.is_ascii_lowercase())
            && self.user.len() <= 32
            && word(&self.user, "_-")
            && !self.user.chars().any(|c| c.is_ascii_uppercase())
            && self.user != "root";
        let checks = [
            (
                self.disk.starts_with("/dev/"),
                "disk must be a path in /dev",
            ),
            (user, "user must be a lower case name other than root"),
            (
                self.hostname.len() <= 63 && word(&self.hostname, "-"),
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
    fn numbers_partitions_by_disk_name() {
        let mut config = example();
        assert_eq!(config.partition(2), "/dev/vda2");
        config.disk = "/dev/nvme0n1".into();
        assert_eq!(config.partition(1), "/dev/nvme0n1p1");
    }
}
