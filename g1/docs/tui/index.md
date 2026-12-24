# g1-tui

Full-screen terminal interfaces: chat windows, installers, repair tools. It needs a terminal and
nothing else, so it runs on a Linux console when there is no display server, over SSH and on a serial
line, and in the terminals of macOS and Windows.

The API follows [ratatui](https://ratatui.rs), so its way of thinking carries over, without its
dependency tree: the block is std and `g1-core`.

```rust
use g1::tui::{Block, Constraint, Input, InputState, KeyCode, Event, Layout, Paragraph, Terminal};

fn main() -> Result<(), g1::tui::Error> {
let mut terminal = Terminal::open()?;
let mut input = InputState::default();
let mut transcript = String::new();
loop {
    terminal.draw(|frame| {
        let [top, bottom] = Layout::vertical([Constraint::Fill(1), Constraint::Length(3)])
            .areas(frame.area());
        frame.render_widget(Paragraph::new(transcript.as_str()).wrap(), top);
        frame.render_stateful_widget(Input::new().block(Block::bordered()), bottom, &mut input);
    })?;
    match terminal.read_event()? {
        Event::Key(key) if key.is_ctrl('c') => return Ok(()),
        Event::Key(key) if key.code == KeyCode::Enter && !key.modifiers.alt => {
            transcript += &input.take();
            transcript += "\n";
        }
        event => {
            input.handle(&event);
        }
    }
}
}
```

## Drawing

There are no retained widgets. [`Terminal::draw`] hands out a [`Frame`] with a blank grid of cells;
the program builds its widgets from its own data, renders them into rectangles, and the cells that
differ from the previous frame are written out. `Layout` splits rectangles, `Rect::centered` places
popups, and `Clear` blanks what is under them.

| Widget | For |
|--------|-----|
| `Block` | borders, titles and padding around something |
| `Paragraph` | text, wrapped and scrolled |
| `List` + `ListState` | choosing from items |
| `Input` + `InputState` | typing, one line or many |
| `Clear` | blanking an area |

A widget of your own implements `Widget` or `StatefulWidget` and writes into the `Buffer`, which can
be made with `Buffer::empty` and checked with `Buffer::rows` in tests.

To follow the end of a growing transcript, scroll a paragraph by
`line_count(width) - height`.

## Without a screen

`RawTerminal` is the terminal in raw mode and nothing more: `read` gives the bytes that are typed,
`write_all` shows some, and `size` says how large it is. A program that connects its terminal to one
elsewhere passes these on.

## Events

`read_event` waits; `poll_event` takes a timeout, for programs that also wait on something else, such
as a reply that streams in from a thread over a channel. Resizes arrive as events. `Ctrl+C` is a key
like any other: raw mode turns signals from the keyboard off, so the program decides what quits.

## Differences from ratatui

- Input is part of the block; ratatui leaves it to a backend such as crossterm.
- `Input` is a text field, which ratatui doesn't have.
- Text types own their strings and have no lifetimes.
- A cell holds one `char`. Combining marks and invisible characters are dropped, so decomposed
  accents show as the bare letter.
- `Paragraph::wrap` takes no options and `scroll` counts rows only.

## The Linux console

[linux-console.md](linux-console.md) covers what a bare console can show and what it sends.

## Restoring the terminal

Dropping the `Terminal` puts the terminal back. So does a panic on the thread that opened it, before
the message is printed; a panic on another thread leaves the screen to the program that keeps running
(with `panic = "abort"`, any panic restores).
A signal that ends the process doesn't run either: a program that may be terminated catches the
signal (`g1-app`'s `Signals`) and returns from `main`.
