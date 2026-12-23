//! System telemetry snapshots, rolling 60-sample histories and simulated sample data.

use std::collections::{HashMap, VecDeque};
use std::time::Instant;

use crate::format;
use crate::sys::{
    self, CpuMeta, RawCpu, RawDisk, RawGpu, RawNet, RawProcess, RawService, ServiceScope,
};

/// Number of samples kept in each rolling performance history: the 60 a chart spans, its left end
/// and the one sliding in.
pub(crate) const HISTORY_LEN: usize = 62;

/// Fixed-length rolling ring buffer of float samples.
#[derive(Clone, Debug)]
pub(crate) struct Ring {
    data: VecDeque<f32>,
}

impl Ring {
    pub(crate) fn new() -> Ring {
        let mut data = VecDeque::with_capacity(HISTORY_LEN);
        for _ in 0..HISTORY_LEN {
            data.push_back(0.0);
        }
        Ring { data }
    }

    pub(crate) fn push(&mut self, value: f32) {
        if self.data.len() >= HISTORY_LEN {
            self.data.pop_front();
        }
        self.data.push_back(value);
    }

    pub(crate) fn as_vec(&self) -> Vec<f32> {
        self.data.iter().copied().collect()
    }
}

/// One process row ready for display in Processes or Details.
/// Display strings and lowercase search keys are precomputed on the worker thread.
#[derive(Clone, Debug)]
pub(crate) struct ProcessRow {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub name_lower: String,
    pub search_blob: String,
    pub cmdline: String,
    pub user: String,
    pub state: char,
    pub nice: i32,
    pub threads: u32,
    pub cpu_pct: f32,
    pub rss_bytes: u64,
    pub mem_pct: f32,
    pub vsize_bytes: u64,
    pub disk_bps: f64,
    pub is_kernel: bool,
    pub pid_text: String,
    pub nice_text: String,
    pub threads_text: String,
    pub cpu_text: String,
    pub mem_text: String,
    pub vsize_text: String,
    pub disk_text: String,
}

impl ProcessRow {
    pub(crate) fn state_label(&self) -> &'static str {
        match self.state {
            'R' => "Running",
            'S' => "Sleeping",
            'D' => "Disk wait",
            'Z' => "Zombie",
            'T' | 't' => "Suspended",
            'I' => "Idle",
            _ => "Other",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct CpuStats {
    pub model: String,
    pub physical_cores: usize,
    pub logical_cores: usize,
    pub freq_mhz: f32,
    pub total_pct: f32,
    pub per_core_pct: Vec<f32>,
    pub history: Vec<f32>,
    pub per_core_history: Vec<Vec<f32>>,
    pub procs_running: u32,
    pub context_switches_per_sec: u64,
    pub load_avg: [f32; 3],
    pub uptime_secs: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct MemStats {
    pub total: u64,
    pub used: u64,
    pub available: u64,
    pub cached: u64,
    pub buffers: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub pct: f32,
    pub history: Vec<f32>,
}

#[derive(Clone, Debug)]
pub(crate) struct DiskStats {
    pub name: String,
    pub model: String,
    pub capacity_bytes: u64,
    pub read_bps: f64,
    pub write_bps: f64,
    pub active_pct: f32,
    pub read_history: Vec<f32>,
    pub write_history: Vec<f32>,
    pub active_history: Vec<f32>,
}

#[derive(Clone, Debug)]
pub(crate) struct NetStats {
    pub name: String,
    pub is_wireless: bool,
    pub up: bool,
    pub link_mbps: Option<u32>,
    pub rx_bps: f64,
    pub tx_bps: f64,
    pub rx_history: Vec<f32>,
    pub tx_history: Vec<f32>,
}

#[derive(Clone, Debug)]
pub(crate) struct GpuStats {
    pub id: String,
    pub name: String,
    pub util_pct: f32,
    pub vram_used: u64,
    pub vram_total: u64,
    pub temp_c: Option<f32>,
    pub power_w: Option<f32>,
    pub history: Vec<f32>,
}

/// Complete telemetry snapshot delivered to the UI thread on each tick.
#[derive(Clone, Debug)]
pub(crate) struct Snapshot {
    pub generation: u64,
    pub current_user: String,
    pub total_processes: usize,
    pub total_threads: u64,
    pub cpu: CpuStats,
    pub mem: MemStats,
    pub disks: Vec<DiskStats>,
    pub nets: Vec<NetStats>,
    pub gpus: Vec<GpuStats>,
    pub processes: Vec<ProcessRow>,
}

/// Stateful sampler that turns consecutive `/proc` and `/sys` reads into rates and histories.
pub(crate) struct Sampler {
    simulate: bool,
    generation: u64,
    current_user: String,
    uid_map: HashMap<u32, String>,
    cpu_meta: CpuMeta,
    last_time: Option<Instant>,
    prev_cpu: Option<RawCpu>,
    prev_disks: HashMap<String, RawDisk>,
    prev_nets: HashMap<String, RawNet>,
    prev_procs: HashMap<u32, (u64, u64)>,
    cpu_ring: Ring,
    core_rings: Vec<Ring>,
    mem_ring: Ring,
    disk_rings: HashMap<String, (Ring, Ring, Ring)>,
    net_rings: HashMap<String, (Ring, Ring)>,
    gpu_rings: HashMap<String, Ring>,
}

impl Sampler {
    pub(crate) fn new(simulate: bool) -> Sampler {
        let current_user = if simulate {
            "alex".into()
        } else {
            std::env::var("USER").unwrap_or_else(|_| "user".into())
        };
        let uid_map = if simulate {
            HashMap::new()
        } else {
            sys::read_uid_map()
        };
        let cpu_meta = if simulate {
            CpuMeta {
                model: "AMD Ryzen 7 7840U w/ Radeon 780M".into(),
                physical_cores: 8,
                logical_cores: 16,
                freq_mhz: 3650.0,
            }
        } else {
            sys::read_cpu_meta()
        };
        let core_rings = (0..cpu_meta.logical_cores).map(|_| Ring::new()).collect();
        let mut sampler = Sampler {
            simulate,
            generation: 0,
            current_user,
            uid_map,
            cpu_meta,
            last_time: None,
            prev_cpu: None,
            prev_disks: HashMap::new(),
            prev_nets: HashMap::new(),
            prev_procs: HashMap::new(),
            cpu_ring: Ring::new(),
            core_rings,
            mem_ring: Ring::new(),
            disk_rings: HashMap::new(),
            net_rings: HashMap::new(),
            gpu_rings: HashMap::new(),
        };
        if simulate {
            // Seed a realistic initial history so the graphs look alive on frame 1.
            for _ in 0..HISTORY_LEN / 2 {
                let _ = sampler.sample_simulated();
            }
        }
        sampler
    }

    pub(crate) fn sample(&mut self) -> Snapshot {
        if self.simulate {
            return self.sample_simulated();
        }
        self.sample_live()
    }

    fn sample_live(&mut self) -> Snapshot {
        self.generation += 1;
        let now = Instant::now();
        let dt = self
            .last_time
            .map(|t| now.duration_since(t).as_secs_f64().max(0.05))
            .unwrap_or(1.0);
        self.last_time = Some(now);

        let raw_cpu = sys::read_cpu_stat();
        let raw_mem = sys::read_meminfo();
        let (uptime_secs, load_avg) = sys::read_uptime_and_load();
        let raw_disks = sys::read_disks();
        let raw_nets = sys::read_networks();
        let raw_gpus = sys::read_gpus();
        let raw_procs = sys::read_processes(&self.uid_map);

        // Refresh CPU frequency occasionally without reparsing cpuinfo every tick.
        if self.generation.is_multiple_of(3) {
            self.cpu_meta = sys::read_cpu_meta();
        }

        let (total_pct, per_core_pct, ctxt_rate, total_jiffies_delta) =
            if let Some(prev) = &self.prev_cpu {
                let total = raw_cpu.total.percent_since(prev.total);
                let cores: Vec<f32> = raw_cpu
                    .cores
                    .iter()
                    .enumerate()
                    .map(|(i, c)| {
                        prev.cores
                            .get(i)
                            .map(|p| c.percent_since(*p))
                            .unwrap_or(0.0)
                    })
                    .collect();
                let ctxt = (raw_cpu
                    .context_switches
                    .saturating_sub(prev.context_switches) as f64
                    / dt) as u64;
                let dj = raw_cpu.total.total.saturating_sub(prev.total.total);
                (total, cores, ctxt, dj)
            } else {
                let cores = vec![0.0; raw_cpu.cores.len().max(self.cpu_meta.logical_cores)];
                (0.0, cores, 0, 0)
            };

        self.cpu_ring.push(total_pct);
        if self.core_rings.len() != per_core_pct.len() {
            self.core_rings = (0..per_core_pct.len()).map(|_| Ring::new()).collect();
        }
        for (ring, &pct) in self.core_rings.iter_mut().zip(&per_core_pct) {
            ring.push(pct);
        }
        self.prev_cpu = Some(raw_cpu.clone());

        let mem_pct = if raw_mem.total > 0 {
            (raw_mem.used() as f64 / raw_mem.total as f64 * 100.0) as f32
        } else {
            0.0
        };
        self.mem_ring.push(mem_pct);

        let disks = self.update_disks(raw_disks, dt);
        let nets = self.update_nets(raw_nets, dt);
        let gpus = self.update_gpus(raw_gpus);

        let processes = self.update_processes(raw_procs, total_jiffies_delta, raw_mem.total, dt);
        let total_processes = processes.len();
        let total_threads: u64 = processes.iter().map(|p| p.threads as u64).sum();

        Snapshot {
            generation: self.generation,
            current_user: self.current_user.clone(),
            total_processes,
            total_threads,
            cpu: CpuStats {
                model: self.cpu_meta.model.clone(),
                physical_cores: self.cpu_meta.physical_cores,
                logical_cores: self.cpu_meta.logical_cores.max(per_core_pct.len()),
                freq_mhz: self.cpu_meta.freq_mhz,
                total_pct,
                per_core_pct,
                history: self.cpu_ring.as_vec(),
                per_core_history: self.core_rings.iter().map(Ring::as_vec).collect(),
                procs_running: raw_cpu.procs_running,
                context_switches_per_sec: ctxt_rate,
                load_avg,
                uptime_secs,
            },
            mem: MemStats {
                total: raw_mem.total,
                used: raw_mem.used(),
                available: raw_mem.available,
                cached: raw_mem.cached,
                buffers: raw_mem.buffers,
                swap_total: raw_mem.swap_total,
                swap_used: raw_mem.swap_used(),
                pct: mem_pct,
                history: self.mem_ring.as_vec(),
            },
            disks,
            nets,
            gpus,
            processes,
        }
    }

    fn update_disks(&mut self, raw_disks: Vec<RawDisk>, dt: f64) -> Vec<DiskStats> {
        let mut out = Vec::with_capacity(raw_disks.len());
        for d in raw_disks {
            let (read_bps, write_bps, active_pct) = if let Some(prev) = self.prev_disks.get(&d.name)
            {
                let rb = d.read_bytes.saturating_sub(prev.read_bytes) as f64 / dt;
                let wb = d.write_bytes.saturating_sub(prev.write_bytes) as f64 / dt;
                let act = ((d.io_ms.saturating_sub(prev.io_ms) as f64 / (dt * 1000.0)) * 100.0)
                    .clamp(0.0, 100.0) as f32;
                (rb, wb, act)
            } else {
                (0.0, 0.0, 0.0)
            };
            let entry = self
                .disk_rings
                .entry(d.name.clone())
                .or_insert_with(|| (Ring::new(), Ring::new(), Ring::new()));
            entry.0.push((read_bps / (1024.0 * 1024.0)) as f32);
            entry.1.push((write_bps / (1024.0 * 1024.0)) as f32);
            entry.2.push(active_pct);
            out.push(DiskStats {
                name: d.name.clone(),
                model: d.model.clone(),
                capacity_bytes: d.capacity_bytes,
                read_bps,
                write_bps,
                active_pct,
                read_history: entry.0.as_vec(),
                write_history: entry.1.as_vec(),
                active_history: entry.2.as_vec(),
            });
            self.prev_disks.insert(d.name.clone(), d);
        }
        out
    }

    fn update_nets(&mut self, raw_nets: Vec<RawNet>, dt: f64) -> Vec<NetStats> {
        let mut out = Vec::with_capacity(raw_nets.len());
        for n in raw_nets {
            let (rx_bps, tx_bps) = if let Some(prev) = self.prev_nets.get(&n.name) {
                (
                    n.rx_bytes.saturating_sub(prev.rx_bytes) as f64 / dt,
                    n.tx_bytes.saturating_sub(prev.tx_bytes) as f64 / dt,
                )
            } else {
                (0.0, 0.0)
            };
            let entry = self
                .net_rings
                .entry(n.name.clone())
                .or_insert_with(|| (Ring::new(), Ring::new()));
            // Store in KB/s for chart scaling.
            entry.0.push((rx_bps / 1024.0) as f32);
            entry.1.push((tx_bps / 1024.0) as f32);
            out.push(NetStats {
                name: n.name.clone(),
                is_wireless: n.is_wireless,
                up: n.up,
                link_mbps: n.link_mbps,
                rx_bps,
                tx_bps,
                rx_history: entry.0.as_vec(),
                tx_history: entry.1.as_vec(),
            });
            self.prev_nets.insert(n.name.clone(), n);
        }
        out
    }

    fn update_gpus(&mut self, raw_gpus: Vec<RawGpu>) -> Vec<GpuStats> {
        let mut out = Vec::with_capacity(raw_gpus.len());
        for g in raw_gpus {
            let ring = self.gpu_rings.entry(g.id.clone()).or_insert_with(Ring::new);
            ring.push(g.util_pct);
            out.push(GpuStats {
                id: g.id,
                name: g.name,
                util_pct: g.util_pct,
                vram_used: g.vram_used,
                vram_total: g.vram_total,
                temp_c: g.temp_c,
                power_w: g.power_w,
                history: ring.as_vec(),
            });
        }
        out
    }

    fn update_processes(
        &mut self,
        raw_procs: Vec<RawProcess>,
        total_jiffies_delta: u64,
        mem_total: u64,
        dt: f64,
    ) -> Vec<ProcessRow> {
        let mut next_prev = HashMap::with_capacity(raw_procs.len());
        let mut rows = Vec::with_capacity(raw_procs.len());
        for p in raw_procs {
            let io_total = p.io_read_bytes.saturating_add(p.io_write_bytes);
            let (cpu_pct, disk_bps) = if let Some(&(prev_j, prev_io)) = self.prev_procs.get(&p.pid)
            {
                let cpu = if total_jiffies_delta > 0 {
                    let dj = p.cpu_jiffies.saturating_sub(prev_j);
                    ((dj as f64 / total_jiffies_delta as f64) * 100.0).clamp(0.0, 100.0) as f32
                } else {
                    0.0
                };
                let dio = io_total.saturating_sub(prev_io) as f64 / dt;
                (cpu, dio)
            } else {
                (0.0, 0.0)
            };
            next_prev.insert(p.pid, (p.cpu_jiffies, io_total));
            let mem_pct = if mem_total > 0 {
                (p.rss_bytes as f64 / mem_total as f64 * 100.0) as f32
            } else {
                0.0
            };
            let name_lower = p.name.to_lowercase();
            let search_blob = format!(
                "{} {} {} {}",
                name_lower,
                p.cmdline.to_lowercase(),
                p.user.to_lowercase(),
                p.pid
            );
            rows.push(ProcessRow {
                pid: p.pid,
                ppid: p.ppid,
                name: p.name,
                name_lower,
                search_blob,
                cmdline: p.cmdline,
                user: p.user,
                state: p.state,
                nice: p.nice,
                threads: p.threads,
                cpu_pct,
                rss_bytes: p.rss_bytes,
                mem_pct,
                vsize_bytes: p.vsize_bytes,
                disk_bps,
                is_kernel: p.is_kernel,
                pid_text: p.pid.to_string(),
                nice_text: p.nice.to_string(),
                threads_text: p.threads.to_string(),
                cpu_text: format::percent(cpu_pct),
                mem_text: format::mem_compact(p.rss_bytes),
                vsize_text: format::mem_compact(p.vsize_bytes),
                disk_text: format::bytes_per_sec(disk_bps),
            });
        }
        self.prev_procs = next_prev;
        rows
    }

    fn sample_simulated(&mut self) -> Snapshot {
        self.generation += 1;
        let t = self.generation as f32 * 0.35;
        let cpu_pct = (24.0 + (t * 0.9).sin() * 11.0 + (t * 2.1).cos() * 6.0).clamp(4.0, 96.0);
        let cores = 16;
        let per_core: Vec<f32> = (0..cores)
            .map(|i| {
                let phase = i as f32 * 0.65;
                (cpu_pct + (t * 1.1 + phase).sin() * 18.0).clamp(2.0, 99.0)
            })
            .collect();
        self.cpu_ring.push(cpu_pct);
        if self.core_rings.len() != cores {
            self.core_rings = (0..cores).map(|_| Ring::new()).collect();
        }
        for (r, &v) in self.core_rings.iter_mut().zip(&per_core) {
            r.push(v);
        }

        let mem_total: u64 = 32 * 1024 * 1024 * 1024;
        let mem_pct = (44.0 + (t * 0.25).sin() * 4.5).clamp(25.0, 85.0);
        let mem_used = ((mem_total as f64) * (mem_pct as f64 / 100.0)) as u64;
        self.mem_ring.push(mem_pct);

        let d_read = (14.0 + (t * 1.4).sin().abs() * 48.0) as f64 * 1024.0 * 1024.0;
        let d_write = (6.0 + (t * 0.8).cos().abs() * 22.0) as f64 * 1024.0 * 1024.0;
        let d_act = (12.0 + (t * 1.2).sin().abs() * 35.0).clamp(1.0, 100.0);
        let disk_e = self
            .disk_rings
            .entry("nvme0n1".into())
            .or_insert_with(|| (Ring::new(), Ring::new(), Ring::new()));
        disk_e.0.push((d_read / (1024.0 * 1024.0)) as f32);
        disk_e.1.push((d_write / (1024.0 * 1024.0)) as f32);
        disk_e.2.push(d_act);

        let rx = (420.0 + (t * 1.3).sin().abs() * 1850.0) as f64 * 1024.0;
        let tx = (110.0 + (t * 0.7).cos().abs() * 420.0) as f64 * 1024.0;
        let net_e = self
            .net_rings
            .entry("wlan0".into())
            .or_insert_with(|| (Ring::new(), Ring::new()));
        net_e.0.push((rx / 1024.0) as f32);
        net_e.1.push((tx / 1024.0) as f32);

        let gpu_pct = (31.0 + (t * 0.6).sin() * 19.0).clamp(3.0, 95.0);
        let gpu_r = self
            .gpu_rings
            .entry("card0".into())
            .or_insert_with(Ring::new);
        gpu_r.push(gpu_pct);

        let gib = 1024 * 1024 * 1024_u64;
        let mib = 1024 * 1024_u64;
        let wobble = (t * 1.1).sin();
        let processes = vec![
            sim_proc(
                1842,
                1,
                "firefox",
                "/usr/lib/firefox/firefox --wayland",
                "alex",
                'R',
                48,
                (11.4 + wobble * 3.5).max(1.0),
                2450 * mib,
                mem_total,
                4.2 * mib as f64,
                false,
            ),
            sim_proc(
                2104,
                1,
                "tess-strata",
                "/usr/bin/tess-strata serve --port 11435",
                "alex",
                'S',
                16,
                (6.2 + wobble * 2.0).max(0.4),
                5200 * mib,
                mem_total,
                0.0,
                false,
            ),
            sim_proc(
                1120,
                1,
                "Hyprland",
                "/usr/bin/Hyprland",
                "alex",
                'R',
                9,
                (3.8 + wobble * 1.2).max(0.5),
                410 * mib,
                mem_total,
                0.0,
                false,
            ),
            sim_proc(
                3310,
                1842,
                "rust-analyzer",
                "rust-analyzer --stdio",
                "alex",
                'R',
                24,
                (4.5 - wobble * 1.8).max(0.2),
                1820 * mib,
                mem_total,
                12.5 * mib as f64,
                false,
            ),
            sim_proc(
                1450,
                1120,
                "tess-shell",
                "/usr/bin/tess-shell",
                "alex",
                'S',
                6,
                0.8,
                84 * mib,
                mem_total,
                0.0,
                false,
            ),
            sim_proc(
                1488,
                1450,
                "tess-bar",
                "/usr/bin/tess-bar",
                "alex",
                'S',
                4,
                0.5,
                62 * mib,
                mem_total,
                0.0,
                false,
            ),
            sim_proc(
                2640,
                1120,
                "ghostty",
                "/usr/bin/ghostty",
                "alex",
                'S',
                8,
                0.6,
                138 * mib,
                mem_total,
                0.0,
                false,
            ),
            sim_proc(
                980,
                1,
                "pipewire",
                "/usr/bin/pipewire",
                "alex",
                'S',
                3,
                0.4,
                32 * mib,
                mem_total,
                0.0,
                false,
            ),
            sim_proc(
                1,
                0,
                "systemd",
                "/sbin/init",
                "root",
                'S',
                1,
                0.1,
                16 * mib,
                mem_total,
                0.0,
                false,
            ),
            sim_proc(
                412,
                1,
                "systemd-journald",
                "/usr/lib/systemd/systemd-journald",
                "root",
                'S',
                1,
                0.1,
                58 * mib,
                mem_total,
                128.0 * 1024.0,
                false,
            ),
            sim_proc(
                2,
                0,
                "kthreadd",
                "[kthreadd]",
                "root",
                'S',
                1,
                0.0,
                0,
                mem_total,
                0.0,
                true,
            ),
        ];
        let total_threads: u64 = processes.iter().map(|p| p.threads as u64).sum();

        Snapshot {
            generation: self.generation,
            current_user: self.current_user.clone(),
            total_processes: processes.len(),
            total_threads,
            cpu: CpuStats {
                model: self.cpu_meta.model.clone(),
                physical_cores: 8,
                logical_cores: 16,
                freq_mhz: 3450.0 + wobble * 420.0,
                total_pct: cpu_pct,
                per_core_pct: per_core,
                history: self.cpu_ring.as_vec(),
                per_core_history: self.core_rings.iter().map(Ring::as_vec).collect(),
                procs_running: 3,
                context_switches_per_sec: 48_200,
                load_avg: [1.42, 1.18, 0.95],
                uptime_secs: 14_520 + self.generation,
            },
            mem: MemStats {
                total: mem_total,
                used: mem_used,
                available: mem_total - mem_used,
                cached: 7 * gib,
                buffers: 512 * mib,
                swap_total: 8 * gib,
                swap_used: 384 * mib,
                pct: mem_pct,
                history: self.mem_ring.as_vec(),
            },
            disks: vec![DiskStats {
                name: "nvme0n1".into(),
                model: "Samsung 990 PRO 1TB".into(),
                capacity_bytes: 1000 * gib,
                read_bps: d_read,
                write_bps: d_write,
                active_pct: d_act,
                read_history: disk_e.0.as_vec(),
                write_history: disk_e.1.as_vec(),
                active_history: disk_e.2.as_vec(),
            }],
            nets: vec![NetStats {
                name: "wlan0".into(),
                is_wireless: true,
                up: true,
                link_mbps: Some(1200),
                rx_bps: rx,
                tx_bps: tx,
                rx_history: net_e.0.as_vec(),
                tx_history: net_e.1.as_vec(),
            }],
            gpus: vec![GpuStats {
                id: "card0".into(),
                name: "AMD Radeon 780M Graphics".into(),
                util_pct: gpu_pct,
                vram_used: 2680 * mib,
                vram_total: 8192 * mib,
                temp_c: Some(52.0 + wobble * 3.0),
                power_w: Some(18.4 + wobble * 4.2),
                history: gpu_r.as_vec(),
            }],
            processes,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn sim_proc(
    pid: u32,
    ppid: u32,
    name: &str,
    cmdline: &str,
    user: &str,
    state: char,
    threads: u32,
    cpu_pct: f32,
    rss_bytes: u64,
    mem_total: u64,
    disk_bps: f64,
    is_kernel: bool,
) -> ProcessRow {
    let vsize_bytes = rss_bytes.saturating_mul(3);
    let name_lower = name.to_lowercase();
    let search_blob = format!(
        "{} {} {} {}",
        name_lower,
        cmdline.to_lowercase(),
        user.to_lowercase(),
        pid
    );
    ProcessRow {
        pid,
        ppid,
        name: name.into(),
        name_lower,
        search_blob,
        cmdline: cmdline.into(),
        user: user.into(),
        state,
        nice: 0,
        threads,
        cpu_pct,
        rss_bytes,
        mem_pct: (rss_bytes as f64 / mem_total as f64 * 100.0) as f32,
        vsize_bytes,
        disk_bps,
        is_kernel,
        pid_text: pid.to_string(),
        nice_text: "0".into(),
        threads_text: threads.to_string(),
        cpu_text: format::percent(cpu_pct),
        mem_text: format::mem_compact(rss_bytes),
        vsize_text: format::mem_compact(vsize_bytes),
        disk_text: format::bytes_per_sec(disk_bps),
    }
}

pub(crate) fn simulated_services() -> Vec<RawService> {
    vec![
        RawService {
            unit: "tess-strata.service".into(),
            scope: ServiceScope::User,
            active: "active".into(),
            sub: "running".into(),
            description: "Local AI model server".into(),
        },
        RawService {
            unit: "tess-shell.service".into(),
            scope: ServiceScope::User,
            active: "active".into(),
            sub: "running".into(),
            description: "TessOS desktop widget host".into(),
        },
        RawService {
            unit: "pipewire.service".into(),
            scope: ServiceScope::User,
            active: "active".into(),
            sub: "running".into(),
            description: "PipeWire Multimedia Service".into(),
        },
        RawService {
            unit: "greetd.service".into(),
            scope: ServiceScope::System,
            active: "active".into(),
            sub: "running".into(),
            description: "Greeter daemon".into(),
        },
        RawService {
            unit: "iwd.service".into(),
            scope: ServiceScope::System,
            active: "active".into(),
            sub: "running".into(),
            description: "Wireless service".into(),
        },
        RawService {
            unit: "tess-models.service".into(),
            scope: ServiceScope::System,
            active: "active".into(),
            sub: "running".into(),
            description: "TessOS shared AI model store".into(),
        },
        RawService {
            unit: "snapper-cleanup.timer".into(),
            scope: ServiceScope::System,
            active: "active".into(),
            sub: "waiting".into(),
            description: "Daily cleanup of snapper snapshots".into(),
        },
        RawService {
            unit: "bluetooth.service".into(),
            scope: ServiceScope::System,
            active: "inactive".into(),
            sub: "dead".into(),
            description: "Bluetooth service".into(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulated_sampler_produces_full_snapshot_and_advances() {
        let mut sampler = Sampler::new(true);
        let a = sampler.sample();
        let b = sampler.sample();
        assert_eq!(b.generation, a.generation + 1);
        assert_eq!(a.cpu.history.len(), HISTORY_LEN);
        assert_eq!(a.cpu.per_core_pct.len(), 16);
        assert!(!a.processes.is_empty());
        assert!(!a.disks.is_empty());
        assert!(!a.nets.is_empty());
        assert!(!a.gpus.is_empty());
    }

    #[test]
    fn ring_keeps_fixed_capacity() {
        let mut r = Ring::new();
        for i in 0..100 {
            r.push(i as f32);
        }
        let v = r.as_vec();
        assert_eq!(v.len(), HISTORY_LEN);
        assert_eq!(v.last().copied(), Some(99.0));
    }
}
