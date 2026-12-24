//! The computer's own battery, read from `/sys`.

use std::path::Path;

const SUPPLIES: &str = "/sys/class/power_supply";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Battery {
    /// What is left, of all batteries together.
    pub percent: u32,
    /// Whether the computer is emptying it.
    pub discharging: bool,
}

/// `None` on a computer without a battery.
pub fn read() -> Option<Battery> {
    from(Path::new(SUPPLIES))
}

/// Whether the computer runs on its battery.
pub fn discharging() -> bool {
    read().is_some_and(|battery| battery.discharging)
}

fn from(folder: &Path) -> Option<Battery> {
    let mut discharging = false;
    // Each battery's percentage, and how much it holds when full.
    let mut levels: Vec<(u64, Option<u64>)> = Vec::new();
    for supply in std::fs::read_dir(folder).ok()?.flatten() {
        let read = |name: &str| {
            let text = std::fs::read_to_string(supply.path().join(name)).unwrap_or_default();
            text.trim().to_owned()
        };
        // A mouse or headset has the scope "Device".
        if read("type") != "Battery" || read("scope") == "Device" {
            continue;
        }
        let Ok(percent) = read("capacity").parse::<u64>() else {
            continue;
        };
        discharging |= read("status") == "Discharging";
        let full = read("energy_full").parse().ok().filter(|full| *full > 0);
        levels.push((percent.min(100), full));
    }
    // Without the size of every battery they count the same.
    let sized = levels.iter().all(|(_, full)| full.is_some());
    let size = |full: Option<u64>| full.filter(|_| sized).unwrap_or(1);
    let whole: u64 = levels.iter().map(|(_, full)| size(*full)).sum();
    let left: u64 = levels.iter().map(|(p, full)| p * size(*full)).sum();
    Some(Battery {
        percent: left.checked_div(whole)? as u32,
        discharging,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_computers_own_batteries_count() {
        let root = std::env::temp_dir().join(format!("tess-shell-battery-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let supply = |name: &str, files: &[(&str, &str)]| {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).expect("a folder");
            for (file, text) in files {
                std::fs::write(dir.join(file), format!("{text}\n")).expect("a file");
            }
        };
        assert_eq!(from(&root), None);
        supply("AC", &[("type", "Mains"), ("online", "0")]);
        supply(
            "mouse",
            &[
                ("type", "Battery"),
                ("scope", "Device"),
                ("status", "Discharging"),
                ("capacity", "3"),
            ],
        );
        assert_eq!(from(&root), None);
        let battery = |name: &str, status: &str, percent: &str, full: &str| {
            supply(
                name,
                &[
                    ("type", "Battery"),
                    ("status", status),
                    ("capacity", percent),
                    ("energy_full", full),
                ],
            );
        };
        let is = |percent, discharging| {
            Some(Battery {
                percent,
                discharging,
            })
        };
        battery("BAT0", "Charging", "40", "30000000");
        assert_eq!(from(&root), is(40, false));
        // A second one of three times the size, which is used first.
        battery("BAT0", "Not charging", "100", "10000000");
        battery("BAT1", "Discharging", "20", "30000000");
        assert_eq!(from(&root), is(40, true));
        battery("BAT1", "Discharging", "20", "");
        assert_eq!(from(&root), is(60, true));
        std::fs::remove_dir_all(&root).expect("clean");
    }
}
