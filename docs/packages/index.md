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
| `tess-compositor` | [TessOS's own compositor](../compositor/index.md), optional through Settings |
| `tess-models` | [The model store](../models/index.md) |
| `tess-aur` | [The AUR check](../aur/index.md) |
| `tess-auth` | [The password window](../auth/index.md) |
| `oh-my-bash` | Optional [Bash prompts](../setup/index.md#bash-prompt) from a pinned upstream commit |
| `yay` | The AUR helper, from a pinned release |
| `tess-strata` | [The model on this computer](../strata/index.md) |
| `tess-installer` | [The installer](../installer/index.md) |
| `tess-settings` | [The system settings app](../settings/index.md) |
| `tess-store` | [The app store and package manager](../store/index.md) |
| `tess-tasks` | [The task manager and system monitor](../tasks/index.md) |
| `tess-disks` | [The disk manager](../disks/index.md) |
| `tess-files` | [The file browser and file picker](../files/index.md) |
| `tess-preview` | [Shows files, and makes the previews of the file browser](../preview/index.md) |
| `tess-gpu` | [Chooses each program's graphics card](../gpu/index.md) |
| `tess-appimage` | [Opens AppImage files](../appimage/index.md) |
| `tess-snip` | [The snipping tool (`Super+S`)](../snip/index.md) |
| `tess-clipboard` | [The clipboard history (`Super+V`)](../clipboard/index.md) |
| `tess-switch` | [The window switcher (`Alt+Tab`)](../switch/index.md) |
| `tess-setup` | [Desktop setup](../setup/index.md), wallpapers, `tess-boot-theme`, [`tess-boot`](../setup/boot.md) and the `tess-unlock` initramfs hooks and binary. Updating it also replaces an unchanged earlier copy of the installer's [EFI copy hook](../installer/index.md#encryption) |
| `tess-titlebars` | [Title bars](../titlebars/index.md), a Hyprland plugin in C++ |
| `tess-plugins` | [Installs plugins](../plugins/index.md) and turns them on and off |
| `tess-code` | [Coding agents side by side](../code/index.md), and [the executor](../code-executor/index.md) for other devices |
| `tess-fiction-writer` | [Fiction Writer](../fiction-writer/index.md), optional through the App Store |
| `tess-proton` | [The plugin for Windows apps and games](../proton/index.md) |
| `tess-firefox` | [The plugin that gives Firefox the theme](../firefox/index.md) |
| `tess-music` | [The music plugin](../music/index.md) |
| `tess-vault` | [The passwords plugin](../vault/index.md) |
| `tess-syncthing` | [The Syncthing plugin](../plugins/syncthing.md) |
| `tess-tailscale` | [The Tailscale plugin](../plugins/tailscale.md) |
| `tessos-keyring` | [The key](#signatures) that signs the packages |
| `tessos-bw` | Bitwarden's client for `tess-vault`, from a pinned release |
| `tess-vm` | [The virtual machine plugin](../vm/index.md) |
| `looking-glass` | Shows machines of `tess-vm` that have a graphics card, from a pinned release |
| `tess-wallpaper-engine` | [The Wallpaper Engine plugin](../wallpaper/engine.md) |
| `linux-wallpaperengine` | Draws scenes for `tess-wallpaper-engine`, from a pinned commit without its browser |
| `tess-dev` | [The development plugin](../plugins/dev.md): `tess-code`, Neovim and development tools |
| `tess-hello` | A script that says hello, showing that the repository reaches a system |

TessOS apps build from the local checkout. The third-party packages use pinned downloads. An app's `pkgver` is
read from its crate's `Cargo.toml`, so the crate holds the only copy of the version. No package has an epoch, which
[marks a fork](../cli/index.md). `tess-source`'s version counts the commits of this repository.

## Building

`cargo xtask repo` runs `makepkg` on every package and writes the repository to `out/repo/`, starting
from empty. It needs `base-devel` on the build machine, installs nothing there (`makepkg --nodeps`,
so build tools such as Rust must already be present) and needs no root.

`./install_local.sh` puts the packages of a checkout on the system it runs on, for trying a change
without a release. It builds the installed `tess-*` packages that changed since their last
build (`cargo xtask local`, into `out/local/`), four at a time, and has pacman install those that differ
from what the system has. An app changed when a file did that Cargo compiled into it, one that its
PKGBUILD installs, or its dependencies; a new version of another crate alone doesn't count. `--all`
builds and installs every one, as after an update of Rust. Names as arguments choose the packages instead. Either way it adds the packages of `pkg/` they need
and the system doesn't have, those of others only while no release has them. It says which build tools
are missing before it builds anything. It leaves forks alone unless they are named.
The next update from the channel replaces such a build once it has a higher version.

## Where a system gets them

`cargo xtask iso` builds the repository first and installs the ISO's own TessOS packages from it. The
ISO carries a copy in `/usr/share/tessos/repo/`; `tess-installer` installs from it and copies it to
`/var/lib/tessos/repo/` on the new system, which lists it for `tessos`, ahead of Arch's repositories.

Updates come from the GitHub release, whose server the installer puts ahead of the copy:

```ini
[tessos]
SigLevel = Required
Server = https://github.com/thomasgoossen04/TessOS/releases/download/repo
Server = file:///var/lib/tessos/repo
```

An ISO with development packages lists the release only if it answers during installation, because
pacman, after a server that answers with an error such as 404, fails on the next one too. A system
on the nightly channel lists the release `nightly` instead. The repository on a nightly ISO has a file
`server` that names it, which has the installer suggest that channel.

## Signatures

pacman takes a package or the database of `tessos` only with a signature from a key it trusts, so
nobody who can change files on GitHub or on the way there can change a system. Three keys sign:

| Key | Signs | Where its secret half is | Who trusts it |
|-----|-------|--------------------------|---------------|
| Release | [Releases](../repo/releasing.md) and `cargo xtask iso --release` | The human's GnuPG keyring, behind a passphrase, and a secret of the release workflow | Every system with `tessos-keyring` that was built with the key |
| Nightly | Nightly builds | The human's GnuPG keyring, and a secret of the nightly workflow | Systems installed from a nightly ISO, and those [set to nightly builds](../repo/releasing.md#changing-the-channel) |
| Development | `cargo xtask repo`, `dev` and `iso` | `work/signing/` of the checkout, without a passphrase | Systems installed from an ISO of that checkout |

`cargo xtask key` makes the release key, once, and writes its public half to `pkg/tessos-keyring/`,
which is committed. The package puts it in `/usr/share/pacman/keyrings/` and has `pacman-key` trust
it. An ISO with development packages also carries the public half of the development key there. The
installer copies the live system's keyring, so the installed system trusts the same keys.

Anyone with a checkout's `work/signing/` can sign packages for the systems installed from its ISOs. An
ISO for other people is therefore built with `cargo xtask iso --release`, which knows only the
release key.

Keep a copy of the secret release key off the computer that signs. Without it no update reaches the
installed systems. To replace the key while the old one still works, release a `tessos-keyring` that
holds both, signed with the old one, and sign with the new one after the systems have updated. A key
that leaked goes into `tessos-revoked` in the same folder, one fingerprint per line.

## Releasing

[Releasing](../repo/releasing.md) is a workflow on GitHub that the owner starts. It runs
`cargo xtask release`, which builds the repository from committed sources, signs it in `out/release/` and
uploads it to the release tagged `repo` of <https://github.com/thomasgoossen04/TessOS>, the database last,
and then removes the files of earlier versions. The command refuses a coding agent, as `cargo xtask key`
and `cargo xtask iso --release` do.

pacman updates a package only when its version rises, so a rebuilt package with the same version
reaches only systems that install it anew. Their package list may be older than the rebuild, and then
names a checksum that the download doesn't have, which pacman reports as a corrupted package. So:

- Setup, the App Store, Settings and `tess-plugins` get the list of `tessos` again before they install
  (`tess_plugins::fresh`). Arch's lists stay, since installing with new ones would mix new packages
  into a system that has not been updated. Without a connection the list that is there is used, with
  the ISO's copy of the packages.
- The installer dates the list that comes from the ISO back to 2000. pacman keeps a list that is newer
  than the server's but takes the server's signature, which then doesn't fit, and an ISO can be newer
  than the last build of its channel.
