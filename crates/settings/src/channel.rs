//! The builds of TessOS that updates come from. `files/tess-channel` changes them.

use g1::uic::tr;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use crate::admin::{Outcome, Sudo};

const PROGRAM: &str = "/usr/lib/tessos/tess-channel";
const SERVERS: &str = "https://github.com/thomasgoossen04/TessOS/releases/download/";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Channel {
    Release,
    Nightly,
}

impl Channel {
    pub(crate) const ALL: [Channel; 2] = [Channel::Release, Channel::Nightly];
    pub(crate) const NAMES: [&str; 2] = ["Release", "Nightly"];

    /// The channel of this system; `None` when its packages come from elsewhere.
    pub(crate) fn current() -> Option<Channel> {
        Channel::of(&std::fs::read_to_string("/etc/pacman.conf").ok()?)
    }

    /// The channel of the first server of `[tessos]` in a pacman configuration that is one.
    fn of(conf: &str) -> Option<Channel> {
        conf.lines()
            .map(str::trim)
            .skip_while(|line| *line != "[tessos]")
            .skip(1)
            .take_while(|line| !line.starts_with('['))
            .filter_map(|line| line.strip_prefix("Server")?.trim_start().strip_prefix('='))
            .find_map(|server| match server.trim().strip_prefix(SERVERS)? {
                "repo" => Some(Channel::Release),
                "nightly" => Some(Channel::Nightly),
                _ => None,
            })
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Channel::Release => "release",
            Channel::Nightly => "nightly",
        }
    }

    pub(crate) fn switch(self, sudo: &Sudo) -> Outcome {
        sudo.run(PROGRAM, &[self.name()])?;
        forget_checked();
        Ok(match self {
            Channel::Release => tr!("Updates now come from releases."),
            Channel::Nightly => tr!("Updates now come from nightly builds."),
        })
    }
}

/// Removes the TessOS list that `checkupdates` keeps, which it would hold on to if the other
/// channel's is older.
fn forget_checked() {
    let Ok(user) = std::fs::metadata("/proc/self").map(|process| process.uid()) else {
        return;
    };
    let lists = std::env::temp_dir().join(format!("checkup-db-{user}/sync"));
    for name in ["tessos.db", "tessos.db.sig"] {
        drop(std::fs::remove_file(Path::new(&lists).join(name)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn conf(servers: &[&str]) -> String {
        let servers: String = servers.iter().map(|s| format!("Server = {s}\n")).collect();
        format!(
            "[options]\nColor\n\n[tessos]\nSigLevel = Required\n{servers}\n[core]\n\
             Include = /etc/pacman.d/mirrorlist\n"
        )
    }

    #[test]
    fn the_program_changes_only_the_server() {
        let file = std::env::temp_dir().join(format!("tess-channel-{}", std::process::id()));
        let (release, nightly) = (format!("{SERVERS}repo"), format!("{SERVERS}nightly"));
        let copy = "file:///var/lib/tessos/repo";
        for before in [&[&release, copy][..], &[&nightly, copy], &[copy], &[]] {
            for (channel, server) in Channel::ALL.into_iter().zip([&release, &nightly]) {
                std::fs::write(&file, conf(before)).expect("a file");
                let program = concat!(env!("CARGO_MANIFEST_DIR"), "/files/tess-channel");
                let status = Command::new(program)
                    .arg(channel.name())
                    .arg(&file)
                    .status();
                assert!(status.expect("tess-channel").success());
                let mut after = vec![server.as_str()];
                after.extend(before.iter().filter(|s| **s == copy));
                let text = std::fs::read_to_string(&file).expect("a file");
                assert_eq!(text, conf(&after));
                assert_eq!(Channel::of(&text), Some(channel));
            }
        }
        std::fs::remove_file(&file).expect("clean");
    }

    #[test]
    fn other_servers_are_no_channel() {
        assert_eq!(Channel::of(&conf(&["http://10.0.2.2:8000"])), None);
        let elsewhere = format!("[core]\nServer = {SERVERS}nightly\n");
        assert_eq!(Channel::of(&elsewhere), None);
    }
}
