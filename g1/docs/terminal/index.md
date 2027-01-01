# g1-terminal

A terminal inside a `g1-ui` view, like the panel of a code editor: a shell or a command line
program runs on a pseudoterminal, and its screen is one element of your UI. Programs behave as they
do in any terminal, so interactive tools such as agent command line programs run unchanged.

```rust,no_run
use g1_terminal::{Terminal, TerminalOptions};
use g1_ui::{AppOptions, Cx, Element, View, column};
use std::process::Command;

struct App {
    terminal: Terminal,
}

impl View for App {
    fn render(&mut self, cx: &mut Cx) -> Element {
        if self.terminal.exit_status().is_some() {
            cx.close();
        }
        column().full_size().child(self.terminal.view(cx, "terminal"))
    }
}

let terminal = Terminal::spawn(Command::new("bash"), TerminalOptions::default())?;
g1_ui::run(&mut App { terminal }, AppOptions::default())?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

With the umbrella crate, enable the `terminal` feature and use `g1::terminal`.

## libghostty-vt

Escape sequences, the screen, scrollback, selection and the encoding of keys and mouse events come
from [libghostty-vt](https://github.com/ghostty-org/ghostty), the terminal core of Ghostty, major
version 1. Terminal emulation is a long tail of behavior that programs depend on, which is why it is
not written here. The library is loaded when the first terminal is made, so building needs neither
it nor Zig, and a program without it gets `Error::Library`.

It is looked for in this order: the path in `G1_GHOSTTY_VT`, next to the program, then the system's
library path, as `libghostty-vt.so.1` (Linux), `libghostty-vt.1.dylib` (macOS) or `ghostty-vt.dll`
(Windows). Arch Linux packages it as `libghostty-vt`; elsewhere build it from Ghostty's source or
ship it next to your program.

## Using a terminal

`Terminal::spawn` runs any `std::process::Command`, so arguments, environment and working directory
are set the usual way. `view(cx, id)` returns the element, which fills the space its parent gives it
and resizes the program to match. Call it in every frame the terminal is visible. A terminal that
is not shown keeps running and keeps its screen, so tabs are a `Vec<Terminal>` and one `view`.

| Call | For |
|---|---|
| `send`, `paste` | typing into the program from your code; `paste` also scrolls to the bottom |
| `title`, `take_bell`, `exit_status` | tab labels and notifications |
| `id` | the process id of a program it started, such as for finding out what a shell runs |
| `screen`, `selection_text` | reading what it shows |
| `font_size`, `set_font_size` | zoom |
| `set_colors` | following a theme that changes; it recolors what is on the screen and tells programs that asked (mode 2031) whether it is dark or light |

While its element is focused the terminal gets every key except your shortcuts. It also has:

- files dropped on it, whose paths are typed, quoted for a shell
- copy with Ctrl+Shift+C or Super+C; paste with Ctrl+Shift+V, Super+V, Shift+Insert or the middle
  button
- selecting by dragging, words by double click and lines by triple click
- scrollback with the wheel, or Shift with PageUp, PageDown, Home and End
- mouse reporting to programs that ask for it, where Shift selects instead

Ctrl with the wheel does nothing in the terminal: it is left to the application, which can read it
from `Cx::events` and call `set_font_size`, as the example does.

## Text

Without a `font` in the options, the first of JetBrains Mono, DejaVu Sans Mono, Noto Sans Mono,
Liberation Mono, Ubuntu Mono and Consolas found in the system's font directories is used, with its
bold and italic faces. Characters it lacks come from DejaVu, the Noto symbol fonts, Segoe UI Symbol
and, for the icons of prompt themes such as Powerline ones, Symbols Nerd Font Mono (on Arch:
`ttf-nerd-fonts-symbols-mono`). Block, braille, straight box drawing characters and Powerline's
solid arrows are drawn as rectangles so that they join. Fonts are those `g1-ui`
reads: TrueType outlines, without color glyphs, shaping or ligatures.

## A program elsewhere

`Terminal::attach` shows a program that this process didn't start, such as one on another computer. It
takes a reader with what the program prints, a writer that gets what is typed, and a `Remote`, which
passes on the terminal's size and says how the program ended. The reader blocks while there is
nothing to show; the terminal has a thread for it.

## Without a window

`Emulator` is the terminal alone: `write` what a program printed, read the `screen`, send
`take_replies` back, and encode input with `key`, `mouse` and `paste`.

```rust,no_run
use g1_terminal::{Emulator, EmulatorOptions};

let mut emulator = Emulator::new(80, 24, EmulatorOptions::default())?;
emulator.write(b"\x1b[1mhello");
assert_eq!(emulator.screen()?.line(0), "hello");
# Ok::<(), g1_terminal::Error>(())
```

`screen` reads every row. To follow a terminal over time, keep one `Screen` and call
`update(&mut screen)`: it reads only the rows that changed since the call before, and says whether
anything did.

## Platforms

Showing a terminal needs a window, which `g1-gpu` opens on Linux (Wayland and X11).
The emulator and the pseudoterminal also build for macOS and Windows (ConPTY). Text is typed
through the keyboard layout; input method composition, as for Chinese or Japanese, does not reach
the window. Control and Alt combinations name a key by its position on a US keyboard.
