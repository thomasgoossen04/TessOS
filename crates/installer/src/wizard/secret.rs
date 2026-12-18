//! A password input showing a dot for each character. The text input holds the password and edits
//! it as any text, drawn in no colour; the dots, the cursor and the selection are drawn over it.

use g1::ui::{Color, Element, TextField, div, with_cx};
use g1::uic::text_field;

/// From one dot to the next, and how wide a dot is.
const STEP: f32 = 10.0;
const DOT: f32 = 7.0;

#[derive(Debug)]
pub(super) struct Secret {
    field: TextField,
}

impl Secret {
    pub(super) fn new(placeholder: &str) -> Secret {
        Secret {
            field: TextField::default().with_placeholder(placeholder),
        }
    }

    pub(super) fn value(&self) -> &str {
        &self.field.text
    }

    pub(super) fn set(&mut self, value: &str) {
        self.field.set_text(value);
    }

    #[cfg(test)]
    pub(super) fn field(&self) -> &TextField {
        &self.field
    }

    /// The input, with the characters themselves when `shown`.
    pub(super) fn input(&mut self, shown: bool) -> Element {
        if shown {
            return text_field(&mut self.field);
        }
        let field = &mut self.field;
        with_cx(|cx| {
            let theme = cx.theme();
            let focused = cx.focused() == field.id();
            // An input takes the colors of its cursor and selection, which only a focused one
            // draws, from the theme.
            let mut blank = theme;
            blank.text = Color::TRANSPARENT;
            blank.selection = Color::TRANSPARENT;
            if focused {
                cx.set_theme(blank);
            }
            let input = text_field(field).text_color(Color::TRANSPARENT);
            if focused {
                cx.set_theme(theme);
            }

            let count = |to: usize| field.text.get(..to).map_or(0, |s| s.chars().count());
            let at = |to: usize| count(to) as f32 * STEP;
            let height = theme.control_height;
            let room = cx.rect_of(field.id()).map_or(0.0, |r| r.width - 24.0);
            // A long password scrolls to keep its cursor in view.
            let scroll = (at(field.cursor()) - room).max(0.0);
            let mut drawn = div()
                .inset(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .clip();
            let selected = field.selection();
            if focused && !selected.is_empty() {
                let (from, to) = (at(selected.start), at(selected.end));
                drawn = drawn.child(
                    div()
                        .absolute(from - scroll, (height - 18.0) / 2.0)
                        .size(to - from, 18.0)
                        .background(theme.selection),
                );
            }
            for i in 0..count(field.text.len()) {
                let x = i as f32 * STEP + (STEP - DOT) / 2.0 - scroll;
                drawn = drawn.child(
                    div()
                        .absolute(x, (height - DOT) / 2.0)
                        .size(DOT, DOT)
                        .rounded(DOT / 2.0)
                        .background(theme.text),
                );
            }
            if focused {
                drawn = drawn.child(
                    div()
                        .id(field.id().child(9))
                        .absolute(at(field.cursor()) - scroll, (height - 16.0) / 2.0)
                        .size(1.5, 16.0)
                        .background(theme.text),
                );
            }
            input.child(drawn)
        })
        .unwrap_or_default()
    }
}
