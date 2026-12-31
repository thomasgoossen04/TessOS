---
name: g1-terminal
description: Working with g1-terminal - a terminal panel for g1-ui that runs a shell or command line program on a pseudoterminal, emulated by libghostty-vt loaded at runtime - Terminal, TerminalOptions, Emulator, Screen, Colors. Use when using g1::terminal or changing anything in crates/terminal.
---

# g1-terminal

User-facing docs: `docs/terminal/index.md`. Example: `examples/terminal` (a terminal window).

## What's in it

| Item | For | File |
|---|---|---|
| `Terminal`, `TerminalOptions` | the widget: PTY, threads, input handling | `src/terminal.rs` |
| `Remote`, `Terminal::attach` | a program that isn't a child of this process | `src/terminal.rs` |
| `Emulator`, `EmulatorOptions`, `Selection`, `MouseEvent` | the emulator without process or window | `src/emulator.rs`, `src/input.rs` |
| `Screen`, `Cell`, `Cursor`, `Colors`, `Rgb`, `Scrollbar` | plain data | `src/screen.rs` |
| (private) drawing | `Screen` to `DrawCommand`s, fonts and fallback, shapes | `src/draw.rs` |
| (private) FFI | hand-written bindings and the symbol table | `src/ffi.rs`, `src/sys/` |

The PTY is `g1-proc`'s `spawn_pty`; `canvas`, `capture_input`, `Cx::events`, clipboard and `Waker`
are `g1-ui`'s.

## How it's built

- **libghostty-vt** is a native dependency loaded with `dlopen`/`LoadLibraryW`, not a crate, so
  `deps.allow` does not list it. A new function is one line in the `api!` table.
- **The FFI mirrors `ghostty/vt.h` by hand.** A wrong layout corrupts memory or silently reads
  zeros: C aligns the unions in `GhosttyPoint` and `GhosttyTerminalScrollViewport` to 8. When
  adding a struct, compare `sizeof` and `offsetof` with a small C program against the header and
  add the assertions to `ffi.rs`. Sized structs need their `size` field set.
- **Callbacks** write to the boxed `Effects` the library holds a pointer to.
- **Threads:** the output thread locks `Shared`, feeds the emulator, queues replies and wakes the
  view. All writes go through a channel to the input thread, so a full PTY never blocks the UI or
  deadlocks against replies.
- **Fonts** are found by file name in `sys::font_files`, not with `Font::load_system`, which knows
  only a fixed list of files.
- **Synchronized output** (mode 2026) keeps the last screen for up to 0.2 s.
- **A frame in which nothing changed costs nothing.** `Terminal` keeps one `Screen` and brings it
  up to date with `Emulator::update`, which reads only the rows the library's render state marks
  dirty and then clears the marks. Output is all the marks are trusted for: whatever else changes
  the screen (`resize`, scrolling, a selection, `set_colors`) sets `Emulator::stale`, which makes
  the next update read every row, and so must any new method that does. `Emulator::screen` reads
  every row and leaves the marks, so it can be called in between. The draw commands are kept with
  what they were drawn for (`Drawn`) and made again when the screen or that changes; anything new
  that `draw` depends on belongs in `Drawn`. `an_updated_screen_is_the_whole_screen_..` compares
  the two reads after each kind of change: add to it when adding one.
- **Keys:** a `KeyDown` and the `Text` right after it are one key press. `Text` alone is a composed
  character. A printable key with no text is a dead key and sends nothing.

## Changing it

- Tests in `tests/terminal.rs` need the library and pass with a note without it. Run them with
  `G1_GHOSTTY_VT=/path/libghostty-vt.so cargo test -p g1-terminal` and check nothing says
  `skipped` (`-- --nocapture`).
- The window path (focus, clipboard, resize) is tested on a headless compositor as in the `g1-gpu`
  skill's "Windows" section; keys come from a `zwp_virtual_keyboard_v1` client.
- Looks can only be judged by the human: ask them to run `cargo run -p example-terminal`.
