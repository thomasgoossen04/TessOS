//! The download of the local model, which the service of `tess-strata` does: how far it is, and
//! the page's content.

use g1::ui::{Element, column, label, scroll_y};
use g1::uic::{Tone, accordion, callout, muted, progress_bar};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

/// Between two looks at the download.
const PACE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Status {
    bytes: u64,
    pub(crate) ready: bool,
    /// The service failed and waits to try again.
    retrying: bool,
    log: Vec<String>,
}

pub(crate) struct Download {
    name: String,
    /// The size of the model, or 0 where it is not known.
    total_gb: u32,
    updates: Receiver<Status>,
    pub(crate) status: Status,
    show_log: bool,
}

impl Download {
    /// Follows the download of the model chosen at installation, if there is one.
    pub(crate) fn follow(home: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(tess_strata::CHOICE).ok()?;
        let choice = tess_strata::Choice::parse(&text).ok()?;
        let marker = home.join(".local/state/tessos/strata-ready");
        let unit = format!("tess-strata@{}.service", std::env::var("USER").ok()?);
        let name = if choice.small() {
            choice.model.clone()
        } else {
            format!("{} {}", choice.family, choice.model)
        };
        let data = PathBuf::from(choice.data());
        let ready = started(&marker, &text);
        let mut download = Self::watch(name, choice.download_gb, move || {
            look(&marker, &text, &unit, data.clone())
        });
        download.status.ready = ready;
        Some(download)
    }

    /// A made-up download, for the simulation.
    pub(crate) fn simulated() -> Self {
        let mut bytes = 0;
        Self::watch("sample model".into(), 20, move || {
            bytes += 2_000_000_000;
            Status {
                bytes,
                ready: bytes >= 20_000_000_000,
                retrying: false,
                log: vec!["Downloading the sample model".into()],
            }
        })
    }

    fn watch(
        name: String,
        total_gb: u32,
        mut look: impl FnMut() -> Status + Send + 'static,
    ) -> Self {
        let (send, updates) = mpsc::channel();
        std::thread::spawn(move || {
            loop {
                let status = look();
                let ready = status.ready;
                if send.send(status).is_err() || ready {
                    break;
                }
                std::thread::sleep(PACE);
            }
        });
        Self {
            name,
            total_gb,
            updates,
            status: Status::default(),
            show_log: false,
        }
    }

    pub(crate) fn poll(&mut self) {
        while let Ok(status) = self.updates.try_recv() {
            self.status = status;
        }
    }

    /// Short of 100 until the model has started.
    fn percent(&self) -> Option<u8> {
        if self.status.ready {
            return Some(100);
        }
        let total = u64::from(self.total_gb) * 1_000_000_000;
        let percent = (self.status.bytes * 100).checked_div(total)?;
        Some(u8::try_from(percent.min(99)).unwrap_or(99))
    }

    pub(crate) fn summary(&self) -> String {
        let gb = self.status.bytes as f64 / 1e9;
        match self.percent() {
            Some(100) => "Ready".into(),
            Some(percent) => format!("{gb:.1} of {} GB · {percent}%", self.total_gb),
            None => format!("{gb:.1} GB downloaded"),
        }
    }

    pub(crate) fn page(&mut self) -> Element {
        let mut body = column()
            .gap(12.)
            .child(label(&self.name).medium())
            .child(label(self.summary()));
        if let Some(percent) = self.percent() {
            body = body.child(progress_bar(f32::from(percent) / 100., Tone::Accent));
        }
        if self.status.retrying {
            body = body.child(callout(
                "The download stopped",
                "It is tried again each minute and continues where it was. The console output says \
                 why it stopped.",
                Tone::Danger,
            ));
        } else if !self.status.ready {
            body = body.child(muted(
                "The model is downloaded and then started. A large one can take a long time.",
            ));
        }
        let mut lines = column().gap(2.);
        for line in &self.status.log {
            lines = lines.child(label(line).text_size(12.).truncate());
        }
        body.child(accordion(
            "model-log",
            "Console output",
            &mut self.show_log,
            scroll_y("model-console").height(250.).child(lines),
        ))
    }
}

/// Whether the chosen model has started, which the service then writes down.
fn started(marker: &Path, choice: &str) -> bool {
    std::fs::read_to_string(marker).is_ok_and(|seen| seen == choice)
}

fn look(marker: &Path, choice: &str, unit: &str, data: PathBuf) -> Status {
    let said = |program: &str, args: &[&str]| {
        Command::new(program)
            .args(args)
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
            .unwrap_or_default()
    };
    Status {
        bytes: size(data),
        ready: started(marker, choice),
        retrying: said("systemctl", &["show", "-p", "SubState", "--value", unit]).trim()
            == "auto-restart",
        log: said(
            "journalctl",
            &["-u", unit, "-n", "14", "-o", "cat", "--no-pager"],
        )
        .lines()
        .map(str::to_owned)
        .collect(),
    }
}

/// What the files under `path` take on the disk; a file made at its full size counts only as far
/// as it is written.
fn size(path: PathBuf) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            Some(if meta.is_dir() {
                size(entry.path())
            } else {
                meta.blocks() * 512
            })
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_only_complete_once_the_model_has_started() {
        let mut download = Download::watch("m".into(), 10, Status::default);
        download.status.bytes = 5_000_000_000;
        assert_eq!(download.percent(), Some(50));
        download.status.bytes = 12_000_000_000;
        assert_eq!(download.percent(), Some(99));
        download.status.ready = true;
        assert_eq!(download.summary(), "Ready");
        download.total_gb = 0;
        download.status.ready = false;
        assert_eq!(download.percent(), None);
    }
}
