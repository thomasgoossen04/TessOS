//! A list of items with a selection that stays in view.

use crate::{Block, Buffer, Modifier, Rect, StatefulWidget, Style, Stylize, Text, Widget};

/// The selection and scroll position of a [`List`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListState {
    pub selected: Option<usize>,
    /// The first visible item.
    pub offset: usize,
}

impl ListState {
    pub fn select(&mut self, selected: Option<usize>) {
        self.selected = selected;
    }

    /// Moves down, stopping at the last of `len` items.
    pub fn select_next(&mut self, len: usize) {
        let next = self.selected.map_or(0, |i| i.saturating_add(1));
        self.selected = len.checked_sub(1).map(|last| next.min(last));
    }

    pub fn select_previous(&mut self) {
        self.selected = Some(self.selected.map_or(0, |i| i.saturating_sub(1)));
    }
}

#[derive(Debug, Clone, Default)]
pub struct List {
    items: Vec<Text>,
    block: Option<Block>,
    style: Style,
    highlight_style: Option<Style>,
    highlight_symbol: String,
}

impl List {
    pub fn new<T: Into<Text>>(items: impl IntoIterator<Item = T>) -> List {
        List {
            items: items.into_iter().map(Into::into).collect(),
            ..List::default()
        }
    }

    pub fn block(mut self, block: Block) -> List {
        self.block = Some(block);
        self
    }

    /// The look of the selected item; reversed by default.
    pub fn highlight_style(mut self, style: Style) -> List {
        self.highlight_style = Some(style);
        self
    }

    /// Shown in front of the selected item; the others are indented by its width.
    pub fn highlight_symbol(mut self, symbol: impl Into<String>) -> List {
        self.highlight_symbol = symbol.into();
        self
    }
}

impl StatefulWidget for List {
    type State = ListState;

    fn render(self, area: Rect, buffer: &mut Buffer, state: &mut ListState) {
        buffer.set_style(area, self.style);
        let inner = match &self.block {
            Some(block) => {
                Widget::render(block, area, buffer);
                block.inner(area)
            }
            None => area,
        };
        let inner = inner.intersection(buffer.area());
        if inner.is_empty() || self.items.is_empty() {
            return;
        }
        let height = |i: usize| self.items[i].lines.len();
        let last = self.items.len() - 1;
        state.selected = state.selected.map(|i| i.min(last));
        state.offset = state.offset.min(last);
        if let Some(selected) = state.selected {
            state.offset = state.offset.min(selected);
            while state.offset < selected
                && (state.offset..=selected).map(height).sum::<usize>() > usize::from(inner.height)
            {
                state.offset += 1;
            }
        }

        let symbol = crate::Line::raw(self.highlight_symbol.as_str());
        let indent = state
            .selected
            .map_or(0, |_| symbol.width().min(usize::from(inner.width)) as u16);
        let highlight = self
            .highlight_style
            .unwrap_or(Style::new().modifier(Modifier::REVERSED));
        let mut y = inner.y;
        for (i, item) in self.items.iter().enumerate().skip(state.offset) {
            let selected = state.selected == Some(i);
            for (row, line) in item.lines.iter().enumerate() {
                if y == inner.bottom() {
                    return;
                }
                if selected && row == 0 {
                    buffer.set_line(inner.x, y, &symbol, indent);
                }
                buffer.set_cells(
                    inner.x + indent,
                    y,
                    line.cells(self.style),
                    inner.width - indent,
                );
                if selected {
                    buffer.set_style(Rect::new(inner.x, y, inner.width, 1), highlight);
                }
                y += 1;
            }
        }
    }
}

impl Widget for List {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        StatefulWidget::render(self, area, buffer, &mut ListState::default());
    }
}

impl Stylize for List {
    type Output = List;

    fn style(mut self, style: Style) -> List {
        self.style = self.style.patch(style);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selection_scrolls_into_view() {
        let mut state = ListState::default();
        let mut buffer = Buffer::empty(Rect::new(0, 0, 4, 2));
        for _ in 0..5 {
            state.select_next(3);
        }
        let list = List::new(["a", "b", "c"]).highlight_symbol("> ");
        StatefulWidget::render(list, buffer.area(), &mut buffer, &mut state);
        assert_eq!(buffer.rows(), ["  b ", "> c "]);
        assert_eq!(state.offset, 1);
    }
}
