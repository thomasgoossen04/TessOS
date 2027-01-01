//! Brings config files that an older TessOS wrote up to date, once each, keeping a copy of what
//! it changes. The owner can turn this off.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// One change to a file in `~/.config/tessos`.
struct Migration {
    /// Kept in the list of the ones done, so it never changes.
    id: &'static str,
    file: &'static str,
    /// The new text, or none when there is nothing to change.
    apply: fn(&str) -> Option<String>,
}

const MIGRATIONS: [Migration; 1] = [Migration {
    id: "desktop-icons-on-every-monitor",
    file: "shell.conf",
    apply: desktop_on_every_monitor,
}];

fn config(home: &Path) -> PathBuf {
    home.join(".config/tessos")
}

fn setting(home: &Path) -> PathBuf {
    config(home).join("migrations.conf")
}

fn done(home: &Path) -> PathBuf {
    home.join(".local/state/tessos/migrations")
}

fn write(file: &Path, text: &str) -> io::Result<()> {
    g1::fs::write_atomic(file, text.as_bytes()).map_err(io::Error::other)
}

/// Whether config files are brought up to date, which they are until the owner says otherwise.
pub fn automatic(home: &Path) -> bool {
    let text = fs::read_to_string(setting(home)).unwrap_or_default();
    !text.lines().any(|line| {
        line.split_once('=')
            .is_some_and(|(key, value)| key.trim() == "automatic" && value.trim() == "false")
    })
}

pub fn set_automatic(home: &Path, on: bool) -> io::Result<()> {
    let text = format!(
        "# Whether TessOS brings config files that an older version wrote up to date.\n\
         automatic = {on}\n"
    );
    fs::create_dir_all(config(home))?;
    write(&setting(home), &text)
}

/// Carries out what is still to do, unless the owner turned it off, and gives what failed.
pub fn run(home: &Path) -> Vec<String> {
    if !automatic(home) {
        return Vec::new();
    }
    let list = done(home);
    let mut had = fs::read_to_string(&list).unwrap_or_default();
    let mut problems = Vec::new();
    let before = had.len();
    for migration in &MIGRATIONS {
        if had.lines().any(|id| id == migration.id) {
            continue;
        }
        match carry_out(migration, &config(home)) {
            Ok(()) => had.push_str(&format!("{}\n", migration.id)),
            Err(e) => problems.push(format!("{}: {e}", migration.file)),
        }
    }
    if had.len() != before {
        let kept = list
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| write(&list, &had));
        if let Err(e) = kept {
            problems.push(format!("{}: {e}", list.display()));
        }
    }
    problems
}

fn carry_out(migration: &Migration, folder: &Path) -> io::Result<()> {
    // Through a link, which stays a link to the owner's own file.
    let file = match folder.join(migration.file).canonicalize() {
        Ok(file) => file,
        // One that is written later is written as it should be.
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let old = fs::read_to_string(&file)?;
    let Some(new) = (migration.apply)(&old) else {
        return Ok(());
    };
    let copy = folder.join(format!("{}.before-{}", migration.file, migration.id));
    if !copy.exists() {
        write(&copy, &old)?;
    }
    write(&file, &new)
}

/// `monitor = any` of the desktop's icons, which the first setups wrote, put them on one monitor
/// only.
fn desktop_on_every_monitor(text: &str) -> Option<String> {
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let (mut section, mut widget, mut any) = (String::new(), None, Vec::new());
    let mut found = Vec::new();
    // A last header ends the last section.
    for (n, line) in text.split('\n').chain(["[]"]).enumerate() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            if widget.take().unwrap_or_else(|| section.clone()) == "desktop" {
                found.append(&mut any);
            }
            any.clear();
            section = name.trim().to_owned();
        } else if let Some((key, value)) = line.split_once('=') {
            match (key.trim(), value.trim()) {
                ("widget", value) => widget = Some(value.to_owned()),
                ("monitor", "any") => any.push(n),
                _ => {}
            }
        }
    }
    for &n in &found {
        lines[n] = lines[n].replacen("any", "all", 1);
    }
    (!found.is_empty()).then(|| lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "# mine\n[search]\nmonitor = any\n\n[desktop]\n  monitor = any\n";
    const NEW: &str = "# mine\n[search]\nmonitor = any\n\n[desktop]\n  monitor = all\n";

    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Home {
            let id = std::process::id();
            let home = std::env::temp_dir().join(format!("tess-migrate-{name}-{id}"));
            let _ = fs::remove_dir_all(&home);
            fs::create_dir_all(config(&home)).expect("folder");
            Home(home)
        }

        fn conf(&self) -> String {
            fs::read_to_string(config(&self.0).join("shell.conf")).expect("shell.conf")
        }

        fn write(&self, text: &str) {
            fs::write(config(&self.0).join("shell.conf"), text).expect("shell.conf");
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn only_the_desktop_is_moved_to_every_monitor() {
        assert_eq!(desktop_on_every_monitor(OLD).as_deref(), Some(NEW));
        assert_eq!(desktop_on_every_monitor(NEW), None);
        let other =
            "[icons]\nmonitor = any\nwidget = desktop\n[desktop]\nwidget = clock\nmonitor = any";
        assert_eq!(
            desktop_on_every_monitor(other).as_deref(),
            Some(
                "[icons]\nmonitor = all\nwidget = desktop\n[desktop]\nwidget = clock\nmonitor = any"
            )
        );
        assert_eq!(
            desktop_on_every_monitor("[desktop]\nmonitor = DP-1\n"),
            None
        );
    }

    #[test]
    fn it_happens_once_and_keeps_a_copy() {
        let home = Home::new("once");
        home.write(OLD);
        assert!(run(&home.0).is_empty());
        assert_eq!(home.conf(), NEW);
        let copy = config(&home.0).join("shell.conf.before-desktop-icons-on-every-monitor");
        assert_eq!(fs::read_to_string(copy).expect("copy"), OLD);
        // The owner's choice afterwards stays.
        home.write(OLD);
        assert!(run(&home.0).is_empty());
        assert_eq!(home.conf(), OLD);
    }

    #[test]
    fn turned_off_it_changes_nothing_until_it_is_on_again() {
        let home = Home::new("off");
        home.write(OLD);
        assert!(automatic(&home.0));
        set_automatic(&home.0, false).expect("kept");
        assert!(!automatic(&home.0));
        assert!(run(&home.0).is_empty());
        assert_eq!(home.conf(), OLD);
        set_automatic(&home.0, true).expect("kept");
        assert!(run(&home.0).is_empty());
        assert_eq!(home.conf(), NEW);
    }

    #[test]
    fn a_linked_file_stays_a_link() {
        let home = Home::new("link");
        let own = home.0.join("dotfiles.conf");
        fs::write(&own, OLD).expect("file");
        let link = config(&home.0).join("shell.conf");
        std::os::unix::fs::symlink(&own, &link).expect("link");
        assert!(run(&home.0).is_empty());
        assert!(link.is_symlink());
        assert_eq!(fs::read_to_string(own).expect("file"), NEW);
    }
}
