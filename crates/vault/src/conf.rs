//! `~/.config/tessos/vault.conf`: which server the owner uses and how the vault locks. It holds no
//! secrets.

use std::path::{Path, PathBuf};

/// Where the vault is kept.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Server {
    /// The owner's own Vaultwarden or Bitwarden server.
    #[default]
    Own,
    /// Vaultwarden on this computer, for this owner only.
    Local,
    Bitwarden,
    BitwardenEu,
}

impl Server {
    pub(crate) const ALL: [Server; 4] = [
        Server::Own,
        Server::Local,
        Server::Bitwarden,
        Server::BitwardenEu,
    ];
    pub(crate) const LABELS: [&str; 4] = [
        "My own server (Vaultwarden or Bitwarden)",
        "Only on this computer",
        "bitwarden.com",
        "bitwarden.eu",
    ];

    fn name(self) -> &'static str {
        match self {
            Server::Own => "own",
            Server::Local => "local",
            Server::Bitwarden => "bitwarden",
            Server::BitwardenEu => "bitwarden-eu",
        }
    }
}

/// The vault stays open, also after a restart: its key is kept in a file.
pub(crate) const NEVER: u64 = u64::MAX;

/// How long the vault stays open without being used, in seconds.
pub(crate) const LOCK_AFTER: [(u64, &str); 6] = [
    (15 * 60, "15 minutes"),
    (3600, "1 hour"),
    (4 * 3600, "4 hours"),
    (12 * 3600, "12 hours"),
    (7 * 24 * 3600, "A week"),
    (NEVER, "Never"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Conf {
    pub(crate) server: Server,
    /// The address of the server, for [`Server::Own`] and [`Server::Local`].
    pub(crate) url: String,
    /// Empty until the owner has logged in.
    pub(crate) email: String,
    pub(crate) lock_after: u64,
    pub(crate) lock_with_screen: bool,
    /// Whether `ssh` gets its keys from the vault.
    pub(crate) ssh: bool,
    /// Whether browsers find a security key with the passkeys of the vault.
    pub(crate) passkeys: bool,
}

impl Default for Conf {
    fn default() -> Conf {
        Conf {
            server: Server::Own,
            url: String::new(),
            email: String::new(),
            lock_after: 12 * 3600,
            lock_with_screen: false,
            ssh: true,
            passkeys: true,
        }
    }
}

impl Conf {
    fn file(home: &Path) -> PathBuf {
        home.join(".config/tessos/vault.conf")
    }

    pub(crate) fn load(home: &Path) -> Conf {
        Conf::parse(&std::fs::read_to_string(Conf::file(home)).unwrap_or_default())
    }

    /// Lines that make no sense keep the default.
    fn parse(text: &str) -> Conf {
        let mut conf = Conf::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "server" => {
                    let known = Server::ALL.into_iter().find(|s| s.name() == value);
                    conf.server = known.unwrap_or_default();
                }
                "url" => conf.url = value.into(),
                "email" => conf.email = value.into(),
                "lock_after" if value == "never" => conf.lock_after = NEVER,
                "lock_after" => {
                    if let Some(seconds) = value.parse().ok().filter(|s| *s > 0) {
                        conf.lock_after = seconds;
                    }
                }
                "lock_with_screen" => conf.lock_with_screen = value == "yes",
                "ssh" => conf.ssh = value == "yes",
                "passkeys" => conf.passkeys = value == "yes",
                _ => {}
            }
        }
        conf
    }

    fn text(&self) -> String {
        let yes = |on: bool| if on { "yes" } else { "no" };
        format!(
            "# Written by Passwords. lock_after is in seconds, or never.\n\
             server = {}\nurl = {}\nemail = {}\nlock_after = {}\nlock_with_screen = {}\nssh = {}\n\
             passkeys = {}\n",
            self.server.name(),
            self.url,
            self.email,
            match self.lock_after {
                NEVER => "never".into(),
                seconds => seconds.to_string(),
            },
            yes(self.lock_with_screen),
            yes(self.ssh),
            yes(self.passkeys),
        )
    }

    pub(crate) fn save(&self, home: &Path) -> Result<(), String> {
        let path = Conf::file(home);
        let write = || {
            std::fs::create_dir_all(path.parent().expect("a file in a folder"))?;
            g1::fs::write_atomic(&path, self.text().as_bytes()).map_err(std::io::Error::other)
        };
        write().map_err(|e| format!("can't write {}: {e}", path.display()))
    }

    pub(crate) fn ready(&self) -> bool {
        !self.email.is_empty()
    }

    /// The address of the server's web page.
    pub(crate) fn address(&self) -> &str {
        match self.server {
            Server::Own | Server::Local => &self.url,
            Server::Bitwarden => "https://vault.bitwarden.com",
            Server::BitwardenEu => "https://vault.bitwarden.eu",
        }
    }

    /// What to call the server in a sentence.
    pub(crate) fn place(&self) -> String {
        match self.server {
            Server::Own => host(&self.url).into(),
            Server::Local => "this computer".into(),
            Server::Bitwarden => "bitwarden.com".into(),
            Server::BitwardenEu => "bitwarden.eu".into(),
        }
    }
}

/// The host of `url`, with its port.
pub(crate) fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    rest.rsplit_once('@').map_or(rest, |(_, host)| host)
}

/// The address of a server as the owner typed or pasted it, such as `vault.example.com` or a link
/// into its web page.
pub(crate) fn server_url(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    let url = if typed.contains("://") {
        typed.to_owned()
    } else {
        format!("https://{typed}")
    };
    let url = url.split(['#', '?']).next().unwrap_or(&url);
    let url = url.trim_end_matches('/');
    let name = host(url).split(':').next().unwrap_or_default();
    if name.is_empty() || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Enter the address of your server, such as vault.example.com.".into());
    }
    if !url.starts_with("https://") {
        return Err(
            "The address has to start with https://. Without it others could read along, and Bitwarden's programs refuse it."
                .into(),
        );
    }
    Ok(url.into())
}

/// Whether `email` can be an account. The server decides for real.
pub(crate) fn email(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    let fine = typed.split_once('@').is_some_and(|(name, domain)| {
        !name.is_empty() && !domain.is_empty() && !typed.contains(char::is_whitespace)
    });
    if fine {
        Ok(typed.into())
    } else {
        Err("Enter the email address of your account.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_saved_is_read_again() {
        let conf = Conf {
            server: Server::Local,
            url: "https://localhost:8222".into(),
            email: "alex@example.com".into(),
            lock_after: 900,
            lock_with_screen: true,
            ssh: false,
            passkeys: false,
        };
        assert_eq!(Conf::parse(&conf.text()), conf);
        let never = Conf {
            lock_after: NEVER,
            ..conf
        };
        assert!(never.text().contains("\nlock_after = never\n"));
        assert_eq!(Conf::parse(&never.text()), never);
        assert_eq!(
            Conf::parse("lock_after = 0\nserver = x\n?"),
            Conf::default()
        );
        assert!(
            LOCK_AFTER
                .iter()
                .any(|(s, _)| *s == Conf::default().lock_after)
        );
    }

    #[test]
    fn addresses_are_cleaned_up_and_encrypted() {
        for typed in [
            "vault.example.com",
            " https://vault.example.com/ ",
            "https://vault.example.com/#/login",
        ] {
            assert_eq!(
                server_url(typed).as_deref(),
                Ok("https://vault.example.com")
            );
        }
        assert_eq!(
            server_url("example.com:8443/pass/").as_deref(),
            Ok("https://example.com:8443/pass")
        );
        for typed in [
            "",
            "https://",
            "http://vault.example.com",
            "a b",
            "ftp://a",
            "http://localhost",
        ] {
            assert!(server_url(typed).is_err(), "{typed}");
        }
        assert_eq!(
            host("https://me@vault.example.com:1/a"),
            "vault.example.com:1"
        );
        assert!(email(" a@b.c ").is_ok() && email("a@").is_err() && email("ab").is_err());
    }
}
