# Packages

TessOS's own software is Arch packages in TessOS's own pacman repository, `tessos`.

## The packages

One folder per package in `pkg/`, holding its `PKGBUILD`:

| Package | What it is |
|---------|------------|
| `tess-agent` | [AI sessions and package installs](../agent/index.md) |
| `tess-chat` | [The Tess AI widget (`Super+T`)](../chat/index.md) |
| `tess-cli` | [`tess`, which forks the apps](../cli/index.md) |
| `tess-shell` | [The widget host](../shell/index.md) |
| `tess-bar` | [The modular bar and taskbar widget](../bar/index.md) |
| `tess-search` | [The Spotlight search widget](../search/index.md) |
| `tess-clock` | [The clock widget](../clock/index.md) |
| `tess-wallpaper` | [The wallpaper of every monitor](../wallpaper/index.md) and the catalog of videos |
| `mpvpaper` | Plays video wallpapers for `tess-wallpaper`, from a pinned release |
| `tess-notifications` | [Notifications and media keys](../notifications/index.md) |
| `tess-source` | The source of TessOS and g1, in `/usr/share/tessos/source` |
| `tess-greeter` | [The login screen](../greeter/index.md) |
| `tess-models` | [The model store](../models/index.md) |
| `tess-aur` | [The AUR check](../aur/index.md) |
| `oh-my-bash` | Optional [Bash prompts](../setup/index.md#bash-prompt) from a pinned upstream commit |
| `yay` | The AUR helper, from a pinned release |
| `tess-strata` | [The model on this computer](../strata/index.md) |
| `tess-installer` | [The installer](../installer/index.md) |
| `tess-settings` | [The system settings app](../settings/index.md) |
| `tess-store` | [The app store and package manager](../store/index.md) |
| `tess-tasks` | [The task manager and system monitor](../tasks/index.md) |
| `tess-files` | [The file browser and file picker](../files/index.md) |
| `tess-snip` | [The snipping tool (`Super+S`)](../snip/index.md) |
| `tess-clipboard` | [The clipboard history (`Super+V`)](../clipboard/index.md) |
| `tess-switch` | [The window switcher (`Alt+Tab`)](../switch/index.md) |
| `tess-setup` | [Desktop setup](../setup/index.md), wallpapers, `tess-boot-theme`, [`tess-boot`](../setup/boot.md) and the `tess-unlock` initramfs hooks and binary |
| `tess-titlebars` | [Title bars](../titlebars/index.md), a Hyprland plugin in C++ |
| `tess-plugins` | [Installs plugins](../plugins/index.md) and turns them on and off |
| `tess-code` | [Coding agents side by side](../code/index.md) |
| `tess-proton` | [The plugin for Windows apps and games](../proton/index.md) |
| `tess-vault` | [The passwords plugin](../vault/index.md) |
| `tessos-bw` | Bitwarden's client for `tess-vault`, from a pinned release |
| `tess-vm` | [The virtual machine plugin](../vm/index.md) |
| `tess-dev` | [The development plugin](../plugins/dev.md): `tess-code`, Neovim and development tools |
| `tess-hello` | A script that says hello, showing that the repository reaches a system |

TessOS apps build from the local checkout. The third-party packages use pinned downloads. An app's `pkgver` is
read from its crate's `Cargo.toml`, so the crate holds the only copy of the version. No package has an epoch, which
[marks a fork](../cli/index.md). `tess-source`'s version counts the commits of TessOS and g1.

## Building

`cargo xtask repo` runs `makepkg` on every package and writes the repository to `out/repo/`, starting
from empty. It needs `base-devel` on the build machine, installs nothing there (`makepkg --nodeps`,
so build tools such as Rust must already be present) and needs no root.

## Where a system gets them

`cargo xtask iso` builds the repository first and installs the ISO's own TessOS packages from it. The
ISO carries a copy in `/usr/share/tessos/repo/`; `tess-installer` installs from it and copies it to
`/var/lib/tessos/repo/` on the new system, which lists it for `tessos`, ahead of Arch's repositories.
The packages are unsigned, so `SigLevel` is `Optional TrustAll`.

Updates come from the GitHub release. The installer puts its server ahead of the copy if the release
answers during installation; on a system installed before the first release, add it by hand:

```ini
Server = https://github.com/thomasgoossen04/TessOS/releases/download/repo
```

It is left out until then because pacman, after a server that answers with an error such as 404,
fails on the next one too.

## Releasing

`cargo xtask release` builds the repository from committed sources of TessOS and g1 and uploads it to
the release tagged `repo` of <https://github.com/thomasgoossen04/TessOS>. It needs `gh`, signed in.
It publishes, so it is the human's to run and refuses a coding agent.
