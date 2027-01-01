# Settings

`tess-settings` is the system settings app: one window with a page for each part of the system.
**All settings** in the bar's [quick settings](../bar/index.md#quick-settings), a right-click on the bar's
cog, the Settings button in the start menu's footer and the start menu's `settings` pin open it. `tess-settings --page sound` opens it
on a page.

The owner's picture and name at the top of the sidebar open the [Accounts](#accounts) page.
The sidebar groups the other pages under Personal, Hardware and System; clicking a group's name folds
it. The search field above them keeps the pages whose name, description or keywords hold every
word typed ("volume" finds Sound, "resolution" Displays) and unfolds their groups.

The window has the theme's background color, without its decorative backdrop. In a see-through theme
(Glass) that color lets part of the desktop through, which Hyprland blurs, so the window is frosted
glass. **See-through windows** on the Appearance page gives any theme such windows, or Glass solid ones, and
**Window opacity**, shown while windows are see-through, sets how much shows: 80% unless chosen, from 30% to 100%. The window opens transparent in every theme so that switching to Glass
shows it at once. The window is at least 752 by 480 pixels, so rows keep their text on one line; a tiling layout
that makes it narrower cuts the page off at the right instead. Dropdowns show eight options and
scroll the rest.

## Try it

`cargo run -p tess-settings -- --simulate` shows it with sample devices and changes nothing on the
computer. On an installed system, run `tess-settings`.

## Pages

| Page | What it changes |
|------|-----------------|
| Accounts | [Who can log in](#accounts): their picture, name, password and permissions, and adding or deleting accounts |
| Appearance | The theme, light or dark, the icon set, see-through windows and their opacity, the [blur](#blur), the accent color, the title bars and the side of their buttons |
| Wallpaper | The [wallpaper](#wallpaper) of all monitors or one, when moving ones pause, downloads, and the icons on the desktop |
| Bar & dock | The bar mode, and the edge and style of the bar and of the taskbar or dock |
| Displays | [How the monitors are arranged](#displays), and each one's resolution and refresh rate, scale and rotation. The scales on offer are the ones nearest to 100, 125, 150, 175, 200 and 300% that divide the resolution into whole pixels, because Hyprland refuses others. And each monitor's [OLED protection](#oled-protection) |
| Graphics | The graphics cards and which are asleep, and on a computer with [hybrid graphics](../gpu/index.md) the mode, each app's card and what keeps the dedicated one awake |
| Sound | The output and input device, their volume and mute |
| Network | Wi-Fi on or off, joining, leaving and forgetting networks; the wired ports' state |
| VPN | [WireGuard and OpenVPN connections](#vpn): adding, connecting, connecting at startup and removing them |
| Bluetooth | Bluetooth on or off, searching, pairing, connecting and removing devices, which adapter is used, and a headset's microphone on or off |
| Keyboard & mouse | The keyboard layout, key repeat, pointer speed and acceleration, scrolling and the touchpad |
| Power | The power profile, and when the computer locks, turns its displays off and suspends |
| Fans | [How fast each fan runs](fans.md): fixed, by curves over one or more temperatures, or left to the hardware |
| Memory | How full the memory is, [swap in compressed memory and in a page file](memory.md), and closing the largest program before the memory runs out |
| Keybinds | The keys of the desktop's shortcuts, and shortcuts of the owner's own |
| Date & time | [The time zone](#date--time), whether the time comes from the internet, the date and time, and how the clocks write them |
| Default apps | The app that opens links, folders and [each kind of file](#default-apps) |
| Widgets | The clock, Spotlight, Tess and the owner's own [widgets](#widgets) on or off, and their settings |
| Plugins | Installing, removing and switching [plugins](#plugins) (shared with `tess-store`) |
| Syncthing | The [folders that sync with other devices](../plugins/syncthing.md). There while the plugin `syncthing` is installed |
| Tailscale | The owner's devices on [one private network](../plugins/tailscale.md). There while the plugin `tailscale` is installed |
| Music | [What plays](../music/index.md): which players show, where, and Spotify. There while the plugin `music` is installed |
| Updates | Checking for and installing TessOS, Arch repository and AUR updates (shared with `tess-store`), with their progress, and whether TessOS comes from [releases or nightly builds](../repo/releasing.md#changing-the-channel), and whether [old configs are brought up to date](../shell/index.md#bringing-old-configs-up-to-date) |
| Snapshots | Earlier states of the system and [rolling back](../store/snapshots.md) to one (shared with `tess-store`) |
| Startup | [Secure Boot](../setup/boot.md) and whether the passphrase, the TPM or the TPM with a PIN unlocks the disk |
| AI | The AI provider (`/etc/tessos/ai.conf`), the local model (`/etc/tessos/strata.conf` and `tess-strata`), and the shared model store |
| About | Nothing: the computer's [hardware](#about), the kernel and the versions of the TessOS packages |

### Accounts

The page opens on the owner's own account, with its picture, name and login name at the top. The
other accounts are listed below and open the same way. The accounts are the ones the
[login screen](../greeter/index.md) lists.

An **administrator** is a member of `wheel`: they may use sudo, change Wi-Fi and use the administrator
password dialog. A **standard** account can only change its own password here. Every other change is
made by an administrator, who can't delete their own account or take their own rights away, so there
is always one left.

| Setting | What it changes |
|---------|-----------------|
| Picture | `/var/lib/tessos/avatars/<login>.png`, a square of 256 pixels, outside the homes because others can't read those |
| Full name | The comment in `/etc/passwd`, which the start menu shows |
| Password | The owner's own through `passwd`, which asks for the current one; another account's through `chpasswd`. The passphrase of an encrypted disk is separate and stays |
| Administrator | Membership of `wheel` |
| Log in automatically | `initial_session` in `/etc/greetd/config.toml`, for one account at most |
| Password window | Whether `sudo`, and SSH and Git, ask in the [password window](../auth/index.md). Each owner chooses for themselves |
| Other permissions | Membership of `systemd-journal`, `uucp`, `wireshark`, `libvirt` and `docker`, where the group exists. The last two give as much control as an administrator has, and say so |

A group counts from the next login. The login name can't be changed, since the home folder and
services are named after it.

A new account gets a home folder of its own. An administrator goes through
[desktop setup](../setup/index.md) at their first login; a standard account starts with the default
desktop. Deleting an account needs it to be logged out, and keeps its files unless **Delete their
files too** is on.

Passwords go to `passwd` and `chpasswd` through a pipe, never on a command line or in a file.

### Appearance

A choice applies at once, as [desktop setup](../setup/index.md) applies it. The app writes
`~/.config/tessos/theme.conf`, gives the window frame in `~/.config/tessos/desktop.lua` the
theme's shape, themes [GTK, Qt, the terminal and the title bars](../ui/index.md#the-desktop-theme)
and reloads Hyprland. The bar and the app itself change with it.

*Colors* offers 25 well-known palettes, such as Nord, Gruvbox and the black and white Mono, that every
theme can wear; *Accent* then lists the palette's own colors. In the theme's own colors it lists the seed
colors and takes a hex color.

An [Oh My Bash prompt](../setup/index.md#bash-prompt) in the desktop theme's colors gets the new
theme's colors, in the prompt theme the owner chose; a prompt in the terminal's colors or a script
of the owner's own stays as it is (`tess_ui::prompt::refresh`). New terminals show it.

The disk unlock screen and boot splash belong to the whole computer, so they keep their theme until
**Use this theme** in the section *Start of the computer*. That asks for the password in
[the dialog](#the-password-dialog) and runs `tess-boot-theme` with the theme file, which writes
`/etc/tessos/boot-theme.conf` and the Plymouth artwork and rebuilds the initramfs. The section shows
the theme the unlock screen has and whether it matches the desktop.

#### Blur

What see-through windows, their title bars and the bars show of what is behind them:

| Choice | Behind windows and bars | Cost |
|--------|-------------------------|------|
| **Off** | Everything there, sharp | None |
| **Fast** (the default) | The wallpaper, which Hyprland blurs once and keeps until it or something else on the desktop's own layer changes | One texture read per pixel |
| **High quality** | Everything there, other windows too | A blur of the area and 112 pixels around it each time something in it changes |

Fast and High quality blur equally strongly. On a Radeon 780M at 1920 by 1080, a window of 1200 by 800 takes 0.2 ms
from the kept blur and 0.9 ms with a new one, and a bar 0.02 instead of 0.3 ms. Popups, Spotlight, Tess
and the other panels that open over windows are blurred anew in both, since they are small and shown briefly, and so
is the clock. A moving wallpaper makes the kept blur anew with each of its frames.

**See-through windows** decides whether anything shows through at all: the windows of TessOS apps, title bars,
panels and widgets, and Firefox. A full-width bar stays solid unless `bar.conf` makes it transparent.

Fast is Hyprland's `xray`, set in `session.lua` of [`tess-shell`](../shell/index.md). The other two are written
between the markers `-- tess-settings: blur` and `-- tess-settings: end of blur` in `desktop.lua`, which
desktop setup keeps. Hyprland's blur shaders stay as they are: replacing them saves a few percent, and
Hyprland ends the session when a replaced shader stops compiling after an update.

### Wallpaper

*Pictures* are the shipped ones, *Live* the scenes in the theme's colors, moving in their tiles, and
*Videos* the [catalog](../wallpaper/index.md#the-catalog) with a search and groups, and *Wallpaper
Engine* what the owner has of [it](../wallpaper/engine.md) while its plugin is installed. Clicking a video
downloads it and then shows it; clicking it again meanwhile stops the download. **Choose file…** opens the
file picker for a picture or video of the owner's own. With several monitors the choice is for all of them or the one picked
above. The page writes `~/.config/tessos/wallpaper.conf`, which `tess-wallpaper` follows at once, and
gives a picture for all monitors to the choices desktop setup saved.

Below are the frame rate, speed, size and sound of [what moves](../wallpaper/index.md#settings), and with the
plugin of Wallpaper Engine the resolution, particles and mouse of its scenes and the
[properties](../wallpaper/engine.md#changing-a-scene) of the one that is shown.

**Show icons on the desktop** switches the [desktop](../files/index.md#the-desktop) in `shell.conf`.

### Bar & dock

The modes are the ones [desktop setup](../bar/index.md#choosing-a-mode) offers. A choice applies at
once: the page changes `bar.conf` and `shell.conf`, which the bar and `tess-shell` follow. Only what
the mode brings along changes, so modules, pins, sizes and comments of the owner's own stay, and so do
the settings of a panel while it is off. The choice also goes into the one desktop setup saved, so
running setup again starts from it.

### Displays

**Apply** gives the running session the new settings and shows a banner. **Keep changes** saves
them; **Revert**, closing the window or 15 seconds without an answer goes back, so a mode the screen can't show
undoes itself. Kept settings are `hl.monitor` lines between the markers
`-- tess-settings: displays` and `-- tess-settings: end of displays` at the end of `desktop.lua`,
after the catch-all monitor rule of `hyprland.lua`. Desktop setup keeps the block when it writes
the file again.

A line names its monitor by its description (`desc:` with the make, model and serial number), because
connector names such as `DP-1` can change with each start: on a computer with two graphics cards they
are counted in the order the cards' drivers load. Monitors whose descriptions don't tell them apart,
such as two of one model without serial numbers, are named by their connectors.

With more than one monitor, the page starts with a map of them. A monitor dragged on it goes to the
nearest free side of another when it is let go, lined up with it when it nearly is, and the others
close the gap it left: the mouse can't cross a gap between monitors, and Hyprland reports ones that
overlap as an error. When a new resolution, scale or rotation changes the size of a monitor, its
neighbours stay on their sides of it. Each monitor is saved with its position in logical pixels,
counted from the top left of all of them, so the arrangement is the same whichever one is found first.

[X11 programs](../desktop/x11.md) follow the first monitor's scale, some once they start again.

### Compositor

At the end of the Displays page: Hyprland, or the experimental
[Tess Compositor](../compositor/index.md). A change asks first, because it restarts the session and
closes every app; **Cancel** leaves everything as it was. The apps that were open start again in
the other compositor, on their workspaces. Tess Compositor is installed first if it is
missing, with the password. The other compositor then starts without a new login
([how](../greeter/index.md#changing-the-compositor)). Tess Compositor then asks, in a window of
`tess-settings --keep-compositor`, whether to keep it, and the session goes back to Hyprland after a
minute without an answer. In a session that began before `tess-greeter`
could do that, the login screen comes up and the dialog says which session to choose there.

### OLED protection

Below the monitors, each has a section for its [OLED protection](../oled/index.md): a preset, and
each part of it to change on its own. A change applies and is saved in
`~/.config/tessos/oled.conf` at once, without **Apply**. The colors of inactive windows and the idle
times go into `desktop.lua`, the title bars' files and `hypridle.conf`. Rows that have no effect in the chosen modes
are left out.

### Sound

The app runs `wpctl` from WirePlumber, which keeps the default devices and volumes across reboots.
Dragging a volume slider sends only the latest value.

### Network

Wi-Fi goes through iwd's D-Bus API (`tess_bar::wifi`), which the owner may use as a member of
wheel, so nothing asks for the password. The page lists the networks in range, strongest first,
with **Join**, **Disconnect** and, for known networks, **Forget**. Joining a secured network that
iwd doesn't know asks for its passphrase in the row below it; iwd gets it through an agent, never on
a command line, and keeps it. The wired ports (`tess_bar::wired`) show whether a cable is in and
their address; systemd-networkd configures them with DHCP by itself. The page reads everything
again every three seconds while it is shown.

### VPN

**Add a VPN** takes the configuration that a workplace, provider or router gives: a WireGuard `.conf`
or an OpenVPN `.ovpn`, as a file or as text. Keys that lie beside an OpenVPN file are put into it, and
a user name and password are asked for when the server wants them. Codes that change at each login, and
other kinds of VPN such as IPsec, are not supported.

A configuration runs as root, and both kinds have settings that run commands, load code or read any
file. The page therefore writes a new configuration from the settings it knows to be harmless, and shows
the lines it left out. A file with control characters, or lines longer than OpenVPN reads, is refused,
because the VPN's program could read it differently than the page does. Keys are only taken from files
beside the configuration.

| File | What it holds |
|------|---------------|
| `/etc/wireguard/ID.conf` | A WireGuard configuration, run by `wg-quick@ID.service` |
| `/etc/openvpn/client/ID.conf`, `ID.auth` | An OpenVPN configuration and its login, run by `openvpn-client@ID.service` |
| `/etc/tessos/vpn/ID.conf` | The name, kind, server and reach, which is what the page shows |

Only root reads the first two, since they hold keys. A VPN that has no file in `/etc/tessos/vpn` isn't
listed.

Adding, removing and **At startup** ask for the password. Connecting and disconnecting don't: a polkit
rule (`50-tess-vpn.rules`) lets an administrator at the computer start and stop these services, as they
may change Wi-Fi. Connecting a VPN that takes all traffic first disconnects another that does.

WireGuard has no connection that can fail, so a VPN that sent something and got nothing back shows *No
answer yet*. OpenVPN says itself when it is connected. DNS servers of either go to systemd-resolved.

### Bluetooth

BlueZ (`bluetooth.service`, `tess_bar::bluetooth`) over D-Bus, which anyone logged in may use.
**Search** looks for devices for 20 seconds; devices in pairing mode appear once they have a name.
**Pair** pairs, trusts and connects a device; paired devices have **Connect** or **Disconnect** and
**Remove**. No pairing agent is registered, so BlueZ pairs the way a device without a screen or keys
does: headphones, speakers, mice and most keyboards pair, a device that insists on a typed code
doesn't. Without an agent BlueZ also leaves the adapter's `Pairable` off, and then a pairing is lost when
the device disconnects. **Pair** turns it on until the device is connected, and off again after that, so
that no other device can pair by itself.

A headset plays in low quality while its microphone is used, because Bluetooth's profile for calls has
no room for more. WirePlumber switches to that profile when a program records, and games with voice chat
record all the time. **Microphone of** a headset turns this off for that headset only: programs don't see
its microphone, so its sound keeps the full quality, and they use another microphone if there is one.
WirePlumber always offers a stand-in for the microphone and switches when a program records from it. The page
hides the stand-in with a rule in
`~/.config/wireplumber/wireplumber.conf.d/60-tess-headset-microphones.conf`. WirePlumber's own setting,
`bluetooth.autoswitch-to-headset-profile`, covers all headsets at once. The rules are read when WirePlumber
starts, so a change restarts it and connects the headset again, which stops all sound for a few seconds.

With more than one adapter, the page shows one that is on, and **Advanced** chooses whether all are used
or only one. An adapter on the Wi-Fi card shares its antennas, so Bluetooth there can slow the internet
down; a USB dongle has its own. The page marks the adapter on the Wi-Fi card, whose address follows the
Wi-Fi's. The others are blocked with rfkill, which switches their radio off without a password. systemd
restores that at each start, for the USB port or slot the adapter is in. Turning Bluetooth on while the
chosen adapter is unplugged frees the other one. Devices are paired with one adapter, so they have to be
paired again after switching.

`90-tess-bluetooth.rules` turns USB power saving off for dongles with Realtek's RTL8761B (`0bda:a728`).
They don't wake up from it: the next command times out and the kernel resets the dongle, which ends its
connections.

### Keyboard & mouse

A change reaches the session at once and is kept as one `hl.config` line between
`-- tess-settings: input` and `-- tess-settings: end of input` in `desktop.lua`. The layouts are the
ones the [installer](../installer/index.md) offers.

The login screen, the text console and the disk unlock screen belong to the whole computer, so
they keep their layout until **Use this layout**, which asks for the password. It writes
`/etc/tessos/greeter.lua`, `/etc/xdg/hypr/hyprland.lua` and `/etc/vconsole.conf` and rebuilds the
initramfs, after which a disk passphrase is typed with the new layout. With full encryption GRUB
takes the passphrase in the US layout whatever is chosen, so there the initramfs stays as it is.

### Power

The profiles come from power-profiles-daemon (`tess_bar::profiles`), which anyone logged in at the
computer may switch and which keeps the choice across a restart. A computer offers only the
profiles its hardware has.

The times are listeners in `~/.config/tessos/hypridle.conf`, which starts as a copy of
`/etc/tessos/hypridle.conf` and replaces it for [Hypridle](../shell/index.md#locking-and-idle).
Listeners of the owner's own in that file stay. **Suspend on battery** counts only while the charger
is not connected, **Suspend** always.

### Keybinds

Each shortcut of the desktop can get other keys, be turned off or go back to its own keys. The
owner's own shortcuts run a command. Keys that something else uses are refused with the name of
what uses them, and so are keys without Super, Ctrl or Alt, except F1 to F12 and Print Screen.

The page writes the changes between `-- tess-settings: keybinds` and
`-- tess-settings: end of keybinds` in `desktop.lua` and reloads Hyprland: an `hl.unbind` for each
changed shortcut of `hyprland.lua`, then an `hl.bind` for each new one. The keys are picked from a
list instead of pressed, because Hyprland acts on a shortcut before an app sees it.

### Date & time

`timedatectl` reads and changes the time zone, network time and the clock, so these are for the whole
computer and ask for the password. The zones are those of `zone.tab`, which has one for each country,
and a search finds them by city or country. The date and time can be typed while they don't come from the
internet. After a change the bar shows the new time at once, and the clock on the wallpaper at the next
minute. Apps that are open may keep the old time zone until they are started again.

The page also chooses the [language of the interface](../translations/index.md), for this account
alone, from English and the languages that have a catalog.

The format is the owner's. 24 or 12 hours goes for the bar (`format` of `[module.clock]` in
[`bar.conf`](../bar/index.md)) and the clock on the wallpaper (`time` of `[clock]` in `shell.conf`). The
date and the seconds are for the bar; the clock on the wallpaper has its own on the
[Widgets](#widgets) page. A format the owner wrote is kept until another date is chosen, and changing the
hours only changes its time. The lock screen always has 24 hours.

### Default apps

Each kind of file, such as pictures, has one app. On offer are the apps that say they open the kind's
main type (PNG for pictures). A choice counts for every type of the kind that the app opens; the
others keep theirs. *Not chosen* means no app is set, and then programs may each open the file with
another one. **One file type** takes a file ending and offers every installed app, those made for
the type first.

The choices are the ones `xdg-mime` keeps in `~/.config/mimeapps.list`, as *Open with* in the
[file browser](../files/index.md) and the browser chosen in desktop setup do. The apps and file types
are read by `tess_files::apps`, so both apps agree on what opens a file.

### Widgets

The widgets are sections of [`shell.conf`](../shell/index.md#the-config), which `tess-shell` follows
at once. Turning one off writes `enabled = false`, so its settings stay for when it is turned on
again; a widget without a section gets the one it ships with. While Spotlight or Tess is off, its
shortcut does nothing.

The [clock](../clock/index.md) has its monitor, position, time and date format, size and style.
Spotlight and Tess have their monitor and position. A value the owner wrote in the file shows as it
is until another is chosen. Other sections are listed with a switch only. The bar and dock and the
icons on the desktop have their switches on their own pages.

### Plugins

The [plugins](../plugins/index.md) with **Install**, **Remove** and a switch for the installed ones, as
in the App Store. Installing and removing ask for the password; switching is the owner's own and
doesn't. **Set up** opens the page of a plugin that has one in Settings, which is in the sidebar while
the plugin is installed.

### AI

The local model comes first: what it is doing, read every two seconds while the page is open
(`tess_strata::status`), with the download's progress, speed and time left, and why it failed, from
the service's journal.

**Choose a model** lists the models of [llama.cpp and Strata](../strata/index.md#the-list) by family.
A family folds open to its models, five at first, each with its download, the memory it takes and what
it is for. Strata has over a hundred, so only those that suit the computer show; **All** adds the
others, marked *Slow here*. The search ignores spaces and dashes: `qwen 4` finds Qwen4-35B-A3B. Until
Strata is installed, **Show them** installs it in the home folder and loads its list, which needs no
password. **Use** asks for the password, installs `llama-cpp` and `ggml-vulkan` if there is no
`llama-server`, as **Start** and **Restart** do, then writes `/etc/tessos/strata.conf` and `ai.conf`
and restarts `tess-strata@<user>.service`. The first model chosen also enables the service; later
ones leave that as the owner set it.

**Start with the computer** enables or disables the service, with the password, and leaves a running
model running. **Free the graphics card now** takes the model off the card at once, game or not, until
it is turned off or the computer restarts. It is for games that Steam or `gamemoderun` didn't start,
and needs no password, since the flag it sets is the owner's own (see
[the model on this computer](../strata/index.md#while-a-game-runs)).

Below it are the provider in `/etc/tessos/ai.conf` (`tess-agent::Strata`) with a connection test,
and the models and location of the shared store (`tess-models list`).

### About

The motherboard with its version and BIOS, the processor, the memory modules and free slots, the
graphics cards with their memory and driver, the built-in drives, the monitors, the network adapters
and a laptop's battery with its health. A part the computer lacks isn't shown, nor is what a maker
left unfilled in the firmware ("Default string").

It is all read without the password, from `/sys`, `/proc`, `lsblk`, `nvidia-smi` where NVIDIA's
driver runs, and udev, which reads the memory modules from the firmware's tables at start. The names
of PCI devices come from `hwdata`. Serial numbers are left out, so the page can be shared.

## The password dialog

A change to `/etc/tessos` or a systemd service asks for the owner's password in a dialog that
floats over the window. Any page can use it: it hands the dialog a sentence saying what will happen
and a job. The dialog checks the password with `sudo -v` and stays open on a wrong one, then runs the
job off the UI thread, each command through `sudo -S`, and the page gets its outcome. Cancelling
gives none. In simulation the job is never run.
