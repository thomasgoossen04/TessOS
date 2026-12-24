//! Grid containers: tracks sized by lengths, shares and content, with items placed by line, by
//! area or in the first free cells.

use std::rc::Rc;

use crate::style::{BOTTOM, LEFT, Line, Place, RIGHT, Size, Style, TOP, Track, Tracks};

use super::boxes::{BoxId, Content};
use super::flex::distribute;
use super::{Floats, Layouter, Space};

const MOST_ROWS: usize = 10_000;

/// The cells an item takes: its first column and row, and how many of each.
#[derive(Clone, Copy, Debug)]
struct Cell {
    column: usize,
    row: usize,
    columns: usize,
    rows: usize,
}

/// The tracks for `room`, with a `repeat(auto-fill)` written out.
fn expand(tracks: &Tracks, room: f32, gap: f32, items: usize) -> Vec<Track> {
    let mut list = tracks.list.clone();
    let Some((pattern, fold)) = tracks.fill.as_ref().filter(|(p, _)| !p.is_empty()) else {
        return list;
    };
    let size = |track: &Track| match track {
        Track::Fixed(length) | Track::AtLeast(length, _) => length.of(room),
        Track::Share(_) | Track::Auto => 0.0,
    };
    let taken: f32 = list.iter().map(|t| size(t) + gap).sum();
    let one: f32 = pattern.iter().map(|t| size(t) + gap).sum();
    let mut times = ((room - taken + gap + 0.01) / one.max(1.0))
        .floor()
        .clamp(1.0, 200.0) as usize;
    if *fold {
        times = times.min(items.div_ceil(pattern.len()).max(1));
    }
    for _ in 0..times {
        list.extend(pattern.iter().cloned());
    }
    list
}

/// An item's first line, counted from 0, and how many tracks it takes, in a grid of `count`.
fn stretch((start, end): (Line, Line), count: usize) -> (Option<usize>, usize) {
    let line = |n: i32| match n {
        1.. => n as usize - 1,
        _ => (count as i32 + 1 + n).max(0) as usize,
    };
    match (start, end) {
        (Line::At(a), Line::At(b)) if a != 0 && b != 0 => {
            let (a, b) = (line(a), line(b));
            (Some(a.min(b)), a.abs_diff(b).max(1))
        }
        (Line::At(a), Line::Span(n)) => (Some(line(a)), n as usize),
        (Line::At(a), _) => (Some(line(a)), 1),
        (Line::Span(n), Line::At(b)) => (Some(line(b).saturating_sub(n as usize)), n as usize),
        (Line::Auto, Line::At(b)) => (Some(line(b).saturating_sub(1)), 1),
        (Line::Span(n), _) | (Line::Auto, Line::Span(n)) => (None, n as usize),
        (Line::Auto, Line::Auto) => (None, 1),
    }
}

impl Layouter<'_> {
    fn cells(&self, style: &Style, items: &[BoxId], columns: usize) -> Vec<Cell> {
        let areas = &style.flex.areas;
        let named = |name: &str| {
            let rows = areas.iter().enumerate();
            let mut found = rows.flat_map(|(r, row)| {
                let cells = row.iter().enumerate();
                cells.filter(|(_, n)| *n == name).map(move |(c, _)| (c, r))
            });
            let first = found.next()?;
            let last = found.last().unwrap_or(first);
            Some(Cell {
                column: first.0,
                row: first.1,
                columns: last.0.saturating_sub(first.0) + 1,
                rows: last.1 - first.1 + 1,
            })
        };
        let mut taken: Vec<Vec<bool>> = Vec::new();
        let free = |taken: &[Vec<bool>], cell: &Cell| {
            let rows = cell.row..cell.row + cell.rows;
            rows.clone().all(|r| {
                let columns = cell.column..cell.column + cell.columns;
                taken
                    .get(r)
                    .is_none_or(|row| columns.clone().all(|c| !row[c]))
            })
        };
        let mut out: Vec<Option<Cell>> = vec![None; items.len()];
        let mut cursor = 0;
        // Items with a row of their own go first, so the others flow around them.
        for placed in [true, false] {
            for (i, &id) in items.iter().enumerate() {
                let flex = &self.style(id).flex;
                let area = Some(flex.area.as_str())
                    .filter(|a| !a.is_empty())
                    .and_then(named);
                let (column, wide) = stretch(flex.column_lines, columns);
                let (row, rows) = stretch(flex.row_lines, style.flex.rows.list.len());
                if (area.is_some() || row.is_some()) != placed {
                    continue;
                }
                let wide = wide.min(columns);
                let mut cell = area.unwrap_or(Cell {
                    column: column.unwrap_or(0),
                    row: row.unwrap_or(0).min(MOST_ROWS),
                    columns: wide,
                    rows: rows.min(MOST_ROWS),
                });
                cell.column = cell.column.min(columns - 1);
                cell.columns = cell.columns.min(columns - cell.column);
                if area.is_none() && (row.is_none() || column.is_none()) {
                    let first = if row.is_some() {
                        cell.row * columns
                    } else {
                        cursor
                    };
                    let mut at = first;
                    loop {
                        let c = at % columns;
                        let fits = match column {
                            Some(_) => c == cell.column,
                            None => c + cell.columns <= columns,
                        };
                        if fits {
                            (cell.column, cell.row) = (c, at / columns);
                            if free(&taken, &cell) {
                                break;
                            }
                        }
                        at += 1;
                    }
                    if row.is_none() {
                        cursor = at;
                    }
                }
                if taken.len() < cell.row + cell.rows {
                    taken.resize(cell.row + cell.rows, vec![false; columns]);
                }
                for row in &mut taken[cell.row..cell.row + cell.rows] {
                    row[cell.column..cell.column + cell.columns].fill(true);
                }
                out[i] = Some(cell);
            }
        }
        out.into_iter().flatten().collect()
    }

    pub(super) fn grid_intrinsic(&mut self, style: &Rc<Style>, children: &[BoxId]) -> (f32, f32) {
        let items: Vec<BoxId> = children
            .iter()
            .copied()
            .filter(|&c| !self.style(c).leaves_flow())
            .collect();
        let gap = style.flex.gap.0.px;
        let tracks = columns_of(style, 0.0, gap, items.len());
        let sizes = self.track_widths(style, &items, &tracks);
        let gaps = gap * (tracks.len() as f32 - 1.0);
        let sum = |f: fn(&(f32, f32)) -> f32| sizes.iter().map(f).sum::<f32>() + gaps;
        (sum(|s| s.0), sum(|s| s.1))
    }

    /// The smallest and largest width the content of each column asks for.
    fn track_widths(
        &mut self,
        style: &Style,
        items: &[BoxId],
        tracks: &[Track],
    ) -> Vec<(f32, f32)> {
        let mut sizes: Vec<(f32, f32)> = tracks
            .iter()
            .map(|track| match track {
                Track::Fixed(length) => (length.px, length.px),
                Track::AtLeast(least, _) => (least.px, least.px),
                Track::Share(_) | Track::Auto => (0.0, 0.0),
            })
            .collect();
        let cells = self.cells(style, items, tracks.len());
        for (&id, cell) in items.iter().zip(&cells) {
            if cell.columns == 1 && !matches!(tracks[cell.column], Track::Fixed(_)) {
                let widths = self.outer_intrinsic(id);
                let size = &mut sizes[cell.column];
                if !matches!(tracks[cell.column], Track::AtLeast(..)) {
                    size.0 = size.0.max(widths.0);
                }
                size.1 = size.1.max(widths.1);
            }
        }
        sizes
    }

    pub(super) fn grid(
        &mut self,
        style: &Rc<Style>,
        children: &[BoxId],
        (x, y, w): (f32, f32, f32),
        space: Space,
    ) -> f32 {
        let items = self.items(children, x, y);
        if items.is_empty() {
            return 0.0;
        }
        let height = space.h.unwrap_or(0.0);
        let gap = (style.flex.gap.0.of(w), style.flex.gap.1.of(height));
        let tracks = columns_of(style, w, gap.0, items.len());
        let cells = self.cells(style, &items, tracks.len());
        let sizes = self.track_widths(style, &items, &tracks);
        let room = w - gap.0 * (tracks.len() as f32 - 1.0);
        let stretch = matches!(style.flex.justify, Place::Auto | Place::Stretch);
        let columns = resolve(&tracks, &sizes, room, w, stretch);
        let (start, between) = distribute(
            style.flex.justify,
            room - columns.iter().sum::<f32>(),
            columns.len(),
        );
        let lefts = starts(x + start, &columns, gap.0 + between);

        let count = cells.iter().map(|c| c.row + c.rows).max().unwrap_or(0);
        let mut rows = vec![0f32; count];
        let row_tracks = expand(&style.flex.rows, height, gap.1, count);
        let widths: Vec<f32> = cells
            .iter()
            .map(|c| {
                lefts[c.column + c.columns - 1] + columns[c.column + c.columns - 1]
                    - lefts[c.column]
            })
            .collect();
        let mut placed: Vec<(f32, f32)> = Vec::new();
        for ((&id, cell), &room) in items.iter().zip(&cells).zip(&widths) {
            let area = Space { w: room, h: None };
            let width = self.item_width(style, id, area);
            let margins = self.margin(id, TOP, room) + self.margin(id, BOTTOM, room);
            let height = self.measure(id, width, area).height + margins;
            placed.push((width, height));
            if cell.rows == 1 {
                rows[cell.row] = rows[cell.row].max(height);
            }
        }
        for (cell, &(_, height)) in cells.iter().zip(&placed) {
            let span = cell.row..cell.row + cell.rows;
            let have = rows[span.clone()].iter().sum::<f32>() + gap.1 * (cell.rows as f32 - 1.0);
            if height > have {
                let more = (height - have) / cell.rows as f32;
                rows[span].iter_mut().for_each(|row| *row += more);
            }
        }
        for (row, track) in rows.iter_mut().zip(&row_tracks) {
            match track {
                Track::Fixed(length) if length.part == 0.0 || space.h.is_some() => {
                    *row = length.of(height);
                }
                Track::AtLeast(least, _) => *row = row.max(least.of(height)),
                _ => {}
            }
        }
        if let Some(h) = space.h {
            grow_rows(
                &mut rows,
                &row_tracks,
                h - gap.1 * (count as f32 - 1.0),
                style,
            );
        }
        let tops = starts(y, &rows, gap.1);
        for (((&id, cell), &room), &(width, natural)) in
            items.iter().zip(&cells).zip(&widths).zip(&placed)
        {
            let last = cell.row + cell.rows - 1;
            let height = tops[last] + rows[last] - tops[cell.row];
            let area = (lefts[cell.column], tops[cell.row], room);
            self.place_cell(style, id, area, height, (width, natural));
        }
        rows.iter().sum::<f32>() + gap.1 * (count as f32 - 1.0).max(0.0)
    }

    fn item_width(&mut self, grid: &Style, id: BoxId, space: Space) -> f32 {
        let own = self.style(id).clone();
        let place = match own.flex.justify_self {
            Place::Auto => grid.flex.justify_items,
            place => place,
        };
        let stretches = matches!(place, Place::Auto | Place::Stretch)
            && own.width == Size::Auto
            && !matches!(self.node(id).content, Content::Replaced(_))
            && own.margin[LEFT] != Size::Auto
            && own.margin[RIGHT] != Size::Auto;
        if stretches {
            let margins = self.margin(id, LEFT, space.w) + self.margin(id, RIGHT, space.w);
            self.clamp_width(id, space.w - margins, space)
        } else {
            self.shrunk_width(id, space)
        }
    }

    fn place_cell(
        &mut self,
        grid: &Style,
        id: BoxId,
        (x, y, w): (f32, f32, f32),
        height: f32,
        (width, natural): (f32, f32),
    ) {
        let own = self.style(id).clone();
        let margin = [TOP, RIGHT, BOTTOM, LEFT].map(|side| self.margin(id, side, w));
        let free = w - width - margin[LEFT] - margin[RIGHT];
        let across = match own.flex.justify_self {
            Place::Auto => grid.flex.justify_items,
            place => place,
        };
        let auto = [LEFT, RIGHT].map(|s| own.margin[s] == Size::Auto);
        let left = match across {
            _ if auto == [true; 2] => free / 2.0,
            _ if auto[0] => free,
            Place::Center => free / 2.0,
            Place::End => free,
            _ => 0.0,
        };
        let down = match own.flex.align_self {
            Place::Auto => grid.flex.align,
            place => place,
        };
        let replaced = matches!(self.node(id).content, Content::Replaced(_));
        let (top, forced) = match down {
            Place::Center => ((height - natural) / 2.0, None),
            Place::End => (height - natural, None),
            Place::Auto | Place::Stretch if own.height == Size::Auto && !replaced => {
                (0.0, Some((height - margin[TOP] - margin[BOTTOM]).max(0.0)))
            }
            _ => (0.0, None),
        };
        let space = Space { w, h: Some(height) };
        let (left, top) = (x + left + margin[LEFT], y + top + margin[TOP]);
        self.place(id, left, top, width, forced, space, &mut Floats::default());
    }
}

fn columns_of(style: &Style, room: f32, gap: f32, items: usize) -> Vec<Track> {
    let mut tracks = expand(&style.flex.columns, room, gap, items);
    let named = style.flex.areas.iter().map(Vec::len).max().unwrap_or(0);
    while tracks.len() < named.max(1) {
        tracks.push(Track::Auto);
    }
    tracks
}

/// Where each of `sizes` starts when they follow each other from `from` on.
pub(super) fn starts(from: f32, sizes: &[f32], gap: f32) -> Vec<f32> {
    let mut at = from;
    let place = |&size: &f32| {
        let start = at;
        at += size + gap;
        start
    };
    sizes.iter().map(place).collect()
}

/// The width of each column when `room` is shared out.
fn resolve(
    tracks: &[Track],
    sizes: &[(f32, f32)],
    room: f32,
    whole: f32,
    stretch: bool,
) -> Vec<f32> {
    let share_of = |track: &Track| match track {
        Track::Share(share) | Track::AtLeast(_, share) => *share,
        _ => 0.0,
    };
    let least = |i: usize| match &tracks[i] {
        Track::Fixed(length) | Track::AtLeast(length, _) => length.of(whole),
        _ => sizes[i].0,
    };
    let mut out: Vec<f32> = (0..tracks.len()).map(least).collect();
    let autos: Vec<usize> = (0..tracks.len())
        .filter(|&i| tracks[i] == Track::Auto)
        .collect();
    let shares: f32 = tracks.iter().map(share_of).sum();
    let wanted: f32 = autos.iter().map(|&i| sizes[i].1 - sizes[i].0).sum();
    let free = room - out.iter().sum::<f32>();
    if free > 0.0 && wanted > 0.0 {
        let part = (free / wanted).min(1.0);
        for &i in &autos {
            out[i] += (sizes[i].1 - sizes[i].0) * part;
        }
    }
    if shares == 0.0 {
        let free = room - out.iter().sum::<f32>();
        if free > 0.0 && !autos.is_empty() && stretch {
            autos
                .iter()
                .for_each(|&i| out[i] += free / autos.len() as f32);
        }
        return out;
    }
    // Shares divide what the other tracks leave; one whose content needs more keeps that.
    let mut open: Vec<usize> = (0..tracks.len())
        .filter(|&i| share_of(&tracks[i]) > 0.0)
        .collect();
    let mut left = room
        - (0..tracks.len())
            .filter(|i| !open.contains(i))
            .map(|i| out[i])
            .sum::<f32>();
    loop {
        let total: f32 = open.iter().map(|&i| share_of(&tracks[i])).sum();
        let one = left.max(0.0) / total.max(1.0);
        let big = open
            .iter()
            .position(|&i| out[i] > one * share_of(&tracks[i]) + 0.01);
        let Some(big) = big else {
            open.iter()
                .for_each(|&i| out[i] = one * share_of(&tracks[i]));
            return out;
        };
        left -= out[open.remove(big)];
    }
}

fn grow_rows(rows: &mut [f32], tracks: &[Track], room: f32, style: &Style) {
    let free = room - rows.iter().sum::<f32>();
    if free <= 0.0 {
        return;
    }
    let share_of = |i: usize| match tracks.get(i) {
        Some(Track::Share(share) | Track::AtLeast(_, share)) => *share,
        _ => 0.0,
    };
    let shares: f32 = (0..rows.len()).map(share_of).sum();
    if shares > 0.0 {
        for (i, row) in rows.iter_mut().enumerate() {
            *row += free * share_of(i) / shares;
        }
    } else if matches!(style.flex.content, Place::Auto | Place::Stretch) {
        let auto = |i: usize| matches!(tracks.get(i), None | Some(Track::Auto));
        let count = (0..rows.len()).filter(|&i| auto(i)).count();
        for (i, row) in rows.iter_mut().enumerate() {
            if auto(i) {
                *row += free / count as f32;
            }
        }
    }
}
