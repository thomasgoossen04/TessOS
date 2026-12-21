//! How the owner likes the lists, in `~/.config/tessos/files.conf`.

use std::path::PathBuf;

use crate::entry::SortBy;
use crate::paths;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Settings {
    pub(crate) grid: bool,
    pub(crate) sort: SortBy,
    pub(crate) descending: bool,
    pub(crate) hidden: bool,
    pub(crate) preview: bool,
    pub(crate) sidebar: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            grid: false,
            sort: SortBy::Name,
            descending: false,
            hidden: false,
            preview: false,
            sidebar: true,
        }
    }
}

fn file() -> PathBuf {
    paths::config().join("tessos/files.conf")
}

impl Settings {
    pub(crate) fn load() -> Settings {
        Settings::parse(&std::fs::read_to_string(file()).unwrap_or_default())
    }

    pub(crate) fn save(self) {
        // A read-only home folder is no reason to stop browsing.
        let _ = g1::fs::write_atomic(file(), self.text().as_bytes());
    }

    fn text(self) -> String {
        let on = |on: bool| if on { "on" } else { "off" };
        format!(
            "view={}\nsort={}\ndescending={}\nhidden={}\npreview={}\nsidebar={}\n",
            if self.grid { "grid" } else { "list" },
            self.sort.label().to_lowercase(),
            on(self.descending),
            on(self.hidden),
            on(self.preview),
            on(self.sidebar)
        )
    }

    /// Anything missing or unknown is the default.
    fn parse(text: &str) -> Settings {
        let mut settings = Settings::default();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let on = value.trim() == "on";
            match key.trim() {
                "view" => settings.grid = value.trim() == "grid",
                "sort" => {
                    let known = SortBy::ALL
                        .into_iter()
                        .find(|s| s.label().eq_ignore_ascii_case(value.trim()));
                    settings.sort = known.unwrap_or(settings.sort);
                }
                "descending" => settings.descending = on,
                "hidden" => settings.hidden = on,
                "preview" => settings.preview = on,
                "sidebar" => settings.sidebar = on,
                _ => {}
            }
        }
        settings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_their_file() {
        let settings = Settings {
            grid: true,
            sort: SortBy::Modified,
            descending: true,
            hidden: true,
            preview: true,
            sidebar: false,
        };
        assert_eq!(Settings::parse(&settings.text()), settings);
        assert_eq!(Settings::parse("sort=odd\nx"), Settings::default());
    }
}
