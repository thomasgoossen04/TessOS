//! Turning the microphone of single Bluetooth headsets off. A headset plays in low quality while
//! its microphone is used, and WirePlumber switches to that by itself as soon as a program records.
//! It does so through a stand-in for the microphone, which a rule in `FILE` gives a media class
//! that WirePlumber neither offers to programs nor links to them.
//!
//! WirePlumber reads its rules only when it starts, and the headset's sound ends with it, so `set`
//! restarts it and connects the headset again.

use g1::uic::tr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use tess_bar::bluetooth;

const FILE: &str = ".config/wireplumber/wireplumber.conf.d/60-tess-headset-microphones.conf";
/// What WirePlumber names the stand-in, before the headset's address.
const NODE: &str = "bluez_input.";
/// How long WirePlumber may take to offer sound to BlueZ again.
const RETURN: Duration = Duration::from_secs(15);

fn file(home: &Path) -> PathBuf {
    home.join(FILE)
}

fn is_address(text: &str) -> bool {
    text.len() == 17
        && text.split(':').count() == 6
        && text
            .split(':')
            .all(|part| part.len() == 2 && part.chars().all(|c| c.is_ascii_hexdigit()))
}

/// The addresses in the rules `text`.
fn parse(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter_map(|line| line.split_once(NODE)?.1.split('"').next())
        .filter(|address| is_address(address))
        .map(str::to_owned)
        .collect()
}

fn rules(addresses: &[String]) -> String {
    let matches: String = addresses
        .iter()
        .map(|address| format!("      {{ node.name = \"{NODE}{address}\" }}\n"))
        .collect();
    format!(
        "# Written by tess-settings: Bluetooth headsets whose microphone is off.\n\
         monitor.bluez.rules = [\n  {{\n    matches = [\n{matches}    ]\n    \
         actions = {{ update-props = {{ media.class = \"Tess/Hidden\" }} }}\n  }}\n]\n"
    )
}

/// The addresses of the headsets whose microphone is off.
pub(crate) fn read(home: &Path) -> Vec<String> {
    std::fs::read_to_string(file(home))
        .map(|text| parse(&text))
        .unwrap_or_default()
}

fn save(home: &Path, address: &str, on: bool) -> Result<(), String> {
    if !is_address(address) {
        return Err(tr!(
            "{address} is not a Bluetooth address.",
            address = address
        ));
    }
    let mut off = read(home);
    off.retain(|other| other != address);
    if !on {
        off.push(address.to_owned());
    }
    let path = file(home);
    if !off.is_empty() {
        return crate::appearance::write(&path, &rules(&off));
    }
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(tr!(
            "can't remove {path}: {e}",
            path = path.display(),
            e = e
        )),
        _ => Ok(()),
    }
}

fn restart_wireplumber() -> Result<(), String> {
    let output = Command::new("systemctl")
        .args(["--user", "restart", "wireplumber.service"])
        .output()
        .map_err(|e| tr!("can't run systemctl: {e}", e = e))?;
    if output.status.success() {
        return Ok(());
    }
    let error = String::from_utf8_lossy(&output.stderr);
    Err(tr!(
        "The sound didn't restart: {error}",
        error = error.trim()
    ))
}

/// Turns the microphone of `headset` on or off and applies it.
pub(crate) fn set(home: &Path, headset: &bluetooth::Device, on: bool) -> Result<(), String> {
    save(home, &headset.address, on)?;
    if headset.connected {
        // One that is just gone needs no disconnecting.
        drop(bluetooth::disconnect(&headset.path));
    }
    restart_wireplumber()?;
    if !headset.connected {
        return Ok(());
    }
    let start = Instant::now();
    loop {
        std::thread::sleep(Duration::from_secs(1));
        match bluetooth::connect(&headset.path) {
            Err(_) if start.elapsed() < RETURN => {}
            result => {
                return result.map_err(|e| {
                    tr!(
                        "The choice is saved, but the headset didn't connect again: {e}",
                        e = e
                    )
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "80:C3:BA:00:00:01";
    const TWO: &str = "80:C3:BA:00:00:02";

    #[test]
    fn each_headset_is_kept_by_itself() {
        let home = std::env::temp_dir().join(format!("tess-headset-{}", std::process::id()));
        assert!(read(&home).is_empty());
        save(&home, ONE, false).expect("saved");
        save(&home, TWO, false).expect("saved");
        save(&home, TWO, false).expect("saved again");
        assert_eq!(read(&home), [ONE, TWO]);
        save(&home, ONE, true).expect("saved");
        assert_eq!(read(&home), [TWO]);
        save(&home, TWO, true).expect("saved");
        assert!(!file(&home).exists());
        save(&home, TWO, true).expect("nothing to remove");
        assert!(save(&home, "x\" }", false).is_err());
        std::fs::remove_dir_all(&home).expect("removed");
    }

    #[test]
    fn a_rule_names_the_stand_in_of_the_headset() {
        let text = rules(&[ONE.to_owned()]);
        assert!(text.contains("{ node.name = \"bluez_input.80:C3:BA:00:00:01\" }"));
        assert_eq!(text.matches('{').count(), text.matches('}').count());
        assert_eq!(text.matches('[').count(), text.matches(']').count());
    }
}
