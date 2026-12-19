# TessOS plan

The rolling queue of work. The top of Queue is next. Finished items are removed and new ones are
added in the same commit as the work (`.agents/skills/planning/SKILL.md`). How things are designed
is in `docs/architecture.md`.

## Queue

### Roll back to a snapshot
A snapshot boots read-only under an overlay; the owner needs one command that makes it the system.
- **Done when:** in the VM, booting an earlier snapshot and running the command keeps that state
  after a normal restart.

### Package installs through a local model
Start `tess-agent` with a Snapper snapshot per request and a confirmed package tool for a local
OpenAI-compatible endpoint.
- **Done when:** a scripted server drives "install htop" through the tool loop, tests cover refusal
  and snapshot failure, and the installer includes the agent package.

### Shell and file tools for plain endpoints
Let the owner review shell commands and file edits and return their results to the model.
- **Done when:** tests exercise approved and declined actions and enforce the privilege boundary.

### `tess-agent` v0
- Bring `claude -p`, `agy -p`, Strata and hosted OpenAI-compatible endpoints under the same
  session and owner confirmation rules.
- **Done when:** in the VM, the same request ("install htop") succeeds through two providers.

### AI sign-in in the wizard
The wizard records which provider the owner chose; signing in, an API key and the local model's
download belong to it too.
- **Needs:** `tess-agent` v0.
- **Done when:** in the VM, the chosen provider answers in the installed system without further
  setup, and the key is readable by the owner only.

### Setup session v0
- First boot starts the AI session in Hyprland; it writes the system's notes folder and can be
  resumed after a reboot.
- **Done when:** in the VM, a session installs and configures something the human asks for, and
  the notes describe it.

### Theme engine
- Apply one of the 18 g1-uic themes (mode and seed color) to Hyprland, GTK, Qt, the terminal and
  the TessOS apps.
- The installer records the owner's choice in `/etc/tessos/theme.conf`.
- Package the [wallpapers](docs/wallpapers.md) and switch the desktop background with the preset.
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
- CI on GitHub, checking out g1 from its mirror (<https://github.com/thomasgoossen04/g1>) into
  `vendor/g1`.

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
