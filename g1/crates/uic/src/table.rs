//! `data_table`: a table with sorting, columns the mouse resizes and selectable rows, which builds
//! only the rows in view. `TableState` keeps what the user did to it between frames, and `DataTable`
//! puts a frame's header and rows together. Rows go by their index in the caller's data, whatever
//! order they are shown in.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use g1_ui::{
    Align, Color, Cursor, Element, ElementId, Justify, Key, KeyPress, Length, Modifiers, Rect,
    Visual, column, div, label, row, scroll_rows, with_cx,
};

use crate::data::table_row_height;
use crate::icons::{UiIcon, ui_icon_muted};
use crate::theme::{UicTheme, current_theme};
use crate::tr;

/// How wide the strip at a column's edge is that takes the mouse.
const GRIP: f32 = 9.0;
/// Two clicks on a row within this many seconds open it.
const DOUBLE_CLICK: f64 = 0.4;

/// Ranges of [`ElementId::child`] indices for the parts of a table.
const BODY: u64 = 1;
const HEADS: u64 = 1 << 32;
const GRIPS: u64 = 2 << 32;
const ROWS: u64 = 1 << 63;

/// One column of a [`data_table`].
#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    title: String,
    width: f32,
    min_width: f32,
    justify: Justify,
    sortable: bool,
}

impl Column {
    /// A column that shares the width others leave, until [`Column::width`] gives it one.
    pub fn new(title: impl Into<String>) -> Column {
        Column {
            title: title.into(),
            width: 0.0,
            min_width: 48.0,
            justify: Justify::Start,
            sortable: true,
        }
    }

    /// The width to start with. When every column has one, they are scaled to fill the table.
    pub fn width(mut self, width: f32) -> Column {
        self.width = width.max(0.0);
        self
    }

    /// The least it can be dragged to, 48 unless set.
    pub fn min_width(mut self, width: f32) -> Column {
        self.min_width = width.max(0.0);
        self
    }

    /// Puts the title and cells at the right edge, as for numbers.
    pub fn right(mut self) -> Column {
        self.justify = Justify::End;
        self
    }

    /// Leaves this column out of a table's sorting.
    pub fn unsortable(mut self) -> Column {
        self.sortable = false;
        self
    }
}

/// How many rows of a [`data_table`] can be selected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowSelection {
    #[default]
    None,
    One,
    /// Ctrl adds rows, Shift takes everything in between and Ctrl+A all of them.
    Many,
}

/// What the user did to a [`data_table`]: sorting, column widths and selected rows. Keep one per
/// table. Rows are indices into the caller's data; after removing or moving some, call
/// [`TableState::clear_selection`].
#[derive(Clone, Debug, Default)]
pub struct TableState {
    sort: Option<(usize, bool)>,
    /// Rows in the order shown; meaningless while `sort` is `None`.
    order: Vec<usize>,
    stale: bool,
    /// The columns' shares of the width, once the user has dragged one.
    widths: Vec<f32>,
    selected: BTreeSet<usize>,
    /// Where a Shift selection starts, and the row the arrow keys move from.
    anchor: usize,
    current: Option<usize>,
    opened: Option<usize>,
    last_click: Option<(usize, f64)>,
}

impl TableState {
    /// The column sorted by, and whether it is descending.
    pub fn sorted_by(&self) -> Option<(usize, bool)> {
        self.sort
    }

    pub fn sort_by(&mut self, column: usize, descending: bool) {
        self.sort = Some((column, descending));
        self.stale = true;
    }

    /// Goes back to the order of the data.
    pub fn clear_sort(&mut self) {
        self.sort = None;
    }

    /// Sorts again in the next frame. Call it when values changed; a changed number of rows is
    /// noticed without it.
    pub fn resort(&mut self) {
        self.stale = true;
    }

    /// The selected rows, in the order of the data.
    pub fn selected(&self) -> impl Iterator<Item = usize> + '_ {
        self.selected.iter().copied()
    }

    pub fn is_selected(&self, row: usize) -> bool {
        self.selected.contains(&row)
    }

    /// Selects `row` and nothing else.
    pub fn select(&mut self, row: usize) {
        self.selected.clear();
        self.selected.insert(row);
        self.anchor = row;
        self.current = Some(row);
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.current = None;
        self.last_click = None;
    }

    /// The row opened in the latest frame, with a double click or Enter.
    pub fn opened(&self) -> Option<usize> {
        self.opened
    }

    /// The row shown at `position`.
    fn row_at(&self, position: usize) -> usize {
        match self.sort {
            Some(_) => self.order.get(position).copied().unwrap_or(position),
            None => position,
        }
    }

    fn position_of(&self, row: usize) -> usize {
        match self.sort {
            Some(_) => self.order.iter().position(|&r| r == row).unwrap_or(0),
            None => row,
        }
    }

    /// Forgets rows past the end and puts the rest in order.
    fn refresh(&mut self, rows: usize, compare: Option<Compare<'_>>) {
        self.selected.split_off(&rows);
        self.current = self.current.filter(|&row| row < rows);
        self.last_click = self.last_click.filter(|&(row, _)| row < rows);
        let (Some((column, descending)), Some(compare)) = (self.sort, compare) else {
            self.sort = None;
            return;
        };
        if self.stale || self.order.len() != rows {
            self.order.clear();
            self.order.extend(0..rows);
            self.order.sort_by(|&a, &b| {
                let order = compare(column, a, b);
                if descending { order.reverse() } else { order }
            });
            self.stale = false;
        }
    }

    /// Selects `row` as a click or an arrow key with `held` asks for.
    fn pick(&mut self, row: usize, rows: usize, held: Modifiers, mode: RowSelection) {
        let many = mode == RowSelection::Many;
        if many && held.shift && self.current.is_some() && self.anchor < rows {
            let (a, b) = (self.position_of(self.anchor), self.position_of(row));
            self.selected = (a.min(b)..=a.max(b)).map(|p| self.row_at(p)).collect();
            self.current = Some(row);
        } else if many && (held.ctrl || held.meta) {
            if !self.selected.remove(&row) {
                self.selected.insert(row);
            }
            self.anchor = row;
            self.current = Some(row);
        } else {
            self.select(row);
        }
    }

    /// Handles a key pressed on the rows; `page` is how many are in view. Returns the position to
    /// bring into view.
    fn key(
        &mut self,
        press: KeyPress,
        rows: usize,
        page: usize,
        mode: RowSelection,
    ) -> Option<usize> {
        let held = press.modifiers;
        if press.key == Key::A && (held.ctrl || held.meta) && mode == RowSelection::Many {
            self.selected = (0..rows).collect();
            return None;
        }
        let at = self.current.map(|row| self.position_of(row));
        let last = rows.checked_sub(1)?;
        let next = match press.key {
            Key::Down => at.map_or(0, |p| p + 1),
            Key::Up => at.map_or(last, |p| p.saturating_sub(1)),
            Key::PageDown => at.unwrap_or(0) + page,
            Key::PageUp => at.unwrap_or(0).saturating_sub(page),
            Key::Home => 0,
            Key::End => last,
            Key::Enter => {
                self.opened = self.current;
                return None;
            }
            _ => return None,
        }
        .min(last);
        let held = Modifiers {
            shift: held.shift,
            ..Modifiers::default()
        };
        self.pick(self.row_at(next), rows, held, mode);
        Some(next)
    }
}

type Compare<'a> = &'a dyn Fn(usize, usize, usize) -> Ordering;

/// A [`data_table`] being put together. It lives until [`DataTable::build`].
pub struct DataTable<'a> {
    id: ElementId,
    state: &'a mut TableState,
    columns: &'a [Column],
    rows: usize,
    compare: Option<Compare<'a>>,
    selection: RowSelection,
    empty: Option<Element>,
}

/// A table of `rows` rows. It fills the height it is given and scrolls inside it, building only the
/// rows that show, so its cost doesn't grow with `rows`. Titles stay in view, and the edge between
/// two can be dragged, which trades width between the columns on either side.
pub fn data_table<'a>(
    id: &str,
    state: &'a mut TableState,
    columns: &'a [Column],
    rows: usize,
) -> DataTable<'a> {
    DataTable {
        id: with_cx(|cx| cx.named_id(id)).unwrap_or_else(|| id.into()),
        state,
        columns,
        rows,
        compare: None,
        selection: RowSelection::None,
        empty: None,
    }
}

/// Text for a cell, cut off with an ellipsis where it doesn't fit.
pub fn table_cell(text: impl Into<String>) -> Element {
    label(text).truncate()
}

impl<'a> DataTable<'a> {
    /// Lets clicks on titles sort: up, down, then back to the order of the data.
    /// `compare(column, a, b)` orders two rows by a column.
    pub fn sortable(mut self, compare: Compare<'a>) -> DataTable<'a> {
        self.compare = Some(compare);
        self
    }

    pub fn selection(mut self, selection: RowSelection) -> DataTable<'a> {
        self.selection = selection;
        self
    }

    /// What to show without rows, instead of "No rows".
    pub fn empty(mut self, element: Element) -> DataTable<'a> {
        self.empty = Some(element);
        self
    }

    /// The table, with `cell(row, column)` in each cell. Every row is [`table_row_height`] high.
    /// Reports a changed selection or order through [`Element::changed`].
    pub fn build(mut self, mut cell: impl FnMut(usize, usize) -> Element) -> Element {
        let t = current_theme();
        let row_height = table_row_height();
        let mut changed = self.handle_titles();
        self.handle_grips();
        changed |= self.handle_rows(row_height);
        self.state.refresh(self.rows, self.compare);

        let body = self.id.child(BODY);
        let focused = with_cx(|cx| cx.focused() == body).unwrap_or(false);
        let content = if self.rows == 0 {
            let empty = self.empty.take().unwrap_or_else(|| {
                label(tr!("No rows"))
                    .text_size(12.5)
                    .text_color(t.palette.muted)
            });
            row()
                .grow(1.0)
                .min_height(row_height * 2.0)
                .align_center()
                .justify(Justify::Center)
                .child(empty)
        } else {
            let list = scroll_rows(body, self.rows, row_height, |position| {
                self.row(&t, position, focused, &mut cell)
            });
            let list = list.grow(1.0).shrink(1.0);
            if self.selection == RowSelection::None {
                list
            } else if self.state.current.is_none() {
                list.focusable()
                    .focus_visual(Visual::default().with_border(t.palette.accent))
            } else {
                list.focusable()
            }
        };
        column()
            .id(self.id)
            .full_width()
            .child(self.header(&t))
            .child(content)
            .mark_changed(changed)
    }

    fn head_id(&self, column: usize) -> ElementId {
        self.id.child(HEADS + column as u64)
    }

    fn grip_id(&self, column: usize) -> ElementId {
        self.id.child(GRIPS + column as u64)
    }

    fn row_id(&self, row: usize) -> ElementId {
        self.id.child(ROWS | row as u64)
    }

    fn sorts(&self, column: usize) -> bool {
        self.compare.is_some() && self.columns.get(column).is_some_and(|c| c.sortable)
    }

    fn handle_titles(&mut self) -> bool {
        let clicked = (0..self.columns.len()).find(|&column| {
            self.sorts(column) && with_cx(|cx| cx.is_clicked(self.head_id(column))).unwrap_or(false)
        });
        let Some(column) = clicked else {
            return false;
        };
        match self.state.sort {
            Some((c, false)) if c == column => self.state.sort_by(column, true),
            Some((c, true)) if c == column => self.state.clear_sort(),
            _ => self.state.sort_by(column, false),
        }
        true
    }

    /// Moves the edge a grip is on, between the outer edges of the two columns it separates.
    fn handle_grips(&mut self) {
        if self.state.widths.len() != self.columns.len() {
            self.state.widths.clear();
        }
        let held = (1..self.columns.len()).find_map(|right| {
            let drag = with_cx(|cx| cx.drag(self.grip_id(right - 1))).flatten()?;
            Some((right, drag))
        });
        let Some((right, drag)) = held.filter(|(_, drag)| drag.moved().x != 0.0) else {
            return;
        };
        let rects: Option<Vec<Rect>> = (0..self.columns.len())
            .map(|column| with_cx(|cx| cx.rect_of(self.head_id(column))).flatten())
            .collect();
        let Some(rects) = rects else { return };
        let mut widths: Vec<f32> = rects.iter().map(|rect| rect.width).collect();
        let left = right - 1;
        let both = widths[left] + widths[right];
        let edge = drag.from.x + GRIP * 0.5 + drag.moved().x;
        let most = (both - self.columns[right].min_width).max(0.0);
        let least = self.columns[left].min_width.min(most);
        widths[left] = (edge - rects[left].x).clamp(least, most);
        widths[right] = both - widths[left];
        self.state.widths = widths;
    }

    fn handle_rows(&mut self, row_height: f32) -> bool {
        self.state.opened = None;
        let mode = self.selection;
        let body = self.id.child(BODY);
        let Some(rect) = with_cx(|cx| cx.rect_of(body)).flatten() else {
            return false;
        };
        if self.rows == 0 {
            return false;
        }
        let clicked = self.clicked_row(rect, row_height);
        let listens =
            mode != RowSelection::None && with_cx(|cx| cx.focused() == body).unwrap_or(false);
        let presses = with_cx(|cx| cx.key_presses())
            .filter(|_| listens)
            .unwrap_or_default();
        if clicked.is_none() && presses.is_empty() {
            return false;
        }
        let was = self.state.selected.clone();
        if let Some(row) = clicked {
            let (time, held) = with_cx(|cx| (cx.time(), cx.modifiers())).unwrap_or_default();
            let twice = self
                .state
                .last_click
                .is_some_and(|(r, at)| r == row && time - at <= DOUBLE_CLICK);
            self.state.last_click = (!twice).then_some((row, time));
            if twice {
                self.state.opened = Some(row);
            }
            if mode != RowSelection::None {
                if !twice {
                    self.state.pick(row, self.rows, held, mode);
                }
                with_cx(|cx| cx.focus(body));
            }
        }
        let page = ((rect.height / row_height) as usize).max(1);
        for press in presses {
            if let Some(position) = self.state.key(press, self.rows, page, mode) {
                reveal(body, position as f32 * row_height, row_height, rect.height);
            }
        }
        was != self.state.selected
    }

    fn clicked_row(&self, body: Rect, row_height: f32) -> Option<usize> {
        let (mouse, offset) =
            with_cx(|cx| (cx.mouse_position(), cx.scroll_offset(self.id.child(BODY))))?;
        let position = ((mouse.y - body.y + offset) / row_height).max(0.0) as usize;
        let row = self.state.row_at(position);
        with_cx(|cx| cx.is_clicked(self.row_id(row)))?.then_some(row)
    }

    /// `cell` as wide as its column. Titles, cells and grips all go through this, so they line up.
    fn sized(&self, column: usize, cell: Element) -> Element {
        let Column {
            width, min_width, ..
        } = self.columns[column];
        if let Some(&share) = self.state.widths.get(column) {
            return cell.grow(share);
        }
        if width <= 0.0 {
            cell.grow(1.0).min_width(min_width)
        } else if self.columns.iter().all(|c| c.width > 0.0) {
            cell.grow(width)
        } else {
            cell.width(width)
        }
    }

    fn header(&self, t: &UicTheme) -> Element {
        let mut titles = row().full_size().align(Align::Stretch);
        let mut grips = row().absolute(0.0, 0.0).full_size().align(Align::Stretch);
        for column in 0..self.columns.len() {
            titles = titles.child(self.sized(column, self.title(t, column)));
            let mut place = row().justify(Justify::End);
            if column + 1 < self.columns.len() {
                place = place.child(self.grip(t, column));
            }
            grips = grips.child(self.sized(column, place));
        }
        row()
            .height(t.dense(34.0))
            .shrink(0.0)
            .background(t.palette.field)
            .child(titles)
            .child(grips)
    }

    fn title(&self, t: &UicTheme, column: usize) -> Element {
        let p = &t.palette;
        let Column { title, justify, .. } = &self.columns[column];
        let sort = self.state.sort.filter(|&(c, _)| c == column);
        let text = label(title.clone())
            .text_size(11.5)
            .text_color(if sort.is_some() { p.text } else { p.muted })
            .medium()
            .truncate();
        let mut head = row()
            .id(self.head_id(column))
            .padding_xy(t.dense(12.0), 0.0)
            .gap(4.0)
            .align_center()
            .justify(*justify)
            .clip()
            .child(text);
        if let Some((_, descending)) = sort {
            let icon = if descending {
                UiIcon::ChevronDown
            } else {
                UiIcon::ChevronUp
            };
            head = head.child(ui_icon_muted(icon, 12.0).shrink(0.0));
        }
        if self.sorts(column) {
            head = head
                .focusable()
                .hover(Visual::background(p.text.with_alpha(0.06)))
                .focus_visual(Visual::background(p.accent.with_alpha(0.14)));
        }
        head
    }

    /// The line at a column's right edge, in a strip that reaches over both columns.
    fn grip(&self, t: &UicTheme, column: usize) -> Element {
        let id = self.grip_id(column);
        let lit = with_cx(|cx| cx.is_hovered(id) || cx.is_pressed(id)).unwrap_or(false);
        let (width, height, color) = if lit {
            (3.0, 1.0, t.palette.accent)
        } else {
            (1.0, 0.5, t.palette.line)
        };
        let strip = row()
            .id(id)
            .absolute(-GRIP * 0.5, 0.0)
            .width(GRIP)
            .full_height()
            .align_center()
            .justify(Justify::Center)
            .cursor(Cursor::ResizeColumn)
            .child(
                div()
                    .width(width)
                    .height(Length::Fraction(height))
                    .background(color),
            );
        div().width(0.0).child(strip)
    }

    fn row(
        &self,
        t: &UicTheme,
        position: usize,
        focused: bool,
        cell: &mut dyn FnMut(usize, usize) -> Element,
    ) -> Element {
        let p = &t.palette;
        let index = self.state.row_at(position);
        let selected = self.selection != RowSelection::None && self.state.is_selected(index);
        let fill = if selected {
            p.selection.unwrap_or_else(|| p.accent.with_alpha(0.14))
        } else if position % 2 == 1 {
            p.field.with_alpha(0.45)
        } else {
            Color::TRANSPARENT
        };
        let mut cells = row()
            .grow(1.0)
            .align(Align::Stretch)
            .text_size(12.5)
            .text_color(p.text)
            .background(fill);
        if focused && self.state.current == Some(index) {
            cells = cells.border(1.0, p.accent);
        }
        for column in 0..self.columns.len() {
            let content = row()
                .padding_xy(t.dense(12.0), 0.0)
                .align_center()
                .justify(self.columns[column].justify)
                .clip()
                .child(cell(index, column));
            cells = cells.child(self.sized(column, content));
        }
        let mut line = column()
            .id(self.row_id(index))
            .interactive()
            .child(
                div()
                    .full_width()
                    .height(t.style.border_width.max(1.0))
                    .background(p.line),
            )
            .child(cells);
        if !selected && self.selection != RowSelection::None {
            line = line.hover(Visual::background(p.field));
        }
        line
    }
}

/// Scrolls `body` no further than it takes to show what is at `top`.
fn reveal(body: ElementId, top: f32, height: f32, view: f32) {
    with_cx(|cx| {
        let offset = cx.scroll_offset(body);
        let shown = offset.min(top).max(top + height - view);
        if shown != offset {
            cx.set_scroll_offset(body, shown);
        }
    });
}
