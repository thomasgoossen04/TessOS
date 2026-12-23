---
name: tess-clipboard
description: The clipboard history (Super+V) - keeps copied text, pictures and files in memory, searches them and pastes one. Use when using or changing anything in crates/clipboard.
---

# tess-clipboard

What it does, what it keeps and its keys: [the docs](../../../docs/clipboard/index.md).

- `src/main.rs`: the commands, which go over `$XDG_RUNTIME_DIR/tess-clipboard-$WAYLAND_DISPLAY.sock`
  to the process of `serve`; that process, which keeps the history; and `show`, the process of the
  panel, which asks it for `list` and `thumb` and sends `remove`, `clear`, `copy` and `paste`.
- `src/watch.rs`: runs `wl-paste --watch`, which runs `tess-clipboard changed` at each change; chooses
  the type to keep and makes the small copies of pictures with ImageMagick.
- `src/history.rs`: the entries, their limits, previews and the search.
- `src/view.rs`: the panel. `src/paste.rs`: copies an entry and presses the paste shortcut.

## Invariants

- The process that stays never opens a window: the graphics driver's memory (80 MB and more) would stay
  with it. Whatever shows something runs in `show`.
- `show` ends with its standard input, which is how `toggle` closes it.
- The panel only gets previews, search text and small copies. `SEARCHED` keeps the list within
  `g1::ipc::MAX_MESSAGE_BYTES`; a test checks it.
- What was copied is never written to a disk, a log or a command's arguments. It goes through pipes.
- Passwords stay out: `CLIPBOARD_STATE=sensitive` and the type `x-kde-passwordManagerHint` are both
  checked, the type again after reading, since the clipboard can change in between.
- `wl-paste` waits for the program that copied, which may hang, so it runs under `timeout` and off the
  interface's thread.
- The watcher ends with the process (`setpriv --pdeathsig`), or there would be two after a crash.
- Pasting uses Hyprland's `send_shortcut`, which presses real keys. `wtype` has a keyboard layout of
  its own, which programs on g1 misread. It comes after the panel closed, when the window has the
  keyboard again.
- Copying an entry again tells the watcher too; `History::add` moves it to the top.

## Changing it

`cargo test -p tess-clipboard` runs the panel headless, and `cargo run -p tess-clipboard -- --simulate`
shows it without touching the clipboard. Test watching and pasting in the VM. On an installed system
`tess fork clipboard` builds a changed one; it takes over at the next login.

Super+V and `serve` are in `crates/installer/files/hyprland.lua`, and the shortcut in
`crates/settings/src/keybinds.rs`. A program it runs goes in the `depends` of
`pkg/tess-clipboard/PKGBUILD`.
