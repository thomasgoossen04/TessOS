# g1-ui example

`g1-ui` is a UI framework for desktop applications. A view builds a tree of elements from its
state every frame, styled with builder methods and laid out as flex boxes; built-in controls report
what the user did, and the tree is drawn with `g1-gpu`, so it needs no windowing or UI crates.

This example demonstrates:

- a `View` with `render` and `on_action`, `Action`s from `on_click` and a `Ctrl+R` shortcut;
- layout with `row`, `column`, `gap`, `padding`, `grow`, `spacer` and `justify`;
- `tabs`, `button`, `primary_button`, `text_input`, `switch`, `checkbox`, `slider` and `progress`;
- a scrolling list of thousands of rows (`scroll_rows`) with hover highlights, a row that scrolls
  sideways (`scroll_x`), an `Image`, a drop shadow;
- a monochrome 👍 in the Ready message when a fallback font covers it;
- switching between the dark and light `Theme` at runtime;
- a transparent window for a desktop widget, with the wallpaper between its cards (`--widget`), and
  a switch for the blur behind it on KDE Plasma's Wayland session;
- a layer-shell bar on every monitor (`--bar`) that windows stay below, following monitors as
  they are plugged in and out with `Monitors`;
- drawing the view into an image with `ImageRenderer` (`--image`);
- a session lock screen on every monitor with `run_lock` and a secret `TextField` (`--lock`).

Run it with:

```sh
cargo run -p example-ui
```

A widget with the desktop showing through, on Wayland or, with `--x11`, under X11 with a compositor:

```sh
cargo run -p example-ui -- --widget
```

On a Wayland compositor with layer-shell (Hyprland, Sway, KDE Plasma), this shows a bar across the
top of every monitor instead. A monitor plugged in gets its own bar, and each bar's Close button
removes that one:

```sh
cargo run -p example-ui -- --bar
```

To lock the session, on a compositor with `ext-session-lock-v1` (Hyprland, Sway); the password is
`g1`:

```sh
cargo run -p example-ui -- --lock
```

If the program is killed or breaks, the session stays locked: keep a terminal on another virtual
console (`Ctrl+Alt+F3`) to get back in.

To draw the demo into an RGBA image file instead, with no window:

```sh
cargo run -p example-ui -- --image /tmp/demo.pam
```

Add `--frames N` to close it after `N` frames. Set `G1_UI_SCALE=1.5` to make everything larger.

See [docs/ui/index.md](../../docs/ui/index.md) for the full guide.
