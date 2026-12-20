# TessOS plan

The rolling queue of work. The top of Queue is next. Finished items are removed and new ones are
added in the same commit as the work (`.agents/skills/planning/SKILL.md`). How things are designed
is in `docs/architecture.md`.

## Queue

### Bar and task bar
Workspaces, open windows, clock, tray, audio, network and battery, as modules the owner can add,
remove and reorder. It includes the layout mode toggle and the local model on/off button.
- **Done when:** the human checks each module in the VM and reorders them from the config.

### Spotlight search (Alt+Space)
Searches through providers that can be added and removed: apps, files, calculator, commands, open
windows, settings pages, and a project picker that opens an AI coding CLI in the chosen folder.
The model is the launcher in the owner's `~/Dev/dotfiles`.
- **Done when:** the providers work by keyboard and a new one is added without changing the others.

### Tess widget (Super+T)
The way to talk to Tess. It opens as a spotlight-like input, and the first prompt turns it into a
chat window with streamed answers, past conversations and action approvals.
- The agent loop of `tess-agent` becomes a library shared by the command and the widget, with
  approval shown by whichever interface is in front. The sudo password goes into a masked field.
- Closing the window keeps the session running and Super+T returns to it.
- `tess-shell` passes the key to the running widget instead of closing it.
- Use `Cx::waker()` to wake the view when a worker sends a reply or the shell requests the widget.
- **Done when:** in the VM, Tess installs a package and changes a config from the widget, and a
  declined action changes nothing.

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

### Live g1-uic disk unlock
For partial encryption, show a live unlock screen in the owner's theme before mounting root.
- **Needs:** the [`g1-boot` backend](docs/g1-wishlist.md#linux-early-boot-ui).
- **Done when:** a partial install boots with the themed g1-uic view, the selected keyboard
  layout works, wrong passwords can be retried and a missing display falls back to text.
  Test a German layout in QEMU and keep secrets out of the initramfs, logs and process arguments.

## Later

- Add provider sign-in and API key setup to the wizard alongside the corresponding providers.
  Keep keys readable by the owner only and verify the configured provider answers after reboot.
- Add `claude -p`, `agy -p`, codex and hosted OpenAI-compatible endpoints to `tess-agent`
  with the same snapshot and approval rules. Verify "install htop" through two providers in the VM.
- More apps: system monitor, image viewer, text viewer, calculator.
- More widgets: calendar, weather, media player, system stats, sticky notes. Widgets that show
  the wallpaper through their background need [transparent surfaces](docs/g1-wishlist.md#transparent-surfaces).
- Reuse one `ImageRenderer` for the title bar background, buttons and ornaments in `tess-ui`.
  Check that switching sizes on virgl in the VM draws each image in full.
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
