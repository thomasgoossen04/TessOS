# TessOS plan

The rolling queue of work. The top of Queue is next. Finished items are removed and new ones are
added in the same commit as the work (`.agents/skills/planning/SKILL.md`). How things are designed
is in `docs/architecture.md`.

## Queue

### An ISO that boots in the VM
Everything after this builds on a live ISO that boots. The profile (`docs/iso/index.md`) and the
commands are in the repo; the ISO has to be built and booted once.
- The human runs `cargo xtask iso`, then `cargo xtask vm`; fix whatever either turns up.
- **Done when:** `cargo xtask vm` boots the ISO to a TessOS-branded root shell for install
  script testing.

### Scripted install, no AI
The classic installer path, as plain steps that later become `tess-installer`.
- Partition the VM disk (EFI + LUKS + btrfs with the subvolume layout snapper needs), pacstrap the
  base, user, boot loader with bootable snapshots, snapper with pacman hooks.
- A minimal Hyprland session that starts after login.
- `cargo xtask vm` can boot the installed disk again (each run creates an empty one and tries the
  ISO first).
- **Done when:** in the VM, the install finishes, the system reboots into Hyprland, a pacman install
  makes a snapshot, and that snapshot boots from the boot menu.

### TessOS package repository
- PKGBUILDs for TessOS's packages and `cargo xtask repo`, which builds them into a local pacman
  repository the ISO and the installed system use.
- **Done when:** the ISO installs a stub `tess-hello` package from the repo and it runs.

### Graphical setup wizard (`tess-installer` v0)
Give the owner a guided setup experience like macOS Setup Assistant or Windows Setup.
- Start a minimal graphical session on the live ISO and open the wizard full-screen.
- Walk through locale, network, disk and encryption, account, drivers and AI provider. Use the
  scripted install steps to apply the choices after the owner reviews them.
- **Needs:** g1 wishlist `g1-cli` (or a small temporary version if the human agrees).
- **Done when:** in the VM, the ISO opens on the welcome screen. The owner can go back and change
  a choice, verify the target disk before confirming erasure, follow progress and restart into
  Hyprland without opening a terminal.

### `tess-agent` v0
- One interface over `claude -p`, `agy -p`, Strata and OpenAI-compatible endpoints; TessOS's own
  tool loop for plain endpoints; privileged actions confirmed by the owner; a snapshot per session.
- **Done when:** in the VM, the same request ("install htop") succeeds through two providers.

### Setup session v0
- First boot starts the AI session in Hyprland; it writes the system's notes folder and can be
  resumed after a reboot.
- **Done when:** in the VM, a session installs and configures something the human asks for, and
  the notes describe it.

### Theme engine
- Apply one of the 18 g1-uic themes (mode and seed color) to Hyprland, GTK, Qt, the terminal and
  the TessOS apps.
- **Needs:** g1 wishlist `g1-uic` theme export.
- **Done when:** switching theme in the VM changes all of them; the human checks it visually.

## Blocked

## Later

- Desktop pieces: bar, launcher, notifications, lock screen, idle, screenshots, clipboard, polkit
  agent, portals, network/Bluetooth/display settings. Decide per piece: a TessOS app or an existing
  tool.
- `tess fix`: the AI from a TTY when the graphical session is broken.
- A safe-mode boot entry that starts a clean session.
- Secret redaction before anything is sent to a cloud provider.
- Exporting the system (packages, configs, notes) to reproduce it on another machine.
- NVIDIA, laptops (power, brightness), Secure Boot, TPM unlock of LUKS, hibernation.
- Automated install tests in QEMU.
- CI: GitHub can't reach the local g1 checkout, so CI needs g1 reachable from GitHub first.

## Open questions

- **Building the apps on the system:** compile everything on first boot as originally planned, or
  ship prebuilt binaries next to the source and rebuild an app only once it is changed (much faster
  first boot)?
- **Updates vs. local AI edits:** when an app the AI changed gets an upstream update, how are the
  two combined? Proposed: the shipped source is a git repository, local edits are commits on a local
  branch, and updates rebase it with the AI resolving conflicts. The same question applies to
  configs.
- **Where the pacman repository is hosted** (the NAS, GitHub releases, ...).
- **How g1 ships:** a snapshot of g1 at a pinned commit inside each TessOS release?
