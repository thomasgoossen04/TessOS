//! A frame with borders and a title around other widgets.

use crate::{Buffer, Line, Rect, Style, Stylize, Widget};

g1_core::bitflags! {
    /// Which sides of a [`Block`] have a border.
    pub struct Borders: u8 {
        const TOP = 1 << 0;
        const RIGHT = 1 << 1;
        const BOTTOM = 1 << 2;
        const LEFT = 1 << 3;
    }
}

/// The characters borders are drawn with. All but `Rounded` are in the fonts of the Linux console.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BorderType {
    #[default]
    Plain,
    Double,
    Rounded,
    Ascii,
}

impl BorderType {
    /// Horizontal, vertical, then the corners: top left, top right, bottom left, bottom right.
    fn symbols(self) -> [char; 6] {
        match self {
            BorderType::Plain => ['─', '│', '┌', '┐', '└', '┘'],
            BorderType::Double => ['═', '║', '╔', '╗', '╚', '╝'],
            BorderType::Rounded => ['─', '│', '╭', '╮', '╰', '╯'],
            BorderType::Ascii => ['-', '|', '+', '+', '+', '+'],
        }
    }
}

/// Empty cells inside the borders.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Padding {
    pub left: u16,
    pub right: u16,
    pub top: u16,
    pub bottom: u16,
}

#[derive(Debug, Clone, Default)]
pub struct Block {
    borders: Borders,
    border_type: BorderType,
    border_style: Style,
    style: Style,
    title: Option<Line>,
    title_bottom: Option<Line>,
    padding: Padding,
}

impl Block {
    /// No borders.
    pub fn new() -> Block {
        Block::default()
    }

    /// Borders on every side.
    pub fn bordered() -> Block {
        Block::new().borders(Borders::all())
    }

    pub fn borders(mut self, borders: Borders) -> Block {
        self.borders = borders;
        self
    }

    pub fn border_type(mut self, border_type: BorderType) -> Block {
        self.border_type = border_type;
        self
    }

    pub fn border_style(mut self, style: Style) -> Block {
        self.border_style = style;
        self
    }

    pub fn title(mut self, title: impl Into<Line>) -> Block {
        self.title = Some(title.into());
        self
    }

    pub fn title_bottom(mut self, title: impl Into<Line>) -> Block {
        self.title_bottom = Some(title.into());
        self
    }

    pub fn padding(mut self, padding: Padding) -> Block {
        self.padding = padding;
        self
    }

    /// The area left for the content. A title takes its row even without a border there.
    pub fn inner(&self, area: Rect) -> Rect {
        let has = |side| u16::from(self.borders.intersects(side));
        let left = has(Borders::LEFT).saturating_add(self.padding.left);
        let right = has(Borders::RIGHT).saturating_add(self.padding.right);
        let top = has(Borders::TOP)
            .max(u16::from(self.title.is_some()))
            .saturating_add(self.padding.top);
        let bottom = has(Borders::BOTTOM)
            .max(u16::from(self.title_bottom.is_some()))
            .saturating_add(self.padding.bottom);
        Rect::new(
            area.x.saturating_add(left.min(area.width)),
            area.y.saturating_add(top.min(area.height)),
            area.width.saturating_sub(left.saturating_add(right)),
            area.height.saturating_sub(top.saturating_add(bottom)),
        )
    }
}

impl Widget for &Block {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        if area.is_empty() {
            return;
        }
        buffer.set_style(area, self.style);
        let [across, down, top_left, top_right, bottom_left, bottom_right] =
            self.border_type.symbols();
        let style = self.border_style;
        let (right, bottom) = (area.right() - 1, area.bottom() - 1);
        for (side, y) in [(Borders::TOP, area.y), (Borders::BOTTOM, bottom)] {
            if self.borders.intersects(side) {
                for x in area.x..area.right() {
                    buffer.set_char(x, y, across, style);
                }
            }
        }
        for (side, x) in [(Borders::LEFT, area.x), (Borders::RIGHT, right)] {
            if self.borders.intersects(side) {
                for y in area.y..area.bottom() {
                    buffer.set_char(x, y, down, style);
                }
            }
        }
        let corners = [
            (Borders::TOP | Borders::LEFT, area.x, area.y, top_left),
            (Borders::TOP | Borders::RIGHT, right, area.y, top_right),
            (Borders::BOTTOM | Borders::LEFT, area.x, bottom, bottom_left),
            (
                Borders::BOTTOM | Borders::RIGHT,
                right,
                bottom,
                bottom_right,
            ),
        ];
        for (sides, x, y, corner) in corners {
            if self.borders.contains(sides) {
                buffer.set_char(x, y, corner, style);
            }
        }
        let inset = u16::from(self.borders.intersects(Borders::LEFT));
        let width = area.width.saturating_sub(2 * inset);
        for (title, y) in [(&self.title, area.y), (&self.title_bottom, bottom)] {
            if let Some(title) = title {
                buffer.set_line(area.x + inset.min(area.width), y, title, width);
            }
        }
    }
}

impl Widget for Block {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        Widget::render(&self, area, buffer);
    }
}

impl Stylize for Block {
    type Output = Block;

    fn style(mut self, style: Style) -> Block {
        self.style = self.style.patch(style);
        self
    }
}
