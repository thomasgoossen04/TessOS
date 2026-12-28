//! The snapshots of the system and what each would bring back. `tess-snapshots`, which runs as root,
//! writes the listing; the snapshot pages of `tess-store` and `tess-settings` read it.

use std::collections::BTreeMap;
use std::process::{Command, Stdio};

use g1::uic::{tr, trn};

/// The program behind the pages. The owner may run its `report` without a password.
pub const HELPER: &str = "/usr/bin/tess-snapshots";

/// A package that differs between two states of the system. An empty version is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub name: String,
    pub from: String,
    pub to: String,
}

/// The versions of the installed packages, by name.
pub type Packages = BTreeMap<String, String>;

/// What changes from one state to the other, by name.
pub fn changes(from: &Packages, to: &Packages) -> Vec<Change> {
    let mut names: Vec<&String> = from.keys().chain(to.keys()).collect();
    names.sort();
    names.dedup();
    let version = |packages: &Packages, name| packages.get(name).cloned().unwrap_or_default();
    names
        .into_iter()
        .filter(|name| from.get(*name) != to.get(*name))
        .map(|name| Change {
            name: name.clone(),
            from: version(from, name),
            to: version(to, name),
        })
        .collect()
}

/// A state of the system to go back to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub number: u32,
    /// Local time, as `2026-12-22 14:05`.
    pub date: String,
    pub description: String,
    /// What the pacman transaction right after it did.
    pub then: Vec<Change>,
    /// What going back to it does to the packages installed now.
    pub back: Vec<Change>,
}

impl Snapshot {
    /// What the snapshot was taken for.
    pub fn title(&self) -> String {
        let names = || {
            let names: Vec<&str> = self.then.iter().map(|c| c.name.as_str()).collect();
            match names.len() {
                0..=3 => names.join(", "),
                n => tr!(
                    "{names} and {more} more",
                    names = names[..2].join(", "),
                    more = n - 2
                ),
            }
        };
        if self.then.is_empty() {
            if self.description.is_empty() {
                tr!("Snapshot {number}", number = self.number)
            } else {
                self.description.clone()
            }
        } else if self.then.iter().all(|c| c.from.is_empty()) {
            tr!("Before installing {names}", names = names())
        } else if self.then.iter().all(|c| c.to.is_empty()) {
            tr!("Before removing {names}", names = names())
        } else {
            tr!("Before updating {names}", names = names())
        }
    }

    /// What the owner agrees to with their password.
    pub fn warning(&self) -> String {
        let packages = match self.back.len() {
            0 => tr!("No package changes"),
            n => trn!(n as u64, "{n} package changes", "{n} packages change"),
        };
        tr!(
            "Go back to the system of {date}. {packages}, and system settings and passwords go back too. Your home folder stays as it is. It takes effect when you restart.",
            date = self.date,
            packages = packages
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Normal,
    /// Rolled back, and still running the system from before.
    Restart,
    /// Started from this snapshot in the boot menu, where nothing done to the system stays.
    Booted(u32),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub state: State,
    /// Newest first.
    pub snapshots: Vec<Snapshot>,
}

impl Listing {
    /// Lines of fields split by tabs, which no field holds.
    pub fn text(&self) -> String {
        let clean = |text: &str| text.replace(['\t', '\n', '\r'], " ");
        let mut out = match self.state {
            State::Normal => "state\tnormal\n".to_string(),
            State::Restart => "state\trestart\n".to_string(),
            State::Booted(number) => format!("state\tbooted\t{number}\n"),
        };
        for s in &self.snapshots {
            out += &format!(
                "snapshot\t{}\t{}\t{}\n",
                s.number,
                clean(&s.date),
                clean(&s.description)
            );
            for (word, list) in [("then", &s.then), ("back", &s.back)] {
                for c in list {
                    out += &format!("{word}\t{}\t{}\t{}\n", c.name, c.from, c.to);
                }
            }
        }
        out
    }

    pub fn parse(text: &str) -> Listing {
        let mut listing = Listing::default();
        for line in text.lines() {
            let fields: Vec<&str> = line.split('\t').collect();
            match fields[..] {
                ["state", "restart"] => listing.state = State::Restart,
                ["state", "booted", number] => {
                    listing.state = State::Booted(number.parse().unwrap_or(0));
                }
                ["snapshot", number, date, description] => {
                    let Ok(number) = number.parse() else { continue };
                    listing.snapshots.push(Snapshot {
                        number,
                        date: date.into(),
                        description: description.into(),
                        ..Snapshot::default()
                    });
                }
                [word @ ("then" | "back"), name, from, to] => {
                    let Some(last) = listing.snapshots.last_mut() else {
                        continue;
                    };
                    let list = if word == "then" {
                        &mut last.then
                    } else {
                        &mut last.back
                    };
                    list.push(Change {
                        name: name.into(),
                        from: from.into(),
                        to: to.into(),
                    });
                }
                _ => {}
            }
        }
        listing
    }
}

/// Reads the snapshots, without a password.
pub fn read() -> Result<Listing, String> {
    let out = Command::new("/usr/bin/sudo")
        .args(["-n", "--", HELPER, "report"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| tr!("can't run sudo: {error}", error = e))?;
    if out.status.success() {
        Ok(Listing::parse(&String::from_utf8_lossy(&out.stdout)))
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// What the owner can do on the page. The apps ask for the password and run it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Create,
    RollBack { number: u32, warning: String },
}

impl Action {
    pub fn description(&self) -> String {
        match self {
            Action::Create => tr!("Take a snapshot of the system as it is now."),
            Action::RollBack { warning, .. } => warning.clone(),
        }
    }

    pub fn busy_label(&self) -> &'static str {
        match self {
            Action::Create => "Taking a snapshot...",
            Action::RollBack { .. } => "Rolling back...",
        }
    }

    pub fn translated_busy_label(&self) -> String {
        match self {
            Action::Create => tr!("Taking a snapshot..."),
            Action::RollBack { .. } => tr!("Rolling back..."),
        }
    }

    /// The program to run as root, with its arguments.
    pub fn command(&self) -> (&'static str, Vec<String>) {
        let (program, args): (_, &[&str]) = match self {
            Action::Create => (
                "/usr/bin/snapper",
                &[
                    "-c",
                    "root",
                    "create",
                    "--cleanup-algorithm",
                    "number",
                    "--description",
                    "Taken by hand",
                ],
            ),
            Action::RollBack { number, .. } => {
                return (HELPER, vec!["rollback".into(), number.to_string()]);
            }
        };
        (program, args.iter().map(ToString::to_string).collect())
    }

    pub fn done(&self) -> &'static str {
        match self {
            Action::Create => "Snapshot taken.",
            Action::RollBack { .. } => "Rolled back. Restart to use the system you went back to.",
        }
    }

    pub fn translated_done(&self) -> String {
        match self {
            Action::Create => tr!("Snapshot taken."),
            Action::RollBack { .. } => {
                tr!("Rolled back. Restart to use the system you went back to.")
            }
        }
    }

    /// What the action does to the sample data of `--simulate`.
    pub fn simulate(&self, listing: &mut Listing) {
        match self {
            Action::Create => listing.snapshots.insert(
                0,
                Snapshot {
                    number: listing.snapshots.first().map_or(1, |s| s.number + 1),
                    date: "2026-01-15 09:30".into(),
                    description: "Taken by hand".into(),
                    ..Snapshot::default()
                },
            ),
            Action::RollBack { .. } => listing.state = State::Restart,
        }
    }
}

/// Restarts the computer, which the owner's session may do.
pub fn restart() -> Result<(), String> {
    let status = Command::new("systemctl")
        .arg("reboot")
        .stdin(Stdio::null())
        .status()
        .map_err(|e| tr!("can't run systemctl: {error}", error = e))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| tr!("The computer can't restart now."))
}

/// Sample snapshots for `--simulate`.
pub fn simulated() -> Listing {
    let change = |name: &str, from: &str, to: &str| Change {
        name: name.into(),
        from: from.into(),
        to: to.into(),
    };
    let update = [
        ("firefox", "132.0-1", "133.0.3-1"),
        ("linux", "6.11.9.arch1-1", "6.12.1.arch1-1"),
        ("mesa", "1:24.2.7-1", "1:24.3.1-1"),
        ("tess-bar", "0.1.7-1", "0.1.8-1"),
    ];
    let undo = update.map(|(name, from, to)| change(name, to, from));
    let mut undo_all = undo.to_vec();
    undo_all.insert(1, change("krita", "5.2.6-1", ""));
    Listing {
        state: State::Normal,
        snapshots: vec![
            Snapshot {
                number: 14,
                date: "2026-01-14 18:20".into(),
                description: "/usr/bin/pacman -S krita".into(),
                then: vec![change("krita", "", "5.2.6-1")],
                back: vec![change("krita", "5.2.6-1", "")],
            },
            Snapshot {
                number: 12,
                date: "2026-01-12 08:05".into(),
                description: "/usr/bin/pacman -Syu".into(),
                then: update.map(|(name, from, to)| change(name, from, to)).into(),
                back: undo_all.clone(),
            },
            Snapshot {
                number: 9,
                date: "2026-01-08 21:41".into(),
                description: "tess-setup".into(),
                then: Vec::new(),
                back: undo_all,
            },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packages(list: &[(&str, &str)]) -> Packages {
        list.iter()
            .map(|(name, version)| (name.to_string(), version.to_string()))
            .collect()
    }

    #[test]
    fn changes_name_what_came_went_and_moved() {
        let old = packages(&[("a", "1-1"), ("b", "1-1"), ("c", "1-1")]);
        let new = packages(&[("b", "1-1"), ("c", "2-1"), ("d", "1-1")]);
        let found: Vec<_> = changes(&old, &new)
            .into_iter()
            .map(|c| (c.name, c.from, c.to))
            .collect();
        let row = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        assert_eq!(
            found,
            [
                row("a", "1-1", ""),
                row("c", "1-1", "2-1"),
                row("d", "", "1-1")
            ]
        );
    }

    #[test]
    fn a_listing_reads_back() {
        for state in [State::Normal, State::Restart, State::Booted(12)] {
            let listing = Listing {
                state,
                ..simulated()
            };
            assert_eq!(Listing::parse(&listing.text()), listing);
        }
        let mut odd = simulated();
        odd.snapshots[2].description = "a\tb\nstate\trestart".into();
        let read = Listing::parse(&odd.text());
        assert_eq!(read.state, State::Normal);
        assert_eq!(read.snapshots[2].description, "a b state restart");
    }

    #[test]
    fn titles_say_what_came_after() {
        let titles: Vec<String> = simulated().snapshots.iter().map(Snapshot::title).collect();
        assert_eq!(
            titles,
            [
                "Before installing krita",
                "Before updating firefox, linux and 2 more",
                "tess-setup"
            ]
        );
    }
}
