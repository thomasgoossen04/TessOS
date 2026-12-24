# g1-ui

A UI framework for desktop applications. A view builds a tree of elements from its own state every
frame; the tree is laid out as flex boxes, painted into a draw list and drawn with `g1-gpu`. There
are no widget objects to keep in sync with the state, and no windowing or UI crates underneath.

```rust,no_run
use g1_ui::{AppOptions, Cx, Element, View, button, column, label};

struct Counter {
    count: u32,
}

impl View for Counter {
    fn render(&mut self, _cx: &mut Cx) -> Element {
        let more = button("More");
        if more.clicked() {
            self.count += 1;
        }
        column()
            .padding(24.0)
            .gap(12.0)
            .child(label(format!("Clicked {} times", self.count)).text_size(20.0))
            .child(more)
    }
}

g1_ui::run(&mut Counter { count: 0 }, AppOptions::default())?;
# Ok::<(), g1_ui::Error>(())
```

## Why it is shaped this way

- **The tree is rebuilt every frame.** `render` reads the state and returns elements; nothing
  survives the frame except what the view owns. A UI can't drift from its state, and conditional or
  repeated parts are plain `if`s and loops.
- **Input is answered from the previous frame.** The previous frame's layout says what is under the
  mouse, so an element knows while it is being built whether it was clicked (`clicked()`), and
  controls such as `checkbox` change the value they are given right away. Things that happen outside
  the tree (shortcuts, clicks on elements with `on_click`) arrive as `Action`s in `on_action`.
- **Plain data, few types.** An `Element` is a value with builder methods; styles, colors and themes
  are structs with public fields. Ids, actions and fonts are small `Copy` values.
- **The core knows no platform.** `Ui` takes `InputEvent`s and produces a `DrawList`; `run` is one
  driver of it (a `g1-gpu` window and renderer, or a [canvas in a web page](web.md)). Tests drive
  `Ui` directly.
- **Text without dependencies.** Fonts are TrueType files read and rasterized by g1-ui itself;
  Inter (regular and medium) is built in.

## Pages

- [elements-and-layout.md](elements-and-layout.md): making elements, styling them, and how layout
  sizes and places them.
- [input-and-actions.md](input-and-actions.md): `View`, `Cx`, element ids, clicks, focus,
  keyboard, shortcuts, actions and animation.
- [controls.md](controls.md): the built-in controls and `TextField`.
- [frames.md](frames.md): `Ui`, `DrawList`, the desktop driver and how a frame is made.
- [images.md](images.md): `ImageRenderer`, drawing a view into an image without a window.
- [web.md](web.md): the same view in a web page, compiled to WebAssembly.
- [lock-screen.md](lock-screen.md): `run_lock`, a session lock screen.
- [dialogs.md](dialogs.md): file, folder and save dialogs of the desktop, with the feature `dialog`.
