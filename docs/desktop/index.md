# What apps expect of the desktop

Everyday programs count on services that a bare Hyprland session lacks. TessOS installs existing
tools for them and only configures them; the packages are in `crates/installer/src/packages.rs` and
the settings in `plumbing` of `crates/installer/src/plan.rs`.

| For | Tool | Set up in |
|-----|------|-----------|
| Password prompts of programs that need an administrator | [`tess-auth`](../auth/index.md) | `session.lua` of `tess-shell` starts it |
| Saved passwords and logins | `gnome-keyring` | `/etc/pam.d/greetd`, `/etc/pam.d/passwd` |
| Sharing the screen | `xdg-desktop-portal-hyprland` | works as installed |
| Sound of PulseAudio, ALSA and JACK programs | PipeWire with WirePlumber | works as installed |
| Sound and microphones of laptops with a sound DSP | `sof-firmware` | works as installed |
| Sharp X11 programs on scaled monitors | [`tess-shell`](x11.md) | `session.lua` of `tess-shell` |
| Dead keys in GTK programs, such as `~` on US international | [`tess-shell`](#dead-keys) | `session.lua` of `tess-shell` |
| Every language and emoji | Noto fonts | works as installed |
| Swap | `zram-generator` | `/etc/systemd/zram-generator.conf`, `/etc/sysctl.d/90-tessos-swap.conf` |
| Running out of memory | `earlyoom`, and `systembus-notify` for its notifications | `earlyoom.service.d/tessos.conf` of `tess-settings`, `/etc/xdg/hypr/hyprland.lua` |

## Keyring

The login password opens the keyring, so no program asks for it. Changing your own password in
Settings or with `passwd` changes the keyring's too. Two cases still ask:

- **Automatic login** has no password to open it with. The first program that needs the keyring asks.
- **A password an administrator set for you** isn't the keyring's. It asks for the old one.

Sandboxed programs reach it through the Secret portal, which `hyprland-portals.conf` of `tess-files`
sends to it.

## Dead keys

On layouts such as US international, `~`, `'`, `"`, `` ` `` and `^` wait for the next key: `~` `a` gives
`ã` and `~` `Space` gives `~`. On Hyprland, GTK 4 hands dead keys to the compositor's input method, and
without one they type nothing. `GTK_IM_MODULE=simple` has GTK programs, Ghostty among them, put them
together themselves.

Linux drops both keys when they make no character together. TessOS types both, so `~` `/` gives `~/`:
its own apps do it in g1, and GTK 4 through `~/.config/gtk-4.0/Compose`, which the session writes and
which includes `/usr/share/tessos/gtk-compose`. It is not written over, nor written for an owner with a
`~/.XCompose`.

An input method such as Fcitx, for Chinese or Japanese, needs this in `~/.config/tessos/desktop.lua`,
from the next login:

```lua
hl.env("GTK_IM_MODULE", "wayland", true)
```

## Sharing the screen

A browser that asks to share gets a window to choose a screen, a window or a region. The picture
goes through PipeWire.

## Sound

The installer names `pipewire-jack` itself. `mpv` needs JACK, and without the name pacman would take
JACK's own server, which can't be installed beside PipeWire's.

## Swap

Half the memory, 8 GB at most, is swap that lives compressed in memory (zram). Settings → Memory
changes its size and adds a page file on the disk; see [memory](../settings/memory.md). A computer
can't hibernate with either. The kernel's own compressed cache (zswap) is off, as
it would compress the same pages twice.

## Opening files

`/usr/share/applications/hyprland-mimeapps.list`, from `tess-files`, says what opens files until you
choose something else in [Settings → Default apps](../settings/index.md):

| Files | App |
|-------|-----|
| Folders | [Files](../files/index.md) |
| Pictures and PDF | [Preview](../preview/index.md) |
| Videos and sound | mpv |
| Comics and DjVu | Papers |
| Text, code and settings files | Text Editor |
| Archives | File Roller |
| 3D models, fonts and e-books | [Preview](../preview/index.md) |
| AppImages | [AppImages](../appimage/index.md) |

Web pages open in the browser chosen in [setup](../setup/index.md). Office documents open in
[Preview](../preview/index.md), which shows their text, until you install an app for them.
