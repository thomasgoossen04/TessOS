# TessOS plan

The rolling queue of work. The top of Queue is next. Finished items are removed and new ones are
added in the same commit as the work (`.agents/skills/planning/SKILL.md`). How things are designed
is in `docs/architecture.md`.

## Queue

### Start menu
A dedicated start menu widget opened from the bar's `menu` button, reading `[start_menu]` in
`bar.conf` (`windows` grid or `mac` list style, pinned apps, search shortcut and power actions).
- **Done when:** clicking the bar's menu button in the VM opens the start menu in the configured
  style and launches pinned apps or power actions.

### Notifications and on-screen display
Notification popups with a history and do-not-disturb, and popups for volume, brightness and media.
- Serve `org.freedesktop.Notifications` on the session bus with `g1::dbus`.
- **Done when:** `notify-send` and the media keys show popups in the VM.

### Lock screen, idle and power menu
Lock on idle and before suspend, screen off, and lock, log out, suspend, restart and shut down.
- **Done when:** the VM locks on idle and unlocks only with the password.

### System settings app
Displays, network, Bluetooth, audio, input, power, default apps, appearance, keybinds, widgets, AI
providers and models.
- Appearance changes also refresh the selected Oh My Bash prompt when it uses system colors,
  without changing the owner’s choice of theme.
- **Done when:** each page changes the system and the change survives a reboot. Split it by page
  when it is taken up.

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

## Later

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
