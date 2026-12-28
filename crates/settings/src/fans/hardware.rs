//! The fans and temperatures of this computer: the kernel's `hwmon` devices, and NVIDIA's cards
//! through their driver. Reading needs no rights, setting a fan needs root.

use g1::uic::tr;
use std::collections::{BTreeMap, HashSet};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::nvidia;

pub const HWMON: &str = "/sys/class/hwmon";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Cpu,
    Gpu,
    Drive,
    Memory,
    Board,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sensor {
    /// Stays the same when the computer restarts: the chip, where it is, and which of its sensors.
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// Whether it is the one that tells how hot a processor or graphics card is.
    pub main: bool,
    /// In °C.
    pub value: f32,
}

/// Where a fan is set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// `pwm<number>` in a folder of `hwmon`.
    Hwmon(PathBuf, u32),
    /// A fan of the NVIDIA card in this PCI slot.
    Nvidia(String, u32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct FanReading {
    /// Stays the same when the computer restarts, as [`Sensor::id`] does.
    pub id: String,
    pub name: String,
    pub rpm: Option<u32>,
    pub percent: Option<u32>,
    /// The lowest speed the hardware takes, in percent.
    pub slowest: u32,
    pub place: Place,
}

impl FanReading {
    /// One that isn't there, for tests and simulation.
    pub fn sample(id: &str) -> FanReading {
        FanReading {
            id: id.into(),
            name: id.into(),
            rpm: None,
            percent: None,
            slowest: 0,
            place: Place::Hwmon(PathBuf::new(), 0),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Readings {
    /// By kind, the main ones first.
    pub sensors: Vec<Sensor>,
    pub fans: Vec<FanReading>,
}

/// What to read: a drive or a sleeping graphics card stays awake when it is asked each second.
#[derive(Debug, Clone, Copy)]
pub enum Which<'a> {
    All,
    Only {
        sensors: &'a HashSet<&'a str>,
        /// The chips in use, as in [`chip_of`]. The main sensor of these is read too, as the
        /// processor's always is, and graphics cards that aren't here are left alone.
        chips: &'a HashSet<&'a str>,
    },
}

/// The chip in the id of a sensor or fan.
pub fn chip_of(id: &str) -> &str {
    id.rsplit_once('/').map_or(id, |(chip, _)| chip)
}

fn text(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn number<T: std::str::FromStr>(path: &Path) -> Option<T> {
    text(path)?.parse().ok()
}

/// The place of a PCI device, such as `0000:01:00.0`.
fn is_slot(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() == 12
        && name.bytes().enumerate().all(|(i, byte)| match i {
            4 | 7 => byte == b':',
            10 => byte == b'.',
            _ => byte.is_ascii_hexdigit(),
        })
}

/// What tells a chip from others of its name. The numbers of `hwmon`, NVMe drives and I2C buses
/// depend on what the kernel finds first, so they are left out.
fn whereabouts(device: &Path) -> String {
    let names: Vec<_> = device
        .iter()
        .map(|part| part.to_string_lossy().into_owned())
        .collect();
    let slot = names.iter().rposition(|name| is_slot(name));
    let last = names.last().cloned().unwrap_or_default();
    let own = match slot {
        Some(at) if at + 1 == names.len() => String::new(),
        _ if last.starts_with("nvme") => String::new(),
        _ if names.iter().any(|name| name.starts_with("i2c-")) => {
            last.split_once('-').map_or(last.clone(), |(_, a)| a.into())
        }
        _ => last,
    };
    match slot {
        Some(at) if own.is_empty() => names[at].clone(),
        Some(at) => format!("{}/{own}", names[at]),
        None => own,
    }
}

fn kind_of(chip: &str) -> Kind {
    match chip {
        "k10temp" | "coretemp" | "zenpower" | "cpu_thermal" => Kind::Cpu,
        "amdgpu" | "radeon" | "nouveau" | "i915" | "xe" => Kind::Gpu,
        "nvme" | "drivetemp" => Kind::Drive,
        "spd5118" | "jc42" => Kind::Memory,
        _ => Kind::Board,
    }
}

/// The name of a sensor for people, and whether it is the main one of its chip.
fn describe(chip: &str, kind: Kind, model: &str, number: u32, label: &str) -> (String, bool) {
    let lower = label.to_lowercase();
    let or_number = |what: &str| match label {
        "" if number == 1 => what.to_owned(),
        "" => format!("{what} {number}"),
        label => format!("{what} {label}"),
    };
    match kind {
        Kind::Cpu => {
            let main = lower.starts_with("tctl")
                || lower.starts_with("package")
                || (label.is_empty() && number == 1);
            let name = if main {
                "Processor".into()
            } else {
                or_number("Processor")
            };
            (name, main)
        }
        Kind::Gpu => match lower.as_str() {
            "" | "edge" | "pkg" => ("Graphics card".into(), number == 1 || !lower.is_empty()),
            "junction" => ("Graphics card hotspot".into(), false),
            "mem" | "vram" => ("Graphics card memory".into(), false),
            _ => (or_number("Graphics card"), false),
        },
        Kind::Drive => {
            let model = if model.is_empty() { "Drive" } else { model };
            match lower.as_str() {
                "composite" => (model.into(), false),
                _ => (or_number(model), false),
            }
        }
        Kind::Memory => (or_number("Memory"), false),
        Kind::Board => {
            let what = match chip {
                "acpitz" => "Case (ACPI)",
                chip if chip.starts_with("prom") => "Chipset",
                chip if chip.starts_with("r8169") => "Network port",
                chip if chip.starts_with("iwlwifi") || chip.starts_with("mt7") => "Wi-Fi",
                _ if label.is_empty() => return (format!("Motherboard {number}"), false),
                _ => return (label.to_owned(), false),
            };
            (or_number(what), false)
        }
    }
}

/// The numbers of the files `<prefix><number><suffix>` among `files`, in order.
fn numbers(files: &[String], prefix: &str, suffix: &str) -> Vec<u32> {
    let mut numbers: Vec<u32> = files
        .iter()
        .filter_map(|file| {
            file.strip_prefix(prefix)?
                .strip_suffix(suffix)?
                .parse()
                .ok()
        })
        .collect();
    numbers.sort_unstable();
    numbers
}

fn chip(dir: &Path, chip: &str, name: &str, which: Which, readings: &mut Readings) {
    let kind = kind_of(name);
    let in_use = match which {
        Which::All => true,
        Which::Only { chips, .. } => chips.contains(chip),
    };
    if kind == Kind::Gpu && !in_use {
        return;
    }
    let files: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    let label = |of: String| text(&dir.join(of)).unwrap_or_default();
    let model = text(&dir.join("device/model")).unwrap_or_default();
    let mut temperatures: Vec<(u32, String, bool)> = numbers(&files, "temp", "_input")
        .into_iter()
        .map(|number| {
            let label = label(format!("temp{number}_label"));
            let (name, main) = describe(name, kind, &model, number, &label);
            (number, name, main)
        })
        .collect();
    // Old processors only have a sensor for each core.
    if kind == Kind::Cpu && !temperatures.iter().any(|(_, _, main)| *main) {
        temperatures
            .iter_mut()
            .for_each(|(_, _, main)| *main = true);
    }
    for (number, name, main) in temperatures {
        let id = format!("{chip}/temp{number}");
        if let Which::Only { sensors, .. } = which
            && !sensors.contains(id.as_str())
            && !(main && (in_use || kind == Kind::Cpu))
        {
            continue;
        }
        let Some(value) = self::number::<f32>(&dir.join(format!("temp{number}_input"))) else {
            continue;
        };
        let value = value / 1000.0;
        // Chips report such values for sensors that aren't connected.
        if (-40.0..=125.0).contains(&value) && value != 0.0 {
            readings.sensors.push(Sensor {
                id,
                name,
                kind,
                main,
                value,
            });
        }
    }
    for number in numbers(&files, "pwm", "") {
        let pwm = dir.join(format!("pwm{number}"));
        let settable = std::fs::metadata(&pwm).is_ok_and(|m| m.permissions().mode() & 0o200 != 0);
        let Some(level) = self::number::<u32>(&pwm).filter(|_| settable) else {
            continue;
        };
        let label = label(format!("fan{number}_label"));
        let name = match (label.as_str(), kind) {
            ("", Kind::Gpu) => "Graphics card".to_owned(),
            ("", _) => format!("Fan {number}"),
            (label, _) => label.to_owned(),
        };
        readings.fans.push(FanReading {
            id: format!("{chip}/fan{number}"),
            name,
            rpm: self::number(&dir.join(format!("fan{number}_input"))),
            percent: Some((level.min(255) * 100 + 127) / 255),
            slowest: 0,
            place: Place::Hwmon(dir.to_owned(), number),
        });
    }
}

/// Reads the chips in `hwmon`, a folder like [`HWMON`], and NVIDIA's cards.
pub fn read(hwmon: &Path, which: Which) -> Readings {
    let mut readings = Readings::default();
    let mut chips = BTreeMap::new();
    for entry in std::fs::read_dir(hwmon).into_iter().flatten().flatten() {
        let dir = entry.path();
        let Some(name) = text(&dir.join("name")) else {
            continue;
        };
        let device = std::fs::canonicalize(dir.join("device")).unwrap_or_default();
        let mut id = name.clone();
        let place = whereabouts(&device);
        if !place.is_empty() {
            id = format!("{name}@{place}");
        }
        let mut again = 2;
        while chips.contains_key(&id) {
            id = format!("{name}@{place}#{again}");
            again += 1;
        }
        chips.insert(id, (dir, name));
    }
    for (id, (dir, name)) in &chips {
        chip(dir, id, name, which, &mut readings);
    }
    let nvidia = match which {
        Which::All => true,
        Which::Only { chips, .. } => chips.iter().any(|chip| chip.starts_with("nvidia@")),
    };
    if nvidia {
        cards(nvidia::cards(), &mut readings);
    }
    tell_apart(&mut readings);
    readings
}

fn cards(cards: Vec<nvidia::Card>, readings: &mut Readings) {
    for card in cards {
        let id = format!("nvidia@{}", card.slot);
        if let Some(value) = card.temperature {
            readings.sensors.push(Sensor {
                id: format!("{id}/temp1"),
                name: card.name.replace("NVIDIA ", ""),
                kind: Kind::Gpu,
                main: true,
                value: value as f32,
            });
        }
        let several = card.fans.len() > 1;
        for (number, fan) in card.fans.into_iter().enumerate() {
            readings.fans.push(FanReading {
                id: format!("{id}/fan{number}"),
                name: if several {
                    format!("Graphics card {}", number + 1)
                } else {
                    "Graphics card".into()
                },
                rpm: fan.rpm,
                percent: fan.percent,
                slowest: fan.slowest,
                place: Place::Nvidia(card.slot.clone(), number as u32),
            });
        }
    }
}

/// Sorts the readings and numbers the names that are there more than once.
fn tell_apart(readings: &mut Readings) {
    readings
        .sensors
        .sort_by_key(|sensor| (sensor.kind, !sensor.main));
    fn number(names: Vec<&mut String>) {
        let all: Vec<String> = names.iter().map(|name| (**name).clone()).collect();
        for (i, name) in names.into_iter().enumerate() {
            let before = all[..i].iter().filter(|other| *other == name).count();
            if before > 0 {
                *name = format!("{name} ({})", before + 1);
            }
        }
    }
    number(readings.sensors.iter_mut().map(|s| &mut s.name).collect());
    number(readings.fans.iter_mut().map(|f| &mut f.name).collect());
}

fn write(path: &Path, value: &str) -> Result<(), String> {
    std::fs::write(path, value).map_err(|e| match e.raw_os_error() {
        // EINVAL and EOPNOTSUPP.
        Some(22 | 95) => "its driver doesn't let it be set".into(),
        _ => tr!("can't write {path}: {e}", path = path.display(), e = e),
    })
}

/// How a fan was before it was taken over: `pwm<n>_enable` and `pwm<n>`. Empty for NVIDIA's.
pub fn before(place: &Place) -> (String, String) {
    match place {
        Place::Hwmon(dir, number) => (
            text(&dir.join(format!("pwm{number}_enable"))).unwrap_or_default(),
            text(&dir.join(format!("pwm{number}"))).unwrap_or_default(),
        ),
        Place::Nvidia(..) => Default::default(),
    }
}

/// Sets the speed of a fan in percent.
pub fn set(place: &Place, percent: u32) -> Result<(), String> {
    match place {
        Place::Hwmon(dir, number) => {
            let enable = dir.join(format!("pwm{number}_enable"));
            // 1 is by hand. The firmware can take a fan back, such as when the computer wakes up.
            if text(&enable).is_some_and(|now| now != "1") {
                write(&enable, "1")?;
            }
            let pwm = dir.join(format!("pwm{number}"));
            let level = (percent.min(100) * 255 + 50) / 100;
            if self::number(&pwm) != Some(level) {
                write(&pwm, &level.to_string())?;
            }
            Ok(())
        }
        Place::Nvidia(slot, fan) => nvidia::set(slot, *fan, Some(percent)),
    }
}

/// Gives a fan back to the hardware, as it was in [`before`].
pub fn release(place: &Place, (enable, pwm): (&str, &str)) -> Result<(), String> {
    match place {
        Place::Hwmon(dir, number) => {
            let put = |file: String, value: &str| match value {
                "" => Ok(()),
                value => write(&dir.join(file), value),
            };
            // Who controls the fan matters most, so it is given back whatever the speed does.
            let level = put(format!("pwm{number}"), pwm);
            let control = put(format!("pwm{number}_enable"), enable);
            control.and(level)
        }
        Place::Nvidia(slot, fan) => nvidia::set(slot, *fan, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!("tess-fans-{name}-{}", std::process::id()));
            drop(std::fs::remove_dir_all(&dir));
            std::fs::create_dir_all(&dir).expect("a folder");
            Folder(dir)
        }

        fn chip(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
            let dir = self.0.join(name);
            std::fs::create_dir_all(&dir).expect("a chip");
            for (file, text) in files {
                std::fs::write(dir.join(file), format!("{text}\n")).expect("a file");
            }
            dir
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            drop(std::fs::remove_dir_all(&self.0));
        }
    }

    #[test]
    fn chips_are_read_and_named() {
        let folder = Folder::new("read");
        folder.chip(
            "hwmon0",
            &[
                ("name", "nct6799"),
                ("temp1_label", "SYSTIN"),
                ("temp1_input", "32000"),
                ("temp2_input", "-128000"),
                ("pwm2", "128"),
                ("pwm2_enable", "5"),
                ("fan2_input", "840"),
                ("pwm2_auto_point1_pwm", "51"),
            ],
        );
        folder.chip(
            "hwmon1",
            &[
                ("name", "k10temp"),
                ("temp1_label", "Tctl"),
                ("temp1_input", "53625"),
                ("temp3_label", "Tccd1"),
                ("temp3_input", "44250"),
            ],
        );
        let ids = HashSet::from(["nct6799/temp1", "k10temp/temp3"]);
        let all = read(
            &folder.0,
            Which::Only {
                sensors: &ids,
                chips: &HashSet::new(),
            },
        );
        let names: Vec<_> = all
            .sensors
            .iter()
            .map(|s| (s.name.as_str(), s.main, s.value))
            .collect();
        assert_eq!(
            names,
            [
                ("Processor", true, 53.625),
                ("Processor Tccd1", false, 44.25),
                ("SYSTIN", false, 32.0)
            ]
        );
        let [fan] = &all.fans[..] else {
            panic!("{:?}", all.fans)
        };
        assert_eq!(
            (fan.id.as_str(), fan.name.as_str()),
            ("nct6799/fan2", "Fan 2")
        );
        assert_eq!((fan.rpm, fan.percent), (Some(840), Some(50)));
        let few = read(
            &folder.0,
            Which::Only {
                sensors: &HashSet::new(),
                chips: &HashSet::new(),
            },
        );
        assert_eq!(few.sensors.len(), 1, "only the processor");
        assert_eq!(few.fans.len(), 1);
    }

    #[test]
    fn a_fan_is_taken_and_given_back() {
        let folder = Folder::new("set");
        let dir = folder.chip("hwmon0", &[("pwm1", "90"), ("pwm1_enable", "2")]);
        let place = Place::Hwmon(dir.clone(), 1);
        let is = |level: &str, enable: &str| {
            assert_eq!(before(&place), (enable.to_owned(), level.to_owned()));
        };
        let was = before(&place);
        set(&place, 40).expect("set");
        is("102", "1");
        set(&place, 100).expect("set");
        is("255", "1");
        release(&place, (&was.0, &was.1)).expect("released");
        is("90", "2");
    }

    #[test]
    fn control_is_given_back_when_the_speed_is_refused() {
        let folder = Folder::new("refused");
        let dir = folder.chip("hwmon0", &[("pwm1_enable", "1")]);
        // A folder can't be written like a file.
        std::fs::create_dir(dir.join("pwm1")).expect("a folder");
        assert!(release(&Place::Hwmon(dir.clone(), 1), ("2", "90")).is_err());
        assert_eq!(text(&dir.join("pwm1_enable")).as_deref(), Some("2"));
    }

    #[test]
    fn old_processors_are_as_hot_as_their_cores() {
        let folder = Folder::new("cores");
        folder.chip(
            "hwmon0",
            &[
                ("name", "coretemp"),
                ("temp2_label", "Core 0"),
                ("temp2_input", "50000"),
                ("temp3_label", "Core 1"),
                ("temp3_input", "60000"),
            ],
        );
        let none = HashSet::new();
        let which = Which::Only {
            sensors: &none,
            chips: &none,
        };
        let read = read(&folder.0, which);
        assert_eq!(read.sensors.len(), 2);
        assert!(read.sensors.iter().all(|sensor| sensor.main));
    }

    /// The fan of an AMD card with these choices, while the card is at 97 °C.
    fn on_a_hot_card(name: &str, change: impl Fn(&mut super::super::Config)) -> Option<u32> {
        let folder = Folder::new(name);
        for (chip, temperature) in [("hwmon0", "97000"), ("hwmon1", "99000")] {
            folder.chip(
                chip,
                &[
                    ("name", "amdgpu"),
                    ("temp1_label", "edge"),
                    ("temp1_input", temperature),
                    ("temp2_label", "junction"),
                    ("temp2_input", "60000"),
                    ("pwm1", "90"),
                    ("pwm1_enable", "2"),
                ],
            );
        }
        folder.chip(
            "hwmon2",
            &[
                ("name", "k10temp"),
                ("temp1_label", "Tctl"),
                ("temp1_input", "50000"),
            ],
        );
        folder.chip("hwmon3", &[("name", "nct6799"), ("pwm1", "90")]);
        let mut config = super::super::Config::default();
        change(&mut config);
        config.check().expect("a config");
        let sensors = super::super::engine::sensors_of(&config);
        let chips = super::super::engine::chips_of(&config);
        let read = read(
            &folder.0,
            Which::Only {
                sensors: &sensors,
                chips: &chips,
            },
        );
        let cards = read
            .sensors
            .iter()
            .filter(|s| s.kind == Kind::Gpu && s.main);
        assert!(cards.count() <= 1, "a card nobody uses is left alone");
        super::super::engine::Engine::default()
            .step(&config, &read.sensors, &read.fans, 1.0)
            .first()
            .and_then(|order| order.speed)
    }

    #[test]
    fn a_hot_card_is_noticed_whatever_its_fan_follows() {
        use super::super::{Curve, Mode, Point};

        let curve = |sensor: &str| Curve {
            sensor: sensor.into(),
            points: vec![Point { at: 20, speed: 30 }],
            steps: false,
            conditions: Vec::new(),
        };
        let fixed = on_a_hot_card("fixed", |config| {
            config.fan_mut("amdgpu/fan1").mode = Mode::Fixed;
        });
        let processor = on_a_hot_card("processor", |config| {
            let fan = config.fan_mut("amdgpu/fan1");
            fan.mode = Mode::Curves;
            fan.curves = vec![curve("k10temp/temp1")];
        });
        let same = on_a_hot_card("same", |config| {
            let fan = config.fan_mut("amdgpu/fan1");
            fan.mode = Mode::Same;
            fan.same_as = "nct6799/fan1".into();
            config.fan_mut("nct6799/fan1").mode = Mode::Fixed;
        });
        let junction = on_a_hot_card("junction", |config| {
            let fan = config.fan_mut("nct6799/fan1");
            fan.mode = Mode::Curves;
            fan.curves = vec![curve("amdgpu/temp2")];
        });
        assert_eq!([fixed, processor, same, junction], [Some(100); 4]);
        let elsewhere = on_a_hot_card("elsewhere", |config| {
            config.fan_mut("nct6799/fan1").mode = Mode::Fixed;
        });
        assert_eq!(elsewhere, Some(50), "that card isn't in use");
    }

    #[test]
    fn ids_do_not_depend_on_the_order_things_are_found_in() {
        for (device, expected) in [
            ("/sys/devices/pci0000:00/0000:00:18.3", "0000:00:18.3"),
            (
                "/sys/devices/pci0000:00/0000:00:01.2/0000:02:00.0/nvme/nvme0",
                "0000:02:00.0",
            ),
            (
                "/sys/devices/pci0000:00/0000:00:14.0/i2c-3/3-0051",
                "0000:00:14.0/0051",
            ),
            ("/sys/devices/platform/it87.2608", "it87.2608"),
            ("", ""),
        ] {
            assert_eq!(whereabouts(Path::new(device)), expected);
        }
    }

    #[test]
    fn cards_and_equal_names_are_told_apart() {
        let card = |slot: &str| nvidia::Card {
            slot: slot.into(),
            name: "NVIDIA GeForce RTX 5070 Ti".into(),
            temperature: Some(44),
            fans: vec![
                nvidia::CardFan {
                    percent: Some(30),
                    rpm: None,
                    slowest: 30,
                };
                2
            ],
        };
        let mut readings = Readings::default();
        cards(
            vec![card("0000:01:00.0"), card("0000:02:00.0")],
            &mut readings,
        );
        tell_apart(&mut readings);
        let names: Vec<_> = readings.fans.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Graphics card 1",
                "Graphics card 2",
                "Graphics card 1 (2)",
                "Graphics card 2 (2)"
            ]
        );
        assert_eq!(readings.sensors[1].name, "GeForce RTX 5070 Ti (2)");
        assert_eq!(readings.fans[3].id, "nvidia@0000:02:00.0/fan1");
    }
}
