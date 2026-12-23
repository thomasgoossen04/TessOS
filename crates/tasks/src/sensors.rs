//! Hardware sensor discovery, parsing and classification from Linux `/sys/class/hwmon`,
//! `/sys/class/powercap`, `/sys/class/power_supply`, `/sys/class/thermal` and GPU telemetry.
//!
//! Parsing and classification helpers take plain data so unit tests cover real driver layouts
//! without touching live host sysfs files.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use crate::sys::RawGpu;

/// Hardware category used to order sensor groups from most to least important.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum SensorGroup {
    Cpu,
    Gpu,
    Storage,
    Fans,
    Memory,
    Power,
    Motherboard,
}

impl SensorGroup {
    pub(crate) const ALL: [SensorGroup; 7] = [
        SensorGroup::Cpu,
        SensorGroup::Gpu,
        SensorGroup::Storage,
        SensorGroup::Fans,
        SensorGroup::Memory,
        SensorGroup::Power,
        SensorGroup::Motherboard,
    ];

    pub(crate) fn title(self) -> &'static str {
        match self {
            SensorGroup::Cpu => "CPU",
            SensorGroup::Gpu => "GPU",
            SensorGroup::Storage => "Storage",
            SensorGroup::Fans => "Cooling & Fans",
            SensorGroup::Memory => "Memory",
            SensorGroup::Power => "Power & Battery",
            SensorGroup::Motherboard => "Motherboard & Other",
        }
    }
}

/// Physical quantity measured by a sensor, ordered by display priority within a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum SensorKind {
    TempC,
    PowerW,
    FanRpm,
    FanPct,
    ClockMhz,
    VoltageV,
    CurrentA,
    BatteryPct,
}

/// One raw sensor measurement before session min/max tracking.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RawSensor {
    pub id: String,
    pub group: SensorGroup,
    pub kind: SensorKind,
    pub priority: u16,
    pub label: String,
    pub source: String,
    /// Block device name (e.g. `"nvme0n1"`) when this sensor belongs to a storage drive.
    pub device: Option<String>,
    pub value: f32,
    pub high: Option<f32>,
    pub crit: Option<f32>,
}

/// Raw RAPL energy counter reading from `/sys/class/powercap`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RawRapl {
    pub id: String,
    pub name: String,
    pub energy_uj: u64,
    pub max_energy_uj: u64,
}

/// One channel discovered inside a single `hwmon*` directory.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HwmonChannel {
    pub prefix: String,
    pub index: u32,
    pub label: Option<String>,
    pub value: f32,
    pub high: Option<f32>,
    pub crit: Option<f32>,
}

/// One `hwmon*` chip directory and its channels.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HwmonChip {
    pub id: String,
    pub name: String,
    pub model: Option<String>,
    pub block_device: Option<String>,
    pub channels: Vec<HwmonChannel>,
}

/// Reads all live hardware sensors from `/sys/class/hwmon`, `/sys/class/power_supply`,
/// `/sys/class/thermal` (as CPU fallback) and `gpus` (`nvidia-smi` telemetry).
pub(crate) fn read_sensors(
    gpus: &[RawGpu],
    rapl_watts: &[(String, String, f32)],
) -> Vec<RawSensor> {
    let chips = read_hwmon_chips();
    let mut sensors = Vec::new();
    let mut dimm_count = 0u32;

    for chip in &chips {
        classify_hwmon_chip(chip, &mut dimm_count, &mut sensors);
    }

    for gpu in gpus {
        if gpu.id.starts_with("nvidia") {
            append_nvidia_sensors(gpu, &mut sensors);
        }
    }

    for (id, name, watts) in rapl_watts {
        let lower = name.to_lowercase();
        let (label, priority) = if lower.starts_with("package") {
            ("Package Power".to_string(), 25)
        } else if lower == "core" {
            ("Core Power".to_string(), 28)
        } else if lower == "dram" {
            ("DRAM Power".to_string(), 32)
        } else {
            (format!("RAPL {name}"), 35)
        };
        sensors.push(RawSensor {
            id: format!("rapl:{id}"),
            group: if lower == "dram" {
                SensorGroup::Memory
            } else {
                SensorGroup::Cpu
            },
            kind: SensorKind::PowerW,
            priority,
            label,
            source: "RAPL".into(),
            device: None,
            value: *watts,
            high: None,
            crit: None,
        });
    }

    sensors.extend(read_batteries());

    if !sensors
        .iter()
        .any(|s| s.group == SensorGroup::Cpu && s.kind == SensorKind::TempC)
        && let Some(tz) = read_thermal_zone_cpu_fallback()
    {
        sensors.push(tz);
    }

    sort_sensors(&mut sensors);
    sensors
}

/// Reads raw RAPL energy counters from `/sys/class/powercap/intel-rapl*`.
pub(crate) fn read_rapl() -> Vec<RawRapl> {
    let Ok(entries) = fs::read_dir("/sys/class/powercap") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let fname = entry.file_name().to_string_lossy().into_owned();
        if !fname.starts_with("intel-rapl:") {
            continue;
        }
        let dir = entry.path();
        let Ok(energy_s) = fs::read_to_string(dir.join("energy_uj")) else {
            continue;
        };
        let Ok(energy_uj) = energy_s.trim().parse::<u64>() else {
            continue;
        };
        let name = fs::read_to_string(dir.join("name"))
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| fname.clone());
        let max_energy_uj = fs::read_to_string(dir.join("max_energy_range_uj"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(u64::MAX);
        out.push(RawRapl {
            id: fname,
            name,
            energy_uj,
            max_energy_uj,
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Converts consecutive RAPL energy readings into average power in Watts.
pub(crate) fn rapl_power_watts(
    prev: &HashMap<String, RawRapl>,
    curr: &[RawRapl],
    dt_secs: f64,
) -> Vec<(String, String, f32)> {
    if dt_secs <= 0.01 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for r in curr {
        let Some(p) = prev.get(&r.id) else { continue };
        let delta_uj = if r.energy_uj >= p.energy_uj {
            r.energy_uj - p.energy_uj
        } else if p.max_energy_uj > p.energy_uj {
            (p.max_energy_uj - p.energy_uj).saturating_add(r.energy_uj)
        } else {
            continue;
        };
        let watts = (delta_uj as f64 / (dt_secs * 1_000_000.0)) as f32;
        if watts.is_finite() && (0.0..=1000.0).contains(&watts) {
            out.push((r.id.clone(), r.name.clone(), watts));
        }
    }
    out
}

fn read_hwmon_chips() -> Vec<HwmonChip> {
    let Ok(entries) = fs::read_dir("/sys/class/hwmon") else {
        return Vec::new();
    };
    let mut dirs: Vec<_> = entries.flatten().collect();
    dirs.sort_by_key(|e| e.file_name());

    let mut chips = Vec::new();
    for entry in dirs {
        let dir = entry.path();
        let id = entry.file_name().to_string_lossy().into_owned();
        let name = fs::read_to_string(dir.join("name"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let dev = dir.join("device");
        let model = fs::read_to_string(dev.join("model"))
            .map(|s| s.trim().to_string())
            .ok()
            .filter(|s| !s.is_empty());
        let block_device = find_hwmon_block_device(&dev);
        let channels = read_hwmon_channels(&dir);
        if !channels.is_empty() {
            chips.push(HwmonChip {
                id,
                name,
                model,
                block_device,
                channels,
            });
        }
    }
    chips
}

fn find_hwmon_block_device(dev: &Path) -> Option<String> {
    // NVMe hwmon lives under `/sys/class/nvme/nvme0/hwmon*`, whose `device` has `nvme0n1` subdirs.
    if let Ok(entries) = fs::read_dir(dev) {
        let mut names: Vec<String> = entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("nvme") && n.contains('n') && !n.contains('p'))
            .collect();
        names.sort();
        if let Some(first) = names.into_iter().next() {
            return Some(first);
        }
    }
    // SATA `drivetemp` has `device/block/<sdX>`.
    if let Ok(entries) = fs::read_dir(dev.join("block")) {
        let mut names: Vec<String> = entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        if let Some(first) = names.into_iter().next() {
            return Some(first);
        }
    }
    None
}

fn read_hwmon_channels(dir: &Path) -> Vec<HwmonChannel> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: HashMap<(String, u32), bool> = HashMap::new();
    for entry in entries.flatten() {
        let fname = entry.file_name().to_string_lossy().into_owned();
        if let Some((prefix, idx, is_avg)) = parse_hwmon_input_file(&fname) {
            let e = found.entry((prefix.to_string(), idx)).or_insert(false);
            if is_avg {
                *e = true;
            }
        }
    }

    let mut keys: Vec<_> = found.into_iter().collect();
    keys.sort_by(|a, b| a.0.cmp(&b.0));

    let mut channels = Vec::new();
    for ((prefix, index), has_avg) in keys {
        let raw_val = if prefix == "power" && has_avg {
            read_f32(&dir.join(format!("power{index}_average")))
                .or_else(|| read_f32(&dir.join(format!("power{index}_input"))))
        } else {
            read_f32(&dir.join(format!("{prefix}{index}_input")))
        };
        let Some(raw) = raw_val else { continue };
        let scale = hwmon_scale(&prefix);
        let value = raw / scale;
        if prefix == "temp" && !(-40.0..=150.0).contains(&value) {
            continue;
        }
        if (prefix == "fan" || prefix == "power" || prefix == "in" || prefix == "curr")
            && (!value.is_finite() || value < 0.0)
        {
            continue;
        }
        let label = fs::read_to_string(dir.join(format!("{prefix}{index}_label")))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let high = read_f32(&dir.join(format!("{prefix}{index}_max")))
            .map(|v| v / scale)
            .filter(|v| prefix != "temp" || (*v > 0.0 && *v <= 150.0));
        let crit = read_f32(&dir.join(format!("{prefix}{index}_crit")))
            .map(|v| v / scale)
            .filter(|v| prefix != "temp" || (*v > 0.0 && *v <= 150.0));

        channels.push(HwmonChannel {
            prefix,
            index,
            label,
            value,
            high,
            crit,
        });
    }
    channels
}

pub(crate) fn parse_hwmon_input_file(fname: &str) -> Option<(&'static str, u32, bool)> {
    for prefix in ["temp", "fan", "power", "in", "curr"] {
        let Some(rest) = fname.strip_prefix(prefix) else {
            continue;
        };
        if let Some(num) = rest.strip_suffix("_input")
            && let Ok(idx) = num.parse::<u32>()
        {
            return Some((prefix, idx, false));
        }
        if prefix == "power"
            && let Some(num) = rest.strip_suffix("_average")
            && let Ok(idx) = num.parse::<u32>()
        {
            return Some((prefix, idx, true));
        }
    }
    None
}

fn hwmon_scale(prefix: &str) -> f32 {
    match prefix {
        "temp" | "in" | "curr" => 1000.0,
        "power" => 1_000_000.0,
        _ => 1.0,
    }
}

fn read_f32(path: &Path) -> Option<f32> {
    fs::read_to_string(path).ok()?.trim().parse::<f32>().ok()
}

/// Classifies every channel of one `HwmonChip` into ordered `RawSensor` rows.
pub(crate) fn classify_hwmon_chip(
    chip: &HwmonChip,
    dimm_count: &mut u32,
    out: &mut Vec<RawSensor>,
) {
    let driver = chip.name.to_lowercase();
    let base_group = driver_group(&driver);

    let dimm_num = if base_group == SensorGroup::Memory {
        *dimm_count += 1;
        Some(*dimm_count)
    } else {
        None
    };

    for ch in &chip.channels {
        let Some(kind) = channel_kind(&ch.prefix) else {
            continue;
        };
        let label_lower = ch.label.as_deref().unwrap_or("").to_lowercase();

        // All fan channels collect into Cooling & Fans so every fan is visible together.
        let group = if kind == SensorKind::FanRpm {
            SensorGroup::Fans
        } else if base_group == SensorGroup::Motherboard
            && (label_lower.contains("cpu") || label_lower.contains("tctl"))
            && kind == SensorKind::TempC
        {
            SensorGroup::Cpu
        } else {
            base_group
        };

        let (label, priority) = format_channel_label_and_priority(
            &driver,
            chip.model.as_deref(),
            chip.block_device.as_deref(),
            dimm_num,
            group,
            kind,
            ch,
        );

        let source = match group {
            SensorGroup::Storage => chip
                .block_device
                .clone()
                .unwrap_or_else(|| chip.name.clone()),
            SensorGroup::Memory => chip.name.clone(),
            _ => chip.model.clone().unwrap_or_else(|| chip.name.clone()),
        };

        out.push(RawSensor {
            id: format!("hwmon:{}:{}{}", chip.id, ch.prefix, ch.index),
            group,
            kind,
            priority,
            label,
            source,
            device: chip.block_device.clone(),
            value: ch.value,
            high: ch.high,
            crit: ch.crit,
        });
    }
}

fn driver_group(driver: &str) -> SensorGroup {
    if matches!(
        driver,
        "k10temp" | "coretemp" | "zenpower" | "zenpower3" | "fam15h_power" | "cpu_thermal"
    ) || driver.starts_with("amd_energy")
    {
        SensorGroup::Cpu
    } else if matches!(driver, "amdgpu" | "nouveau" | "i915" | "xe" | "radeon") {
        SensorGroup::Gpu
    } else if driver == "nvme" || driver == "drivetemp" {
        SensorGroup::Storage
    } else if driver == "spd5118" || driver == "jc42" {
        SensorGroup::Memory
    } else if driver.starts_with("bat")
        || driver.starts_with("ucsi_source_psy")
        || driver.contains("psu")
    {
        SensorGroup::Power
    } else {
        SensorGroup::Motherboard
    }
}

fn channel_kind(prefix: &str) -> Option<SensorKind> {
    match prefix {
        "temp" => Some(SensorKind::TempC),
        "fan" => Some(SensorKind::FanRpm),
        "power" => Some(SensorKind::PowerW),
        "in" => Some(SensorKind::VoltageV),
        "curr" => Some(SensorKind::CurrentA),
        _ => None,
    }
}

fn format_channel_label_and_priority(
    driver: &str,
    model: Option<&str>,
    block: Option<&str>,
    dimm_num: Option<u32>,
    group: SensorGroup,
    kind: SensorKind,
    ch: &HwmonChannel,
) -> (String, u16) {
    let raw_label = ch.label.as_deref().unwrap_or("");
    let lower = raw_label.to_lowercase();

    match group {
        SensorGroup::Cpu => {
            let label = if !raw_label.is_empty() {
                raw_label.to_string()
            } else {
                match kind {
                    SensorKind::TempC => format!("CPU Temp {}", ch.index),
                    SensorKind::PowerW => "CPU Power".into(),
                    SensorKind::VoltageV => format!("CPU Voltage {}", ch.index),
                    SensorKind::CurrentA => format!("CPU Current {}", ch.index),
                    _ => format!("CPU {}", ch.index),
                }
            };
            let priority = match kind {
                SensorKind::TempC => {
                    if lower.contains("tctl")
                        || lower.contains("tdie")
                        || lower.contains("package")
                        || lower == "cpu"
                    {
                        0
                    } else if lower.contains("tccd") {
                        10 + ch.index as u16
                    } else if lower.contains("core") {
                        20 + ch.index as u16
                    } else {
                        15 + ch.index as u16
                    }
                }
                SensorKind::PowerW => 30 + ch.index as u16,
                SensorKind::VoltageV => 40 + ch.index as u16,
                _ => 50 + ch.index as u16,
            };
            (label, priority)
        }
        SensorGroup::Gpu => {
            let label = if !raw_label.is_empty() {
                match lower.as_str() {
                    "edge" => "GPU Core (Edge)".into(),
                    "junction" => "GPU Hotspot".into(),
                    "mem" => "GPU Memory".into(),
                    "ppt" => "GPU Power (PPT)".into(),
                    "vddgfx" => "GPU Core Voltage".into(),
                    "vddnb" => "GPU SoC Voltage".into(),
                    _ => raw_label.to_string(),
                }
            } else {
                match kind {
                    SensorKind::TempC => format!("GPU Temp {}", ch.index),
                    SensorKind::PowerW => "GPU Power".into(),
                    SensorKind::VoltageV => format!("GPU Voltage {}", ch.index),
                    _ => format!("GPU {}", ch.index),
                }
            };
            let priority = match kind {
                SensorKind::TempC => {
                    if lower == "edge" || ch.index == 1 {
                        0
                    } else if lower == "junction" || lower.contains("hotspot") {
                        5
                    } else if lower == "mem" {
                        10
                    } else {
                        15 + ch.index as u16
                    }
                }
                SensorKind::PowerW => 20 + ch.index as u16,
                SensorKind::ClockMhz => 30 + ch.index as u16,
                SensorKind::VoltageV => 40 + ch.index as u16,
                _ => 50 + ch.index as u16,
            };
            (label, priority)
        }
        SensorGroup::Storage => {
            let drive = model
                .or(block)
                .map(str::to_string)
                .unwrap_or_else(|| "Drive".into());
            let is_primary = lower == "composite" || (raw_label.is_empty() && ch.index == 1);
            let label = if is_primary {
                drive
            } else if !raw_label.is_empty() {
                format!("{drive} ({raw_label})")
            } else {
                format!("{drive} (Sensor {})", ch.index)
            };
            let priority = if is_primary { 0 } else { 10 + ch.index as u16 };
            (label, priority)
        }
        SensorGroup::Fans => {
            let label = if !raw_label.is_empty() {
                raw_label.to_string()
            } else if matches!(driver, "amdgpu" | "nouveau" | "radeon") {
                "GPU Fan".into()
            } else {
                format!("Fan {}", ch.index)
            };
            let base = if lower.contains("cpu") {
                0
            } else if lower.contains("gpu") || matches!(driver, "amdgpu" | "nouveau" | "radeon") {
                5
            } else if lower.contains("pump") || lower.contains("aio") {
                10
            } else {
                20
            };
            let priority = if ch.value > 0.0 {
                base + ch.index as u16
            } else {
                100 + base + ch.index as u16
            };
            (label, priority)
        }
        SensorGroup::Memory => {
            let n = dimm_num.unwrap_or(1);
            let label = if !raw_label.is_empty() {
                format!("DIMM {n} ({raw_label})")
            } else {
                format!("DIMM {n}")
            };
            (label, n as u16)
        }
        SensorGroup::Power => {
            let label = if !raw_label.is_empty() {
                raw_label.to_string()
            } else {
                match kind {
                    SensorKind::PowerW => format!("Power {}", ch.index),
                    SensorKind::VoltageV => format!("Voltage {}", ch.index),
                    SensorKind::CurrentA => format!("Current {}", ch.index),
                    SensorKind::TempC => format!("Power Temp {}", ch.index),
                    _ => format!("Sensor {}", ch.index),
                }
            };
            (label, ch.index as u16)
        }
        SensorGroup::Motherboard => {
            let label = if !raw_label.is_empty() {
                raw_label.to_string()
            } else if driver == "acpitz" {
                format!("ACPI Zone {}", ch.index)
            } else if driver.starts_with("iwlwifi")
                || driver.starts_with("r8169")
                || driver.starts_with("mt79")
            {
                "Network Adapter".into()
            } else if driver.starts_with("prom") {
                "Chipset".into()
            } else {
                match kind {
                    SensorKind::TempC => format!("Board Temp {}", ch.index),
                    SensorKind::VoltageV => format!("Voltage {}", ch.index),
                    SensorKind::PowerW => format!("Board Power {}", ch.index),
                    SensorKind::CurrentA => format!("Board Current {}", ch.index),
                    _ => format!("Sensor {}", ch.index),
                }
            };
            let priority = match kind {
                SensorKind::TempC => {
                    if driver.starts_with("prom")
                        || lower.contains("chipset")
                        || lower.contains("vrm")
                    {
                        ch.index as u16
                    } else if driver == "acpitz" {
                        35 + ch.index as u16
                    } else if driver.starts_with("iwlwifi")
                        || driver.starts_with("r8169")
                        || driver.starts_with("mt79")
                    {
                        25 + ch.index as u16
                    } else {
                        10 + ch.index as u16
                    }
                }
                SensorKind::PowerW => 45 + ch.index as u16,
                SensorKind::VoltageV => 60 + ch.index as u16,
                SensorKind::CurrentA => 80 + ch.index as u16,
                _ => 90 + ch.index as u16,
            };
            (label, priority)
        }
    }
}

fn append_nvidia_sensors(gpu: &RawGpu, out: &mut Vec<RawSensor>) {
    if let Some(temp) = gpu.temp_c {
        out.push(RawSensor {
            id: format!("gpu:{}:temp", gpu.id),
            group: SensorGroup::Gpu,
            kind: SensorKind::TempC,
            priority: 0,
            label: "GPU Core".into(),
            source: gpu.name.clone(),
            device: None,
            value: temp,
            high: Some(83.0),
            crit: Some(93.0),
        });
    }
    if let Some(power) = gpu.power_w {
        out.push(RawSensor {
            id: format!("gpu:{}:power", gpu.id),
            group: SensorGroup::Gpu,
            kind: SensorKind::PowerW,
            priority: 20,
            label: "GPU Power".into(),
            source: gpu.name.clone(),
            device: None,
            value: power,
            high: None,
            crit: None,
        });
    }
    if let Some(clock) = gpu.clock_mhz {
        out.push(RawSensor {
            id: format!("gpu:{}:clock", gpu.id),
            group: SensorGroup::Gpu,
            kind: SensorKind::ClockMhz,
            priority: 30,
            label: "GPU Clock".into(),
            source: gpu.name.clone(),
            device: None,
            value: clock,
            high: None,
            crit: None,
        });
    }
    if let Some(fan_pct) = gpu.fan_pct {
        out.push(RawSensor {
            id: format!("gpu:{}:fan", gpu.id),
            group: SensorGroup::Fans,
            kind: SensorKind::FanPct,
            priority: if fan_pct > 0.0 { 5 } else { 105 },
            label: "GPU Fan".into(),
            source: gpu.name.clone(),
            device: None,
            value: fan_pct,
            high: None,
            crit: None,
        });
    }
}

fn read_batteries() -> Vec<RawSensor> {
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
        return Vec::new();
    };
    let mut dirs: Vec<_> = entries.flatten().collect();
    dirs.sort_by_key(|e| e.file_name());
    let mut out = Vec::new();

    for entry in dirs {
        let dir = entry.path();
        let kind = fs::read_to_string(dir.join("type"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if kind != "Battery" {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let status = fs::read_to_string(dir.join("status"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let source = if status.is_empty() {
            name.clone()
        } else {
            format!("{name} ({status})")
        };

        if let Some(cap) = read_f32(&dir.join("capacity")) {
            out.push(RawSensor {
                id: format!("bat:{name}:cap"),
                group: SensorGroup::Power,
                kind: SensorKind::BatteryPct,
                priority: 0,
                label: "Battery Charge".into(),
                source: source.clone(),
                device: None,
                value: cap.clamp(0.0, 100.0),
                high: None,
                crit: None,
            });
        }
        let power_w = read_f32(&dir.join("power_now"))
            .map(|uw| uw.abs() / 1_000_000.0)
            .or_else(|| {
                let ua = read_f32(&dir.join("current_now"))?;
                let uv = read_f32(&dir.join("voltage_now"))?;
                Some((ua.abs() * uv.abs()) / 1_000_000_000_000.0)
            });
        if let Some(w) = power_w {
            out.push(RawSensor {
                id: format!("bat:{name}:power"),
                group: SensorGroup::Power,
                kind: SensorKind::PowerW,
                priority: 5,
                label: "Battery Power".into(),
                source: source.clone(),
                device: None,
                value: w,
                high: None,
                crit: None,
            });
        }
        if let Some(uv) = read_f32(&dir.join("voltage_now")) {
            out.push(RawSensor {
                id: format!("bat:{name}:volt"),
                group: SensorGroup::Power,
                kind: SensorKind::VoltageV,
                priority: 10,
                label: "Battery Voltage".into(),
                source: source.clone(),
                device: None,
                value: uv / 1_000_000.0,
                high: None,
                crit: None,
            });
        }
        if let Some(tenth_c) = read_f32(&dir.join("temp")) {
            let c = tenth_c / 10.0;
            if (-20.0..=100.0).contains(&c) {
                out.push(RawSensor {
                    id: format!("bat:{name}:temp"),
                    group: SensorGroup::Power,
                    kind: SensorKind::TempC,
                    priority: 15,
                    label: "Battery Temp".into(),
                    source,
                    device: None,
                    value: c,
                    high: Some(45.0),
                    crit: Some(60.0),
                });
            }
        }
    }
    out
}

fn read_thermal_zone_cpu_fallback() -> Option<RawSensor> {
    let entries = fs::read_dir("/sys/class/thermal").ok()?;
    let mut dirs: Vec<_> = entries.flatten().collect();
    dirs.sort_by_key(|e| e.file_name());
    for entry in dirs {
        let fname = entry.file_name().to_string_lossy().into_owned();
        if !fname.starts_with("thermal_zone") {
            continue;
        }
        let dir = entry.path();
        let kind = fs::read_to_string(dir.join("type"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let lower = kind.to_lowercase();
        if !(lower.contains("pkg") || lower.contains("cpu") || lower.contains("tcpu")) {
            continue;
        }
        let mc = read_f32(&dir.join("temp"))?;
        let c = mc / 1000.0;
        if (-40.0..=150.0).contains(&c) {
            return Some(RawSensor {
                id: format!("thermal:{fname}"),
                group: SensorGroup::Cpu,
                kind: SensorKind::TempC,
                priority: 0,
                label: "Package".into(),
                source: kind,
                device: None,
                value: c,
                high: None,
                crit: None,
            });
        }
    }
    None
}

pub(crate) fn sort_sensors(sensors: &mut [RawSensor]) {
    sensors.sort_by(|a, b| {
        a.group
            .cmp(&b.group)
            .then_with(|| a.priority.cmp(&b.priority))
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.label.cmp(&b.label))
            .then_with(|| a.id.cmp(&b.id))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hwmon_input_filenames() {
        assert_eq!(
            parse_hwmon_input_file("temp1_input"),
            Some(("temp", 1, false))
        );
        assert_eq!(
            parse_hwmon_input_file("fan3_input"),
            Some(("fan", 3, false))
        );
        assert_eq!(
            parse_hwmon_input_file("power1_average"),
            Some(("power", 1, true))
        );
        assert_eq!(parse_hwmon_input_file("in0_input"), Some(("in", 0, false)));
        assert_eq!(parse_hwmon_input_file("temp1_label"), None);
        assert_eq!(parse_hwmon_input_file("temp1_max"), None);
    }

    #[test]
    fn classifies_and_orders_chips_by_importance() {
        let mut out = Vec::new();
        let mut dimms = 0;

        let board = HwmonChip {
            id: "hwmon1".into(),
            name: "it8696".into(),
            model: None,
            block_device: None,
            channels: vec![
                HwmonChannel {
                    prefix: "temp".into(),
                    index: 1,
                    label: None,
                    value: 36.0,
                    high: Some(80.0),
                    crit: None,
                },
                HwmonChannel {
                    prefix: "fan".into(),
                    index: 1,
                    label: Some("CPU Fan".into()),
                    value: 1150.0,
                    high: None,
                    crit: None,
                },
                HwmonChannel {
                    prefix: "fan".into(),
                    index: 2,
                    label: None,
                    value: 0.0,
                    high: None,
                    crit: None,
                },
            ],
        };
        let cpu = HwmonChip {
            id: "hwmon5".into(),
            name: "k10temp".into(),
            model: None,
            block_device: None,
            channels: vec![
                HwmonChannel {
                    prefix: "temp".into(),
                    index: 3,
                    label: Some("Tccd1".into()),
                    value: 49.0,
                    high: None,
                    crit: None,
                },
                HwmonChannel {
                    prefix: "temp".into(),
                    index: 1,
                    label: Some("Tctl".into()),
                    value: 54.5,
                    high: None,
                    crit: Some(95.0),
                },
            ],
        };
        let nvme = HwmonChip {
            id: "hwmon3".into(),
            name: "nvme".into(),
            model: Some("Samsung 990 PRO".into()),
            block_device: Some("nvme0n1".into()),
            channels: vec![
                HwmonChannel {
                    prefix: "temp".into(),
                    index: 2,
                    label: Some("Sensor 1".into()),
                    value: 44.0,
                    high: None,
                    crit: None,
                },
                HwmonChannel {
                    prefix: "temp".into(),
                    index: 1,
                    label: Some("Composite".into()),
                    value: 41.0,
                    high: Some(70.0),
                    crit: Some(80.0),
                },
            ],
        };
        let ram = HwmonChip {
            id: "hwmon7".into(),
            name: "spd5118".into(),
            model: None,
            block_device: None,
            channels: vec![HwmonChannel {
                prefix: "temp".into(),
                index: 1,
                label: None,
                value: 38.0,
                high: Some(55.0),
                crit: Some(85.0),
            }],
        };

        for chip in [&board, &cpu, &nvme, &ram] {
            classify_hwmon_chip(chip, &mut dimms, &mut out);
        }
        sort_sensors(&mut out);

        // CPU Tctl comes before Tccd1, then Storage Composite before Sensor 1,
        // then active CPU Fan before idle Fan 2, then Memory DIMM 1, then Motherboard.
        let summary: Vec<(SensorGroup, &str)> =
            out.iter().map(|s| (s.group, s.label.as_str())).collect();
        assert_eq!(
            summary,
            vec![
                (SensorGroup::Cpu, "Tctl"),
                (SensorGroup::Cpu, "Tccd1"),
                (SensorGroup::Storage, "Samsung 990 PRO"),
                (SensorGroup::Storage, "Samsung 990 PRO (Sensor 1)"),
                (SensorGroup::Fans, "CPU Fan"),
                (SensorGroup::Fans, "Fan 2"),
                (SensorGroup::Memory, "DIMM 1"),
                (SensorGroup::Motherboard, "Board Temp 1"),
            ]
        );
    }

    #[test]
    fn computes_rapl_watts_including_wraparound() {
        let mut prev = HashMap::new();
        prev.insert(
            "intel-rapl:0".into(),
            RawRapl {
                id: "intel-rapl:0".into(),
                name: "package-0".into(),
                energy_uj: 90_000_000,
                max_energy_uj: 100_000_000,
            },
        );
        let curr = vec![RawRapl {
            id: "intel-rapl:0".into(),
            name: "package-0".into(),
            energy_uj: 15_000_000,
            max_energy_uj: 100_000_000,
        }];
        let w = rapl_power_watts(&prev, &curr, 1.0);
        assert_eq!(w.len(), 1);
        assert!((w[0].2 - 25.0).abs() < 0.01);
    }
}
