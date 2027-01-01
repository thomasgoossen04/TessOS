# Input and actions

A view is a type that implements `View`. Its `render` builds the frame's tree; its `on_action`
receives `Action`s. Both get a `Cx`, the handle to the UI for that frame.

```rust
use g1_ui::{Action, Cx, Element, InputEvent, Key, Size, Theme, Ui, View, button, column, label};

const RESET: Action = Action::new(1);

struct Counter {
    count: u32,
}

impl View for Counter {
    fn render(&mut self, _cx: &mut Cx) -> Element {
        let more = button("More").id("more");
        if more.clicked() {
            self.count += 1;
        }
        column()
            .shortcut("Ctrl+R", RESET)
            .child(label(format!("{}", self.count)))
            .child(more)
            .child(button("Reset").on_click(RESET))
    }

    fn on_action(&mut self, action: Action, _cx: &mut Cx) {
        if action == RESET {
            self.count = 0;
        }
    }
}

let mut ui = Ui::new(Theme::dark());
let mut view = Counter { count: 5 };
let size = Size::new(400.0, 300.0);
ui.frame(&mut view, size, 1.0, 1.0 / 60.0);
ui.push_event(InputEvent::KeyDown { key: Key::Ctrl, repeat: false });
ui.push_event(InputEvent::KeyDown { key: Key::R, repeat: false });
ui.frame(&mut view, size, 1.0, 1.0 / 60.0);
assert_eq!(view.count, 0);
```

## Element ids

Input is matched to elements by `ElementId`. An element gets the next id of the frame when it is
made, so the same tree gives the same ids frame after frame. Where the tree changes shape between
frames (items added above an element, a part shown conditionally), give the element a name with
`.id("save")` so a click lands on the same element. Built-in controls pick their own ids: see
[controls.md](controls.md).

## What an element reports

While a view builds the tree, each element answers from the input since the previous frame:

| Query | True when |
|-------|-----------|
| `clicked()` | the left button went down and up on it (or Enter/Space while it has focus) |
| `right_clicked()` | the right button was released on it |
| `hovered()` | the mouse is over it |
| `pressed()` | the left button went down on it and is still held |
| `focused()` | it has keyboard focus |
| `changed()`, `submitted()`, `selected()` | a control changed its value, Enter was pressed in a text input, a tab was chosen |

Only elements that take input are hit by the mouse: ones made `interactive()`, `focusable()`, given
`on_click`, `hover` or `active`, and scroll containers. The topmost one under the mouse takes it, and
it hides elements below it from the mouse. A label inside a button is not interactive, so clicks on
it reach the button. A disabled element (`disabled(true)`) takes the mouse but never reports clicks.

The wheel scrolls the nearest scroll container around the element under the mouse, so an overlay
keeps it from the content it covers. A `scroll_x` takes both directions of the wheel. The thumb of a scroll container's scrollbar can be dragged with
the left button; it takes the mouse from what is under it and leaves keyboard focus where it is.

## Dragging and the pointer

`Cx::drag(id)` follows the left button from the press on an element to its release, wherever the
mouse goes. It gives where the element was at the press (`from`) and how far the mouse has moved
since (`moved()`). Computing the new place from those two, not from the previous frame, keeps the
element under the mouse even after it was held at a limit. The frame with `released` set is the last,
and has the final position. Below, a bar is made wider by its right edge:

```rust
use g1_ui::{Cursor, Cx, Element, View, div, row};

struct Panel {
    width: f32,
}

impl View for Panel {
    fn render(&mut self, cx: &mut Cx) -> Element {
        if let Some(drag) = cx.drag("edge") {
            self.width = (drag.from.x + drag.moved().x).max(80.0);
        }
        row()
            .child(div().width(self.width))
            .child(div().id("edge").width(6.0).cursor(Cursor::ResizeColumn))
    }
}
```

`cursor(Cursor::..)` sets what the mouse pointer looks like over an element and over what is in it
without a cursor of its own. A held element keeps its cursor while the mouse is elsewhere. Text
inputs have `Cursor::Text`, and disabled elements the default. `Cursor::Hidden` shows no pointer, for
a video or a presentation. `Ui::cursor` tells a driver which one to show.

## Dragging files in and out

Files can be dragged between windows of any program. A view that takes them looks at `Cx::files_over`
each frame, says with `Cx::accept_files` what letting go would do where the mouse is, and gets the
list from `Cx::files_dropped` in the frame they are dropped. `Cx::mouse_position` follows held files,
so `rect_of` and hovering work as with the mouse alone. Without `accept_files` they are refused.

`Cx::start_drag_out` drags files out with the held button. Its `icon` is an element, drawn once and
carried by the system over every window. From the next frame on `Cx::dragging_out` is true, no
button is held anymore, and over the view's own window the files come back through `files_over`:

```rust
use g1_ui::{Cx, DragOut, DropAction, Element, Size, View, div, label};

#[derive(Default)]
struct Shelf {
    file: String,
    asked: bool,
}

impl View for Shelf {
    fn render(&mut self, cx: &mut Cx) -> Element {
        if cx.files_over().is_some() {
            cx.accept_files(DropAction::Copy);
        }
        if let Some(files) = cx.files_dropped() {
            self.file = files.uri_list.lines().next().unwrap_or_default().into();
        }
        let drag = cx.drag("file").filter(|d| d.moved().x.hypot(d.moved().y) > 8.0);
        if drag.is_some() && !self.asked {
            cx.start_drag_out(DragOut {
                uri_list: format!("{}\r\n", self.file),
                icon: Some(label("1 file")),
                icon_size: Size::new(60.0, 20.0),
                ..DragOut::default()
            });
        }
        self.asked = drag.is_some();
        div().id("file").interactive().child(label(&self.file))
    }
}
```

Only Wayland does this. Elsewhere `dragging_out` stays false and the view keeps the mouse, so it can
go on with a drag inside its own window. Without a window, tests push `InputEvent::FilesOver`,
`FilesDropped` and `DragOutStarted` and read `Ui::take_drag_out` and `Ui::accepted_files`.

## Focus and keyboard

Clicking a `focusable()` element focuses it; clicking anything else clears focus. Tab and Shift+Tab
move focus through focusable elements in paint order. Enter and Space click the focused element,
except in text inputs, which take typed text instead. `Cx::focus`, `Cx::blur` and `Cx::focused`
manage focus from code; `Cx::key_presses` lists the keys pressed since the previous frame.

## Elements that handle input themselves

A terminal, an editor or a canvas needs every key and pointer event. `capture_input()` makes an
element interactive and focusable and lets it keep Tab, Enter, Space and the wheel over it; while
rendering, `Cx::events` returns the frame's `InputEvent`s in order. Shortcuts still come first and
their key presses are left out. `is_hovered`, `focused` and `rect_of` with the element's id say
which events are its own.

`Cx::set_window_title` renames the window. `Cx::set_blur_behind` switches the blur behind a
[transparent window](frames.md#transparent-windows).

`Cx::set_clipboard` puts text on the system clipboard. `Cx::request_paste` asks for its text, which
arrives as `InputEvent::Paste` in a later frame. An element with `takes_text` that has the focus also
gets it from `Cx::text_inputs`, like typed text. `KeyPress::clipboard_edit` says whether a key press
stands for copy, cut or paste.

`Cx::open_dialog` opens a [file dialog](dialogs.md) of the desktop.

## Actions and shortcuts

An `Action` is a `kind` and a `data` word. Elements send one with `on_click(action)`, a key
combination sends one with `shortcut("Ctrl+S", action)` while the element is on screen (later
elements win), and `Cx::dispatch` sends one from code. Actions reach `on_action` before the next
`render`, or, when sent during `render`, right after it, followed by another frame.

`Cx::mouse_just_pressed` says the left button went down, wherever it was, for controls that close
on a press outside.

## Closing the window

`View::on_close` is asked when the desktop wants the window closed, with its close button or a shortcut.
It returns `true` by default. A view with unsaved work returns `false`, shows a question in the next
frame, and calls `Cx::close` once the user agrees:

```rust
use g1_ui::{Cx, Element, View, button, column, label};

struct Editor {
    unsaved: bool,
    asking: bool,
}

impl View for Editor {
    fn render(&mut self, cx: &mut Cx) -> Element {
        if !self.asking {
            return label("text");
        }
        let discard = button("Discard");
        if discard.clicked() {
            cx.close();
        }
        column().child(label("Close without saving?")).child(discard)
    }

    fn on_close(&mut self) -> bool {
        self.asking = self.unsaved;
        !self.asking
    }
}
```

A page in a browser and a layer surface whose monitor goes away can't refuse. Save what must not be lost
as it changes, since a logout doesn't wait for an answer either.

## Animation and redraws

`Cx::waker` returns a `Waker` for other threads: `wake` gets a new frame built by an app that is
asleep waiting for input.

`Theme::motion` (`Off`, `Subtle`, `Fluid`) sets how the springs behind `Cx::animate` and
`Cx::appear` move; `appear` runs from 0 to 1 for something that has just shown up.

The desktop driver only draws when something happened. `Cx::animate(key, target)` moves a value
toward a target on a spring and keeps frames coming until it settles. `Cx::request_redraw` asks for
one more frame, `Cx::request_redraw_after(delay)` for one after a delay. `Cx::time` and
`Cx::delta_time` give the frame's clock; `Cx::close` ends the app.

Each frame asked for costs work on an idle computer too, so ask for one at the time something
changes instead of checking again in steps. A control with a text caret of its own asks
`Cx::caret_shown` whether to draw it: carets blink for ten seconds after the latest key or press, then
stay on, and are off in a window without the keyboard.

What `animate` and `set_state` store, and scroll offsets, are kept by id. Once there are thousands,
those that no frame has used for the longest are forgotten, so an app whose ids come and go with its
data doesn't grow. State that must last belongs in the view.
