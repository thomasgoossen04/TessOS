//! Flex containers: items in rows or columns that grow and shrink to share the space.

use std::rc::Rc;

use crate::style::{BOTTOM, LEFT, Overflow, Place, RIGHT, Size, Style, TOP};

use super::boxes::{BoxId, Content};
use super::{Floats, Layouter, Space};

struct FlexItem {
    id: BoxId,
    /// The size of the border box along the main axis.
    main: f32,
    least: f32,
    most: f32,
    grow: f32,
    shrink: f32,
    /// Margins along the main axis, `None` when auto, and across it.
    margin: [Option<f32>; 2],
    across: f32,
    /// The size of the margin box across the main axis.
    cross: f32,
}

impl FlexItem {
    fn margins(&self) -> f32 {
        self.margin[0].unwrap_or(0.0) + self.margin[1].unwrap_or(0.0)
    }
}

/// Where the first of `count` things goes and how much is added between them.
pub(super) fn distribute(place: Place, free: f32, count: usize) -> (f32, f32) {
    let n = count.max(1) as f32;
    let room = free.max(0.0);
    match place {
        Place::Center => (free / 2.0, 0.0),
        Place::End => (free, 0.0),
        Place::Between if count > 1 => (0.0, room / (n - 1.0)),
        Place::Around => (room / n / 2.0, room / n),
        Place::Evenly => (room / (n + 1.0), room / (n + 1.0)),
        _ => (0.0, 0.0),
    }
}

impl Layouter<'_> {
    /// The children that take part, in `order`; the others wait to be placed absolutely.
    pub(super) fn items(&mut self, children: &[BoxId], x: f32, y: f32) -> Vec<BoxId> {
        let mut items = Vec::new();
        for &child in children {
            if self.style(child).leaves_flow() {
                self.absolute.push((child, x, y));
            } else {
                items.push(child);
            }
        }
        items.sort_by_key(|&id| self.style(id).flex.order);
        items
    }

    pub(super) fn flex_intrinsic(&mut self, style: &Rc<Style>, children: &[BoxId]) -> (f32, f32) {
        let gap = style.flex.gap.0.px;
        let (mut least, mut most, mut count) = (0f32, 0f32, 0);
        for &child in children {
            if self.style(child).leaves_flow() {
                continue;
            }
            let mut widths = self.outer_intrinsic(child);
            if let Some(basis) = self.style(child).flex.basis.absolute().filter(|b| *b > 0.0) {
                widths.1 = widths.1.max(basis);
            }
            if style.flex.column {
                least = least.max(widths.0);
                most = most.max(widths.1);
            } else {
                least = if style.flex.wrap {
                    least.max(widths.0)
                } else {
                    least + widths.0
                };
                most += widths.1;
            }
            count += 1;
        }
        let gaps = gap * (count as f32 - 1.0).max(0.0);
        match (style.flex.column, style.flex.wrap) {
            (true, _) => (least, most),
            (false, true) => (least, most + gaps),
            (false, false) => (least + gaps, most + gaps),
        }
    }

    pub(super) fn flex(
        &mut self,
        style: &Rc<Style>,
        children: &[BoxId],
        area: (f32, f32, f32),
        space: Space,
    ) -> f32 {
        let mut items = self.items(children, area.0, area.1);
        if style.flex.reverse {
            items.reverse();
        }
        if style.flex.column {
            self.flex_column(style, &items, area, space)
        } else {
            self.flex_rows(style, &items, area, space)
        }
    }

    fn flex_item(&mut self, id: BoxId, space: Space, column: bool) -> FlexItem {
        let style = self.style(id).clone();
        let margin = |side: usize| style.margin[side].of(space.w);
        let edges = Self::edges(&style, space.w);
        let (across_edges, down_edges) = (edges[LEFT] + edges[RIGHT], edges[TOP] + edges[BOTTOM]);
        let fixed = |side: usize| margin(side).unwrap_or(0.0);
        let mut item = FlexItem {
            id,
            main: 0.0,
            least: 0.0,
            most: f32::MAX,
            grow: style.flex.grow,
            shrink: style.flex.shrink,
            margin: [margin(LEFT), margin(RIGHT)],
            across: fixed(TOP) + fixed(BOTTOM),
            cross: 0.0,
        };
        if column {
            item.margin = [margin(TOP), margin(BOTTOM)];
            item.across = fixed(LEFT) + fixed(RIGHT);
            let basis = match style.flex.basis {
                Size::Auto => style.height,
                basis => basis,
            };
            item.main = Self::height_of(&style, basis, space, down_edges).unwrap_or(-1.0);
            let limit = |size: Size| Self::height_of(&style, size, space, down_edges);
            item.least = limit(style.min_height).unwrap_or(0.0);
            item.most = limit(style.max_height).unwrap_or(f32::MAX);
            return item;
        }
        let basis = match style.flex.basis {
            Size::Auto => style.width,
            basis => basis,
        };
        item.main = match self.width_for(id, basis, space, across_edges) {
            Some(w) => w,
            None if matches!(self.node(id).content, Content::Replaced(_)) => {
                self.replaced_size(id, space).0
            }
            None => self.intrinsic(id).1,
        };
        item.most = self
            .width_for(id, style.max_width, space, across_edges)
            .unwrap_or(f32::MAX);
        item.least = match self.width_for(id, style.min_width, space, across_edges) {
            Some(least) => least,
            None if style.overflow.0 != Overflow::Visible => across_edges,
            None => {
                let content = self.intrinsic(id).0;
                let own = self.width_for(id, style.width, space, across_edges);
                content.min(own.unwrap_or(f32::MAX))
            }
        }
        .min(item.most);
        item
    }

    fn flex_rows(
        &mut self,
        style: &Rc<Style>,
        ids: &[BoxId],
        (x, y, w): (f32, f32, f32),
        space: Space,
    ) -> f32 {
        let gap = (
            style.flex.gap.0.of(w),
            style.flex.gap.1.of(space.h.unwrap_or(0.0)),
        );
        let mut lines: Vec<Vec<FlexItem>> = vec![Vec::new()];
        let mut used = 0.0;
        for &id in ids {
            let item = self.flex_item(id, space, false);
            let size = item.main.clamp(item.least, item.most.max(item.least)) + item.margins();
            let full = lines.last().is_some_and(|l| !l.is_empty());
            if style.flex.wrap && full && used + gap.0 + size > w + 0.01 {
                lines.push(Vec::new());
                used = 0.0;
            }
            let line = lines.last_mut().expect("there is always a line");
            used += size + if line.is_empty() { 0.0 } else { gap.0 };
            line.push(item);
        }
        let single = lines.len() == 1;
        let mut top = y;
        let mut heights = Vec::new();
        for line in &mut lines {
            let gaps = gap.0 * (line.len() as f32 - 1.0).max(0.0);
            share(line, w - gaps);
            let mut height = 0f32;
            for item in line.iter_mut() {
                item.cross = self.measure(item.id, item.main, space).height + item.across;
                height = height.max(item.cross);
            }
            heights.push(height);
        }
        let gaps = gap.1 * (heights.len() as f32 - 1.0);
        let content: f32 = heights.iter().sum::<f32>() + gaps;
        let mut between = 0.0;
        if let Some(h) = space.h {
            if single {
                heights[0] = h;
            } else if matches!(style.flex.content, Place::Auto | Place::Stretch) {
                let extra = (h - content).max(0.0) / heights.len() as f32;
                heights.iter_mut().for_each(|height| *height += extra);
            } else {
                let (start, more) = distribute(style.flex.content, h - content, heights.len());
                top += start;
                between = more;
            }
        }
        let start = top;
        for (line, &height) in lines.iter().zip(&heights) {
            self.place_row(style, line, (x, top, w), (height, gap.0), space);
            top += height + gap.1 + between;
        }
        (top - gap.1 - between - start).max(0.0)
    }

    fn place_row(
        &mut self,
        style: &Style,
        line: &[FlexItem],
        (x, y, w): (f32, f32, f32),
        (height, gap): (f32, f32),
        space: Space,
    ) {
        let gaps = gap * (line.len() as f32 - 1.0).max(0.0);
        let used: f32 = line.iter().map(|i| i.main + i.margins()).sum::<f32>() + gaps;
        let (auto, start, between) = spread(style, line, w - used);
        let mut left = x + start;
        for item in line {
            let own = self.style(item.id).clone();
            left += item.margin[0].unwrap_or(auto);
            let place = match own.flex.align_self {
                Place::Auto => style.flex.align,
                place => place,
            };
            let auto_margins = [TOP, BOTTOM].map(|s| own.margin[s] == Size::Auto);
            let replaced = matches!(self.node(item.id).content, Content::Replaced(_));
            let stretches = matches!(place, Place::Auto | Place::Stretch)
                && own.height == Size::Auto
                && !replaced
                && auto_margins == [false; 2];
            let free = height - item.cross;
            let (offset, forced) = match place {
                _ if auto_margins == [true; 2] => (free / 2.0, None),
                _ if auto_margins[0] => (free, None),
                _ if stretches => {
                    let limit = Self::height_of(&own, own.max_height, space, 0.0);
                    let h = (height - item.across).min(limit.unwrap_or(f32::MAX));
                    (0.0, Some(h.max(0.0)))
                }
                Place::Center => (free / 2.0, None),
                Place::End => (free, None),
                Place::Baseline => (self.baseline_offset(line, item, space), None),
                _ => (0.0, None),
            };
            let top = y + offset + self.margin(item.id, TOP, space.w);
            let mut floats = Floats::default();
            self.place(item.id, left, top, item.main, forced, space, &mut floats);
            left += item.main + item.margin[1].unwrap_or(auto) + gap + between;
        }
    }

    /// How far `item` moves down for its text to line up with the rest of its row.
    fn baseline_offset(&mut self, line: &[FlexItem], item: &FlexItem, space: Space) -> f32 {
        let mut baseline = |item: &FlexItem| {
            let top = self.margin(item.id, TOP, space.w);
            self.measure(item.id, item.main, space).baseline + top
        };
        let lowest = line.iter().map(&mut baseline).fold(0.0, f32::max);
        lowest - baseline(item)
    }

    fn flex_column(
        &mut self,
        style: &Rc<Style>,
        ids: &[BoxId],
        (x, y, w): (f32, f32, f32),
        space: Space,
    ) -> f32 {
        let gap = style.flex.gap.1.of(space.h.unwrap_or(0.0));
        let mut items = Vec::new();
        let mut widths = Vec::new();
        for &id in ids {
            let mut item = self.flex_item(id, space, true);
            let own = self.style(id).clone();
            let place = match own.flex.align_self {
                Place::Auto => style.flex.align,
                place => place,
            };
            let auto_margins = [LEFT, RIGHT].map(|s| own.margin[s] == Size::Auto);
            let stretches = matches!(place, Place::Auto | Place::Stretch)
                && own.width == Size::Auto
                && !matches!(self.node(id).content, Content::Replaced(_))
                && auto_margins == [false; 2];
            let width = if stretches {
                self.clamp_width(id, w - item.across, space)
            } else {
                self.shrunk_width(id, space)
            };
            let free = w - width - item.across;
            let offset = match place {
                _ if auto_margins == [true; 2] => free / 2.0,
                _ if auto_margins[0] => free,
                Place::Center => free / 2.0,
                Place::End => free,
                _ => 0.0,
            };
            let natural = self.measure(id, width, space).height;
            if item.main < 0.0 || space.h.is_none() {
                item.main = natural.max(item.main);
            }
            if own.min_height == Size::Auto && own.overflow.1 == Overflow::Visible {
                item.least = natural.min(item.most);
            }
            widths.push((width, offset + self.margin(id, LEFT, space.w)));
            items.push(item);
        }
        let gaps = gap * (items.len() as f32 - 1.0).max(0.0);
        let used = |items: &[FlexItem]| -> f32 {
            items.iter().map(|i| i.main + i.margins()).sum::<f32>() + gaps
        };
        if let Some(h) = space.h {
            share(&mut items, h - gaps);
        }
        let content = used(&items);
        let free = space.h.map_or(0.0, |h| h - content);
        let (auto, start, between) = spread(style, &items, free);
        let mut top = y + start;
        for (item, (width, left)) in items.iter().zip(widths) {
            top += item.margin[0].unwrap_or(auto);
            let mut floats = Floats::default();
            let forced = Some(item.main);
            self.place(item.id, x + left, top, width, forced, space, &mut floats);
            top += item.main + item.margin[1].unwrap_or(auto) + gap + between;
        }
        content
    }
}

/// Grows or shrinks the items of a line to fill `room`.
fn share(items: &mut [FlexItem], room: f32) {
    let margins: f32 = items.iter().map(FlexItem::margins).sum();
    let room = room - margins;
    let grows = items.iter().map(|i| i.main).sum::<f32>() < room;
    let mut settled = vec![false; items.len()];
    loop {
        let taken: f32 = items.iter().map(|i| i.main).sum();
        let free = room - taken;
        let factor = |item: &FlexItem| match grows {
            true => item.grow,
            false => item.shrink * item.main,
        };
        let open = || items.iter().zip(&settled).filter(|(_, s)| !**s);
        let total: f32 = open().map(|(item, _)| factor(item)).sum();
        if total <= 0.0 || free.abs() < 0.01 {
            break;
        }
        // Factors that add up to less than one take only that part of the space.
        let free = if grows { free * total.min(1.0) } else { free };
        let sizes: Vec<f32> = items
            .iter()
            .map(|item| item.main + free * factor(item) / total)
            .collect();
        let limited = |item: &FlexItem, size: f32| size.max(0.0).min(item.most).max(item.least);
        let violation: f32 = (0..items.len())
            .filter(|&i| !settled[i])
            .map(|i| limited(&items[i], sizes[i]) - sizes[i])
            .sum();
        let mut again = false;
        for i in 0..items.len() {
            if settled[i] {
                continue;
            }
            let off = limited(&items[i], sizes[i]) - sizes[i];
            if violation.abs() < 0.01 || off * violation > 0.0 {
                items[i].main = limited(&items[i], sizes[i]);
                settled[i] = true;
                again |= off != 0.0;
            }
        }
        if !again {
            break;
        }
    }
    for item in items {
        item.main = item.main.min(item.most).max(item.least);
    }
}

/// What each auto margin gets, where the first item goes, and the extra space between items.
fn spread(style: &Style, items: &[FlexItem], free: f32) -> (f32, f32, f32) {
    let autos = items
        .iter()
        .flat_map(|i| i.margin)
        .filter(Option::is_none)
        .count();
    if autos > 0 && free > 0.0 {
        return (free / autos as f32, 0.0, 0.0);
    }
    let place = match (style.flex.justify, style.flex.reverse) {
        (Place::Auto | Place::Start | Place::Stretch, true) => Place::End,
        (Place::End, true) => Place::Start,
        (place, _) => place,
    };
    let (start, between) = distribute(place, free, items.len());
    (0.0, start, between)
}
