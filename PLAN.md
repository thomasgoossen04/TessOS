# TessOS plan

The rolling queue of work. The top of Queue is next. Finished items are removed and new ones are
added in the same commit as the work (`.agents/skills/planning/SKILL.md`). How things are designed
is in `docs/architecture.md`.

## Queue

### Try the live desktop in the VM and on real hardware
The wallpaper service, video wallpapers and the icons on the desktop are covered by tests without a
display only.
- Check that Hyprland answers `j/locked` as `tess-wallpaper` reads it, that a video pauses behind a
  window and goes on, and that hovering the icons takes the keyboard from no window.
- **Done when:** a video, a live scene and the icons work on two monitors after a login, and moving
  wallpapers pause when covered, locked, on battery and during a game.
- **Needs:** a graphics card with Vulkan for the icons.

### OLED protection for the bar and dock
Reduce the time bright, static elements stay on an OLED display. Give each panel on each monitor
four modes in Settings → Displays: always visible, auto-hide, hide on window overlap or dim until
hovered.
- Let the owner adjust edge reveal and hide delays and the dim level. Keep panels visible while
  their menus are open.
- Optionally shift icons and text a few pixels within the panel every few minutes, pausing during
  interaction.
- **Done when:** in a two-monitor VM, each mode works independently on the selected display,
  hidden panels reveal at the edge, and shifting leaves windows in place and buttons clickable.

### OLED protection presets in setup and display settings
Offer opt-in Balanced, Protective and Maximum presets per monitor, with individual overrides.
- Pair a dimming or hidden bar and hidden dock with optional dark panel backgrounds, softer text
  and highlights, dimmer inactive borders and title bars, and rotating or black wallpaper.
- Make idle dimming and standby delays adjustable and respect idle inhibitors during playback
  and presentations.
- **Done when:** in the VM, a preset chosen in setup and overrides made in Displays survive a
  reboot, leave the second monitor unchanged and resume idle timers when an inhibitor ends.
- **Needs:** OLED protection for the bar and dock.

### Settings: default apps and widgets
Default apps per file type and turning widgets on and off with their settings.
- **Done when:** each page changes the system in the VM and the change survives a reboot.

### Quick settings panel
Network, Bluetooth, audio output, brightness, power profile, do-not-disturb and theme, opened from
the bar. It shares its controls with the settings app.
- **Done when:** each control works from the panel in the VM.

### Snapshots and updates app
Lists snapshots with what changed, rolls back, installs updates and shows which apps are forked.
- **Done when:** an update is installed and rolled back from the app in the VM.

### Screenshots, clipboard history and window switcher
Region and window capture with annotation, a searchable clipboard history, and Alt+Tab.
- **Done when:** each works from its keybind in the VM.

### Desktop plumbing
Polkit agent, screen sharing through the portal, keyring and default apps for common file types,
using existing tools.
- **Done when:** in the VM a browser shares the screen, a program gets a password prompt and every
  common file type opens.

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
- Theme popular apps through their own theme files: VS Code, Zed, Neovim, btop, Obsidian and
  Chromium's color policy. Colors only, a theme the owner chose wins, and each has a switch in Settings.
- Add standalone apps for viewing images, reading text files and doing calculations.
- Add desktop widgets for the calendar, weather, media playback, system stats and sticky notes.
- Search Pexels for video wallpapers from Settings, with the owner's own free key. Its API terms rule
  out wallpaper apps, so it needs Pexels' written approval for an operating system's picker first.
- Play Wallpaper Engine's wallpapers for owners who have it on Steam, through
  [linux-wallpaperengine](https://github.com/Almamu/linux-wallpaperengine).
- `tess fix`: the AI from a TTY when the graphical session is broken. See [`g1-tui`](docs/g1-wishlist.md#g1-tui).
- A safe-mode boot entry that starts a clean session.
- Exporting the system (packages, configs, notes) to reproduce it on another machine.
- Support Secure Boot, TPM unlock of LUKS and hibernation.
- Automated install tests in QEMU for full, partial and no encryption. Cover normal and snapshot
  boots, including a non-US keyboard at unlock.
- CI on GitHub, checking out g1 from its mirror (<https://github.com/thomasgoossen04/g1>) into
  `vendor/g1`.

## Open questions
