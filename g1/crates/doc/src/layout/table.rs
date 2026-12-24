//! Tables: columns as wide as their cells need, rows as high, and cells over several of either.

use g1_ui::Rect;

use crate::style::{BOTTOM, Display, LEFT, Overflow, RIGHT, Size, TOP, VerticalAlign};

use super::boxes::{BoxId, Content};
use super::grid::starts;
use super::{Floats, Layouter, Space};

struct Row {
    /// The row's own box; cells straight in a table have none.
    id: Option<BoxId>,
    cells: Vec<BoxId>,
}

struct Cell {
    id: BoxId,
    row: usize,
    column: usize,
    rows: usize,
    columns: usize,
}

struct Table {
    captions: Vec<BoxId>,
    rows: Vec<Row>,
    cells: Vec<Cell>,
    columns: usize,
    /// Negative when neighbouring cells share their borders.
    spacing: (f32, f32),
    /// Space around the outer cells.
    around: (f32, f32),
}

const MOST_CELLS: usize = 1 << 20;

/// What a column asks for: its smallest and largest width, and a share of the table.
#[derive(Clone, Copy, Default)]
struct Column {
    least: f32,
    most: f32,
    part: f32,
    fixed: bool,
}

impl Layouter<'_> {
    fn collect_rows(&self, id: BoxId, table: &mut Table) {
        let boxes = self.boxes;
        let Content::Blocks(children) = &boxes[id as usize].content else {
            return;
        };
        let mut groups: [Vec<Row>; 3] = Default::default();
        for &child in children {
            let group = match self.style(child).display {
                Display::Caption => {
                    table.captions.push(child);
                    continue;
                }
                Display::HeadGroup => 0,
                Display::FootGroup => 2,
                _ => 1,
            };
            self.rows_of(child, &mut groups[group]);
        }
        table.rows = groups.into_iter().flatten().collect();
    }

    fn rows_of(&self, id: BoxId, out: &mut Vec<Row>) {
        let boxes = self.boxes;
        let style = self.style(id);
        if style.leaves_flow() {
            return;
        }
        match (&boxes[id as usize].content, style.display) {
            (
                Content::Blocks(children),
                Display::RowGroup | Display::HeadGroup | Display::FootGroup,
            ) => children.iter().for_each(|&c| self.rows_of(c, out)),
            (Content::Blocks(children), Display::Row) => out.push(Row {
                id: Some(id),
                cells: children
                    .iter()
                    .copied()
                    .filter(|&c| !self.style(c).leaves_flow())
                    .collect(),
            }),
            _ => match out.last_mut().filter(|row| row.id.is_none()) {
                Some(row) => row.cells.push(id),
                None => out.push(Row {
                    id: None,
                    cells: vec![id],
                }),
            },
        }
    }

    fn read_table(&self, id: BoxId) -> Table {
        let style = self.style(id).clone();
        let mut table = Table {
            captions: Vec::new(),
            rows: Vec::new(),
            cells: Vec::new(),
            columns: 0,
            spacing: style.border_spacing,
            around: style.border_spacing,
        };
        self.collect_rows(id, &mut table);
        let mut taken: Vec<Vec<bool>> = vec![Vec::new(); table.rows.len()];
        let mut area = 0;
        for (r, row) in table.rows.iter().enumerate() {
            let mut column = 0;
            for &cell in &row.cells {
                while taken[r].get(column) == Some(&true) {
                    column += 1;
                }
                let (columns, rows) = self.node(cell).span;
                let rows = rows.min(table.rows.len() - r);
                area += rows * columns;
                if area > MOST_CELLS {
                    return table;
                }
                for line in &mut taken[r..r + rows] {
                    if line.len() < column + columns {
                        line.resize(column + columns, false);
                    }
                    line[column..column + columns].fill(true);
                }
                table.cells.push(Cell {
                    id: cell,
                    row: r,
                    column,
                    rows,
                    columns,
                });
                column += columns;
                table.columns = table.columns.max(column);
            }
        }
        if style.collapse_borders {
            let border = |side: usize| {
                let widths = table
                    .cells
                    .iter()
                    .map(|c| self.style(c.id).border[side].used());
                widths.fold(0.0, f32::max)
            };
            let shared = (
                border(LEFT).min(border(RIGHT)),
                border(TOP).min(border(BOTTOM)),
            );
            table.spacing = (-shared.0, -shared.1);
            table.around = (
                -shared.0.min(style.border[LEFT].used()),
                -shared.1.min(style.border[TOP].used()),
            );
        }
        table
    }

    fn table_columns(&mut self, table: &Table) -> Vec<Column> {
        let mut columns = vec![Column::default(); table.columns];
        let mut wide: Vec<&Cell> = Vec::new();
        for cell in &table.cells {
            if cell.columns > 1 {
                wide.push(cell);
                continue;
            }
            let (least, most) = self.intrinsic(cell.id);
            let column = &mut columns[cell.column];
            column.least = column.least.max(least);
            column.most = column.most.max(most);
            match self.style(cell.id).width {
                Size::Fixed(length) if length.part > 0.0 => {
                    column.part = column.part.max(length.part);
                }
                Size::Fixed(_) => column.fixed = true,
                _ => {}
            }
        }
        wide.sort_by_key(|cell| cell.columns);
        for cell in wide {
            let (least, most) = self.intrinsic(cell.id);
            let span = &mut columns[cell.column..cell.column + cell.columns];
            let count = span.len() as f32;
            let gaps = table.spacing.0 * (count - 1.0);
            let missing = |have: f32, want: f32| ((want - gaps - have) / count).max(0.0);
            let least = missing(span.iter().map(|c| c.least).sum(), least);
            let most = missing(span.iter().map(|c| c.most).sum(), most);
            for column in span {
                column.least += least;
                column.most = (column.most + most).max(column.least);
            }
        }
        columns
    }

    pub(super) fn table_intrinsic(&mut self, id: BoxId) -> (f32, f32) {
        let table = self.read_table(id);
        let columns = self.table_columns(&table);
        let gaps = table.spacing.0 * (table.columns as f32 - 1.0).max(0.0) + 2.0 * table.around.0;
        let least = columns.iter().map(|c| c.least).sum::<f32>() + gaps;
        let mut most = columns.iter().map(|c| c.most).sum::<f32>() + gaps;
        // A column that is a share of the table makes the table wide enough for that share.
        let parts: f32 = columns.iter().map(|c| c.part).sum();
        let rest: f32 = columns
            .iter()
            .filter(|c| c.part == 0.0)
            .map(|c| c.most)
            .sum();
        for column in columns.iter().filter(|c| c.part > 0.0) {
            most = most.max(column.most / column.part);
        }
        if parts > 0.0 && parts < 1.0 {
            most = most.max(rest / (1.0 - parts));
        }
        let caption = table.captions.iter().map(|&c| self.intrinsic(c).0);
        let caption = caption.fold(0.0, f32::max);
        (least.max(caption), most.max(caption).max(0.0))
    }

    pub(super) fn table(&mut self, id: BoxId, (x, y, w): (f32, f32, f32), space: Space) -> f32 {
        let table = self.read_table(id);
        let mut top = y;
        for &caption in &table.captions {
            let around = Space { w, h: None };
            let mut floats = Floats::default();
            top += self
                .place(caption, x, top, w, None, around, &mut floats)
                .height;
        }
        if table.columns == 0 {
            return top - y;
        }
        let columns = self.table_columns(&table);
        let gaps = table.spacing.0 * (table.columns as f32 - 1.0) + 2.0 * table.around.0;
        let widths = share_columns(&columns, w - gaps);
        let lefts = starts(x + table.around.0, &widths, table.spacing.0);
        let across = |cell: &Cell| {
            let last = cell.column + cell.columns - 1;
            lefts[last] + widths[last] - lefts[cell.column]
        };

        let mut heights = vec![0f32; table.rows.len()];
        for (row, height) in table.rows.iter().zip(&mut heights) {
            if let Some(id) = row.id {
                *height = self.style(id).height.absolute().unwrap_or(0.0);
            }
        }
        let mut natural = Vec::with_capacity(table.cells.len());
        for cell in &table.cells {
            let width = across(cell);
            let height = self
                .measure(cell.id, width, Space { w: width, h: None })
                .height;
            natural.push(height);
            if cell.rows == 1 {
                heights[cell.row] = heights[cell.row].max(height);
            }
        }
        for (cell, &height) in table.cells.iter().zip(&natural) {
            let span = &mut heights[cell.row..cell.row + cell.rows];
            let have = span.iter().sum::<f32>() + table.spacing.1 * (cell.rows as f32 - 1.0);
            if height > have {
                span[cell.rows - 1] += height - have;
            }
        }
        let rows = heights.len() as f32;
        let gaps = table.spacing.1 * (rows - 1.0) + 2.0 * table.around.1;
        let content = heights.iter().sum::<f32>() + gaps;
        if let Some(h) = space.h.filter(|h| *h > content + (top - y)) {
            let more = (h - content - (top - y)) / rows;
            heights.iter_mut().for_each(|height| *height += more);
        }
        let tops = starts(top + table.around.1, &heights, table.spacing.1);
        self.place_rows(&table, (x, w), &tops, &heights);
        let mut row = usize::MAX;
        for (cell, &natural) in table.cells.iter().zip(&natural) {
            if cell.row != row {
                self.separate('\n');
                row = cell.row;
            } else {
                self.out.text.push('\t');
            }
            let last = cell.row + cell.rows - 1;
            let height = tops[last] + heights[last] - tops[cell.row];
            let at = (lefts[cell.column], tops[cell.row], across(cell));
            self.place_table_cell(cell.id, at, height, natural);
        }
        heights.iter().sum::<f32>() + gaps + (top - y)
    }

    fn place_rows(&mut self, table: &Table, (x, w): (f32, f32), tops: &[f32], heights: &[f32]) {
        for ((row, &top), &height) in table.rows.iter().zip(tops).zip(heights) {
            let Some(id) = row.id else { continue };
            let style = self.style(id).clone();
            if style.has_look() && style.visible {
                let (left, width) = (x + table.around.0, w - 2.0 * table.around.0);
                self.push_box(&style, Rect::new(left, top, width, height), 0);
            }
            if self.node(id).anchor {
                self.out.anchors.push((self.node(id).node, top));
            }
        }
    }

    /// Places a cell and moves what is in it down to where its alignment wants it.
    fn place_table_cell(
        &mut self,
        id: BoxId,
        (x, y, w): (f32, f32, f32),
        height: f32,
        natural: f32,
    ) {
        let style = self.style(id).clone();
        let mut inside = self.mark();
        inside.items += usize::from(style.has_look() && style.visible);
        let space = Space { w, h: None };
        self.joined = true;
        self.place(id, x, y, w, Some(height), space, &mut Floats::default());
        self.joined = false;
        let free = match style.vertical {
            VerticalAlign::Middle => (height - natural) / 2.0,
            VerticalAlign::Bottom => height - natural,
            _ => 0.0,
        };
        let clipped = style.overflow != (Overflow::Visible, Overflow::Visible);
        if free > 0.0 && !clipped {
            inside.items = inside.items.min(self.out.items.len());
            self.shift(inside, 0.0, free);
        }
    }
}

/// Shares `room` between the columns: what they need first, then up to what they want, then
/// whatever is left in proportion.
fn share_columns(columns: &[Column], room: f32) -> Vec<f32> {
    let mut widths: Vec<f32> = columns.iter().map(|c| c.least).collect();
    let wants: Vec<f32> = columns
        .iter()
        .map(|c| {
            if c.part > 0.0 {
                (c.part * room).max(c.least)
            } else {
                c.most.max(c.least)
            }
        })
        .collect();
    let free = room - widths.iter().sum::<f32>();
    let wanted: f32 = wants
        .iter()
        .zip(&widths)
        .map(|(want, have)| want - have)
        .sum();
    if free <= 0.0 {
        return widths;
    }
    if wanted > 0.0 {
        let part = (free / wanted).min(1.0);
        for (width, want) in widths.iter_mut().zip(&wants) {
            *width += (want - *width) * part;
        }
    }
    let free = room - widths.iter().sum::<f32>();
    if free > 0.01 {
        let flexible = |c: &Column| c.part == 0.0 && !c.fixed;
        let any = columns.iter().any(flexible);
        let takes = |c: &Column| !any || flexible(c);
        let total: f32 = columns
            .iter()
            .zip(&widths)
            .filter(|(c, _)| takes(c))
            .map(|(_, w)| w.max(1.0))
            .sum();
        for (column, width) in columns.iter().zip(&mut widths) {
            if takes(column) {
                *width += free * width.max(1.0) / total;
            }
        }
    }
    widths
}
