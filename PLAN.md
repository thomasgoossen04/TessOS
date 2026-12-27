# TessOS plan

The rolling queue of work. The top of Queue is next. Finished items are removed and new ones are
added in the same commit as the work (`.agents/skills/planning/SKILL.md`). How things are designed
is in `docs/architecture.md`.

## Queue

### Keep each monitor's OLED protection when its connector changes
`oled.conf` and what follows from it (Hypridle, the title bars, the window rules) name monitors by
connector, which can change with each start on a computer with two graphics cards. An OLED monitor then
loses its protection, or another monitor gets it. The sections of `wallpaper.conf` and `monitor` in
`shell.conf` have the same problem.
- **Done when:** after a restart that swaps the connector names, each monitor has its own protection,
  wallpaper and widgets, and files that name connectors still work.

### Run the TessOS desktop on Tess Compositor
An experimental Rust compositor (`tess-compositor`) on Smithay, so owners can try a more integrated
desktop while Hyprland stays the stable default. It reads Hyprland's Lua config and answers its IPC,
so both sessions share themes, display settings, shortcuts and layouts, and no app needs to know.
Start from `crates/compositor/next-steps.md`, and delete that file when this is done.
- **Done when:** in the VM, a session on it shows the bar, the widgets and windows in the floating,
  tiling and scrolling layouts, with the owner's theme, shortcuts and display settings; the screen
  locks; and X11 programs open.

### Switch between Hyprland and Tess Compositor from Settings
- **Done when:** in the VM, Settings warns that apps will close and lets the owner cancel or switch
  either way by restarting the graphical session without rebooting. If Tess Compositor fails to
  start, the greeter offers Hyprland without a restart loop, including after automatic login.
- **Needs:** the desktop on Tess Compositor.

### Reopen apps after switching compositors
- **Done when:** in the VM, supported apps that were open before a switch are open after it, on their
  workspaces.
- **Needs:** switching from Settings.

### Compare Tess Compositor with Hyprland
- **Done when:** the docs hold idle memory (PSS) and frame times of both under the same workload in
  the VM, with the script that measures them.
- **Needs:** the desktop on Tess Compositor.

### Notice every closed connection on macOS
In about 1 of 200 runs on a Mac, the test `large_messages_go_through_and_oversized_ones_are_refused` of
`g1-ipc` hangs: one side called `close`, and the reader of the other side stays in `recvmsg`. No descriptors
are involved. Two threads may shut the same socket down at once: `close`, and the reader that it wakes.
- **Done when:** that test passes 2000 times in a row on a Mac.

### Refresh the package list before `tess` and the agent install
`tess`, when it puts back an app's own package, and `tess-agent` run `pacman -S` with the list that is
there, so a TessOS package that was rebuilt under the same version fails its checksum.
- **Done when:** both install through what `tess_plugins::fresh` does, and the agent still shows the
  owner a command they can read.

### Count only the chosen Strata model in its download's progress
`tess_strata::status` counts every file in Strata's folder, so with another Strata model on the disk the
AI page starts part way, or says *Loading* during a download. Strata's builds of one family can share a
folder, so the folder alone doesn't tell them apart.
- **Done when:** in the VM, choosing a second Strata model shows its download from the start.

### Try an agent on Windows
`tess-code add-device` sets up a Windows computer and commands run there in the desktop session. No agent
was started there, and only PowerShell was tried as the shell of its SSH server.
- **Done when:** an agent works on a Windows computer, and one whose SSH server uses `cmd` can be added.

### Let the dedicated card of a laptop sleep
A card that stays awake empties the battery whatever [`tess-gpu`](docs/gpu/index.md) puts on it.
NVIDIA's cards older than the RTX 30 series need a module option and udev rules to sleep, and the
System Monitor and About run `nvidia-smi`, which wakes one.
- **Done when:** on a laptop with an NVIDIA card, `tess-gpu` shows it asleep on an idle desktop, also
  with System Monitor and Settings open.

### Control the fans of newer AMD cards and ThinkPads
The [Fans page](docs/settings/fans.md) sets fans through `pwm` files. Radeon cards from the RX 7000 series
take a curve in `gpu_od/fan_ctrl/fan_curve` instead, and `thinkpad_acpi` refuses speeds unless it is
loaded with `fan_control=1`.
- **Done when:** on such a card and such a laptop, a curve on the Fans page changes the fan's speed, and
  turning fan control off gives it back.

### Restart into Windows with every boot loader
The power menu has [Boot Windows](docs/bar/index.md#power) only where systemd-boot found a Windows on its
own EFI partition. GRUB doesn't tell what is in its menu, and a Windows with an EFI partition on its own
disk is only in the firmware's menu, whose next start (`BootNext`) takes root to set.
- **Done when:** in the VM with a second disk that has a Windows boot loader, Boot Windows starts it from
  a TessOS with GRUB, and from one with systemd-boot.

## Blocked

### Publish the first release from GitHub
The [workflows](docs/repo/releasing.md) need keys and environments that only the human can make.
- Follow "Setting it up" in `docs/repo/releasing.md`, push, and run Nightly and then Release.
- **Done when:** the ISO creator from the release makes both ISOs, and a system installed from each
  updates from its channel with `sudo pacman -Syu`.

## Later

- Share the bar, dock and popups through the `tess-bar` library so the desktop simulator renders
  the same controls as the installed desktop.
- Add `claude -p`, `agy -p`, Codex and hosted OpenAI-compatible endpoints to `tess-agent` under
  the same snapshot and approval rules. Add sign-in and owner-only API key storage to the wizard
  and redact secrets before sending data to cloud providers. After reboot, verify "install htop"
  through two providers in the VM.
- Theme popular apps through their own theme files: VS Code, Zed, btop, Obsidian and
  Chromium's color policy. Colors only, a theme the owner chose wins, and each has a switch in Settings.
- Add standalone apps for viewing images, reading text files and doing calculations.
- Add desktop widgets for the calendar, weather, media playback, system stats and sticky notes.
- Search Pexels for video wallpapers from Settings, with the owner's own free key. Its API terms rule
  out wallpaper apps, so it needs Pexels' written approval for an operating system's picker first.
- Show the Epic, GOG and Amazon games an owner has in `tess-proton`, and install them from there.
- `tess fix`: the AI from a TTY when the graphical session is broken. See [`g1-tui`](docs/g1-wishlist.md#g1-tui).
- A safe-mode boot entry that starts a clean session.
- Exporting the system (packages, configs, notes) to reproduce it on another machine.
- Printing: CUPS, finding printers on the network and a Settings page.
- Installing beside another system or in free space instead of on a whole disk.
- Support hibernation.
- Automated install tests in QEMU for full, partial and no encryption. Cover normal and snapshot
  boots, including a non-US keyboard at unlock.
- Run `cargo xtask check` on GitHub for each push.
- A window for `tess-creator` on Windows and macOS, once g1 opens windows there.

## Open questions
