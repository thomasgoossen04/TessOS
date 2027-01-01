# TessOS plan

The rolling queue of work. The top of Queue is next. Finished items are removed and new ones are
added in the same commit as the work (`.agents/skills/planning/SKILL.md`). How things are designed
is in `docs/architecture.md`.

## Queue

### Put pictures on the pages of Fiction Writer
A novel has illustrations, and pages, the book preview and the exports hold text only.
- **Done when:** a picture with a caption, a description and a size (in the text, full page or chapter
  opener) is added to a page, shows on the formatted page, in the preview, in both PDFs and in an EPUB, and
  is renamed, deleted, imported and synced with its series. A conflict between two devices keeps both
  versions, and a missing or broken picture is named without stopping the export.

### Render stills of models
Agents only see the quick view of a model, without shadows or lights of its own.
- **Done when:** `model_render` and `tess-code model-render` make a draft or final picture with a chosen
  camera, lens, lights and size, on the graphics card when Blender can use it. The owner sees that it works
  and can stop it.

### Draw models in ink, pencil and wash
A novel wants drawings more than renders.
- **Done when:** `model_render` makes ink and chalk on toned paper, pencil, ink wash and the plain render of
  any model and camera, the same each time for the same seed, with lettering that can be read.
- **Needs:** Render stills of models.

### Give model scripts hulls, cut-outs, plates and lettering
A ship such as the Merlin needed hundreds of lines of geometry of its own.
- **Done when:** `shapes.py` has lofts, cut-outs, plates that follow a surface, placing on a surface,
  lettering, joining and mirroring, parts can be marked as floating, and a rebuilt Merlin, drawn by the Rust
  code, stands up beside the drawing it was first made for.

### Make art in the story chat
The owner asks for a picture in their own words, and the AI works it out of the pages.
- **Done when:** every program of the story chat has the model tools with their permission question, the
  rules and guide say how to go from the text to silhouettes to detail, the model and the picture show beside the chat and
  follow each round, and nothing enters the series until the owner saves it.
- **Needs:** the items above.

### Keep a cast of models in the series
Later pictures should show the same ship and the same people.
- **Done when:** a model is saved with a world or character page, follows it when it is renamed or deleted, is
  in the backup, and is replaced only when the owner chooses that. Pictures made earlier stay as they are.
- **Needs:** Make art in the story chat.

### Combine models in a scene
Illustrations show people and things together, such as somebody touching a ship in a hangar.
- **Done when:** a script brings saved models into a scene without changing their files, poses simple
  figures, sets a camera and lights, and the picture goes through every style to a page, a PDF and an EPUB.
- **Needs:** Keep a cast of models in the series.

### Keep each monitor's OLED protection when its connector changes
`oled.conf` and what follows from it (Hypridle, the title bars, the window rules) name monitors by
connector, which can change with each start on a computer with two graphics cards. An OLED monitor then
loses its protection, or another monitor gets it. The sections of `wallpaper.conf` and `monitor` in
`shell.conf` have the same problem.
- **Done when:** after a restart that swaps the connector names, each monitor has its own protection,
  wallpaper and widgets, and files that name connectors still work.

### Wrap Fiction Writer for translation
Its interface is English in every language. The rules of the story chat name
buttons that the owner is told to click, so the AI has to know those names in the owner's language.
What is parsed, stored or sent to a model stays English.
- **Done when:** its text is in `translations/en.json`, a chat in another language names the buttons as
  they are shown, and the full `cargo xtask check` passes.

### Draw X11 programs in the monitor's own pixels in Tess Compositor
`session.lua` sets `xwayland.force_zero_scaling`, and `tess-shell` tells X11 programs the scale. Tess
Compositor ignores the option, so on a monitor with a scale other than 1 an X11 program draws larger
and is then stretched again.
- **Done when:** in the VM with a monitor at scale 2, an X11 program (`xterm`) is as large as a Wayland
  one and sharp, and the mouse hits what it points at in it.

### Give the options that Tess Compositor only knows their effect
It knows all 407 options of Hyprland, and reads fewer than half of them. Among the rest: the options of
tablets and touch devices, `layout.single_window_aspect_ratio`, the special scale of the layouts,
`group.insert_after_current` and the other rules of groups, `misc.new_float_force_onscreen`,
`input.float_switch_override_focus` and `xwayland.use_nearest_neighbor`.
- **Done when:** every option either does what Hyprland's description of it says, with a test, or is
  named in [what is left out](docs/compositor/index.md#what-hyprland-does-and-this-doesnt).

### Try Tess Compositor on real graphics cards
It ran in a VM only. NVIDIA, AMD and Intel cards, two cards in one computer, variable refresh rates,
suspend, touchpads, a headset that a program leases and a fullscreen program that asks for buffers
the monitor shows directly need a computer of their own.
- **Done when:** the owner used it for a day on theirs, and what went wrong is fixed.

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

### Reap the programs that long-running apps start
`tess-search` starts apps and never waits for them, so each one that closes stays in the process table
until Search itself ends: after two hours of use it held a `tess-code` and a `tess-store` that had
closed. `tess-bar` starts programs the same way (`desktop.rs`, `system.rs`).
- **Done when:** after starting and closing an app from Search and from the bar, `ps` shows no
  `<defunct>` child of either, and the app still outlives Search when Search closes.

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
- HDR, color management and tearing in Tess Compositor, once Smithay has them: its page flips wait
  for the monitor, and it draws every surface as sRGB.
- Share the keyboard and mouse of Tess Compositor with another computer (`hyprland_input_capture`).
  It needs the server side of libei's protocol, as a block of g1 or a crate.
- Write only the rows of the glyph atlas that changed. `g1-gpu` copies whole mip levels, so a frame
  with one new glyph copies the whole atlas: 1 MB at first, 16 MB once it has grown to its largest.
  Needs a copy of part of a texture in `g1-gpu`, on every backend.
- Blur a backdrop again only when something was drawn behind it since the last blur. In an opaque
  window every glass panel after the first one scales the whole frame down and blurs it once more.
  Measure on integrated graphics at 4K first, where the fill rate limits a frame.
- Add desktop widgets for the calendar, weather, system stats and sticky notes.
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
