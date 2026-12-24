//! Text, optionally wrapped, scrolled and framed.

use crate::text::wrap;
use crate::{Alignment, Block, Buffer, Rect, Style, Stylize, Text, Widget, char_width};

#[derive(Debug, Clone, Default)]
pub struct Paragraph {
    text: Text,
    block: Option<Block>,
    style: Style,
    alignment: Option<Alignment>,
    wrap: bool,
    scroll: usize,
}

impl Paragraph {
    pub fn new(text: impl Into<Text>) -> Paragraph {
        Paragraph {
            text: text.into(),
            ..Paragraph::default()
        }
    }

    pub fn block(mut self, block: Block) -> Paragraph {
        self.block = Some(block);
        self
    }

    pub fn alignment(mut self, alignment: Alignment) -> Paragraph {
        self.alignment = Some(alignment);
        self
    }

    /// Wraps long lines at spaces; without it they are cut off.
    pub fn wrap(mut self) -> Paragraph {
        self.wrap = true;
        self
    }

    /// Skips this many rows from the top, counted after wrapping.
    pub fn scroll(mut self, rows: usize) -> Paragraph {
        self.scroll = rows;
        self
    }

    /// Rows the text takes in a paragraph `width` columns wide, the block's borders not counted.
    /// Scrolling by `line_count(w) - height` shows the end.
    pub fn line_count(&self, width: u16) -> usize {
        let area = Rect::new(0, 0, width, u16::MAX);
        let width = self.block.as_ref().map_or(area, |b| b.inner(area)).width;
        if !self.wrap {
            return self.text.lines.len();
        }
        self.text
            .lines
            .iter()
            .map(|line| {
                let cells: Vec<_> = line.cells(self.style).collect();
                wrap(&cells, usize::from(width)).len()
            })
            .sum()
    }
}

impl Widget for Paragraph {
    fn render(self, area: Rect, buffer: &mut Buffer) {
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
        let width = usize::from(inner.width);
        let mut skip = self.scroll;
        let mut y = inner.y;
        for line in &self.text.lines {
            let cells: Vec<_> = line.cells(self.style).collect();
            let rows = if self.wrap {
                wrap(&cells, width)
            } else {
                std::iter::once(0..cells.len()).collect()
            };
            for row in rows {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                if y == inner.bottom() {
                    return;
                }
                let row = &cells[row];
                let used: usize = row.iter().map(|cell| char_width(cell.0)).sum();
                let free = width.saturating_sub(used);
                let indent = match line.alignment.or(self.alignment) {
                    Some(Alignment::Center) => free / 2,
                    Some(Alignment::Right) => free,
                    Some(Alignment::Left) | None => 0,
                } as u16;
                buffer.set_cells(
                    inner.x + indent,
                    y,
                    row.iter().copied(),
                    inner.width - indent,
                );
                y += 1;
            }
        }
    }
}

impl Stylize for Paragraph {
    type Output = Paragraph;

    fn style(mut self, style: Style) -> Paragraph {
        self.style = self.style.patch(style);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrapped_paragraph_scrolls_by_rows_inside_its_block() {
        let paragraph = Paragraph::new("one two three\nfour")
            .block(Block::bordered())
            .wrap();
        assert_eq!(paragraph.line_count(7), 4);
        let mut buffer = Buffer::empty(Rect::new(0, 0, 7, 4));
        paragraph.scroll(2).render(buffer.area(), &mut buffer);
        assert_eq!(buffer.rows(), ["┌─────┐", "│three│", "│four │", "└─────┘"]);
    }
}
