//! The computer's battery, from `/sys/class/power_supply`.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Charging,
    Discharging,
    Full,
    /// Plugged in without charging, as with a charge limit.
    Idle,
}

/// All batteries of the computer taken together.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Battery {
    pub percent: u32,
    pub status: Status,
    /// What is in it and what fits, in watt-hours; zero when it doesn't say.
    pub energy: f64,
    pub full: f64,
    /// The watts that go in or out.
    pub rate: f64,
}

impl Battery {
    pub fn sample() -> Battery {
        Battery {
            percent: 64,
            status: Status::Discharging,
            energy: 32.0,
            full: 50.0,
            rate: 9.6,
        }
    }

    /// The minutes until it is empty, or full while it charges, at `rate` watts.
    pub fn minutes(&self, rate: f64) -> Option<u32> {
        let left = match self.status {
            Status::Discharging => self.energy,
            Status::Charging => self.full - self.energy,
            Status::Full | Status::Idle => return None,
        };
        let minutes = left / rate * 60.0;
        // A rate near zero, as right after plugging in, says nothing.
        (rate > 0.0 && left > 0.0 && minutes < 48.0 * 60.0).then_some(minutes.round() as u32)
    }
}

/// The battery, or `None` on a computer without one.
pub fn read() -> Option<Battery> {
    read_in(Path::new("/sys/class/power_supply"))
}

fn read_in(dir: &Path) -> Option<Battery> {
    let found: Vec<Battery> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|entry| read_one(&entry.path()))
        .collect();
    let sum = |of: fn(&Battery) -> f64| found.iter().map(of).sum::<f64>();
    let (energy, full) = (sum(|b| b.energy), sum(|b| b.full));
    let any = |status| found.iter().any(|b| b.status == status);
    let status = if any(Status::Discharging) {
        Status::Discharging
    } else if any(Status::Charging) {
        Status::Charging
    } else if any(Status::Idle) {
        Status::Idle
    } else {
        Status::Full
    };
    let percent = match found.as_slice() {
        [] => return None,
        [one] => one.percent,
        _ if full > 0.0 => (energy / full * 100.0).round() as u32,
        many => many.iter().map(|b| b.percent).sum::<u32>() / many.len() as u32,
    };
    Some(Battery {
        percent: percent.min(100),
        status,
        energy,
        full,
        rate: sum(|b| b.rate),
    })
}

fn read_one(path: &Path) -> Option<Battery> {
    let text = |name: &str| {
        let text = std::fs::read_to_string(path.join(name)).ok()?;
        Some(text.trim().to_owned())
    };
    // The kernel counts in millionths. Some drivers give a current that flows out as negative.
    let number = |name: &str| Some(text(name)?.parse::<f64>().ok()?.abs() / 1e6);
    // The battery of a mouse or a headset has the scope of its device.
    if text("type")? != "Battery" || text("scope").is_some_and(|scope| scope == "Device") {
        return None;
    }
    let volts = number("voltage_now").unwrap_or_default();
    // Some batteries count energy and others charge, which the voltage turns into energy.
    let watts = |energy: &str, charge: &str| {
        number(energy)
            .or_else(|| Some(number(charge)? * volts))
            .unwrap_or_default()
    };
    Some(Battery {
        percent: text("capacity")?.parse().ok()?,
        status: match text("status").unwrap_or_default().as_str() {
            "Charging" => Status::Charging,
            "Discharging" => Status::Discharging,
            "Full" => Status::Full,
            _ => Status::Idle,
        },
        energy: watts("energy_now", "charge_now"),
        full: watts("energy_full", "charge_full"),
        rate: watts("power_now", "current_now"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_batteries_that_count_charge_or_energy() {
        let dir = std::env::temp_dir().join(format!("tess-bar-battery-{}", std::process::id()));
        let add = |name: &str, files: &[(&str, &str)]| {
            let path = dir.join(name);
            std::fs::create_dir_all(&path).expect("folder");
            for (file, text) in files {
                std::fs::write(path.join(file), format!("{text}\n")).expect("file");
            }
        };
        add("ACAD", &[("type", "Mains"), ("online", "0")]);
        let mouse = [("type", "Battery"), ("scope", "Device"), ("capacity", "5")];
        add("hidpp_battery_0", &mouse);
        assert_eq!(read_in(&dir), None);

        let charge = [
            ("type", "Battery"),
            ("status", "Discharging"),
            ("capacity", "50"),
            ("voltage_now", "10000000"),
            ("charge_now", "2000000"),
            ("charge_full", "4000000"),
            ("current_now", "-1000000"),
        ];
        add("BAT1", &charge);
        let one = read_in(&dir).expect("a battery");
        assert_eq!((one.percent, one.status), (50, Status::Discharging));
        assert_eq!((one.energy, one.full, one.rate), (20.0, 40.0, 10.0));
        assert_eq!(one.minutes(one.rate), Some(120));

        let energy = [
            ("type", "Battery"),
            ("status", "Not charging"),
            ("capacity", "100"),
            ("energy_now", "40000000"),
            ("energy_full", "40000000"),
            ("power_now", "0"),
        ];
        add("BAT2", &energy);
        let both = read_in(&dir).expect("batteries");
        assert_eq!((both.percent, both.status), (75, Status::Discharging));
        assert_eq!(both.minutes(both.rate), Some(360));
        std::fs::remove_dir_all(&dir).expect("removed");
    }

    #[test]
    fn only_a_battery_in_use_has_a_time() {
        let sample = Battery::sample();
        let charging = Battery {
            status: Status::Charging,
            ..sample
        };
        assert_eq!(charging.minutes(18.0), Some(60));
        let idle = Battery {
            status: Status::Idle,
            ..sample
        };
        assert_eq!(idle.minutes(18.0), None);
        assert_eq!(sample.minutes(0.0), None);
        assert_eq!(sample.minutes(0.001), None, "months");
    }
}
