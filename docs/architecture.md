# TessOS architecture

The design of TessOS and every decision made about it. Parts that aren't built yet are described as
designed; `PLAN.md` says what is next.

## What it is

TessOS is the owner's own daily-driver distribution: minimal by default, and highly customizable
without having to know how. Ricing is made accessible through AI. The installer handles what must
always work (disks, user, network, drivers), and first-login desktop setup handles appearance,
layout, browser, Bash prompt and extra packages without AI. Once on the desktop, Tess (the AI
agent) augments, tweaks, fixes and personalizes the system, and it can change and rebuild TessOS's
own apps, whose source ships with the system.

It is built and tested as an ISO in a VM. The owner moves their main machine to it once it is done
enough. Audience: the owner first, shareable later.

## Decisions

| Topic | Decision |
|-------|----------|
| Base | Arch Linux, rolling. Chosen over NixOS: AI agents know Arch well, editing and rebuilding app source fits it naturally, and the AI CLIs run without workarounds. Rollback comes from snapshots instead of generations. |
| Safety net | btrfs root with snapper. A snapshot before and after every pacman transaction, which covers what the AI does as root; snapshots are bootable from the boot menu. |
| Boot | UEFI, with GRUB or systemd-boot as the owner chooses in the installer. GRUB is the default and covers every kind of encryption. systemd-boot starts [signed images](setup/boot.md) for Secure Boot and unlocking the disk with the TPM, which GRUB can't be trusted with because it starts any initramfs. With GRUB, [partial encryption](installer/index.md#encryption) boots EFI copies of the kernel and initramfs for a live g1-uic unlock through g1-boot, with a text fallback. Full encryption keeps both inside LUKS2. Plain btrfs needs no unlock. Snapshots boot their own kernels through grub-btrfs, or are chosen in the initramfs of a signed image. |
| Windows beside TessOS | The [installer](installer/index.md#windows) never erases a Windows, or the boot loader of one on another disk, unless told to. |
| Desktop services | [Existing tools](desktop/index.md) for sound, password prompts, saved passwords, screen sharing and opening files, configured by the installer. Writing our own would add much code around passwords and media for little gain. |
| Session lock | [Hypridle and Hyprlock](shell/index.md#locking-and-idle) handle inactivity and Wayland session locking. A computer on its battery suspends when nobody uses it, and before the battery [is empty](notifications/index.md#battery). The shell reads the desktop palette at lock time and checks Hypridle's lock status before a menu suspend. PAM checks the account password. |
| Login | greetd with `tess-greeter`, TessOS's own login screen, in the chosen theme. |
| Desktop | Hyprland, with floating, tiling and scrolling layouts. |
| Themes | The 18 themes of g1-uic (`g1/crates/uic/themes.json`), each with light and dark palettes and 16 seed colors, or in one of 25 [well-known palettes](../g1/docs/uic/schemes.md). One theme drives the [disk unlock screen](setup/index.md#disk-unlock), Hyprland, the TessOS apps, GTK, Qt, KDE's apps, the terminal and the [desktop wallpaper](wallpapers.md). |
| Languages | Interfaces are written in English. Other languages are [JSON catalogs](translations/index.md), which Tess translates on the owner's request, so TessOS ships none but the English list of texts. |
| OLED monitors | [Protection against burn-in](oled/index.md) is chosen per monitor and off by default. Panels dim, hide or make way for windows; Hyprland says where the mouse and the windows are. Presets also cover colors, the wallpaper, idle dimming and standby. Those and a screen saver in the theme's colors go through Hypridle so idle inhibitors hold them off. |
| Wallpaper | [`tess-wallpaper`](wallpaper/index.md) shows pictures, videos and live scenes and pauses what nobody can see. Videos come from a list of freely licensed ones that ships with releases and are downloaded from their publishers, so TessOS runs no server and needs no accounts. [Wallpaper Engine](wallpaper/engine.md) is a plugin for those who own it, without its web pages, since their Chromium has no sandbox. |
| Desktop icons | The [file browser](files/index.md#the-desktop) draws them, so they share its operations, undo and previews. They are on by default and one switch turns them off. |
| File previews | [`tess-preview`](preview/index.md) shows files and draws the file browser's icons from their contents, with g1-doc for documents. It runs as a process of its own for each icon, so a broken file can't end the desktop. It opens pictures and PDFs by default; Papers stays for searching, printing and unlocking a PDF. |
| Apps | All TessOS apps in Rust 1.100 on g1, in this repo, one crate each (`tess-<app>`). |
| Source on the system | Apps and widgets ship as prebuilt binaries together with their source, g1's source and their skills, so the owner or the AI can fork one and rebuild it there. An app that isn't forked takes the normal updates. |
| Plugins | What is too specific, heavy or complicated for every system is a [plugin](plugins/index.md): a package with a manifest and hooks, chosen in setup or the App Store. They are packages because pacman already does dependencies, updates, snapshots and removal, and hooks run as the owner so that a plugin gets no more root than its package. |
| Hybrid graphics | The desktop stays on one card and programs are [offloaded to the other](gpu/index.md) through their environment, chosen per app, for games and by a mode. The launchers set it, so nothing needs a restart or a login, and the screen is never switched between cards. |
| Passwords | [`tess-vault`](vault/index.md), a plugin, puts Bitwarden's own client in every program, so TessOS does no cryptography of its own. It is the official one because servers refuse others for accounts with their latest encryption. Its [passkeys](vault/index.md#passkeys) reach browsers as a virtual security key, which every browser knows without an extension. It leaves the [keyring](desktop/index.md#keyring) alone: programs write tokens there all the time, which would fill the vault and fail while it is locked. |
| Password prompts | [`tess-auth`](auth/index.md) is the desktop's polkit agent and the askpass program of `sudo`, `ssh` and `git`, so there is one window, in the owner's theme. polkit's and sudo's own programs check the password. `sudo` in a terminal uses it only if the owner wants that, through a script earlier in the desktop's `PATH`, so `/usr/bin/sudo` and logins without a desktop stay as they are. |
| Music | [`tess-music`](music/index.md), a plugin, shows what plays through MPRIS, which music apps and browsers speak alike, so one module covers Spotify, YouTube and the rest. The bar has the module and the plugin turns it on. The library of Spotify needs an app that each owner registers, since Spotify allows an app of one person only a few users. Tess has no part in it, as Spotify's terms keep its content away from AI. |
| Windows programs | [`tess-proton`](proton/index.md), a plugin, runs them with Proton through `umu-launcher`, for apps as well as games, so there is one thing to keep working. Each app has a Windows of its own and keeps the Proton it was installed with, so neither another app nor an update breaks it. |
| Coding agents | [`tess-code`](code/index.md), in the development plugin, runs the agents' own command line programs in terminals and has no agent loop of its own, so each keeps its features and sign-in. Their files are links to a store outside the repositories, which every program follows. The first agent works in the project's folders and merges the others' worktrees; only the owner starts agents. [Plugins](code/index.md#plugins) of a project show files as pages beside the agent, which opens and closes them; they are part of the app, so a new kind of page is a module there. Code keeps a bounded history of agent messages in memory for each project, separate from the agents’ inboxes. The Changes view shares the Models plugin’s 3D viewer and reads each side from its own revision. The owner sees each checkout's changes, commits, merges and pushes in the app, which runs the system's `git`, and has a shell in each. Commands and agents can run on the owner's [other devices](code-executor/index.md) through ssh, with a key that can only start the executor there. |
| Fiction writing | [Fiction Writer](fiction-writer/index.md) is optional in the App Store. It exports books as EPUB, and as light and dark PDF set by typst, which only this app depends on. The owner and the chat agent share one layout file. Each series shares Markdown references across stories. The human directs and saves revisions. A sidebar groups pages by story, world, characters and plans, and opens each in the editor. Open pages and the files of the story chat share one strip of tabs. While an AI writes, other pages are read only. The story chat runs an interactive CLI, including Pi with the Tess model, beside Code’s live Preview tabs. The human can send its brief to an independently selected writer. Proposals stay in a per-series folder outside the repository, among them renames and deletions, which the human accepts one by one. Chapters are numbered in their names and sorted by that number. [Pictures and 3D models](fiction-writer/art.md) are files of the series too, compact because every version stays in the history, and a page shows a picture as a plain Markdown image. The story chat makes them with the model tools of Code, which Fiction Writer serves itself, since Code may not be installed. They stay in the chat's folder until the human saves them. A model belongs to a world or character page, and each picture keeps a copy of the model it was made from, so a new version changes no earlier picture. Flat art is SVG with a few elements of our own for views of models, labels and measurements, which Code replaces by plain SVG before g1-doc paints it. So agents write a format they know, and a blueprint follows its model. Code draws from Blender's passes in Rust, without another crate. Only saved pages enter Git history, which pushes automatically when the owner connects a remote. Other devices import the series from that remote, and each brings in what the others saved. Where two devices changed the same part of a page, the one that was pushed first is kept, and the other stays as unsaved text on its device. |
| Without AI | The whole OS is usable without any AI. AI features are settings the owner can leave off, and everything they do can be done by hand. |
| Updating forks | The shipped source is a git repository, local edits are commits on a local branch and updates rebase it. The AI resolves conflicts if the owner has that turned on; otherwise the owner resolves them, keeps the old fork or returns to the shipped version. A forked app is a local package that pacman updates leave alone until the rebase has built. [`tess`](cli/index.md) does all of this. Configs follow the same rules. |
| Package hosting | The TessOS pacman repository is hosted on GitHub releases, so installed systems update with pacman. The owner releases it with [a button on GitHub](repo/releasing.md), so a release needs no computer of theirs. Packages and database must be [signed](packages/index.md#signatures). The key is a secret of the release workflow, which only `main` can use; nightly builds are signed with another one, which only systems that the owner set to nightly builds trust. Test builds have a key of their own instead of a system that skips the check, so the VM tests what owners run. |
| The ISO | [`tess-creator`](creator/index.md) makes it on the user's computer, from a [thin ISO](creator/index.md#thin-isos) on GitHub and the packages on Arch's servers. GitHub takes no file as large as the whole ISO, and building it on the spot would take a Linux system. Putting back what was cut out gives the ISO that was tested, on every system. |
| g1 | Part of this repository, in `g1/`, so a TessOS change and the g1 change it needs are one history, and every release holds the g1 it was built with. It stays a workspace of its own that knows nothing of TessOS and keeps its own principles: few dependencies, small APIs and one API on every platform. |
| Hyprland updates | The title bar plugin only loads into the Hyprland it was built for, so a pacman hook compiles it on the system when Hyprland changes. Pinning the version would hold back every update until TessOS released. |
| Minimizing windows | The [title bar](titlebars/index.md#minimizing-a-window), Super+M and taskbar move a window silently to a special workspace named for its original workspace number. The bar and Spotlight use that number to restore the window independently of the process that minimized it. |
| Title bars | Floating windows have title bars in the style of a g1-uic theme, which the owner can change or turn off. Desktop setup previews the same decoration that tess-ui renders for the Hyprland plugin. The plugin draws the window title and handles the mouse. It is the only code outside Rust. Programs that always draw window buttons of their own [get no bar](titlebars/index.md#programs-with-their-own-bar), by a list of known ones. |
| Models | AI model files live once, in a [central store](models/index.md) on the system drive by default, on its own subvolume. Apps that need their own folder get symlinks into it. |
| Search by meaning | The [file browser](files/index.md#search-by-meaning) can find files by meaning with a small embedding model that llama.cpp runs on the processor. It is off until the owner turns it on, needs no provider and leaves the graphics card alone. |
| AI providers | The owner can run [a model on the computer](strata/index.md), connect to an existing Strata server over a trusted network or skip AI setup. The installer and agent share the [Strata settings](agent/index.md#connection-settings). Between the small models and Strata's, mixtures of experts keep their experts in memory and about 3 GB on the graphics card, and while a game runs the model leaves the card, so that a gaming computer can keep it running. |
| Development | ISO built with archiso, tested in QEMU with KVM and OVMF. Never on the development host. |

## Shape of the system (intended)

### Install in two phases

1. **Installer** (`tess-installer`, prebuilt on the ISO) runs without AI. The live ISO starts a
   minimal graphical session and opens a full-screen TessOS welcome screen. Each page covers one
   decision in plain language, with suggested defaults and Back and Next controls that work
   with a keyboard or mouse. Going back preserves earlier choices.

   The [ISO](iso/index.md) carries the Arch and TessOS packages for an offline installation.
   Updates use the installed system's repositories once the computer is online.
   The wizard covers keyboard, appearance, locale, optional networking, optional LUKS2 encryption,
   the user account and GPU drivers. It can be
   run simulated on any desktop, so its interface is worked on without a VM.
   Before writing to disk, it shows the selected drive's model and capacity, explains what
   will be erased and asks for explicit confirmation. It shows progress as it prepares the btrfs
   subvolumes for snapper, installs the base packages and sets up the boot loader.
   The last screen offers to restart and explains what happens on first boot.

2. **Setup session** runs [tess-setup](setup/index.md) at the owner’s first Hyprland login, without
   AI. The owner chooses appearance, wallpaper, layout, a browser, optional Arch or AUR packages
   (checked with [tess-aur](aur/index.md)), [plugins](plugins/index.md) and an optional [Oh My Bash prompt](setup/index.md#bash-prompt)
   using the selected prompt theme’s colors or the desktop palette. The owner reviews the resolved
   packages and enters the account password in the setup window. Setup sends it to sudo through a
   pipe for each privileged command.
   Setup takes a root snapshot before applying the choices. Its checkpoint, desktop files and
   notes live in the separate home subvolume and persist across reboots and root rollbacks.

### Apps and widgets

Apps are normal windows, such as system settings and the file browser. Widgets are parts of the
desktop itself, such as the bar, the task bar, a clock on the wallpaper, the spotlight search
(`Alt+Space`) and Tess. Widgets are modular and fully customizable, and `tess-shell` manages them.

Each widget is its own program on its own layer-shell surface, and `tess-shell` supervises them, so
one widget is forked, rebuilt or crashes alone. This costs more memory than one program holding
every widget, which would rebuild the whole desktop for any change. The built-in widgets
[follow theme and icon changes](shell/index.md#behaviour) in place so open sessions survive.

Hyprland starts one [notification service](notifications/index.md) per session. It owns
`org.freedesktop.Notifications` on the session bus and keeps history in memory. Media key
commands share its overlay and run device controls in separate processes.

Tess is the name of the AI agent that configures, customizes and fixes the system. Its widget opens
with `Super+T` as a spotlight-like input and becomes a chat window after the first prompt.

### The agent layer

`tess-agent` puts one interface in front of every provider. Claude Code and Antigravity bring their
own tools; for a plain model endpoint (Strata or OpenAI-compatible) TessOS runs its own tool loop
(shell, file edits, privileged actions). Privileged actions go through TessOS with the owner's
confirmation, not through unrestricted sudo, so only they ask for a password. Root changes are
package installs and removals, which snap-pac snapshots; a session takes no snapshot of its own,
since the home folder is outside the root snapshot anyway. What TessOS is and how to operate it is in
the system prompt and in the shipped `docs/`, which the model reads without asking. A command that
changes the owner's desktop or files runs once they approve it, unable to gain privileges.
The [package tools](agent/index.md) accept one repository package name. TessOS builds the
Snapper and pacman commands, asks on the controlling terminal and ends the session on refusal
or a failed privileged command. Strata is the v0 provider. Each shell command, file read and
complete file replacement needs separate approval. These actions run as the owner and send
their results to Strata. The inspection shell uses Landlock and no-new-privileges.

### The system's notes

The AI keeps a notes folder about the system, on the model of the owner's `system` preset in
`~/Dev/dotfiles/claude/presets/system`: an `AGENTS.md` describing the system and its working rules,
and topic folders (customization, software, hardware, troubleshooting). The setup session writes it;
later sessions read it first and keep it current.

### Packages

TessOS's apps and configs are Arch packages in TessOS's own pacman repository, which the ISO and the
installed system both use. Each app's package version is its crate version. How it is built and how a
system gets it: [packages](packages/index.md).

### Recovery

- Boot into an earlier snapshot from the boot menu.
- [Roll back](store/snapshots.md) to a snapshot from the App Store, Settings or a terminal, also from
  a system started from a snapshot.
- `tess fix`, the AI from a TTY, for when the graphical session is broken.

## Open questions

See `PLAN.md` → Open questions.
