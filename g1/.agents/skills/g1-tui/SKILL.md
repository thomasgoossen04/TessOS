---
name: g1-tui
description: Working with g1-tui - full-screen terminal interfaces with a ratatui-style API and no ratatui dependency, for terminals and the bare Linux console - Terminal, Frame, Buffer, Layout, Style, Line/Text, Block, Paragraph, List, Input, events. Use when using g1::tui or changing anything in crates/tui.
---

# g1-tui

User-facing docs live in `docs/tui/`. The developer API mirrors ratatui's names; the crate depends on
`g1-core` only, never on ratatui or crossterm.

## Files

| File | Holds |
|---|---|
| `src/lib.rs` | exports and `Error` |
| `src/terminal.rs` | `Terminal`, `Frame`, the cell diff, panic restore |
| `src/raw.rs` | `RawTerminal`, the terminal without a screen on it |
| `src/event.rs` | `Event` types and the byte decoder |
| `src/buffer.rs` | `Cell`, `Buffer`, wide characters |
| `src/text.rs` | `Span`, `Line`, `Text`, `char_width`, word wrap |
| `src/layout.rs`, `src/geometry.rs`, `src/style.rs` | splitting, rectangles, colors and SGR |
| `src/widgets/` | `Block`, `Paragraph`, `List`, `Input`, `Clear`, the traits |
| `src/sys/` | `Console`: `/dev/tty` through libc calls on Unix, `CONIN$`/`CONOUT$` on Windows |

## Rules

- Control characters never reach the terminal: all text goes through `Buffer::set_char`, which
  filters with `text::printable`. Text from a model or a log is untrusted.
- Every glyph the widgets draw by default is in the Linux console font.
- A wide character is a cell followed by a `'\0'` cell; writes keep the pair whole.
- Every mode `ENTER` turns on, `LEAVE` turns off.
- Widgets and the decoder are tested without a terminal, through `Buffer::rows` and byte strings.
