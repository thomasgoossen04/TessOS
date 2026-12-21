//! The About page: the computer, the system and the versions of the TessOS packages.

use std::process::Command;
use std::sync::mpsc::Receiver;

use g1::ui::{Element, column};
use g1::uic::{kv_text, muted, settings_section};

use crate::work::{Job, Work};

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct System {
    pub(crate) host: String,
    pub(crate) os: String,
    pub(crate) kernel: String,
    pub(crate) cpu: String,
    pub(crate) memory: String,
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

/// The first `model name` of `/proc/cpuinfo`, with the number of threads.
fn cpu(info: &str) -> Option<String> {
    let model = info.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        (key.trim() == "model name").then(|| value.trim().to_owned())
    })?;
    let threads = info
        .lines()
        .filter(|line| line.starts_with("processor"))
        .count();
    Some(if threads > 1 {
        format!("{model} · {threads} threads")
    } else {
        model
    })
}

/// `MemTotal` of `/proc/meminfo`, in GiB.
fn memory(info: &str) -> Option<String> {
    let kib: f64 = info
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    Some(format!("{:.1} GiB", kib / 1024. / 1024.))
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
    let unknown = || "Unknown".to_owned();
    System {
        host: read_file("/proc/sys/kernel/hostname").trim().to_owned(),
        os: os_name(&read_file("/etc/os-release")).unwrap_or_else(unknown),
        kernel: read_file("/proc/sys/kernel/osrelease").trim().to_owned(),
        cpu: cpu(&read_file("/proc/cpuinfo")).unwrap_or_else(unknown),
        memory: memory(&read_file("/proc/meminfo")).unwrap_or_else(unknown),
        packages: packages(&pacman),
    }
}

fn sample() -> System {
    System {
        host: "tessos".into(),
        os: "Arch Linux".into(),
        kernel: "6.18.2-arch1-1".into(),
        cpu: "AMD Ryzen 7 7840U · 16 threads".into(),
        memory: "30.6 GiB".into(),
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
            return muted("Reading the system…");
        };
        let computer = vec![
            kv_text("Name", &s.host),
            kv_text("Processor", &s.cpu),
            kv_text("Memory", &s.memory),
        ];
        let system = vec![
            kv_text("Base", &s.os),
            kv_text("Kernel", &s.kernel),
            kv_text("Settings app", env!("CARGO_PKG_VERSION")),
        ];
        let apps = if s.packages.is_empty() {
            vec![muted("pacman lists no TessOS packages.")]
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
        column()
            .gap(24.0)
            .child(settings_section("This computer", "", padded(computer)))
            .child(settings_section("System", "", padded(system)))
            .child(settings_section(
                "TessOS apps",
                "Versions of the installed packages.",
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
        let info = "processor\t: 0\nmodel name\t: AMD Ryzen 7\nprocessor\t: 1\nmodel name\t: AMD Ryzen 7\n";
        assert_eq!(cpu(info).as_deref(), Some("AMD Ryzen 7 · 2 threads"));
        assert_eq!(
            memory("MemTotal:       32097280 kB\nMemFree: 1 kB\n").as_deref(),
            Some("30.6 GiB")
        );
        assert_eq!(
            packages("bash 5.2-1\ntess-bar 0.1.5-1\n"),
            [("tess-bar".to_owned(), "0.1.5-1".to_owned())]
        );
    }
}
