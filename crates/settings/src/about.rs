//! The About page: the computer and its hardware, the system and the versions of the TessOS packages.

use g1::uic::tr;
use std::process::Command;
use std::sync::mpsc::Receiver;

use g1::ui::{Element, column};
use g1::uic::{kv_text, muted, settings_section};

use crate::hardware::{self, Part};
use crate::work::{Job, Work};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct System {
    pub(crate) host: String,
    pub(crate) os: String,
    pub(crate) kernel: String,
    pub(crate) hardware: Vec<Part>,
    /// `(package, version)` of every installed `tess-*` package.
    pub(crate) packages: Vec<(String, String)>,
}

/// `PRETTY_NAME` of `/etc/os-release`.
fn os_name(release: &str) -> Option<String> {
    let value = release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))?;
    Some(value.trim().trim_matches('"').to_owned())
}

/// The `tess-*` lines of `pacman -Q`.
fn packages(list: &str) -> Vec<(String, String)> {
    list.lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(name, _)| name.starts_with("tess-"))
        .map(|(name, version)| (name.to_owned(), version.trim().to_owned()))
        .collect()
}

fn read_file(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn read() -> System {
    let pacman = Command::new("pacman")
        .arg("-Q")
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    let unknown = || tr!("Unknown");
    System {
        host: read_file("/proc/sys/kernel/hostname").trim().to_owned(),
        os: os_name(&read_file("/etc/os-release")).unwrap_or_else(unknown),
        kernel: read_file("/proc/sys/kernel/osrelease").trim().to_owned(),
        hardware: hardware::read(),
        packages: packages(&pacman),
    }
}

fn sample() -> System {
    System {
        host: "tessos".into(),
        os: tr!("Arch Linux"),
        kernel: "6.18.2-arch1-1".into(),
        hardware: hardware::sample(),
        packages: vec![
            ("tess-bar".into(), "0.1.5-1".into()),
            ("tess-settings".into(), "0.1.0-1".into()),
            ("tess-setup".into(), "0.1.21-1".into()),
        ],
    }
}

pub(crate) struct AboutPage {
    system: Option<System>,
    reading: Option<Receiver<System>>,
}

impl AboutPage {
    pub(crate) fn new() -> AboutPage {
        AboutPage {
            system: None,
            reading: None,
        }
    }

    pub(crate) fn refresh(&mut self, work: &Work) {
        if work.simulated() {
            self.system = Some(sample());
        } else if self.reading.is_none() {
            self.reading = Some(work.spawn(read));
        }
    }

    pub(crate) fn poll(&mut self) {
        if let Some(system) = self.reading.poll() {
            self.system = Some(system);
        }
    }

    pub(crate) fn render(&self) -> Element {
        let Some(s) = &self.system else {
            return muted(&tr!("Reading the system…"));
        };
        let system = vec![
            kv_text(&tr!("Computer name"), &s.host),
            kv_text(&tr!("Base"), &s.os),
            kv_text(&tr!("Kernel"), &s.kernel),
            kv_text(&tr!("Settings app"), env!("CARGO_PKG_VERSION")),
        ];
        let apps = if s.packages.is_empty() {
            vec![muted(&tr!("pacman lists no TessOS packages."))]
        } else {
            s.packages
                .iter()
                .map(|(name, version)| kv_text(name, version))
                .collect()
        };
        let padded = |rows: Vec<Element>| {
            let mut list = column().gap(8.0).padding(14.0);
            for item in rows {
                list = list.child(item);
            }
            vec![list]
        };
        let mut page =
            column()
                .gap(24.0)
                .child(settings_section(&tr!("System"), "", padded(system)));
        for part in &s.hardware {
            let rows = part.rows.iter().map(|(name, value)| kv_text(name, value));
            page = page.child(settings_section(&part.title, "", padded(rows.collect())));
        }
        page.child(settings_section(
            &tr!("TessOS apps"),
            &tr!("Versions of the installed packages."),
            padded(apps),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_files_are_read() {
        assert_eq!(
            os_name("NAME=\"Arch Linux\"\nPRETTY_NAME=\"Arch Linux\"\n").as_deref(),
            Some("Arch Linux")
        );
        assert_eq!(
            packages("bash 5.2-1\ntess-bar 0.1.5-1\n"),
            [("tess-bar".to_owned(), "0.1.5-1".to_owned())]
        );
    }
}
