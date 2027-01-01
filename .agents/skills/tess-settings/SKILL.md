---
name: tess-settings
description: The system settings app - appearance, displays, sound, about and the pages of the other areas. Use when using or changing anything in crates/settings.
---

# tess-settings

What each page does and the files it writes: [the docs](../../../docs/settings/index.md).

## Modules

- `src/main.rs`: the command line (`--simulate`, `--page <name>`) and the window.
- `src/words.rs`: `in_language`, the translation of the tables the pages are made from (page names,
  shortcuts, fan modes). A new entry in such a table needs its line there. Elsewhere text is wrapped
  in `tr!` where it is made. What is compared, stored, written to a config or passed to a program
  stays English: a translated name never builds a key.
- `src/view.rs`: `Settings`, the `g1::ui::View`: the sidebar (`GROUPS`, folded per group, and the
  search, which filters with `Page::matches`), `Page` with its title, icon, summary, search
  `keywords` and `--page` name.
  A page's state is read again each time it is opened (`refresh`). `SIDEBAR + CONTENT_MIN` is the
  window's `min_size`; every dropdown is `select_scrolling` with `MENU_ROWS`, and a switch that
  needs its own id is `switch(id, on)`, since `.id(..)` on g1's switch stops its clicks. The sidebar and page
  are built in `ornate`, `app_shell` outside it, which keeps the theme's backdrop off; its
  background is `Appearance::window_fill`, see-through in Glass, or in any theme by choice, for Hyprland's blur, in a window
  that is always `transparent`.
- `src/accounts.rs`: the Accounts page and the owner's card at the top of the sidebar, which opens it;
  the page is in no group and draws its own title. `src/people.rs`: reading the accounts and the
  changes to them (`create`, `delete`, `set_group`, ..), which take a `Sudo`. `PERMISSIONS` are the
  groups on offer.
- `src/work.rs`: `Work` runs jobs on threads and wakes the window; `home` is `None` in simulation.
  `Job::poll` takes a finished job's result.
- `src/appearance.rs`: the Appearance page (the icon set row shows `UiIcon` samples drawn in the
  chosen look; the opacity slider only saves `theme.conf`; the custom color hides while a palette is worn). It applies a look with
  `tess_bar::theme::apply`, which quick settings shares: `theme.conf`,
  the window frame and title bar plugin in `desktop.lua` (`tess_bar::set_window_frame`,
  `set_desktop_layout`), `tess_ui::Appearance::apply_desktop`, `tess_ui::prompt::refresh`, then
  `hyprctl reload`. The blur choice is `tess_bar::Blur`, kept in `desktop.lua` (`Block::Blur`) and saved by the
  same `job`, so that the two never write the file at once. Its section *Start of the computer* compares `/etc/tessos/boot-theme.conf`
  with the theme and runs `tess-boot-theme` through `Admin`.
- `src/wallpaper.rs`: the Wallpaper page over `tess_wallpaper`'s `Config`, `Scene`, `catalog` and `engine`. One
  download at a time; pictures of the tiles are decoded by `magick` on a thread. The icons on the
  desktop are `tess_bar::set_desktop_icons`.
- `src/displays.rs`: `j/monitors all` into `Display`, `monitor_lua`, whose `output` picks the
  description over the connector, which can change with each start, `fitting_scale` (Hyprland reports any other scale as an error), the try-then-keep flow
  (`Stage`) and the displays block of `desktop.lua` (`tess_bar::Block::Displays`).
- `src/compositor.rs`: `CompositorSection` below the Displays page: which compositor runs, and the
  dialog that warns before the session restarts. `switch` writes what `tess-greeter session` reads and
  ends the session. `open_apps` is the list of programs with windows that it leaves in
  `$XDG_RUNTIME_DIR/tess-session-apps`: a workspace, a tab and a shell command on each line.
- `src/keep.rs`: `--keep-compositor`, the window that asks whether to keep Tess Compositor, which starts
  it when `TESS_TRIAL` is set.
- `src/arrange.rs`: the map on the Displays page. `map` draws it and follows the drag; `drop_at`,
  `resize`, `snap` and `join` are the geometry, on `Area`s in logical pixels: monitors always touch
  and never overlap.
- `src/oled.rs`: `OledRows`, the OLED protection of each monitor on the Displays page. It saves at
  once through `tess_bar::oled::save`, apart from the page's **Apply**. `saver_hint` says when
  the screen saver never shows, for which the page also reads the Power page's time. Hold `hypr::writing` while
  changing `desktop.lua`.
- `src/sound.rs`: the Sound page over `tess_bar::audio`, whose `worker` runs changes in order on a
  thread and drops volume changes a later one replaces.
- `src/bar.rs`: the Bar & dock page: `tess_bar::SetupPanels` read from and applied to `bar.conf` and
  `shell.conf`, and to the choices setup saved (`appearance::save_setup_state`).
- `src/admin.rs`: `Admin`, the password dialog over the whole window (`app_shell`'s overlay).
  `Admin::ask(what, job)` returns a receiver for the job's `Outcome`; the job gets a `Sudo` that runs
  commands and writes files as root, and `feed`s a program input that no command line may show. It checks the password first and keeps itself open on a
  wrong one; cancelling closes the receiver without an outcome. Never runs a job in simulation.
- `src/network.rs`: the Network page: `tess_bar::wifi` and `tess_bar::wired`, read every three
  seconds while shown; the passphrase row under the network being joined. Row buttons get ids from
  the network's object (`row_button`) so a list that reorders keeps clicks on the right row.
- `src/vpn/mod.rs`: the VPN page: `Vpn`s from `/etc/tessos/vpn`, their units' states, and the jobs that
  add and remove them through `Admin`. `src/vpn/import.rs`: `read` writes a new
  configuration from a WireGuard or OpenVPN file, never copying a line of it. `INTERFACE`, `PEER` and
  `SAFE` are the settings it keeps. Before adding one, check in the program's manual that no form of it
  runs, loads, reads or writes a file. `files/tess-vpn.rules` is the polkit rule.
- `src/bluetooth.rs`: the Bluetooth page: `tess_bar::bluetooth`, read every three seconds while
  shown; a search holds its own thread for `SEARCH`, since BlueZ ends it with the connection.
  **Advanced** calls `use_only`, with an adapter's address, since `hciN` changes whenever it is reset.
  `files/tess-bluetooth.rules` keeps dongles awake that fail after USB power saving; it runs when the
  adapter is added, because `btusb` turns power saving on just before. Add another dongle's USB id
  there once its log shows `tx timeout` after idling.
- `src/headset.rs`: a headset's microphone on or off on the Bluetooth page: a WirePlumber rule per address
  that gives the stand-in microphone (`bluez_input.<address>`) the media class `Tess/Hidden`. A class
  with `Audio` in it, such as `Audio/Source/Internal`, still gets linked to programs that record. `set`
  restarts WirePlumber and connects the headset again. Try rules on a PipeWire of your own, with its own
  `XDG_RUNTIME_DIR` and a WirePlumber profile without `hardware.bluetooth`, never on the owner's.
- `src/input.rs`: the Keyboard & mouse page: `Input`, one line of Lua that `eval` applies and the
  input block keeps, read back with `Input::read`. Sliders apply while dragged and save when let go.
  `set_computer` gives the login screen, console and initramfs the layout through `Admin`;
  `tess_ui::keyboard` holds the layouts and the line in the system's Hyprland configs.
- `src/graphics.rs`: the Graphics page over [`tess_gpu`](../tess-gpu/SKILL.md): the cards, the
  mode and each app's card in `graphics.conf`.
- `src/power.rs`: the Power page: `tess_bar::profiles` and `tess_shell::idle::Times`. Saving the
  times has Hyprland run `tess-shell idle`, which restarts Hypridle.
- `src/fans/`: fan control ([why and how](../../../docs/settings/fans.md)), in the crate's library since
  the page and the service share it. `config.rs`: `Config`, the JSON of `/etc/tessos/fans.json`;
  `check` is what the service trusts, so a new field gets its range there and an `nserde` default.
  `engine.rs`: `wanted`, the speed a `Fan` asks for, and `Engine`, which adds the margin, the speed of
  change, the limit and missing sensors; it touches no hardware. `hardware.rs`: `hwmon`, the stable
  ids and the names. `nvidia.rs`: NVML, loaded at run time.
- `src/bin/tess-fans.rs`: the service, its socket, and `on`, `off` and `detect`, which the page runs
  through `Admin`. It writes how a fan was to `/run/tess-fans/taken` before it changes it.
  `files/tess-fans.service` runs `tess-fans release` after it, however it ended.
- `src/fan_page.rs`: the Fans page. It edits a copy of `Config` and sends all of it when the mouse is up.
  `src/fan_chart.rs`: the chart whose points are dragged.
- `src/memory.rs`: the Memory page over `tess-memory report`, read every two seconds while shown, and
  its changes through `Admin`. `src/bin/tess-memory.rs` is that helper: zram, the page file on its own
  btrfs subvolume and earlyoom's limits. [Why it works this way](../../../docs/settings/memory.md).
  `files/earlyoom.conf` is earlyoom's drop-in. The installer writes the same zram and sysctl files,
  which a test compares.
- `src/keybinds.rs`: the Keybinds page: `ACTIONS` mirrors the shortcuts of
  `crates/installer/files/hyprland.lua` (a test compares them), `Binds` is the keybinds block, whose
  lines end in the action's id. A new shortcut in `hyprland.lua` gets an entry in `ACTIONS`, or in
  `Keys::fixed` and `fixed` when it can't change.
- `src/default_apps.rs`: the Default apps page: `KINDS` (each kind's first type decides which apps
  are on offer) over `tess_files::apps::Programs`, saved one at a time with `set_default`.
- `src/datetime.rs`: the Date & time page: `timedatectl` through `Admin` for the time zone, network time
  and the clock, and the clocks' formats in `bar.conf` and `shell.conf`. `with_hours` changes any format
  between 24 and 12 hours; `BarFormat` knows the formats the page can make, and others are the owner's.
  The page also sets the interface language through `tess_ui::i18n`.
- `src/widgets.rs`: the Widgets page: `Edit`s to `shell.conf`, applied to the page's copy at once and
  to the file as it is when they are saved. Turning a widget off sets `enabled = false`. A setting of
  the clock goes in here when `tess-clock` gets one.
- `src/plugins.rs`: the Plugins page over `tess_store::plugins` and `plugins_ui`. `has_page` says
  whether the plugin of a page is installed, read at start; `Settings::offers` hides the page
  without it.
- `src/syncthing/`: the page of the plugin `syncthing` ([docs](../../../docs/plugins/syncthing.md)).
  - `api.rs`: finds the address and key in `config.xml`, sends requests; `curl` for TLS and sockets.
  - `state.rs`: `State`, all the page shows, read by `State::read` and kept fresh with the events;
    the words and colors for folders and devices; `sample` over `sample.json`.
  - `mod.rs`: `SyncthingPage`, the main page, its notices and `Screen`s. What the owner asks for is a
    `Go`; changes are `Step`s that run in order on a worker.
  - `folder.rs`, `device.rs`, `options.rs`: the editors, which turn into `Step`s. `info.rs`: the
    lists that open from the page.
  - `form.rs`: `Form`, rows that edit a `JsonValue` by path (`options.natEnabled`).
- `src/tailscale.rs`: the page of the plugin `tailscale` ([docs](../../../docs/plugins/tailscale.md)),
  over the `tailscale` command. `start_login` runs `tailscale up` until the owner logged in; the page
  to open comes from `AuthURL` in the state. Try commands on a daemon of your own: `tailscaled
  --tun=userspace-networking --statedir=DIR --socket=DIR/s.sock --no-logs-no-support`.
- `src/music.rs`: the page of the plugin `music` ([docs](../../../docs/music/index.md)). It writes
  `music.conf` through `tess_music::Config`, and the widget's section of `shell.conf`.
- `src/json.rs`: reading and changing a `JsonValue` by path.
- `src/snapshots.rs`: the Snapshots page: `tess_store::snapshots` and `snapshots_ui` with the shared
  password dialog.
- `src/startup.rs`: the Startup page over `tess-boot report`, `enroll` and `tpm` of `tess-setup`. The
  passphrase and PIN go through `Sudo::feed`.
- `src/updates.rs`: the Updates page, with the switch of `tess_shell::migrate`: shares `tess_store::pacman` and `tess_store::updates_ui`
  with `tess-store`, runs `pacman -Syu` (and optional `yay -Sua`) through `Admin`, and offers a
  button to open `tess-store`. The update and its progress are `tess_store::progress`, which gets the
  lines of pacman from `Sudo::follow`; yay runs sudo itself, so it gets `Sudo::password`. `src/channel.rs`: `Channel`, release or nightly builds, read from
  `/etc/pacman.conf` and changed by `files/tess-channel`, which the installer also runs (`trust`).
- `src/ai.rs`: the AI page: the local model's status (`tess_strata::status`, read every two seconds
  while shown) with the download's progress and speed, the model list (`src/models.rs`), the switch
  that starts the service with the computer (`Change::Startup`; choosing a model enables the service
  only the first time), the switch that frees the graphics card (`tess_strata::games`), the provider (`/etc/tessos/ai.conf`, connection test) and the model
  store (`tess-models list`). Changes go through `Admin`; `install_llama` adds the packages of the
  installer's `SERVER` list when they are missing, so keep `LLAMA_PACKAGES` the same.
- `src/models.rs`: `Picker`, the AI page's model list: `llama_models` and `tess_strata::catalog`, read
  on a thread once Strata is installed, grouped by `family_title`. `Computer::suits` decides what the
  filter hides. `render` returns the model whose **Use** was clicked; `ai.rs` applies it. `sample` is
  what simulation shows.
- `src/about.rs`: `/proc`, `/etc/os-release` and `pacman -Q` for the About page.
- `src/hardware.rs`: the hardware on the About page as titled `(name, value)` rows. The readers take
  text or a folder, so tests give them their own. Add no serial numbers.
- `src/hypr.rs`: requests over Hyprland's `.socket.sock`; `eval` runs Lua in the session (one line);
  `save_block` writes a block of `desktop.lua`.
- `files/tess-settings.desktop`: the menu entry, in the `Settings` category, which the start menu's
  `settings` pin finds first.

## Invariants

- The UI thread never runs a command or touches the socket: everything goes through `Work` or the
  sound worker.
- Simulation reads and changes nothing on the computer; each page has a `sample`.
- Lua sent to Hyprland or written to `desktop.lua` only holds values filtered to the characters
  they need (`connector`, the mode digits, `xkb`) or is quoted (`quote`), so a name can't break out
  of its string.
- `desktop.lua` belongs to desktop setup and the bar too: change only the frame, the plugin line
  and the blocks (`tess_bar::Block`), and keep the rest. Setup carries the blocks over
  (`tess_bar::keep_settings_blocks`).
- A display change is saved only after **Keep changes**.
- Anything that needs root goes through `Admin`; a page never runs `sudo` or asks for a password
  itself. Fan control asks for it once, to turn on; from then on the service takes changes over a
  socket that only `wheel` can open, and checks them.
- A fan that the service took always goes back to the hardware: test that for every way it can end.
- Never set fans on the development host. Run `tess-fans run` in `unshare --user --map-root-user
  --mount` with a folder of fake `hwmon` files mounted over `/sys/class/hwmon`, a tmpfs on `/run` and
  `/etc/tessos`, and an `/etc/group` whose `wheel` is group 0.

- A change to Syncthing's configuration is a `Step::Config`, which edits the one that is there when
  it runs. Never write back the page's copy.
- Never run or test against the owner's own Syncthing: start one with `syncthing serve --home DIR` on
  another port, and give `Api::open` a home whose `.local/state/syncthing` is that folder.

## Adding a page

Add it to `Page` (all its `match`es, `keywords` included), `Page::ALL` and a group in `GROUPS`, give it a module with
`new`, `refresh`, `poll` and `render` like `sound.rs`, and wire those into `Settings`. Describe it
in the docs' table. A page of a plugin is also in `Page::of_plugin`, and its name is the `settings` of
the plugin's manifest. Reading and changing what quick settings also shows belongs in the `tess-bar`
library.

## Changing it

`cargo test -p tess-settings` covers the parsers, the Lua, every page in every theme and clicks on
the sidebar and theme tiles. Preview with `cargo run -p tess-settings -- --simulate`. Test real
changes in the VM; on an installed system `tess fork settings` builds a changed one.
