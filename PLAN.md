# TessOS plan

The rolling queue of work. The top of Queue is next. Finished items are removed and new ones are
added in the same commit as the work (`.agents/skills/planning/SKILL.md`). How things are designed
is in `docs/architecture.md`.

## Queue

### Desktop plumbing
What everyday apps expect of a desktop, with existing tools: a polkit agent, a keyring that the login
unlocks, screen sharing through the portal, sound for PulseAudio, ALSA and JACK programs, fonts for
every language and emoji, swap in compressed memory, and apps for common file types.
- **Done when:** in the VM a browser shares the screen and plays sound, a program gets a password
  prompt and stores a secret, and every common file type opens.

### Screenshots, clipboard history and window switcher
Region and window capture with annotation, a searchable clipboard history, and Alt+Tab.
- **Done when:** each works from its keybind in the VM.

### Signed packages and the first release
Updates of TessOS's own packages reach no installed system: there is no release, and pacman takes
the packages unsigned.
- Sign the packages and the database in `cargo xtask release`, ship the public key and make the
  signature required.
- **Done when:** an installed system updates from a release, refuses a changed package, and rolls
  the update back.

### Quick settings panel
Network, Bluetooth, audio output, brightness, power profile, do-not-disturb and theme, opened from
the bar. It shares its controls with the settings app.
- **Done when:** each control works from the panel in the VM.

### Graphics card passthrough for virtual machines
Give a machine of `tess-vm` a graphics card of its own for near-native Windows, shown with Looking
Glass, as in the owner's `win11` VM (`~/Dev/dotfiles/claude/presets/system/software/win11-vm.md`).
- Offer it only when a second card has its own IOMMU group. Such machines need `qemu:///system`, so
  the plugin gets the `libvirt` group and socket, and a libvirt hook that frees the card at start,
  names what still holds it and gives it back at stop.
- **Done when:** on hardware with two cards, a Windows machine starts with the card, shows through
  Looking Glass, and the card works on the desktop again after shutdown.

### Switch between Hyprland and Tess Compositor from Settings
Build an experimental Rust compositor (`tess-compositor`) on Smithay so owners can try a more
integrated desktop while keeping Hyprland as the stable default and recovery option.
- **Done when:** in the VM, Settings warns that apps will close and lets the owner cancel or
  switch either way by restarting the graphical session without rebooting. Both sessions share
  themes, display settings, shortcuts and floating, tiling and scrolling layouts. Supported apps
  restore their sessions. If Tess Compositor fails to start, the greeter offers Hyprland without
  a restart loop, including after automatic login. Compare idle memory (PSS) and frame times
  under the same workload on both compositors.

## Blocked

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
- Play Wallpaper Engine's wallpapers for owners who have it on Steam, through
  [linux-wallpaperengine](https://github.com/Almamu/linux-wallpaperengine).
- `tess fix`: the AI from a TTY when the graphical session is broken. See [`g1-tui`](docs/g1-wishlist.md#g1-tui).
- A safe-mode boot entry that starts a clean session.
- Exporting the system (packages, configs, notes) to reproduce it on another machine.
- Printing: CUPS, finding printers on the network and a Settings page.
- Installing beside another system or in free space instead of on a whole disk.
- Support Secure Boot, TPM unlock of LUKS and hibernation.
- Automated install tests in QEMU for full, partial and no encryption. Cover normal and snapshot
  boots, including a non-US keyboard at unlock.
- CI on GitHub, checking out g1 from its mirror (<https://github.com/thomasgoossen04/g1>) into
  `vendor/g1`.

## Open questions
