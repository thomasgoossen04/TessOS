//! The owner's choices, in `~/.config/tessos/graphics.conf`.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// Which card something uses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Choice {
    #[default]
    Auto,
    Integrated,
    Dedicated,
}

impl Choice {
    pub const ALL: [Choice; 3] = [Choice::Auto, Choice::Integrated, Choice::Dedicated];

    pub fn word(self) -> &'static str {
        match self {
            Choice::Auto => "auto",
            Choice::Integrated => "integrated",
            Choice::Dedicated => "dedicated",
        }
    }
}

impl FromStr for Choice {
    type Err = String;

    fn from_str(word: &str) -> Result<Choice, String> {
        Choice::ALL
            .into_iter()
            .find(|choice| choice.word() == word)
            .ok_or_else(|| format!("`{word}` is not auto, integrated or dedicated"))
    }
}

impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Anything but `Auto` puts everything on that card, whatever is chosen for each app.
    pub mode: Choice,
    /// Whether games start on the dedicated card when nothing is chosen for them.
    pub games: bool,
    /// The choice of each app that has one, by the id of its `.desktop` file without the ending.
    pub apps: BTreeMap<String, Choice>,
    /// The address of the card to take as the integrated one, where the guess is wrong.
    pub integrated: Option<String>,
    /// The same for the dedicated one.
    pub dedicated: Option<String>,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            mode: Choice::Auto,
            games: true,
            apps: BTreeMap::new(),
            integrated: None,
            dedicated: None,
        }
    }
}

/// An app's id as the config has it.
pub fn app_id(id: &str) -> &str {
    id.strip_suffix(".desktop").unwrap_or(id)
}

/// The config of the owner who runs this, if they have a home.
pub fn user_file() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let config = set("XDG_CONFIG_HOME")
        .filter(|path| path.is_absolute())
        .or_else(|| Some(set("HOME")?.join(".config")))?;
    Some(config.join("tessos/graphics.conf"))
}

impl Config {
    pub fn parse(text: &str) -> Config {
        let mut config = Config::default();
        for line in text.lines().filter(|line| !line.trim().starts_with('#')) {
            // An app's id may have a `=` in it, its choice has none.
            let Some((key, value)) = line.rsplit_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            let slot = || Some(value.to_owned()).filter(|v| !v.is_empty());
            match key {
                "mode" => config.mode = value.parse().unwrap_or_default(),
                "games" => config.games = value != "auto",
                "integrated" => config.integrated = slot(),
                "dedicated" => config.dedicated = slot(),
                _ => {
                    if let (Some(id), Ok(choice)) = (key.strip_prefix("app."), value.parse()) {
                        config.set(id, choice);
                    }
                }
            }
        }
        config
    }

    pub fn text(&self) -> String {
        let games = if self.games { "dedicated" } else { "auto" };
        let mut text = format!("mode = {}\ngames = {games}\n", self.mode);
        for (key, slot) in [
            ("integrated", &self.integrated),
            ("dedicated", &self.dedicated),
        ] {
            if let Some(slot) = slot {
                text += &format!("{key} = {slot}\n");
            }
        }
        for (id, choice) in &self.apps {
            text += &format!("app.{id} = {choice}\n");
        }
        text
    }

    /// The config in `path`; the default when there is none.
    pub fn read(path: &Path) -> Result<Config, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(Config::parse(&text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(format!("can't read {}: {e}", path.display())),
        }
    }

    pub fn load() -> Config {
        user_file()
            .and_then(|path| Config::read(&path).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        g1::fs::write_atomic(path, self.text().as_bytes())
            .map_err(|e| format!("can't write {}: {e}", path.display()))
    }

    pub fn set(&mut self, id: &str, choice: Choice) {
        if choice == Choice::Auto {
            self.apps.remove(app_id(id));
        } else {
            self.apps.insert(app_id(id).to_owned(), choice);
        }
    }

    pub fn of(&self, id: &str) -> Choice {
        self.apps.get(app_id(id)).copied().unwrap_or_default()
    }

    /// The card an app starts on. `demanding` is whether it is a game or asks for the dedicated
    /// card itself; `Auto` leaves it where the desktop draws.
    pub fn choice(&self, id: &str, demanding: bool) -> Choice {
        match (self.mode, self.of(id)) {
            (Choice::Auto, Choice::Auto) if demanding && self.games => Choice::Dedicated,
            (Choice::Auto, own) => own,
            (mode, _) => mode,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_config_reads_back_what_it_writes() {
        let mut config = Config {
            mode: Choice::Integrated,
            games: false,
            dedicated: Some("0000:01:00.0".into()),
            ..Config::default()
        };
        config.set("steam.desktop", Choice::Dedicated);
        config.set("odd=name", Choice::Integrated);
        assert_eq!(Config::parse(&config.text()), config);
        config.set("steam", Choice::Auto);
        assert!(!config.apps.contains_key("steam"));
        assert_eq!(
            Config::parse("mode = fast\n# games = auto\n"),
            Config::default()
        );
    }

    #[test]
    fn the_mode_comes_before_the_app_and_the_app_before_games() {
        let mut config = Config::default();
        assert_eq!(config.choice("firefox", false), Choice::Auto);
        assert_eq!(config.choice("supertux", true), Choice::Dedicated);
        config.set("supertux", Choice::Integrated);
        config.set("blender", Choice::Dedicated);
        assert_eq!(config.choice("supertux.desktop", true), Choice::Integrated);
        assert_eq!(config.choice("blender", false), Choice::Dedicated);
        config.games = false;
        assert_eq!(config.choice("xonotic", true), Choice::Auto);
        config.mode = Choice::Integrated;
        assert_eq!(config.choice("blender", false), Choice::Integrated);
    }
}
