//! An editable text field, such as the message box of a chat.

use crate::{
    Block, Buffer, Event, KeyCode, Position, Rect, StatefulWidget, Style, Stylize, Widget,
    char_width,
};

/// The text and cursor of an [`Input`].
#[derive(Debug, Clone, Default)]
pub struct InputState {
    value: String,
    /// A byte offset into `value`, on a character boundary.
    cursor: usize,
    /// The columns of the last render, which Up and Down move by.
    width: u16,
    scroll: usize,
}

impl InputState {
    pub fn value(&self) -> &str {
        &self.value
    }

    /// Replaces the text and puts the cursor at its end.
    pub fn set_value(&mut self, value: impl Into<String>) {
        self.value = value.into();
        self.cursor = self.value.len();
    }

    /// Returns the text and empties the field, for submitting it.
    pub fn take(&mut self) -> String {
        self.cursor = 0;
        self.scroll = 0;
        std::mem::take(&mut self.value)
    }

    pub fn insert(&mut self, text: &str) {
        let text: String = text
            .chars()
            .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
            .collect();
        self.value.insert_str(self.cursor, &text);
        self.cursor += text.len();
    }

    /// The rows the text takes in a field `width` columns wide, to size it.
    pub fn height(&self, width: u16) -> usize {
        rows(&self.value, width).len()
    }

    /// Applies a key or paste. Returns `false` for events it has no use for, which include a plain
    /// Enter: that one is the caller's to act on. Alt+Enter and Ctrl+J start a new line.
    pub fn handle(&mut self, event: &Event) -> bool {
        match event {
            Event::Paste(text) => {
                self.insert(text);
                true
            }
            Event::Key(key) => {
                let word = key.modifiers.ctrl || key.modifiers.alt;
                match key.code {
                    KeyCode::Enter if word || key.modifiers.shift => self.insert("\n"),
                    KeyCode::Char('j') if key.modifiers.ctrl => self.insert("\n"),
                    KeyCode::Char('a') if key.modifiers.ctrl => self.cursor = self.line_start(),
                    KeyCode::Char('e') if key.modifiers.ctrl => self.cursor = self.line_end(),
                    KeyCode::Char('u') if key.modifiers.ctrl => self.delete_to(self.line_start()),
                    KeyCode::Char('k') if key.modifiers.ctrl => self.delete_to(self.line_end()),
                    KeyCode::Char('w') if key.modifiers.ctrl => self.delete_to(self.word_left()),
                    KeyCode::Char('b') if key.modifiers.alt => self.cursor = self.word_left(),
                    KeyCode::Char('f') if key.modifiers.alt => self.cursor = self.word_right(),
                    KeyCode::Char(c) if !word => self.insert(c.encode_utf8(&mut [0; 4])),
                    KeyCode::Backspace if word => self.delete_to(self.word_left()),
                    KeyCode::Backspace => self.delete_to(self.left()),
                    KeyCode::Delete => self.delete_to(self.right()),
                    KeyCode::Left if word => self.cursor = self.word_left(),
                    KeyCode::Right if word => self.cursor = self.word_right(),
                    KeyCode::Left => self.cursor = self.left(),
                    KeyCode::Right => self.cursor = self.right(),
                    KeyCode::Home => self.cursor = self.line_start(),
                    KeyCode::End => self.cursor = self.line_end(),
                    KeyCode::Up => return self.move_row(-1),
                    KeyCode::Down => return self.move_row(1),
                    _ => return false,
                }
                true
            }
            Event::Resize(_) => false,
        }
    }

    fn delete_to(&mut self, other: usize) {
        let (start, end) = (self.cursor.min(other), self.cursor.max(other));
        self.value.replace_range(start..end, "");
        self.cursor = start;
    }

    fn left(&self) -> usize {
        let before = self.value[..self.cursor].chars().next_back();
        self.cursor - before.map_or(0, char::len_utf8)
    }

    fn right(&self) -> usize {
        let after = self.value[self.cursor..].chars().next();
        self.cursor + after.map_or(0, char::len_utf8)
    }

    fn word_left(&self) -> usize {
        let before = self.value[..self.cursor].trim_end();
        before.rfind(char::is_whitespace).map_or(0, |i| {
            i + before[i..].chars().next().map_or(0, char::len_utf8)
        })
    }

    fn word_right(&self) -> usize {
        let after = &self.value[self.cursor..];
        let word = after.trim_start();
        let skipped = after.len() - word.len();
        self.cursor + skipped + word.find(char::is_whitespace).unwrap_or(word.len())
    }

    fn line_start(&self) -> usize {
        self.value[..self.cursor].rfind('\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self) -> usize {
        let after = self.value[self.cursor..].find('\n');
        after.map_or(self.value.len(), |i| self.cursor + i)
    }

    /// Moves a row up or down, keeping the column. `false` if there is no such row.
    fn move_row(&mut self, by: isize) -> bool {
        let rows = rows(&self.value, self.width.max(1));
        let (row, column) = locate(&self.value, &rows, self.cursor);
        let Some(&(start, end)) = row.checked_add_signed(by).and_then(|i| rows.get(i)) else {
            return false;
        };
        let mut used = 0;
        self.cursor = self.value[start..end]
            .char_indices()
            .find(|&(_, c)| {
                used += columns(c);
                used > column
            })
            .map_or(end, |(i, _)| start + i);
        true
    }
}

fn columns(c: char) -> usize {
    if c == '\t' { 1 } else { char_width(c) }
}

/// The byte ranges of the rows. A row never fills the last column, which is left for the cursor.
fn rows(value: &str, width: u16) -> Vec<(usize, usize)> {
    let room = usize::from(width).saturating_sub(1).max(1);
    let mut rows = Vec::new();
    let (mut start, mut used) = (0, 0);
    for (i, c) in value.char_indices() {
        if c == '\n' {
            rows.push((start, i));
            (start, used) = (i + 1, 0);
            continue;
        }
        if used > 0 && used + columns(c) > room {
            rows.push((start, i));
            (start, used) = (i, 0);
        }
        used += columns(c);
    }
    rows.push((start, value.len()));
    rows
}

/// The row and column of the byte offset `cursor`.
fn locate(value: &str, rows: &[(usize, usize)], cursor: usize) -> (usize, usize) {
    let row = rows.iter().rposition(|&(start, _)| start <= cursor);
    let row = row.unwrap_or(0);
    let column = value[rows[row].0..cursor].chars().map(columns).sum();
    (row, column)
}

/// The text field. Rendering it places the cursor in it and scrolls to keep the cursor in view.
#[derive(Debug, Clone, Default)]
pub struct Input {
    block: Option<Block>,
    style: Style,
    placeholder: String,
    mask: Option<char>,
}

impl Input {
    pub fn new() -> Input {
        Input::default()
    }

    pub fn block(mut self, block: Block) -> Input {
        self.block = Some(block);
        self
    }

    /// Shown dimmed while the field is empty.
    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Input {
        self.placeholder = placeholder.into();
        self
    }

    /// Shows every character as `mask`, for passwords.
    pub fn mask(mut self, mask: char) -> Input {
        self.mask = Some(mask);
        self
    }
}

impl StatefulWidget for Input {
    type State = InputState;

    fn render(self, area: Rect, buffer: &mut Buffer, state: &mut InputState) {
        buffer.set_style(area, self.style);
        let inner = match &self.block {
            Some(block) => {
                Widget::render(block, area, buffer);
                block.inner(area)
            }
            None => area,
        };
        let inner = inner.intersection(buffer.area());
        if inner.is_empty() {
            return;
        }
        state.width = inner.width;
        let rows = rows(&state.value, inner.width);
        let (row, column) = locate(&state.value, &rows, state.cursor);
        let height = usize::from(inner.height);
        state.scroll = state
            .scroll
            .min(rows.len().saturating_sub(height))
            .min(row)
            .max((row + 1).saturating_sub(height));

        if state.value.is_empty() {
            let style = self.style.dim();
            let text = self.placeholder.chars().map(|c| (c, style));
            buffer.set_cells(inner.x, inner.y, text, inner.width);
        }
        let visible = rows.iter().skip(state.scroll).take(height);
        for (y, &(start, end)) in (inner.y..).zip(visible) {
            let text = state.value[start..end].chars();
            let text = text.map(|c| (self.mask.unwrap_or(c), self.style));
            buffer.set_cells(inner.x, y, text, inner.width);
        }
        buffer.cursor = Some(Position {
            x: inner.x + (column as u16).min(inner.width - 1),
            y: inner.y + (row - state.scroll) as u16,
        });
    }
}

impl Stylize for Input {
    type Output = Input;

    fn style(mut self, style: Style) -> Input {
        self.style = self.style.patch(style);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{KeyEvent, Modifiers};

    fn press(state: &mut InputState, code: KeyCode, ctrl: bool) -> bool {
        let modifiers = Modifiers {
            ctrl,
            ..Modifiers::default()
        };
        state.handle(&Event::Key(KeyEvent { code, modifiers }))
    }

    #[test]
    fn keys_edit_around_the_cursor() {
        let mut state = InputState::default();
        state.insert("héllo wörld");
        press(&mut state, KeyCode::Char('w'), true);
        press(&mut state, KeyCode::Home, false);
        press(&mut state, KeyCode::Right, false);
        press(&mut state, KeyCode::Delete, false);
        press(&mut state, KeyCode::Char('e'), false);
        assert_eq!(state.value(), "hello ");
        assert!(!press(&mut state, KeyCode::Enter, false));
        assert_eq!(state.take(), "hello ");
        assert_eq!(state.value(), "");
    }

    #[test]
    fn long_text_wraps_scrolls_and_places_the_cursor() {
        let mut state = InputState::default();
        state.insert("abcdefg\nhi");
        let mut buffer = Buffer::empty(Rect::new(0, 0, 4, 2));
        StatefulWidget::render(Input::new(), buffer.area(), &mut buffer, &mut state);
        assert_eq!(buffer.rows(), ["g   ", "hi  "]);
        assert_eq!(buffer.cursor, Some(Position { x: 2, y: 1 }));
        assert!(press(&mut state, KeyCode::Up, false));
        assert!(press(&mut state, KeyCode::Up, false));
        buffer.clear(buffer.area());
        StatefulWidget::render(Input::new(), buffer.area(), &mut buffer, &mut state);
        assert_eq!(buffer.rows(), ["def ", "g   "]);
    }
}
