# TessOS plan

The rolling queue of work. The top of Queue is next. Finished items are removed and new ones are
added in the same commit as the work (`.agents/skills/planning/SKILL.md`). How things are designed
is in `docs/architecture.md`.

## Queue

### Widgets follow theme changes at once
The bar reloads `theme.conf` when it changes, but the clock, Spotlight and Tess read it only when
they start, so a theme or icon set chosen in settings reaches them at the next login.
- **Done when:** changing the theme in settings changes the clock, Spotlight and Tess in the VM
  without logging out.

### Notifications and on-screen display
Notification popups with a history and do-not-disturb, and popups for volume, brightness and media.
- Serve `org.freedesktop.Notifications` on the session bus with `g1::dbus`.
- **Done when:** `notify-send` and the media keys show popups in the VM.

### Lock screen, idle and power menu
Lock on idle and before suspend, screen off, and lock, log out, suspend, restart and shut down.
- **Done when:** the VM locks on idle and unlocks only with the password.

### Settings: appearance extras
The wallpaper, refreshing the selected Oh My Bash prompt when it uses system colors (without
changing the owner's choice of prompt theme), and the disk unlock theme, which needs the password.
- **Done when:** changing the theme in settings changes the prompt colors and the unlock screen in
  the VM.

### Settings: network and Bluetooth
Wi-Fi (`iwctl`), wired connections and Bluetooth pairing (BlueZ over `g1::dbus`). The quick settings
panel shares these controls.
- **Done when:** the VM joins a Wi-Fi network and pairs a Bluetooth device from the app.

### Settings: input, keybinds and power
Keyboard layout, mouse and touchpad, the desktop's keybinds and power profiles and idle times.
- **Done when:** each changes the system in the VM and survives a reboot.
- **Needs:** Lock screen, idle and power menu (for the idle times).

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
- **Needs:** OLED protection for the bar and dock, Settings: appearance extras and Settings: input,
  keybinds and power.

### Settings: default apps, widgets, AI providers and models
Default apps per file type, turning widgets on and off with their settings, and the AI provider and
models (`tess-models`, `tess-strata`).
- **Done when:** each page changes the system in the VM and the change survives a reboot.

### Quick settings panel
Network, Bluetooth, audio output, brightness, power profile, do-not-disturb and theme, opened from
the bar. It shares its controls with the settings app.
- **Done when:** each control works from the panel in the VM.

### File browser
Browse, copy, move, trash, search, thumbnails, open with, removable drives and network shares. It
also serves as the file picker other apps open.
It should also have an option to install a small embedded model to make searching AI powered (preferably CPU run and stored in RAM)
- **Done when:** the human manages files and a USB drive with it in the VM.

### Snapshots and updates app
Lists snapshots with what changed, rolls back, installs updates and shows which apps are forked.
- **Done when:** an update is installed and rolled back from the app in the VM.

### Screenshots, clipboard history and window switcher
Region and window capture with annotation, a searchable clipboard history, and Alt+Tab.
- **Done when:** each works from its keybind in the VM.

### Desktop plumbing
Polkit agent, XDG portals (screen sharing, file picker), keyring, removable drive mounting and
default apps for common file types, using existing tools.
- **Done when:** in the VM a browser shares the screen, a program gets a password prompt and every
  common file type opens.

## Blocked

### Every icon in the owner's icon set
The settings sidebar and the installer's menu button draw plain Lucide icons, and a few icons
stand in for ones `UiIcon` lacks (the window layout, the local model, wired network, battery
warning, low volume, Wi-Fi strength).
- **Done when:** switching to Filled or Pixel in settings changes the settings sidebar's icons and
  each icon above is its own.
- **Needs:** [the rest of TessOS's icons in `UiIcon`, and `UiIcon` in `sidebar_item_icon` and
  `icon_button`](docs/g1-wishlist.md#icons).

## Later

- The desktop simulator draws its own copy of the bar, dock and popups. Move `tess-bar`'s view
  and popups into its library so the simulator shows the real ones.

- Add provider sign-in and API key setup to the wizard alongside the corresponding providers.
  Keep keys readable by the owner only and verify the configured provider answers after reboot.
- Add `claude -p`, `agy -p`, codex and hosted OpenAI-compatible endpoints to `tess-agent`
  with the same snapshot and approval rules. Verify "install htop" through two providers in the VM.
- More apps: system monitor, image viewer, text viewer, calculator.
- More widgets: calendar, weather, media player, system stats, sticky notes. Widgets that show
  the wallpaper through their background can use `WindowOptions::transparent`.
- `tess fix`: the AI from a TTY when the graphical session is broken. See [`g1-tui`](docs/g1-wishlist.md#g1-tui).
- A safe-mode boot entry that starts a clean session.
- Secret redaction before anything is sent to a cloud provider.
- Exporting the system (packages, configs, notes) to reproduce it on another machine.
- NVIDIA, laptops (power, brightness), Secure Boot, TPM unlock of LUKS, hibernation.
- Automated install tests in QEMU for full, partial and no encryption. Cover normal and snapshot
  boots, including a non-US keyboard at unlock.
- Apps render on the GPU that drives the screen. With a second card, Vulkan may pick that one and the
  compositor refuse its frames: the likely, unconfirmed, cause of the wizard failing in the GPU VM.
- CI on GitHub, checking out g1 from its mirror (<https://github.com/thomasgoossen04/g1>) into
  `vendor/g1`.

## Open questions
