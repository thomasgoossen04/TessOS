//! How far `pacstrap` is, read from the lines pacman prints when its output is no terminal. It is
//! most of an installation, so the progress bar moves with it.

use crate::plan::{PACKAGES_FROM, PACKAGES_TO};

#[derive(Debug, Default)]
pub(super) struct Packages {
    total: usize,
    downloaded: usize,
    installed: usize,
}

impl Packages {
    /// Takes in one line of the log.
    pub(super) fn read(&mut self, line: &str) {
        if let Some(rest) = line.strip_prefix("Packages (") {
            self.total = rest.split(')').next().map_or(0, |n| n.parse().unwrap_or(0));
        } else if self.total == 0 {
            // The package databases are downloaded before there is a total.
        } else if line.ends_with(" downloading...") {
            self.downloaded += 1;
        } else if line.starts_with("installing ") && line.ends_with("...") {
            self.installed += 1;
        }
    }

    /// The percentage of the whole installation, once the packages are known.
    pub(super) fn percent(&self) -> Option<u8> {
        let done = self.downloaded.min(self.total) + self.installed.min(self.total);
        let span = usize::from(PACKAGES_TO - PACKAGES_FROM);
        let part = (span * done).checked_div(2 * self.total)?;
        Some(PACKAGES_FROM + u8::try_from(part).unwrap_or(0))
    }

    /// What pacman is busy with, in words.
    pub(super) fn doing(&self) -> Option<String> {
        let (verb, done) = if self.installed > 0 {
            ("Installed", self.installed)
        } else {
            ("Downloaded", self.downloaded)
        };
        (self.total > 0).then(|| format!("{verb} {done} of {} packages", self.total))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_lines_of_pacman() {
        let mut packages = Packages::default();
        packages.read(" core downloading...");
        assert_eq!(packages.percent(), None);
        packages.read("Packages (2) htop-3.5.3-1  tree-2.3.2-1");
        assert_eq!(packages.percent(), Some(PACKAGES_FROM));
        for line in [
            " htop-3.5.3-1-x86_64 downloading...",
            " tree-2.3.2-1-x86_64 downloading...",
            "checking keyring...",
        ] {
            packages.read(line);
        }
        assert_eq!(packages.percent(), Some((PACKAGES_FROM + PACKAGES_TO) / 2));
        packages.read("installing tree...");
        packages.read("installing htop...");
        assert_eq!(packages.percent(), Some(PACKAGES_TO));
        assert_eq!(
            packages.doing().as_deref(),
            Some("Installed 2 of 2 packages")
        );
    }
}
