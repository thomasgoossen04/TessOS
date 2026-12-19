# TessOS plan

The rolling queue of work. The top of Queue is next. Finished items are removed and new ones are
added in the same commit as the work (`.agents/skills/planning/SKILL.md`). How things are designed
is in `docs/architecture.md`.

## Queue

### Verify desktop setup in the VM
- **Done when:** on a fresh install, `tess-setup` resumes after reboot, applies a named theme,
  wallpaper and layout, and handles cancellation and a wrong password in the setup window.
  One in-app password entry authorizes a snapshot and the chosen browser and app installation.
  Check the notes and desktop at the next login.

### Theme engine
- Extend the [desktop theme](docs/setup/index.md) to GTK, Qt and the terminal. Refresh running
  applications when the owner switches a preset.
- **Done when:** switching a preset in the VM changes all of them. The human checks it visually.

### Central model store
Every model is downloaded once, whichever app asks for it.
- `/var/lib/tessos/models` on the system drive, on its own btrfs subvolume so snapshots and
  rollbacks leave it alone. The installer creates it, and the owner can move it to another drive.
- Strata uses it directly; apps that insist on their own folder get symlinks into it.
- **Done when:** in the VM, two apps use one downloaded model, a root rollback keeps it, and moving
  the store leaves both working.

### Strata setup in the installer
A new system can have a working local model without a second machine.
- The AI page offers: install Strata here, use a server on the network, or decide later.
- Installing offers every model Strata offers, read from Strata's own catalog, with the download
  size and whether it fits the GPU, RAM and disk. Files go to the model store.
- A failed or skipped download finishes the installation and can be resumed afterwards.
- **Needs:** central model store.
- **Done when:** on a fresh install the chosen model answers `tess-agent 'Hello'` after reboot.

### Forking and updating the apps
Every app and widget ships as a prebuilt binary with its source, and the owner or the AI can fork
one. This settles how they are packaged, so it comes before there are many of them.
- Unforked apps update through pacman from the TessOS repository.
- A forked app is built on the system and keeps its local changes when upstream moves.
- One command forks, rebuilds, updates and returns an app to the shipped version.
- **Needs:** the open questions on updates, repository hosting and how g1 ships.
- **Done when:** in the VM, a forked app and an unforked one both take an update, and the fork
  keeps its change.

### `tess-shell`, the widget host
The base for every widget: it starts them, restarts one that crashes, places them per monitor from a
config that reloads on change, and passes on keybinds and theme changes.
- **Needs:** the open question on the widget process model; g1 choosing a layer surface's monitor.
- **Done when:** a clock on the wallpaper is added, moved and removed by editing the config, on
  two monitors.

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
- **Done when:** in the VM, Tess installs a package and changes a config from the widget, and a
  declined action changes nothing.

### Notifications and on-screen display
Notification popups with a history and do-not-disturb, and popups for volume, brightness and media.
- **Needs:** g1 D-Bus.
- **Done when:** `notify-send` and the media keys show popups in the VM.

### Lock screen, idle and power menu
Lock on idle and before suspend, screen off, and lock, log out, suspend, restart and shut down.
- **Needs:** g1 session lock.
- **Done when:** the VM locks on idle and unlocks only with the password.

### System settings app
Displays, network, Bluetooth, audio, input, power, default apps, appearance, keybinds, widgets, AI
providers and models.
- **Done when:** each page changes the system and the change survives a reboot. Split it by page
  when it is taken up.

### Quick settings panel
Network, Bluetooth, audio output, brightness, power profile, do-not-disturb and theme, opened from
the bar. It shares its controls with the settings app.
- **Done when:** each control works from the panel in the VM.

### File browser
Browse, copy, move, trash, search, thumbnails, open with, removable drives and network shares. It
also serves as the file picker other apps open.
- **Done when:** the human manages files and a USB drive with it in the VM.

### Snapshots and updates app
Lists snapshots with what changed, rolls back, installs updates and shows which apps are forked.
- **Needs:** forking and updating the apps.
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
- More widgets: calendar, weather, media player, system stats, sticky notes.
- `tess fix`: the AI from a TTY when the graphical session is broken.
- A safe-mode boot entry that starts a clean session.
- Secret redaction before anything is sent to a cloud provider.
- Exporting the system (packages, configs, notes) to reproduce it on another machine.
- NVIDIA, laptops (power, brightness), Secure Boot, TPM unlock of LUKS, hibernation.
- Automated install tests in QEMU.
- CI on GitHub, checking out g1 from its mirror (<https://github.com/thomasgoossen04/g1>) into
  `vendor/g1`.

## Open questions

- **Widget process model:** proposed: each widget is its own program on its own layer-shell surface,
  and `tess-shell` supervises them, so one widget is forked, rebuilt or crashes alone. The other way,
  all widgets compiled into `tess-shell`, uses less memory but rebuilds the whole desktop for any
  change.
- **Updates vs. local AI edits:** proposed: the shipped source is a git repository, local edits are
  commits on a local branch, and updates rebase it with the AI resolving conflicts. A forked app is
  built as a local package that pacman updates leave alone until the rebase has built. The same
  question applies to configs.
- **Where the pacman repository is hosted:** proposed: GitHub releases, so installed systems update
  with pacman and need no fetching from the source repository.
- **How g1 ships:** proposed: a snapshot of g1 at a pinned commit inside each TessOS release.
