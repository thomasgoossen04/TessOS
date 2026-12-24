//! Blanking an area before drawing a popup over it.

use crate::{Buffer, Rect, Widget};

pub struct Clear;

impl Widget for Clear {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        buffer.clear(area);
    }
}
