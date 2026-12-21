//! Human-readable formatting for resource quantities, rates, durations and frequencies.

/// Formats a byte count using binary units (`B`, `KiB`, `MiB`, `GiB`, `TiB`).
pub(crate) fn bytes(n: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    const TIB: f64 = GIB * 1024.0;
    let v = n as f64;
    if v >= TIB {
        format!("{:.1} TiB", v / TIB)
    } else if v >= GIB {
        format!("{:.1} GiB", v / GIB)
    } else if v >= MIB {
        format!("{:.1} MiB", v / MIB)
    } else if v >= KIB {
        format!("{:.0} KiB", v / KIB)
    } else {
        format!("{n} B")
    }
}

/// Formats a byte count compactly in MiB/GiB for process tables.
pub(crate) fn mem_compact(n: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let v = n as f64;
    if v >= GIB {
        format!("{:.2} GiB", v / GIB)
    } else if v >= 10.0 * MIB {
        format!("{:.0} MiB", v / MIB)
    } else {
        format!("{:.1} MiB", v / MIB)
    }
}

/// Formats a throughput in bytes per second (`0 B/s`, `12.4 KB/s`, `3.2 MB/s`, `1.1 GB/s`).
pub(crate) fn bytes_per_sec(bps: f64) -> String {
    let bps = bps.max(0.0);
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    if bps >= GB {
        format!("{:.2} GB/s", bps / GB)
    } else if bps >= MB {
        format!("{:.1} MB/s", bps / MB)
    } else if bps >= KB {
        format!("{:.0} KB/s", bps / KB)
    } else {
        format!("{:.0} B/s", bps)
    }
}

/// Formats a network rate in bits per second (`0 Kbps`, `420 Kbps`, `12.5 Mbps`, `1.2 Gbps`).
pub(crate) fn bits_per_sec(bytes_per_s: f64) -> String {
    let bps = (bytes_per_s.max(0.0)) * 8.0;
    const KBPS: f64 = 1_000.0;
    const MBPS: f64 = 1_000_000.0;
    const GBPS: f64 = 1_000_000_000.0;
    if bps >= GBPS {
        format!("{:.2} Gbps", bps / GBPS)
    } else if bps >= MBPS {
        format!("{:.1} Mbps", bps / MBPS)
    } else if bps >= KBPS {
        format!("{:.0} Kbps", bps / KBPS)
    } else {
        format!("{:.0} bps", bps)
    }
}

/// Formats a percentage with one decimal below 10% and whole numbers above.
pub(crate) fn percent(p: f32) -> String {
    let p = p.clamp(0.0, 999.9);
    if p < 10.0 && p > 0.05 {
        format!("{p:.1}%")
    } else {
        format!("{p:.0}%")
    }
}

/// Formats a clock frequency in MHz as `GHz` or `MHz`.
pub(crate) fn freq_mhz(mhz: f32) -> String {
    if mhz >= 1000.0 {
        format!("{:.2} GHz", mhz / 1000.0)
    } else if mhz > 0.0 {
        format!("{mhz:.0} MHz")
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
}
