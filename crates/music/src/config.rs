//! `~/.config/tessos/music.conf`, with a `key = value` on each line.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Players that never show up, by [`Player::app`](crate::Player::app).
    pub ignore: Vec<String>,
    /// Whether a notification says which song starts.
    pub notify: bool,
    /// Whether the lock screen shows what plays.
    pub lock: bool,
    /// The app the owner registered with Spotify, empty without one.
    pub client_id: String,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            ignore: Vec::new(),
            notify: false,
            lock: true,
            client_id: String::new(),
        }
    }
}

pub fn path(home: &Path) -> PathBuf {
    home.join(".config/tessos/music.conf")
}

impl Config {
    pub fn parse(text: &str) -> Config {
        let mut config = Config::default();
        for line in text.lines().map(str::trim) {
            let Some((key, value)) = line.split_once('=').filter(|_| !line.starts_with('#')) else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "ignore" => {
                    config.ignore = value
                        .split(',')
                        .map(|app| app.trim().to_lowercase())
                        .filter(|app| !app.is_empty())
                        .collect();
                }
                "notify" => config.notify = value == "true",
                "lock" => config.lock = value != "false",
                "client_id" => config.client_id = value.into(),
                _ => {}
            }
        }
        config
    }

    pub fn format(&self) -> String {
        format!(
            "ignore = {}\nnotify = {}\nlock = {}\nclient_id = {}\n",
            self.ignore.join(", "),
            self.notify,
            self.lock,
            self.client_id
        )
    }

    /// The owner's settings, or the defaults without a file.
    pub fn load() -> Config {
        std::env::var_os("HOME")
            .and_then(|home| std::fs::read_to_string(path(Path::new(&home))).ok())
            .map_or_else(Config::default, |text| Config::parse(&text))
    }

    pub fn save(&self, home: &Path) -> Result<(), String> {
        let path = path(home);
        let write = || {
            std::fs::create_dir_all(path.parent().expect("a file in a folder"))?;
            g1::fs::write_atomic(&path, self.format().as_bytes()).map_err(std::io::Error::other)
        };
        write().map_err(|e| format!("can't write {}: {e}", path.display()))
    }
}

/// Whether `id` has the form of a Spotify client ID.
pub fn is_client_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_being_written() {
        let config = Config {
            ignore: vec!["firefox".into(), "mpv".into()],
            notify: true,
            lock: false,
            client_id: "0123456789abcdef0123456789abcdef".into(),
        };
        assert_eq!(Config::parse(&config.format()), config);
        assert_eq!(Config::parse("# mine\nnonsense\n"), Config::default());
        assert!(is_client_id(&config.client_id));
        assert!(!is_client_id("0123\"\nurl = x"));
    }
}
