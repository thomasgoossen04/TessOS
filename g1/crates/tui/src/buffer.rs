//! The grid of cells that widgets draw into.

use crate::text::printable;
use crate::{Color, Line, Modifier, Position, Rect, Style, char_width};

/// The second column of a wide character.
pub(crate) const CONTINUATION: char = '\0';

/// One character cell of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub symbol: char,
    pub fg: Color,
    pub bg: Color,
    pub modifiers: Modifier,
}

impl Default for Cell {
    fn default() -> Cell {
        Cell {
            symbol: ' ',
            fg: Color::Reset,
            bg: Color::Reset,
            modifiers: Modifier::empty(),
        }
    }
}

impl Cell {
    pub fn set_style(&mut self, style: Style) {
        self.fg = style.fg.unwrap_or(self.fg);
        self.bg = style.bg.unwrap_or(self.bg);
        self.modifiers |= style.modifiers;
    }
}

/// The cells of a rectangle. Positions are screen positions; anything outside is ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Buffer {
    area: Rect,
    cells: Vec<Cell>,
    /// Where the text cursor is shown; `None` hides it.
    pub cursor: Option<Position>,
}

impl Buffer {
    /// A buffer of blank cells.
    pub fn empty(area: Rect) -> Buffer {
        Buffer {
            area,
            cells: vec![Cell::default(); usize::from(area.width) * usize::from(area.height)],
            cursor: None,
        }
    }

    pub fn area(&self) -> Rect {
        self.area
    }

    fn index(&self, x: u16, y: u16) -> Option<usize> {
        self.area.contains(Position { x, y }).then(|| {
            usize::from(y - self.area.y) * usize::from(self.area.width)
                + usize::from(x - self.area.x)
        })
    }

    pub fn get(&self, x: u16, y: u16) -> Option<&Cell> {
        self.index(x, y).map(|i| &self.cells[i])
    }

    /// Writes one character, taking two cells if it is wide. A wide character that doesn't fit is
    /// left out. Returns the columns it takes.
    pub fn set_char(&mut self, x: u16, y: u16, c: char, style: Style) -> u16 {
        let Some(c) = printable(c) else {
            return 0;
        };
        let width = char_width(c) as u16;
        let Some(i) = self.index(x, y) else {
            return width;
        };
        if width == 2 && self.index(x.saturating_add(1), y).is_none() {
            return width;
        }
        self.split_wide(x, y);
        if width == 2 {
            self.split_wide(x + 1, y);
            self.cells[i + 1].set_style(style);
            self.cells[i + 1].symbol = CONTINUATION;
        }
        self.cells[i].set_style(style);
        self.cells[i].symbol = c;
        width
    }

    /// Blanks the wide character that covers `x`, so that no half of one is left behind.
    fn split_wide(&mut self, x: u16, y: u16) {
        let Some(i) = self.index(x, y) else {
            return;
        };
        if self.cells[i].symbol == CONTINUATION {
            self.cells[i - 1].symbol = ' ';
        } else if char_width(self.cells[i].symbol) == 2 {
            self.cells[i + 1].symbol = ' ';
        }
    }

    /// Writes a line from `x`, stopping after `width` columns. Returns the column after it.
    pub fn set_line(&mut self, x: u16, y: u16, line: &Line, width: u16) -> u16 {
        self.set_cells(x, y, line.cells(Style::new()), width)
    }

    pub(crate) fn set_cells(
        &mut self,
        x: u16,
        y: u16,
        cells: impl Iterator<Item = (char, Style)>,
        width: u16,
    ) -> u16 {
        let end = x.saturating_add(width);
        let mut x = x;
        for (c, style) in cells {
            let columns = char_width(c) as u16;
            if columns > end - x {
                break;
            }
            x += self.set_char(x, y, c, style);
        }
        x
    }

    /// Lays `style` over every cell of `area`.
    pub fn set_style(&mut self, area: Rect, style: Style) {
        let area = self.area.intersection(area);
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                if let Some(i) = self.index(x, y) {
                    self.cells[i].set_style(style);
                }
            }
        }
    }

    /// Blanks `area` and resets its colors.
    pub fn clear(&mut self, area: Rect) {
        let area = self.area.intersection(area);
        for y in area.y..area.bottom() {
            self.split_wide(area.x, y);
            self.split_wide(area.right().saturating_sub(1), y);
            for x in area.x..area.right() {
                if let Some(i) = self.index(x, y) {
                    self.cells[i] = Cell::default();
                }
            }
        }
    }

    /// The text of each row without styles, for tests.
    pub fn rows(&self) -> Vec<String> {
        self.cells
            .chunks(usize::from(self.area.width).max(1))
            .map(|row| {
                let symbols = row.iter().map(|cell| cell.symbol);
                symbols.filter(|&c| c != CONTINUATION).collect()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overwriting_half_of_a_wide_character_blanks_the_rest() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 4, 1));
        buffer.set_line(0, 0, &Line::raw("日本"), 4);
        buffer.set_char(1, 0, 'x', Style::new());
        buffer.set_char(2, 0, 'y', Style::new());
        assert_eq!(buffer.rows(), [" xy "]);
        buffer.set_char(3, 0, '日', Style::new());
        assert_eq!(buffer.rows(), [" xy "]);
    }
}
