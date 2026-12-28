//! Human-readable formatting for resource quantities, rates, durations and frequencies.

use g1::uic::tr;

/// Formats a byte count using binary units (`B`, `KiB`, `MiB`, `GiB`, `TiB`).
pub(crate) fn bytes(n: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    const TIB: f64 = GIB * 1024.0;
    let v = n as f64;
    if v >= TIB {
        tr!("{n} TiB", n = format!("{:.1}", v / TIB))
    } else if v >= GIB {
        tr!("{n} GiB", n = format!("{:.1}", v / GIB))
    } else if v >= MIB {
        tr!("{n} MiB", n = format!("{:.1}", v / MIB))
    } else if v >= KIB {
        tr!("{n} KiB", n = format!("{:.0}", v / KIB))
    } else {
        tr!("{n} B", n = n)
    }
}

/// Formats a byte count compactly in MiB/GiB for process tables.
pub(crate) fn mem_compact(n: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let v = n as f64;
    if v >= GIB {
        tr!("{n} GiB", n = format!("{:.2}", v / GIB))
    } else if v >= 10.0 * MIB {
        tr!("{n} MiB", n = format!("{:.0}", v / MIB))
    } else {
        tr!("{n} MiB", n = format!("{:.1}", v / MIB))
    }
}

/// Formats a throughput in bytes per second (`0 B/s`, `12.4 KB/s`, `3.2 MB/s`, `1.1 GB/s`).
pub(crate) fn bytes_per_sec(bps: f64) -> String {
    let bps = bps.max(0.0);
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    if bps >= GB {
        tr!("{n} GB/s", n = format!("{:.2}", bps / GB))
    } else if bps >= MB {
        tr!("{n} MB/s", n = format!("{:.1}", bps / MB))
    } else if bps >= KB {
        tr!("{n} KB/s", n = format!("{:.0}", bps / KB))
    } else {
        tr!("{n} B/s", n = format!("{bps:.0}"))
    }
}

/// Formats a network rate in bits per second (`0 Kbps`, `420 Kbps`, `12.5 Mbps`, `1.2 Gbps`).
pub(crate) fn bits_per_sec(bytes_per_s: f64) -> String {
    let bps = (bytes_per_s.max(0.0)) * 8.0;
    const KBPS: f64 = 1_000.0;
    const MBPS: f64 = 1_000_000.0;
    const GBPS: f64 = 1_000_000_000.0;
    if bps >= GBPS {
        tr!("{n} Gbps", n = format!("{:.2}", bps / GBPS))
    } else if bps >= MBPS {
        tr!("{n} Mbps", n = format!("{:.1}", bps / MBPS))
    } else if bps >= KBPS {
        tr!("{n} Kbps", n = format!("{:.0}", bps / KBPS))
    } else {
        tr!("{n} bps", n = format!("{bps:.0}"))
    }
}

/// Formats a percentage with one decimal below 10% and whole numbers above.
pub(crate) fn percent(p: f32) -> String {
    let p = p.clamp(0.0, 999.9);
    if p < 10.0 && p > 0.05 {
        tr!("{n}%", n = format!("{p:.1}"))
    } else {
        tr!("{n}%", n = format!("{p:.0}"))
    }
}

/// Temperature display unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TempUnit {
    Celsius,
    Fahrenheit,
}

impl TempUnit {
    pub(crate) fn convert(self, temp_c: f32) -> f32 {
        match self {
            TempUnit::Celsius => temp_c,
            TempUnit::Fahrenheit => temp_c * 9.0 / 5.0 + 32.0,
        }
    }

    pub(crate) fn suffix(self) -> &'static str {
        match self {
            TempUnit::Celsius => "°C",
            TempUnit::Fahrenheit => "°F",
        }
    }
}

/// Formats a temperature in °C or °F with one decimal place (`54.2°C`, `129.6°F`).
pub(crate) fn temp(temp_c: f32, unit: TempUnit) -> String {
    format!("{:.1}{}", unit.convert(temp_c), unit.suffix())
}

/// Formats a compact whole-degree temperature (`54°C`, `130°F`).
pub(crate) fn temp_short(temp_c: f32, unit: TempUnit) -> String {
    format!("{:.0}{}", unit.convert(temp_c), unit.suffix())
}

/// Formats power in watts (`18.4 W`, `142 W`).
pub(crate) fn power_w(w: f32) -> String {
    if w >= 100.0 {
        tr!("{n} W", n = format!("{w:.0}"))
    } else {
        tr!("{n} W", n = format!("{w:.1}"))
    }
}

/// Formats a fan speed in RPM (`1,240 RPM` or `0 RPM`).
pub(crate) fn fan_rpm(rpm: f32) -> String {
    let n = rpm.round().max(0.0) as u32;
    if n >= 1000 {
        tr!("{n} RPM", n = format!("{},{:03}", n / 1000, n % 1000))
    } else {
        tr!("{n} RPM", n = n)
    }
}

/// Formats a voltage in volts (`1.245 V`, `12.02 V`).
pub(crate) fn voltage(v: f32) -> String {
    if v >= 10.0 {
        tr!("{n} V", n = format!("{v:.2}"))
    } else {
        tr!("{n} V", n = format!("{v:.3}"))
    }
}

/// Formats a current in amperes (`12.4 A`).
pub(crate) fn current_a(a: f32) -> String {
    tr!("{n} A", n = format!("{a:.1}"))
}

/// Formats a clock frequency in MHz as `GHz` or `MHz`.
pub(crate) fn freq_mhz(mhz: f32) -> String {
    if mhz >= 1000.0 {
        tr!("{n} GHz", n = format!("{:.2}", mhz / 1000.0))
    } else if mhz > 0.0 {
        tr!("{n} MHz", n = format!("{mhz:.0}"))
    } else {
        "—".into()
    }
}

/// Formats an uptime in seconds as `d:hh:mm:ss` or `hh:mm:ss`.
pub(crate) fn uptime(secs: u64) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3600;
    let mins = (secs % 3600) / 60;
    let s = secs % 60;
    if days > 0 {
        format!("{days}:{hours:02}:{mins:02}:{s:02}")
    } else {
        format!("{hours:02}:{mins:02}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_byte_sizes() {
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(2048), "2 KiB");
        assert_eq!(bytes(5 * 1024 * 1024), "5.0 MiB");
        assert_eq!(bytes(16 * 1024 * 1024 * 1024), "16.0 GiB");
    }

    #[test]
    fn formats_rates_and_uptime() {
        assert_eq!(bytes_per_sec(0.0), "0 B/s");
        assert_eq!(bytes_per_sec(1536.0 * 1024.0), "1.5 MB/s");
        assert_eq!(bits_per_sec(125_000.0), "1.0 Mbps");
        assert_eq!(uptime(3661), "01:01:01");
        assert_eq!(uptime(90_061), "1:01:01:01");
    }

    #[test]
    fn formats_percentages_and_frequencies() {
        assert_eq!(percent(0.0), "0%");
        assert_eq!(percent(4.3), "4.3%");
        assert_eq!(percent(42.7), "43%");
        assert_eq!(freq_mhz(3850.0), "3.85 GHz");
        assert_eq!(freq_mhz(0.0), "—");
    }

    #[test]
    fn formats_hardware_sensor_values() {
        assert_eq!(temp(54.2, TempUnit::Celsius), "54.2°C");
        assert_eq!(temp(0.0, TempUnit::Fahrenheit), "32.0°F");
        assert_eq!(temp_short(100.0, TempUnit::Fahrenheit), "212°F");
        assert_eq!(power_w(18.4), "18.4 W");
        assert_eq!(power_w(145.2), "145 W");
        assert_eq!(fan_rpm(0.0), "0 RPM");
        assert_eq!(fan_rpm(1240.0), "1,240 RPM");
        assert_eq!(voltage(1.245), "1.245 V");
        assert_eq!(voltage(12.08), "12.08 V");
        assert_eq!(current_a(14.3), "14.3 A");
    }
}
