# Controls

Built-in controls are ordinary elements built from smaller ones and styled from the `Theme`
(`Cx::theme`, `Cx::set_theme`, `Theme::dark()`, `Theme::light()`). The stateful ones change the
value they are given during `render`, so the view's state is the only copy of it.

```rust
use g1_ui::{Cx, Element, Size, TextField, Theme, Ui, View, checkbox, column, slider, text_input};

struct Settings {
    autosave: bool,
    volume: f32,
    name: TextField,
}

impl View for Settings {
    fn render(&mut self, _cx: &mut Cx) -> Element {
        let name = text_input(&mut self.name);
        if name.submitted() {
            self.autosave = true;
        }
        column()
            .gap(12.0)
            .child(name.width(240.0))
            .child(checkbox("Autosave", &mut self.autosave))
            .child(slider("volume", &mut self.volume, 0.0..100.0))
    }
}

let mut view = Settings {
    autosave: false,
    volume: 50.0,
    name: TextField::new("Starfall").with_placeholder("Project name"),
};
let mut ui = Ui::new(Theme::light());
ui.frame(&mut view, Size::new(400.0, 300.0), 1.0, 1.0 / 60.0);
assert!(ui.rect_of(view.name.id()).is_some());
```

| Control | Does |
|---------|------|
| `button(text)`, `primary_button(text)` | a button; check `clicked()` or give it `on_click` |
| `checkbox(text, &mut bool)`, `switch(text, &mut bool)` | flip the value when clicked, animated |
| `slider(id, &mut f32, range)` | sets the value while dragged; arrow keys step it when focused |
| `progress(Some(fraction))`, `progress(None)` | a bar, or a moving bar for work of unknown length |
| `tabs(id, &labels, active)` | a tab row; `selected()` reports a tab clicked this frame |
| `text_input(&mut TextField)` | single-line text editing |
| `divider()` | a one-pixel line in the border color |

## Ids of controls

Stateful controls decide what happened while they are being made, so their id is fixed at that
point: labeled controls derive it from the label (a second control with the same label in one frame
gets the next id of a sequence), `slider` and `tabs` take one, and a text input uses its
`TextField`'s. Giving such a control another `.id(...)` afterwards disconnects it from its input;
`button` is the exception, since its `clicked()` is asked after it is made.

## TextField

A `TextField` holds the text (`text`, public), a placeholder, the cursor and the selection; the view
keeps it between frames. `text_input` edits it while it has focus: typing replaces the selection,
Backspace and Delete remove a character (a word with Ctrl), Left and Right move by character (by
word with Ctrl), Home and End go to the ends, Shift extends the selection, Ctrl+A selects everything,
and Enter makes `submitted()` true. Ctrl+C, Ctrl+X and Ctrl+V (or Cmd, or Ctrl+Insert, Shift+Delete and
Shift+Insert) copy, cut and paste through the system clipboard; pasted lines are joined by spaces. The mouse places the cursor and drags a selection. Long text
scrolls horizontally to keep the cursor visible.

### Secret fields

For passwords and passphrases, `TextField::default().with_secret()`, or the `secret` field to switch
a "show password" box. `text_input` then draws one mark per character in place of the text, with the
same cursor, selection and mouse handling. None of the text reaches the `DrawList`, only how many
characters there are, and `Debug` leaves it out. Ctrl+arrows and Ctrl+Backspace treat the text as one
word, so the cursor doesn't show where words are. Copying and cutting do nothing in a secret field;
pasting works. `g1_uic::text_field` draws a secret field in the theme's style.
