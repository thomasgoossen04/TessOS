# Task manager (`tess-tasks`)

`tess-tasks` is TessOS's built-in task manager and system monitor, installed on every system by
default and opened with `Ctrl+Shift+Esc` (or from the application launcher). It renders inside
`g1::uic::ornate` using the owner's active TessOS theme, icon set and window translucency
(`tess_ui::Appearance`).

## Views

- **Processes** (`--page processes`): live process list with search, filters (*Apps & user*, *All*,
  *Active*), sortable columns with total CPU/memory/disk readouts in the header, heat-tinted
  resource cells, a selected-process inspector bar, and *End task* (`SIGTERM`), *Force kill*
  (`SIGKILL` with confirmation) and *Suspend* / *Resume* (`SIGSTOP` / `SIGCONT`) controls.
- **Performance** (`--page performance`): split resource view with live mini-graphs for CPU,
  Memory, physical disks, network interfaces and GPUs, paired with a g1 area chart of the last 60
  samples that slides steadily between them, a CPU *Overall* / *Logical processors* per-core
  toggle, and hardware/utilization counters including CPU, drive and GPU temperatures. Pointing at
  a chart, or moving through it with the arrow keys, shows the values of a sample; the legend of
  the disk and network charts hides and shows a series.
- **Sensors** (`--page sensors`): hardware monitor showing live temperatures, fan speeds, power
  draw, clocks and voltages from `/sys/class/hwmon`, `/sys/class/powercap` (RAPL),
  `/sys/class/power_supply`, `/sys/class/thermal` and `nvidia-smi`. The most important readings
  (CPU, GPU, hottest drive and primary fan or battery) appear in summary cards at the top, followed
  by hardware groups ordered by priority (*CPU*, *GPU*, *Storage*, *Cooling & Fans*, *Memory*,
  *Power & Battery*, *Motherboard & Other*). Each row shows current, session min and session max
  with thermal color indicators, a °C / °F toggle, a *Reset min/max* button, search and category
  filters.
- **Services** (`--page services`): systemd user and system service units with search, scope and
  state filters, status badges, and *Start*, *Stop* and *Restart* controls.
- **Details** (`--page details`): full low-level process table including kernel threads, PID, user,
  state, nice value, thread count, CPU %, RSS and virtual memory.

## Telemetry and responsiveness

All `/proc`, `/sys`, `nvidia-smi` and `systemctl` reads run on a background worker thread so
rendering never blocks on I/O. The sidebar lets the owner switch between *Fast (0.5s)*,
*Normal (1s)*, *Slow (2s)* and *Paused*, or trigger an immediate refresh.

It starts at *Fast*, where the charts span 30 seconds; they span a minute at *Normal* and two at
*Slow*. A new value slides in over the time until the next one. For that the charts redraw
each time they have moved by half a pixel while the Performance page is open, at most about 60 times
a second: narrow graphs, such as the per-core ones, and slower updates take fewer frames. In a theme
without motion they redraw once per sample.

## Running outside TessOS

`tess-tasks` works on any Linux host; pass `--simulate` to preview realistic sample telemetry and
graphs without touching real processes or services.

`--theme <name>` (any of the 18 themes, in any case) and `--light` / `--dark` show another look than
the owner's, which then stays while the window is open:

```sh
cargo run -p tess-tasks -- --simulate --page performance --theme glass --light
```
