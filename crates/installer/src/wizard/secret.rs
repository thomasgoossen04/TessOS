//! A password input showing a dot for each character. The text input it wraps edits the dots, so
//! the cursor and the selection sit where they are seen; what was typed is carried over to the
//! value.

use g1::ui::{Color, Element, TextField, with_cx};
use g1::uic::text_field;

/// Stands for one hidden character, and is on no keyboard.
pub(super) const DOT: char = '●';

#[derive(Debug)]
pub(super) struct Secret {
    field: TextField,
    value: String,
}

impl Secret {
    pub(super) fn new(placeholder: &str) -> Secret {
        Secret {
            field: TextField::default().with_placeholder(placeholder),
            value: String::new(),
        }
    }

    pub(super) fn value(&self) -> &str {
        &self.value
    }

    pub(super) fn set(&mut self, value: &str) {
        self.value = value.into();
        self.field.set_text("");
    }

    #[cfg(test)]
    pub(super) fn field(&self) -> &TextField {
        &self.field
    }

    /// The input, with the characters themselves when `shown`.
    pub(super) fn input(&mut self, shown: bool) -> Element {
        let display = if shown {
            self.value.clone()
        } else {
            self.value.chars().map(|_| DOT).collect()
        };
        if self.field.text != display {
            self.field.text.clone_from(&display);
        }
        let input = text_field(&mut self.field);
        if self.field.text == display {
            return input;
        }
        if shown {
            self.value.clone_from(&self.field.text);
            return input;
        }
        self.value = unmask(&self.value, &self.field.text, self.field.cursor());
        // This frame's input still holds what was typed: hide it, and draw the dots next.
        with_cx(|cx| cx.request_redraw());
        input.text_color(Color::TRANSPARENT)
    }
}

/// The value after the dots standing for `old` were edited into `edited`, with the cursor at byte
/// `cursor`.
fn unmask(old: &str, edited: &str, cursor: usize) -> String {
    let dots = edited.chars().filter(|c| *c == DOT).count();
    let mut old_chars = old.chars();
    // Nothing was removed: every dot is still the character it stood for.
    if dots == old.chars().count() {
        return edited
            .chars()
            .filter_map(|c| if c == DOT { old_chars.next() } else { Some(c) })
            .collect();
    }
    // Something was removed, and anything typed in its place ends at the cursor.
    let (before, after) = edited.split_at(cursor.min(edited.len()));
    let kept = before.trim_end_matches(|c| c != DOT);
    let typed = &before[kept.len()..];
    let tail = old.chars().count().saturating_sub(after.chars().count());
    let head = old_chars.by_ref().take(kept.chars().count());
    head.chain(typed.chars())
        .chain(old.chars().skip(tail))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_of_the_dots_reach_the_value() {
        let at = |dots: usize| dots * DOT.len_utf8();
        // Typed at the end, and twice in the middle within one frame.
        assert_eq!(unmask("", "a", 1), "a");
        assert_eq!(unmask("ab", "●●c", at(2) + 1), "abc");
        assert_eq!(unmask("ab", "●xy●", at(1) + 2), "axyb");
        // Backspace, Delete, and a selection typed over.
        assert_eq!(unmask("abc", "●●", at(2)), "ab");
        assert_eq!(unmask("abc", "●●", at(1)), "ac");
        assert_eq!(unmask("abcd", "●Z●", at(1) + 1), "aZd");
        assert_eq!(unmask("abc", "", 0), "");
    }
}
