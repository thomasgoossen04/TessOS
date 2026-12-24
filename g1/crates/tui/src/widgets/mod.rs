//! The widget traits and the widgets that come with the block.

pub(crate) mod block;
pub(crate) mod clear;
pub(crate) mod input;
pub(crate) mod list;
pub(crate) mod paragraph;

use crate::{Buffer, Line, Rect, Span, Text};

/// Something that draws itself into a rectangle of a buffer. Widgets are built for one frame.
pub trait Widget {
    fn render(self, area: Rect, buffer: &mut Buffer);
}

/// A widget that keeps something between frames, such as a selection, in a state the caller owns.
pub trait StatefulWidget {
    type State;

    fn render(self, area: Rect, buffer: &mut Buffer, state: &mut Self::State);
}

impl Widget for &Line {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        if !area.is_empty() {
            buffer.set_line(area.x, area.y, self, area.width);
        }
    }
}

impl Widget for Line {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        paragraph::Paragraph::new(self).render(area, buffer);
    }
}

impl Widget for Span {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        Line::from(self).render(area, buffer);
    }
}

impl Widget for Text {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        paragraph::Paragraph::new(self).render(area, buffer);
    }
}

impl Widget for &str {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        Text::raw(self).render(area, buffer);
    }
}
