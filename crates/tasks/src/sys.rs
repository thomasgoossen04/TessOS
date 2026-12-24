//! Linux `/proc`, `/sys`, `systemctl` and process-signal readers and parsers.
//!
//! Parsing functions take strings so they are unit-tested without touching a live system.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;

/// Raw jiffies from one line of `/proc/stat`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CpuTicks {
    pub active: u64,
    pub total: u64,
}

impl CpuTicks {
    /// Percentage of CPU time spent active between `prev` and `self` (`0.0..=100.0`).
    pub(crate) fn percent_since(self, prev: CpuTicks) -> f32 {
        let dt = self.total.saturating_sub(prev.total);
        if dt == 0 {
            return 0.0;
        }
        let da = self.active.saturating_sub(prev.active);
        ((da as f64 / dt as f64) * 100.0).clamp(0.0, 100.0) as f32
    }
}

/// Raw CPU counters read from `/proc/stat`.
#[derive(Clone, Debug, Default)]
pub(crate) struct RawCpu {
    pub total: CpuTicks,
    pub cores: Vec<CpuTicks>,
    pub context_switches: u64,
    pub procs_running: u32,
}

/// Static + dynamic CPU metadata.
#[derive(Clone, Debug, Default)]
pub(crate) struct CpuMeta {
    pub model: String,
    pub physical_cores: usize,
    pub logical_cores: usize,
    pub freq_mhz: f32,
}

/// Raw memory counters from `/proc/meminfo` (all in bytes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RawMem {
    pub total: u64,
    pub available: u64,
    pub free: u64,
    pub buffers: u64,
    pub cached: u64,
    pub swap_total: u64,
    pub swap_free: u64,
}

impl RawMem {
    pub(crate) fn used(self) -> u64 {
        self.total.saturating_sub(self.available)
    }

    pub(crate) fn swap_used(self) -> u64 {
        self.swap_total.saturating_sub(self.swap_free)
    }
}

/// Raw counters for one block device from `/proc/diskstats`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RawDisk {
    pub name: String,
    pub model: String,
    pub capacity_bytes: u64,
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub io_ms: u64,
}

/// Raw counters for one network interface from `/proc/net/dev`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RawNet {
    pub name: String,
    pub is_wireless: bool,
    pub up: bool,
    pub link_mbps: Option<u32>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

/// One GPU reading from `/sys/class/drm` or `nvidia-smi`.
#[derive(Clone, Debug, Default)]
pub(crate) struct RawGpu {
    pub id: String,
    pub name: String,
    pub util_pct: f32,
    pub vram_used: u64,
    pub vram_total: u64,
    pub temp_c: Option<f32>,
    pub power_w: Option<f32>,
    pub fan_pct: Option<f32>,
    pub clock_mhz: Option<f32>,
}

/// Raw per-process snapshot read from `/proc/<pid>/*`.
#[derive(Clone, Debug)]
pub(crate) struct RawProcess {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub cmdline: String,
    pub user: String,
    pub state: char,
    pub nice: i32,
    pub threads: u32,
    pub cpu_jiffies: u64,
    pub rss_bytes: u64,
    pub vsize_bytes: u64,
    pub io_read_bytes: u64,
    pub io_write_bytes: u64,
    pub is_kernel: bool,
}

/// A systemd service entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RawService {
    pub unit: String,
    pub scope: ServiceScope,
    pub active: String,
    pub sub: String,
    pub description: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ServiceScope {
    System,
    User,
}

/// Signals the user can send to a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Signal {
    Term,
    Kill,
    Stop,
    Cont,
}

impl Signal {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Signal::Term => "SIGTERM",
            Signal::Kill => "SIGKILL",
            Signal::Stop => "SIGSTOP",
            Signal::Cont => "SIGCONT",
        }
    }

    fn flag(self) -> &'static str {
        match self {
            Signal::Term => "TERM",
            Signal::Kill => "KILL",
            Signal::Stop => "STOP",
            Signal::Cont => "CONT",
        }
    }
}

/// Systemctl actions supported from the Services page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ServiceAction {
    Start,
    Stop,
    Restart,
}

impl ServiceAction {
    pub(crate) fn verb(self) -> &'static str {
        match self {
            ServiceAction::Start => "start",
            ServiceAction::Stop => "stop",
            ServiceAction::Restart => "restart",
        }
    }
}

pub(crate) fn read_cpu_stat() -> RawCpu {
    fs::read_to_string("/proc/stat")
        .map(|s| parse_proc_stat(&s))
        .unwrap_or_default()
}

pub(crate) fn parse_proc_stat(text: &str) -> RawCpu {
    let mut out = RawCpu::default();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(tag) = parts.next() else { continue };
        if tag == "cpu" {
            out.total = parse_cpu_line(parts);
        } else if tag.starts_with("cpu") && tag[3..].chars().all(|c| c.is_ascii_digit()) {
            out.cores.push(parse_cpu_line(parts));
        } else if tag == "ctxt" {
            out.context_switches = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        } else if tag == "procs_running" {
            out.procs_running = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        }
    }
    out
}

fn parse_cpu_line<'a>(parts: impl Iterator<Item = &'a str>) -> CpuTicks {
    let vals: Vec<u64> = parts.filter_map(|s| s.parse::<u64>().ok()).collect();
    let user = vals.first().copied().unwrap_or(0);
    let nice = vals.get(1).copied().unwrap_or(0);
    let system = vals.get(2).copied().unwrap_or(0);
    let idle = vals.get(3).copied().unwrap_or(0);
    let iowait = vals.get(4).copied().unwrap_or(0);
    let irq = vals.get(5).copied().unwrap_or(0);
    let softirq = vals.get(6).copied().unwrap_or(0);
    let steal = vals.get(7).copied().unwrap_or(0);
    let active = user + nice + system + irq + softirq + steal;
    let total = active + idle + iowait;
    CpuTicks { active, total }
}

pub(crate) fn read_cpu_meta() -> CpuMeta {
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let mut meta = parse_cpuinfo(&cpuinfo);
    if let Some(mhz) = read_scaling_freq_mhz() {
        meta.freq_mhz = mhz;
    }
    meta
}

pub(crate) fn parse_cpuinfo(text: &str) -> CpuMeta {
    let mut model = String::new();
    let mut logical = 0usize;
    let mut cores_per_socket = 0usize;
    let mut mhz_sum = 0.0_f64;
    let mut mhz_count = 0usize;
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        match key {
            "processor" => logical += 1,
            "model name" if model.is_empty() => model = val.to_string(),
            "cpu cores" if cores_per_socket == 0 => {
                cores_per_socket = val.parse().unwrap_or(0);
            }
            "cpu MHz" => {
                if let Ok(m) = val.parse::<f64>() {
                    mhz_sum += m;
                    mhz_count += 1;
                }
            }
            _ => {}
        }
    }
    if model.is_empty() {
        model = "CPU".into();
    }
    CpuMeta {
        model,
        physical_cores: if cores_per_socket > 0 {
            cores_per_socket
        } else {
            logical.max(1)
        },
        logical_cores: logical.max(1),
        freq_mhz: if mhz_count > 0 {
            (mhz_sum / mhz_count as f64) as f32
        } else {
            0.0
        },
    }
}

fn read_scaling_freq_mhz() -> Option<f32> {
    let dir = fs::read_dir("/sys/devices/system/cpu").ok()?;
    let mut sum_khz = 0.0_f64;
    let mut count = 0usize;
    for entry in dir.flatten() {
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if !s.starts_with("cpu") || !s[3..].chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let path = entry.path().join("cpufreq/scaling_cur_freq");
        if let Ok(raw) = fs::read_to_string(path)
            && let Ok(khz) = raw.trim().parse::<f64>()
        {
            sum_khz += khz;
            count += 1;
        }
    }
    (count > 0).then_some((sum_khz / count as f64 / 1000.0) as f32)
}

pub(crate) fn read_meminfo() -> RawMem {
    fs::read_to_string("/proc/meminfo")
        .map(|s| parse_meminfo(&s))
        .unwrap_or_default()
}

pub(crate) fn parse_meminfo(text: &str) -> RawMem {
    let mut m = RawMem::default();
    let mut sreclaimable = 0u64;
    for line in text.lines() {
        let Some((k, rest)) = line.split_once(':') else {
            continue;
        };
        let kib = rest
            .split_whitespace()
            .next()
            .and_then(|n| n.parse::<u64>().ok())
            .unwrap_or(0);
        let bytes = kib.saturating_mul(1024);
        match k.trim() {
            "MemTotal" => m.total = bytes,
            "MemAvailable" => m.available = bytes,
            "MemFree" => m.free = bytes,
            "Buffers" => m.buffers = bytes,
            "Cached" => m.cached = bytes,
            "SReclaimable" => sreclaimable = bytes,
            "SwapTotal" => m.swap_total = bytes,
            "SwapFree" => m.swap_free = bytes,
            _ => {}
        }
    }
    m.cached = m.cached.saturating_add(sreclaimable);
    if m.available == 0 && m.total > 0 {
        m.available = m.free.saturating_add(m.buffers).saturating_add(m.cached);
    }
    m
}

pub(crate) fn read_uptime_and_load() -> (u64, [f32; 3]) {
    let uptime = fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .map(|s| s as u64)
        .unwrap_or(0);
    let load = fs::read_to_string("/proc/loadavg")
        .map(|s| parse_loadavg(&s))
        .unwrap_or([0.0; 3]);
    (uptime, load)
}

pub(crate) fn parse_loadavg(text: &str) -> [f32; 3] {
    let mut it = text
        .split_whitespace()
        .filter_map(|s| s.parse::<f32>().ok());
    [
        it.next().unwrap_or(0.0),
        it.next().unwrap_or(0.0),
        it.next().unwrap_or(0.0),
    ]
}

pub(crate) fn read_disks() -> Vec<RawDisk> {
    let Ok(text) = fs::read_to_string("/proc/diskstats") else {
        return Vec::new();
    };
    let mut disks = parse_diskstats(&text);
    disks.retain(|d| {
        let block = Path::new("/sys/block").join(&d.name);
        block.exists()
    });
    for d in &mut disks {
        let base = Path::new("/sys/block").join(&d.name);
        d.model = fs::read_to_string(base.join("device/model"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        d.capacity_bytes = fs::read_to_string(base.join("size"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0)
            .saturating_mul(512);
    }
    disks
}

pub(crate) fn parse_diskstats(text: &str) -> Vec<RawDisk> {
    let mut out = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 13 {
            continue;
        }
        let name = parts[2];
        if !is_physical_disk_name(name) {
            continue;
        }
        let sectors_read: u64 = parts[5].parse().unwrap_or(0);
        let sectors_written: u64 = parts[9].parse().unwrap_or(0);
        let io_ms: u64 = parts[12].parse().unwrap_or(0);
        out.push(RawDisk {
            name: name.to_string(),
            model: String::new(),
            capacity_bytes: 0,
            read_bytes: sectors_read.saturating_mul(512),
            write_bytes: sectors_written.saturating_mul(512),
            io_ms,
        });
    }
    out
}

fn is_physical_disk_name(name: &str) -> bool {
    if name.starts_with("loop")
        || name.starts_with("ram")
        || name.starts_with("zram")
        || name.starts_with("dm-")
        || name.starts_with("sr")
    {
        return false;
    }
    if name.starts_with("nvme") {
        // Keep nvme0n1, skip partitions nvme0n1p1.
        return !name.contains('p');
    }
    if name.starts_with("mmcblk") {
        return !name.contains('p');
    }
    // Keep sda, vda, hda; skip sda1, vda2.
    !name.chars().last().is_some_and(|c| c.is_ascii_digit())
}

pub(crate) fn read_networks() -> Vec<RawNet> {
    let Ok(text) = fs::read_to_string("/proc/net/dev") else {
        return Vec::new();
    };
    let mut nets = parse_net_dev(&text);
    for net in &mut nets {
        let base = Path::new("/sys/class/net").join(&net.name);
        net.is_wireless = base.join("wireless").exists();
        net.up = fs::read_to_string(base.join("operstate"))
            .map(|s| s.trim() == "up")
            .unwrap_or(false);
        net.link_mbps = fs::read_to_string(base.join("speed"))
            .ok()
            .and_then(|s| s.trim().parse::<i32>().ok())
            .filter(|&v| v > 0)
            .map(|v| v as u32);
    }
    nets
}

pub(crate) fn parse_net_dev(text: &str) -> Vec<RawNet> {
    let mut out = Vec::new();
    for line in text.lines().skip(2) {
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        let name = iface.trim();
        if name.is_empty() || name == "lo" {
            continue;
        }
        let cols: Vec<u64> = rest
            .split_whitespace()
            .filter_map(|s| s.parse::<u64>().ok())
            .collect();
        if cols.len() < 9 {
            continue;
        }
        out.push(RawNet {
            name: name.to_string(),
            is_wireless: false,
            up: true,
            link_mbps: None,
            rx_bytes: cols[0],
            tx_bytes: cols[8],
        });
    }
    out
}

pub(crate) fn read_gpus() -> Vec<RawGpu> {
    let mut gpus = Vec::new();
    let mut has_nvidia = false;
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        let mut cards: Vec<String> = entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("card") && n[4..].chars().all(|c| c.is_ascii_digit()))
            .collect();
        cards.sort();
        for card in cards {
            let dev = Path::new("/sys/class/drm").join(&card).join("device");
            let vendor = fs::read_to_string(dev.join("vendor"))
                .map(|s| s.trim().to_lowercase())
                .unwrap_or_default();
            if vendor == "0x10de" {
                has_nvidia = true;
                continue;
            }
            let busy = fs::read_to_string(dev.join("gpu_busy_percent"))
                .ok()
                .and_then(|s| s.trim().parse::<f32>().ok());
            let vram_used = fs::read_to_string(dev.join("mem_info_vram_used"))
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            let vram_total = fs::read_to_string(dev.join("mem_info_vram_total"))
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            if busy.is_none() && vram_total == 0 {
                continue;
            }
            let (temp_c, power_w) = read_hwmon_temp_power(&dev.join("hwmon"));
            let label = match vendor.as_str() {
                "0x1002" => format!("AMD GPU ({card})"),
                "0x8086" => format!("Intel GPU ({card})"),
                _ => format!("GPU ({card})"),
            };
            gpus.push(RawGpu {
                id: card,
                name: label,
                util_pct: busy.unwrap_or(0.0).clamp(0.0, 100.0),
                vram_used,
                vram_total,
                temp_c,
                power_w,
                fan_pct: None,
                clock_mhz: None,
            });
        }
    }
    if has_nvidia {
        gpus.extend(read_nvidia_smi());
    }
    gpus
}

fn read_hwmon_temp_power(hwmon_dir: &Path) -> (Option<f32>, Option<f32>) {
    let Ok(entries) = fs::read_dir(hwmon_dir) else {
        return (None, None);
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let temp = fs::read_to_string(p.join("temp1_input"))
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .map(|mc| mc / 1000.0);
        let power = fs::read_to_string(p.join("power1_average"))
            .or_else(|_| fs::read_to_string(p.join("power1_input")))
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .map(|uw| uw / 1_000_000.0);
        if temp.is_some() || power.is_some() {
            return (temp, power);
        }
    }
    (None, None)
}

fn read_nvidia_smi() -> Vec<RawGpu> {
    let Ok(out) = Command::new("nvidia-smi")
        .args([
            "--query-gpu=index,name,utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw,fan.speed,clocks.current.graphics",
            "--format=csv,noheader,nounits",
        ])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    parse_nvidia_smi(&String::from_utf8_lossy(&out.stdout))
}

pub(crate) fn parse_nvidia_smi(text: &str) -> Vec<RawGpu> {
    let mut out = Vec::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split(',').map(str::trim).collect();
        if cols.len() < 7 {
            continue;
        }
        let util = cols[2].parse::<f32>().unwrap_or(0.0).clamp(0.0, 100.0);
        let vram_used_mib = cols[3].parse::<u64>().unwrap_or(0);
        let vram_total_mib = cols[4].parse::<u64>().unwrap_or(0);
        let temp = cols[5].parse::<f32>().ok();
        let power = cols[6].parse::<f32>().ok();
        let fan_pct = cols
            .get(7)
            .and_then(|s| s.parse::<f32>().ok())
            .map(|v| v.clamp(0.0, 100.0));
        let clock_mhz = cols.get(8).and_then(|s| s.parse::<f32>().ok());
        out.push(RawGpu {
            id: format!("nvidia{}", cols[0]),
            name: cols[1].to_string(),
            util_pct: util,
            vram_used: vram_used_mib * 1024 * 1024,
            vram_total: vram_total_mib * 1024 * 1024,
            temp_c: temp,
            power_w: power,
            fan_pct,
            clock_mhz,
        });
    }
    out
}

pub(crate) fn read_uid_map() -> HashMap<u32, String> {
    fs::read_to_string("/etc/passwd")
        .map(|s| parse_passwd(&s))
        .unwrap_or_default()
}

pub(crate) fn parse_passwd(text: &str) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let mut parts = line.split(':');
        let Some(name) = parts.next() else { continue };
        let _pw = parts.next();
        let Some(uid_s) = parts.next() else { continue };
        if let Ok(uid) = uid_s.parse::<u32>() {
            map.insert(uid, name.to_string());
        }
    }
    map
}

pub(crate) fn read_processes(users: &HashMap<u32, String>) -> Vec<RawProcess> {
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    let page_size: u64 = 4096;
    let mut procs = Vec::new();
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let Some(pid) = fname.to_string_lossy().parse::<u32>().ok() else {
            continue;
        };
        let dir = entry.path();
        let Ok(stat) = fs::read_to_string(dir.join("stat")) else {
            continue;
        };
        let Some(mut p) = parse_proc_pid_stat(pid, &stat, page_size) else {
            continue;
        };
        let cmd_raw = fs::read(dir.join("cmdline")).unwrap_or_default();
        if cmd_raw.is_empty() {
            p.is_kernel = true;
            p.cmdline = format!("[{}]", p.name);
        } else {
            p.cmdline = cmd_raw
                .split(|&b| b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).into_owned())
                .collect::<Vec<_>>()
                .join(" ");
        }
        if let Ok(status) = fs::read_to_string(dir.join("status"))
            && let Some(uid) = parse_status_uid(&status)
        {
            p.user = users.get(&uid).cloned().unwrap_or_else(|| uid.to_string());
        }
        if let Ok(io_text) = fs::read_to_string(dir.join("io")) {
            let (r, w) = parse_proc_io(&io_text);
            p.io_read_bytes = r;
            p.io_write_bytes = w;
        }
        procs.push(p);
    }
    procs
}

pub(crate) fn parse_proc_pid_stat(pid: u32, text: &str, page_size: u64) -> Option<RawProcess> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    if close <= open {
        return None;
    }
    let name = text[open + 1..close].to_string();
    let rest = text.get(close + 2..)?;
    let cols: Vec<&str> = rest.split_whitespace().collect();
    if cols.len() < 22 {
        return None;
    }
    let state = cols[0].chars().next().unwrap_or('?');
    let ppid = cols[1].parse::<u32>().unwrap_or(0);
    let utime = cols[11].parse::<u64>().unwrap_or(0);
    let stime = cols[12].parse::<u64>().unwrap_or(0);
    let nice = cols[16].parse::<i32>().unwrap_or(0);
    let threads = cols[17].parse::<u32>().unwrap_or(1);
    let vsize = cols[20].parse::<u64>().unwrap_or(0);
    let rss_pages = cols[21].parse::<i64>().unwrap_or(0).max(0) as u64;
    Some(RawProcess {
        pid,
        ppid,
        name,
        cmdline: String::new(),
        user: String::new(),
        state,
        nice,
        threads,
        cpu_jiffies: utime.saturating_add(stime),
        rss_bytes: rss_pages.saturating_mul(page_size),
        vsize_bytes: vsize,
        io_read_bytes: 0,
        io_write_bytes: 0,
        is_kernel: false,
    })
}

pub(crate) fn parse_status_uid(text: &str) -> Option<u32> {
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            return rest.split_whitespace().next()?.parse().ok();
        }
    }
    None
}

pub(crate) fn parse_proc_io(text: &str) -> (u64, u64) {
    let mut read_b = 0u64;
    let mut write_b = 0u64;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("read_bytes:") {
            read_b = rest.trim().parse().unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("write_bytes:") {
            write_b = rest.trim().parse().unwrap_or(0);
        }
    }
    (read_b, write_b)
}

pub(crate) fn read_services() -> Vec<RawService> {
    let mut all = Vec::new();
    for (scope, extra) in [
        (ServiceScope::User, Some("--user")),
        (ServiceScope::System, None),
    ] {
        let mut cmd = Command::new("systemctl");
        if let Some(flag) = extra {
            cmd.arg(flag);
        }
        cmd.args([
            "list-units",
            "--type=service",
            "--all",
            "--no-pager",
            "--no-legend",
            "--plain",
        ]);
        if let Ok(out) = cmd.output()
            && out.status.success()
        {
            all.extend(parse_systemctl_units(
                &String::from_utf8_lossy(&out.stdout),
                scope,
            ));
        }
    }
    all
}

pub(crate) fn parse_systemctl_units(text: &str, scope: ServiceScope) -> Vec<RawService> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(5, char::is_whitespace);
        let Some(unit) = parts.next() else { continue };
        let Some(_load) = parts.next().map(str::trim_start) else {
            continue;
        };
        // Re-split cleanly because columns are separated by variable spaces.
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.len() < 4 {
            continue;
        }
        let active = tokens[2].to_string();
        let sub = tokens[3].to_string();
        let description = if tokens.len() > 4 {
            tokens[4..].join(" ")
        } else {
            String::new()
        };
        out.push(RawService {
            unit: unit.to_string(),
            scope,
            active,
            sub,
            description,
        });
    }
    out
}

pub(crate) fn send_signal(pid: u32, signal: Signal) -> Result<(), String> {
    let out = Command::new("kill")
        .args(["-s", signal.flag(), &pid.to_string()])
        .output()
        .map_err(|e| format!("failed to run kill: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            format!("kill {} failed for PID {pid}", signal.name())
        } else {
            err
        })
    }
}

pub(crate) fn control_service(
    unit: &str,
    scope: ServiceScope,
    action: ServiceAction,
) -> Result<(), String> {
    let mut cmd = Command::new("systemctl");
    if scope == ServiceScope::User {
        cmd.arg("--user");
    }
    cmd.args([action.verb(), unit]);
    let out = cmd
        .output()
        .map_err(|e| format!("failed to run systemctl: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            format!("systemctl {} {unit} failed", action.verb())
        } else {
            err
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signals_end_a_process() {
        use std::os::unix::process::ExitStatusExt;
        for (signal, number) in [(Signal::Term, 15), (Signal::Kill, 9)] {
            let mut child = Command::new("sleep").arg("30").spawn().expect("sleep");
            let sent = send_signal(child.id(), signal);
            if sent.is_err() {
                let _ = child.kill();
            }
            let status = child.wait().expect("wait");
            assert_eq!(sent, Ok(()));
            assert_eq!(status.signal(), Some(number));
        }
    }

    #[test]
    fn parses_proc_stat_and_computes_cpu_percent() {
        let t1 = "cpu  100 0 50 850 0 0 0 0 0 0\ncpu0 50 0 25 425 0 0 0 0\ncpu1 50 0 25 425 0 0 0 0\nctxt 12345\nprocs_running 2\n";
        let t2 = "cpu  150 0 75 975 0 0 0 0 0 0\ncpu0 80 0 45 475 0 0 0 0\ncpu1 70 0 30 500 0 0 0 0\nctxt 13000\nprocs_running 3\n";
        let a = parse_proc_stat(t1);
        let b = parse_proc_stat(t2);
        assert_eq!(a.cores.len(), 2);
        assert_eq!(b.procs_running, 3);
        let pct = b.total.percent_since(a.total);
        // Active delta = 75, total delta = 200 -> 37.5%
        assert!((pct - 37.5).abs() < 0.01, "got {pct}");
    }

    #[test]
    fn parses_meminfo() {
        let sample = "MemTotal:       16384000 kB\nMemFree:         2000000 kB\nMemAvailable:    8192000 kB\nBuffers:          500000 kB\nCached:          4000000 kB\nSReclaimable:     500000 kB\nSwapTotal:       4096000 kB\nSwapFree:        3096000 kB\n";
        let m = parse_meminfo(sample);
        assert_eq!(m.total, 16_384_000 * 1024);
        assert_eq!(m.used(), 8_192_000 * 1024);
        assert_eq!(m.swap_used(), 1_000_000 * 1024);
        assert_eq!(m.cached, 4_500_000 * 1024);
    }

    #[test]
    fn parses_pid_stat_with_spaces_and_parens_in_comm() {
        let stat = "4210 (Web Content (1)) S 1000 4210 1000 0 -1 4194304 100 0 0 0 250 50 0 0 20 0 12 0 999 104857600 2560 18446744073709551615 0 0 0 0 0 0 0 0 0 0 0 0 17 1 0 0 0 0 0";
        let p = parse_proc_pid_stat(4210, stat, 4096).expect("valid stat");
        assert_eq!(p.name, "Web Content (1)");
        assert_eq!(p.state, 'S');
        assert_eq!(p.ppid, 1000);
        assert_eq!(p.cpu_jiffies, 300);
        assert_eq!(p.threads, 12);
        assert_eq!(p.rss_bytes, 2560 * 4096);
    }

    #[test]
    fn parses_diskstats_and_filters_partitions() {
        let text = "\
 259       0 nvme0n1 100 0 2000 50 200 0 4000 80 0 120 130 0 0 0 0
 259       1 nvme0n1p1 10 0 200 5 20 0 400 8 0 12 13 0 0 0 0
   7       0 loop0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0
   8       0 sda 50 0 1000 10 60 0 2000 20 0 30 30 0 0 0 0
   8       1 sda1 50 0 1000 10 60 0 2000 20 0 30 30 0 0 0 0
";
        let disks = parse_diskstats(text);
        let names: Vec<&str> = disks.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["nvme0n1", "sda"]);
        assert_eq!(disks[0].read_bytes, 2000 * 512);
        assert_eq!(disks[0].write_bytes, 4000 * 512);
    }

    #[test]
    fn parses_net_dev_skipping_loopback() {
        let text = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 1000 10 0 0 0 0 0 0 1000 10 0 0 0 0 0 0
wlan0: 50000 50 0 0 0 0 0 0 25000 25 0 0 0 0 0 0
";
        let nets = parse_net_dev(text);
        assert_eq!(nets.len(), 1);
        assert_eq!(nets[0].name, "wlan0");
        assert_eq!(nets[0].rx_bytes, 50_000);
        assert_eq!(nets[0].tx_bytes, 25_000);
    }

    #[test]
    fn parses_systemctl_units() {
        let text = "\
tess-strata.service  loaded active running Local AI model server
NetworkManager.service loaded failed failed Network Manager
";
        let units = parse_systemctl_units(text, ServiceScope::System);
        assert_eq!(units.len(), 2);
        assert_eq!(units[0].unit, "tess-strata.service");
        assert_eq!(units[0].active, "active");
        assert_eq!(units[0].description, "Local AI model server");
        assert_eq!(units[1].active, "failed");
    }

    #[test]
    fn parses_nvidia_smi_csv() {
        let text = "0, NVIDIA GeForce RTX 4080, 42, 3200, 16384, 54, 112.5\n";
        let gpus = parse_nvidia_smi(text);
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].name, "NVIDIA GeForce RTX 4080");
        assert!((gpus[0].util_pct - 42.0).abs() < 0.01);
        assert_eq!(gpus[0].vram_used, 3200 * 1024 * 1024);
        assert_eq!(gpus[0].temp_c, Some(54.0));
    }
}
