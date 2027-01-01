---
name: tess-files
description: The TessOS file browser (Super+F), the file picker of other apps, and search by meaning with a small model on the processor. Use when using or changing anything in crates/files.
---

# tess-files

What it offers and why: `docs/files/index.md`.

## Modules

- `src/main.rs`: the command line. One program is the window, the picker (`--picker`), the icons on
  the desktop (`--desktop`, or the name `tess-desktop`), two D-Bus services (`--portal`, `--manager`) and the search by meaning (`--index`).
- `src/view/mod.rs`: `Files`, the window's state: tabs, `Act` (everything the owner can do, whether
  from a button, menu or key), keys, opening, searching, dropping.
- `src/view/`: `list.rs` (rows, tiles, selecting), `bars.rs` (tabs, toolbar, search, preview,
  status, picker), `side.rs` (sidebar, running operations), `drag.rs` (files held by the mouse), `menu.rs`, `dialogs.rs`, `tests.rs`.
- `src/view/desk.rs`: the desktop: `Desk` holds each icon's monitor and place (merged into
  `~/.local/state/tessos/desktop-icons` under a `FileLock` across per-monitor instances), `desk_part`
  draws this monitor's icons and `desk_act` turns or drops the `Act`s that need tabs. `Files::desk`
  is set only there.
- `src/work.rs`: `Work::run` runs a job on a thread; the job sends back closures that change `Files`.
- `src/entry.rs`: a file as the lists show it, sorting, and sizes and dates in words.
- `src/ops.rs`: every change to files (`Op`), its progress, and the steps that undo it.
- `src/archive.rs`: listing archives, taking entries out (`extract`, `unpack_temp`), passwords and
  locked packing. `bsdtar`, `7z` and the compressors do the work.
- `src/view/archive.rs`: looking into an archive (`Where::Archive`), the *Extract all* and password
  dialogs, and `archive_act`, which every `Act` goes through while an archive is open.
- `src/view/across.rs`: the one selection over the desktops of all monitors. Each instance listens
  on a socket named after its monitor and tells the others (`g1::ipc`) the selected paths and what of
  the box is theirs to draw; `Files::share` sends what changed in a frame, and what is `heard` is not
  sent on. The instance that draws the box works out the icons under it on every monitor
  (`Desk::under_on`), so `selected` holds files of all of them, and `Tab::chosen` reads all entries
  on the desktop. Monitor places come from Hyprland's `j/monitors`, less what bars reserve.
- `src/trash.rs`, `src/places.rs`, `src/clipboard.rs`: the freedesktop trash, the bookmarks GTK
  programs share, and files on the clipboard through `wl-clipboard`.
- `src/lib.rs`: the library `apps`, `paths` and `picker` are in, which `tess-settings` uses too.
- `src/picker.rs`: what goes between the picker's window and who opens it, and `pick_file` for other
  TessOS apps.
- `src/apps.rs`: file types, `.desktop` files, default programs, the terminal, and shortcuts
  (`shortcut`, `trusted`, `installed_name`, `shortcut_icon`). `Programs` answers
  many lookups from one reading. `App::start_in` puts an app on its graphics card
  ([`tess_gpu`](../tess-gpu/SKILL.md)).
- `src/drives.rs` (udisks through `tess_disks::udisks`), `src/shares.rs` (gvfs through `gio`).
- `src/thumbs.rs`: previews that [`tess-preview`](../tess-preview/SKILL.md) makes in a process of its own, kept in
  `~/.cache/tessos`; `maker` says which files have none,
  and the icons of shortcuts, found by `tess_bar::icons`. A missing icon is looked for again.
- `src/search.rs`: search by name. `src/engine.rs`: the model and the `llama-server` that runs it.
  `src/index.rs`: the background program that reads files and answers searches by meaning.
- `files/hyprland-mimeapps.list`: [what opens files](../../../docs/desktop/index.md#opening-files)
  until the owner chooses; its apps are in the installer's `PACKAGES`.
- `src/portal.rs`: `org.freedesktop.impl.portal.FileChooser` and `org.freedesktop.FileManager1`.
  `src/pick.rs`: which files a picker's filters let through.
- `src/settings.rs`, `src/paths.rs`, `src/sys.rs`: `files.conf`, paths and their names, local time from libc.
- `files/`: what the package installs beside the binary.

## How it's built

- `render` never touches a disk or waits for a program. Buttons push an `Act`; after the frame is
  built `Files::act` runs it, and anything slow goes through `Work::run`.
- The parts are built in `ornate`; the window itself is only `Appearance::window_fill`, see-through in
  Glass for Hyprland's blur. Don't add `theme_backdrop`: it covers the blurred desktop.
- Each tab has an id and each search its own `stop`, so an answer for a folder or query the owner has
  left is dropped.
- The lists build only what is on screen, at places `list::Layout` works out from the file count.
- One thread lists the open folder every second and reloads the theme. Shares are asked every ten.
- The desktop is a widget of `tess-shell` over every monitor (`monitor = all`) on the bottom layer,
  with the keyboard on demand. Each instance shows only the icons assigned to its monitor (unplaced
  files and icons from unplugged monitors fall back to the primary monitor closest to `0, 0`),
  watches `desktop-icons` and `Monitors` for changes, and merges edits under `desktop-icons.lock`.
  It follows the theme itself, so the shell doesn't restart it. Without Vulkan it waits instead of
  ending, or the shell would start it again.
- An entry in an archive has the path `archive/inside` and `mode == 0`: no such file exists, so
  nothing may read it. `archive_act` drops what would change it; a new `Act` that touches files has
  to be listed there.
- Reading an archive goes through `Files::unlocked`, which asks for the password and then goes on
  with a `Then`.
- `7z` reads a password from its input. Never pass one as an argument, and keep it in `Secret`, whose
  `Debug` shows nothing.
- `7z` opens zip, 7z and rar. Without it `bsdtar` reads those that aren't locked.
- Extracting goes into a hidden folder first and what arrives is moved from there, so stopping or a
  failure leaves nothing. Files taken out to open or copy are in `~/.cache/tessos/archives`, and the
  next window removes those of windows that are gone, except what is on the clipboard.
- The portal starts `tess-files --picker` per request, writes a `picker::Request` to its stdin and reads
  a `picker::Answer` from its stdout. Nothing else may print there.
- The index listens on `$XDG_RUNTIME_DIR/tessos/files-index.sock` for its own user only.
  `~/.config/tessos/files-meaning` marks it as on, and `tess-files-index.service` starts it at login.
- `llama-server` listens on the loopback address only, with `--device none`, and dies with its parent.

## Invariants

- Nothing is replaced or deleted without the owner choosing it. Copies are written to a `.part` file
  and renamed, and a move across drives deletes the original only after the copy is complete.
- `ops.rs` refuses to delete, move or trash the root, the home folder and the system's folders.
- A shortcut that isn't `trusted` never starts without the owner seeing its command.
- `Entry::name` is the file's name everywhere; only `tile` on the desktop shows `Entry::desk_name`.
- Files that look like they hold secrets are never read by the index (`index.rs`).
- The model is pinned by commit, size and SHA-256 in `engine.rs`. Another model gives other numbers,
  so changing it also needs a new index file.
- The picker's window title (`PICKER_TITLE`) is matched by a rule in
  `crates/installer/files/hyprland.lua` that lets it float.

## Changing it

- `cargo test -p tess-files` runs everything, including clicks, keys and drags in a window without a
  display. Tests set `Files::settings` directly: `Act`s that change settings write the owner's file.
- `cargo run -p tess-files` opens the window on any Linux desktop, and with `-- --desktop` the icons on
  one with layer-shell.
- A new `Act` that needs tabs, the toolbar or the sidebar goes into `Files::desk_act` too.
- Text is only sent to a focused element, so the list takes the focus whenever nothing else has it.
- What is in `Files::running` ends with the process, so every way to close the window goes through
  `Files::close`, which asks (`Dialog::Close`); `closing` then waits for it.
- A press on a file is `Drag`; past `START` the system gets it through `Cx::start_drag_out`, and from
  then on (`Drag::out`) this window's own files come back through `cx.files_over` like another
  program's. `holding` covers both that and the drag inside the window that remains without Wayland.
  A new place to drop on calls `drop_here` while it is built, or adds a `Target`.
- Files dragged out of an archive have `Drag::packed`: `take_out` unpacks them when the mouse moves, and
  the system gets the drag when they are `ready`. Let go of before that, they wait in `landing`.
- Real drags are tested in `tess-compositor --headless` with a virtual pointer, always with `-c` and
  an `XDG_RUNTIME_DIR` and `HOME` of its own.
- `ui_icon_button` gives its element an id of its own; add `.id(..)` to find it in a test.
- Don't pass `llama-server` flags that only some versions have. Unknown flags stop it from starting.
- `Super+F` is bound in `crates/installer/files/hyprland.lua` and listed in
  `crates/settings/src/keybinds.rs`; a test there keeps the two the same.
- A new program it calls goes into `pkg/tess-files/PKGBUILD`.
- The tests with passwords need `7z` on `PATH` and say `skipped` without it.

Interface text is wrapped for translation, by the rules in the `new-app` skill. `label()` of
`Kind` and `SortBy` is parsed, stored and sent to the search model, so it stays English; `title()`
is what the window shows. File names the app makes and the picker window's title stay as they are.
