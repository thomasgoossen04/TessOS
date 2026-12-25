//! `~/.config/tessos/auth.conf`: which programs ask for passwords in the window of `tess-auth`.
//! Programs that ask polkit always do.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Conf {
    /// `sudo` in a terminal.
    pub sudo: bool,
    /// `ssh`, and `git` when it needs a password.
    pub ssh: bool,
}

impl Conf {
    fn file(home: &Path) -> PathBuf {
        home.join(".config/tessos/auth.conf")
    }

    pub fn load(home: &Path) -> Conf {
        Conf::parse(&std::fs::read_to_string(Conf::file(home)).unwrap_or_default())
    }

    fn parse(text: &str) -> Conf {
        let on = |key: &str| text.lines().any(|line| line == format!("{key} = yes"));
        Conf {
            sudo: on("sudo"),
            ssh: on("ssh"),
        }
    }

    /// `files/sudo` and `session.lua` of `tess-shell` look for these lines as they are.
    fn text(self) -> String {
        let yes = |on: bool| if on { "yes" } else { "no" };
        format!("sudo = {}\nssh = {}\n", yes(self.sudo), yes(self.ssh))
    }

    pub fn save(self, home: &Path) -> Result<(), String> {
        let path = Conf::file(home);
        let write = || {
            std::fs::create_dir_all(path.parent().expect("a file in a folder"))?;
            g1::fs::write_atomic(&path, self.text().as_bytes()).map_err(std::io::Error::other)
        };
        write().map_err(|e| format!("can't write {}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_saved_is_read_again() {
        for (sudo, ssh) in [(false, false), (true, false), (false, true), (true, true)] {
            let conf = Conf { sudo, ssh };
            assert_eq!(Conf::parse(&conf.text()), conf);
        }
        assert_eq!(Conf::parse("sudo = maybe\n#ssh = yes\n"), Conf::default());
    }

    #[test]
    fn the_scripts_look_for_what_is_written() {
        let on = Conf {
            sudo: true,
            ssh: true,
        };
        assert!(include_str!("../files/sudo").contains("'sudo = yes'"));
        assert!(on.text().contains("sudo = yes\n"));
        let session = include_str!("../../shell/files/session.lua");
        assert!(session.contains(r#"line == "ssh = yes""#));
        assert!(on.text().contains("ssh = yes\n"));
    }
}
