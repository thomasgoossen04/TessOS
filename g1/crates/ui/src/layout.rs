//! Flexbox-style layout in two passes. `measure` computes every element's natural size bottom-up
//! (text is measured, and broken into lines when the space it can get is too narrow); `place`
//! hands out the final rectangles top-down, sharing free space by `grow` and overflow by `shrink`
//! weighted by each child's size. A negative available size means unconstrained.

use g1_core::HashMap;

use crate::element::{Content, Element};
use crate::event::ElementId;
use crate::geom::{Rect, Size};
use crate::kept::Kept;
use crate::style::{
    Align, Direction, Justify, Length, Overflow, OverlayOptions, Position, ResolvedText, Side,
};
use crate::text::Sized;

/// Lays out `root` in a viewport; a root with an `Auto` size fills it.
pub(crate) fn layout(root: &mut Element, viewport: Size, text: ResolvedText, scroll: &Kept<f32>) {
    measure(root, viewport.width, viewport.height, text);
    let width = root
        .style
        .width
        .resolve(viewport.width)
        .unwrap_or(viewport.width);
    let height = root
        .style
        .height
        .resolve(viewport.height)
        .unwrap_or(viewport.height);
    place(root, Rect::new(0.0, 0.0, width, height), scroll);
    if has_overlay(root) {
        place_overlays(root, viewport, text, scroll);
    }
}

fn has_overlay(el: &Element) -> bool {
    el.overlay.is_some() || el.children.iter().any(has_overlay)
}

fn clamp(value: f32, min: Length, max: Length, available: f32) -> f32 {
    let mut out = value;
    if let Some(max) = max.resolve(available) {
        out = out.min(max);
    }
    if let Some(min) = min.resolve(available) {
        out = out.max(min);
    }
    out.max(0.0)
}

fn in_flow(el: &Element) -> bool {
    el.style.position == Position::Flow && el.overlay.is_none()
}

fn grows_along(el: &Element, row: bool) -> bool {
    let main = if row { el.style.width } else { el.style.height };
    el.style.grow > 0.0 && main.is_auto()
}

/// The width one unit of `grow` gets in a row once the fixed children have taken theirs, so that
/// text in growing children is measured against its real width. None when nothing grows. Measures
/// the fixed children of a row with a known width on the way, which `measure_children` counts on:
/// measuring them there too would double the work with every row inside a row.
fn row_share(el: &mut Element, avail_w: f32, avail_h: f32, text: ResolvedText) -> Option<f32> {
    if el.style.direction != Direction::Row || avail_w < 0.0 {
        return None;
    }
    let mut taken = 0.0;
    let mut total_grow = 0.0;
    let mut count = 0;
    for child in el.children.iter_mut().filter(|c| in_flow(c)) {
        if grows_along(child, true) {
            total_grow += child.style.grow;
        } else {
            measure(child, avail_w, avail_h, text);
            taken += child.measured.width;
        }
        taken += child.style.margin.horizontal();
        count += 1;
    }
    if total_grow == 0.0 {
        return None;
    }
    if count > 1 {
        taken += el.style.gap * (count - 1) as f32;
    }
    Some((avail_w - taken).max(0.0) / total_grow.max(1.0))
}

fn measure(el: &mut Element, avail_w: f32, avail_h: f32, parent_text: ResolvedText) {
    let text = parent_text.inherit(&el.text_style);
    let pad_x = el.style.padding.horizontal();
    let pad_y = el.style.padding.vertical();
    let fixed_w = el.style.width.resolve(avail_w);
    let fixed_h = el.style.height.resolve(avail_h);
    let limit = |width| clamp(width, el.style.min_width, el.style.max_width, avail_w);
    let inner_w = match fixed_w {
        Some(w) => (limit(w) - pad_x).max(0.0),
        None if avail_w >= 0.0 => (limit(avail_w) - pad_x).max(0.0),
        None => match el.style.max_width.resolve(avail_w) {
            Some(max) => (max - pad_x).max(0.0),
            None => -1.0,
        },
    };
    let inner_h = match fixed_h {
        Some(h) => (h - pad_y).max(0.0),
        None if avail_h >= 0.0 => (avail_h - pad_y).max(0.0),
        None => -1.0,
    };
    let content = match &el.content {
        Content::Text(s) => measure_text(s, el, text, inner_w),
        Content::Image(image) => Size::new(image.width() as f32, image.height() as f32),
        Content::Shader { .. } | Content::Canvas(_) | Content::Draw(_) | Content::None => {
            measure_children(el, inner_w, inner_h, text)
        }
    };
    let width = fixed_w.unwrap_or(content.width + pad_x);
    let height = fixed_h.unwrap_or(content.height + pad_y);
    el.measured = Size::new(
        clamp(width, el.style.min_width, el.style.max_width, avail_w),
        clamp(height, el.style.min_height, el.style.max_height, avail_h),
    );
}

fn measure_text(s: &str, el: &Element, text: ResolvedText, inner_w: f32) -> Size {
    let font = Sized::new(text.font, text.size);
    let natural = font.measure(s);
    let single_line = el.text_style.truncate || el.text_style.nowrap;
    if single_line {
        return Size::new(natural, text.line_px());
    }
    if inner_w >= 0.0 && natural > inner_w {
        let lines = font.lines(s, Some(inner_w)).len();
        return Size::new(inner_w, lines as f32 * text.line_px());
    }
    let lines = s.split('\n').count();
    Size::new(natural, lines as f32 * text.line_px())
}

fn measure_children(el: &mut Element, inner_w: f32, inner_h: f32, text: ResolvedText) -> Size {
    let row = el.style.direction == Direction::Row;
    let share = row_share(el, inner_w, inner_h, text);
    let fixed_done = row && inner_w >= 0.0;
    let mut main = 0.0;
    let mut cross: f32 = 0.0;
    let mut count = 0;
    // The widest growing child of a row per unit of `grow`, and the units.
    let (mut unit, mut units) = (0.0_f32, 0.0);
    for child in &mut el.children {
        if child.overlay.is_some() {
            continue;
        }
        let child_w = match share {
            Some(share) if grows_along(child, true) => share,
            _ => inner_w,
        };
        if !(fixed_done && in_flow(child) && !grows_along(child, true)) {
            measure(child, child_w, inner_h, text);
        }
        if !in_flow(child) {
            continue;
        }
        let m = child.style.margin;
        let (w, h) = (
            child.measured.width + m.horizontal(),
            child.measured.height + m.vertical(),
        );
        let (child_main, child_cross, min_main, margin_main, avail_main) = if row {
            (w, h, child.style.min_width, m.horizontal(), inner_w)
        } else {
            (h, w, child.style.min_height, m.vertical(), inner_h)
        };
        main += if row && grows_along(child, row) {
            unit = unit.max(child.measured.width / child.style.grow);
            units += child.style.grow;
            margin_main
        } else if grows_along(child, row) {
            min_main.resolve(avail_main).unwrap_or(0.0) + margin_main
        } else {
            child_main
        };
        cross = cross.max(child_cross);
        count += 1;
    }
    main += unit * units;
    if count > 1 {
        main += el.style.gap * (count - 1) as f32;
    }
    if row {
        Size::new(main, cross)
    } else {
        Size::new(cross, main)
    }
}

/// The main-axis size a flow child starts from before free space or overflow is shared out.
fn base_main(child: &Element, row: bool, content: Rect) -> f32 {
    if grows_along(child, row) {
        return 0.0;
    }
    if row {
        child
            .style
            .width
            .resolve(content.width)
            .unwrap_or(child.measured.width)
    } else {
        child
            .style
            .height
            .resolve(content.height)
            .unwrap_or(child.measured.height)
    }
}

fn place(el: &mut Element, rect: Rect, scroll: &Kept<f32>) {
    let moved = el.style.offset;
    let rect = Rect::new(rect.x + moved.x, rect.y + moved.y, rect.width, rect.height);
    el.rect = rect;
    let content = rect.inset(el.style.padding);
    let row = el.style.direction == Direction::Row;
    let (avail_main, avail_cross) = if row {
        (content.width, content.height)
    } else {
        (content.height, content.width)
    };
    let gap = el.style.gap;

    let mut used = 0.0;
    let mut total_grow = 0.0;
    let mut total_shrink = 0.0;
    let mut count = 0;
    for child in el.children.iter().filter(|c| in_flow(c)) {
        let m = child.style.margin;
        let base = base_main(child, row, content);
        used += base + if row { m.horizontal() } else { m.vertical() };
        total_grow += child.style.grow;
        total_shrink += child.style.shrink * base;
        count += 1;
    }
    let gaps = if count > 1 {
        gap * (count - 1) as f32
    } else {
        0.0
    };
    let free = avail_main - used - gaps;

    let (mut cursor, mut extra_gap) = (0.0, 0.0);
    if free > 0.0 && total_grow <= 0.0 && count > 0 {
        match el.style.justify {
            Justify::Start => {}
            Justify::Center => cursor = free * 0.5,
            Justify::End => cursor = free,
            Justify::SpaceBetween if count > 1 => extra_gap = free / (count - 1) as f32,
            Justify::SpaceBetween => {}
            Justify::SpaceAround => {
                extra_gap = free / count as f32;
                cursor = extra_gap * 0.5;
            }
        }
    }

    let scrolls = el.style.overflow == Overflow::Scroll;
    let mut offset = 0.0;
    if scrolls {
        let (padding, length) = if row {
            (el.style.padding.horizontal(), rect.width)
        } else {
            (el.style.padding.vertical(), rect.height)
        };
        el.content_length = used + gaps + padding;
        let max = (el.content_length - length).max(0.0);
        offset = scroll.peek(el.id).unwrap_or(0.0).clamp(0.0, max);
        el.scroll_offset = offset;
    }

    let (across, down) = if row { (offset, 0.0) } else { (0.0, offset) };
    let align_items = el.style.align_items;
    for child in &mut el.children {
        if child.overlay.is_some() {
            continue;
        }
        if let Position::Absolute {
            top,
            right,
            bottom,
            left,
        } = child.style.position
        {
            let span =
                |start: Option<f32>, end: Option<f32>, len: Length, measured: f32, total: f32| {
                    match (start, end, len) {
                        (Some(a), Some(b), Length::Auto) => (total - a - b).max(0.0),
                        _ => len.resolve(total).unwrap_or(measured),
                    }
                };
            let w = span(
                left,
                right,
                child.style.width,
                child.measured.width,
                content.width,
            );
            let h = span(
                top,
                bottom,
                child.style.height,
                child.measured.height,
                content.height,
            );
            let x = match (left, right) {
                (Some(l), _) => content.x + l,
                (None, Some(r)) => content.right() - w - r,
                (None, None) => content.x,
            };
            let y = match (top, bottom) {
                (Some(t), _) => content.y + t,
                (None, Some(b)) => content.bottom() - h - b,
                (None, None) => content.y,
            };
            place(child, Rect::new(x - across, y - down, w, h), scroll);
            continue;
        }

        let base = base_main(child, row, content);
        let mut main = base;
        if free > 0.0 && total_grow > 0.0 {
            main += free * child.style.grow / total_grow;
        } else if !scrolls && free < 0.0 && total_shrink > 0.0 {
            main += free * child.style.shrink * base / total_shrink;
        }
        let m = child.style.margin;
        main = if row {
            clamp(
                main,
                child.style.min_width,
                child.style.max_width,
                content.width,
            )
        } else {
            clamp(
                main,
                child.style.min_height,
                child.style.max_height,
                content.height,
            )
        };

        let align = child.style.align_self.unwrap_or(align_items);
        let (cross_len, cross_measured, margin_cross) = if row {
            (child.style.height, child.measured.height, m.vertical())
        } else {
            (child.style.width, child.measured.width, m.horizontal())
        };
        let mut cross = cross_len
            .resolve(if row { content.height } else { content.width })
            .unwrap_or(cross_measured);
        if align == Align::Stretch && cross_len.is_auto() {
            cross = (avail_cross - margin_cross).max(0.0);
        }
        cross = if row {
            clamp(
                cross,
                child.style.min_height,
                child.style.max_height,
                content.height,
            )
        } else {
            clamp(
                cross,
                child.style.min_width,
                child.style.max_width,
                content.width,
            )
        };
        let free_cross = avail_cross - cross - margin_cross;
        let cross_offset = match align {
            Align::Start | Align::Stretch => 0.0,
            Align::Center => free_cross * 0.5,
            Align::End => free_cross,
        };

        let child_rect = if row {
            Rect::new(
                content.x + cursor + m.left - across,
                content.y + cross_offset + m.top,
                main,
                cross,
            )
        } else {
            Rect::new(
                content.x + cross_offset + m.left,
                content.y + cursor + m.top - down,
                cross,
                main,
            )
        };
        place(child, child_rect, scroll);
        let margin_main = if row { m.horizontal() } else { m.vertical() };
        cursor += main + margin_main + gap + extra_gap;
    }
}

fn collect_rects(el: &Element, rects: &mut HashMap<ElementId, Rect>) {
    rects.insert(el.id, el.rect);
    for child in &el.children {
        if child.overlay.is_none() {
            collect_rects(child, rects);
        }
    }
}

fn place_overlays(root: &mut Element, viewport: Size, text: ResolvedText, scroll: &Kept<f32>) {
    let mut rects = HashMap::default();
    collect_rects(root, &mut rects);
    place_overlays_in(root, viewport, text, scroll, &mut rects);
}

fn place_overlays_in(
    el: &mut Element,
    viewport: Size,
    text: ResolvedText,
    scroll: &Kept<f32>,
    rects: &mut HashMap<ElementId, Rect>,
) {
    let parent_rect = el.rect;
    for child in &mut el.children {
        if let Some(overlay) = child.overlay {
            let anchor = rects.get(&overlay.anchor).copied().unwrap_or(parent_rect);
            place_overlay(child, anchor, overlay.options, viewport, text, scroll);
            collect_rects(child, rects);
        }
        place_overlays_in(child, viewport, text, scroll, rects);
    }
}

fn place_overlay(
    el: &mut Element,
    anchor: Rect,
    options: OverlayOptions,
    viewport: Size,
    text: ResolvedText,
    scroll: &Kept<f32>,
) {
    let margin = options.viewport_margin.max(0.0);
    let max_w = (viewport.width - 2.0 * margin).max(0.0);
    let max_h = (viewport.height - 2.0 * margin).max(0.0);
    let avail_w = if options.match_width {
        anchor.width.min(max_w)
    } else {
        max_w
    };
    measure(el, avail_w, max_h, text);
    let w = if options.match_width {
        clamp(anchor.width, el.style.min_width, el.style.max_width, max_w)
    } else {
        el.measured.width
    }
    .min(max_w);
    let h = el.measured.height.min(max_h);
    let x = anchor.x.min(viewport.width - margin - w).max(margin);
    let space_below = (viewport.height - margin - (anchor.bottom() + options.gap)).max(0.0);
    let space_above = (anchor.y - options.gap - margin).max(0.0);
    let below_y = anchor.bottom() + options.gap;
    let above_y = anchor.y - options.gap - h;
    let raw_y = match options.side {
        Side::Below => {
            if h <= space_below || space_below >= space_above {
                below_y
            } else {
                above_y
            }
        }
        Side::Above => {
            if h <= space_above || space_above >= space_below {
                above_y
            } else {
                below_y
            }
        }
    };
    let y = raw_y.min(viewport.height - margin - h).max(margin);
    place(el, Rect::new(x, y, w, h), scroll);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::element::{column, div, label, row};
    use crate::text::Font;

    fn text() -> ResolvedText {
        ResolvedText {
            size: 14.0,
            color: crate::Color::WHITE,
            font: Font::REGULAR,
            line_height: 1.35,
        }
    }

    fn lay(mut root: Element, w: f32, h: f32) -> Element {
        layout(&mut root, Size::new(w, h), text(), &Kept::default());
        root
    }

    #[test]
    fn an_auto_root_fills_the_viewport() {
        let root = lay(div(), 300.0, 200.0);
        assert_eq!(root.rect, Rect::new(0.0, 0.0, 300.0, 200.0));
    }

    #[test]
    fn rows_place_children_side_by_side_with_gap_and_padding() {
        let root = lay(
            row()
                .padding(10.0)
                .gap(5.0)
                .child(div().size(20.0, 10.0))
                .child(div().size(30.0, 10.0)),
            200.0,
            100.0,
        );
        assert_eq!(root.children[0].rect.x, 10.0);
        assert_eq!(root.children[1].rect.x, 35.0);
        assert_eq!(root.children[1].rect.width, 30.0);
        assert_eq!(root.children[0].rect.height, 10.0);
    }

    #[test]
    fn text_held_narrow_by_a_max_width_gets_the_height_of_its_lines() {
        let words = "Each one after the first gets worktrees of its own";
        let narrow = lay(column().child(label(words).width(100.0)), 800.0, 400.0);
        let height = narrow.children[0].rect.height;
        assert!(height > text().line_px() * 1.5);
        let itself = label(words).max_width(100.0);
        let parent = column().max_width(100.0).child(label(words));
        for held in [itself, parent] {
            let root = lay(
                column()
                    .align_center()
                    .child(held)
                    .child(div().height(20.0)),
                800.0,
                400.0,
            );
            assert_eq!(root.children[0].rect.height, height);
            assert_eq!(root.children[1].rect.y, height);
        }
    }

    #[test]
    fn grow_shares_free_space_by_weight() {
        let root = lay(
            row()
                .child(div().width(100.0))
                .child(div().grow(1.0))
                .child(div().grow(3.0)),
            500.0,
            50.0,
        );
        assert_eq!(root.children[1].rect.width, 100.0);
        assert_eq!(root.children[2].rect.width, 300.0);
        assert_eq!(root.children[2].rect.x, 200.0);
    }

    #[test]
    fn stretch_fills_the_cross_axis_and_center_centers() {
        let root = lay(
            column()
                .child(div().height(10.0))
                .child(div().size(40.0, 10.0).align_self(Align::Center)),
            200.0,
            100.0,
        );
        assert_eq!(root.children[0].rect.width, 200.0);
        assert_eq!(root.children[1].rect.x, 80.0);
    }

    #[test]
    fn justify_distributes_free_space() {
        let place = |justify| {
            lay(
                row()
                    .justify(justify)
                    .child(div().width(20.0))
                    .child(div().width(20.0)),
                100.0,
                10.0,
            )
        };
        let between = place(Justify::SpaceBetween);
        assert_eq!(between.children[1].rect.x, 80.0);
        let center = place(Justify::Center);
        assert_eq!(center.children[0].rect.x, 30.0);
        let end = place(Justify::End);
        assert_eq!(end.children[0].rect.x, 60.0);
    }

    #[test]
    fn overflow_shrinks_children_by_size() {
        let root = lay(
            row().child(div().width(300.0)).child(div().width(100.0)),
            200.0,
            10.0,
        );
        assert_eq!(root.children[0].rect.width, 150.0);
        assert_eq!(root.children[1].rect.width, 50.0);
    }

    #[test]
    fn long_text_wraps_to_the_width_it_gets() {
        let words = "word ".repeat(40);
        let root = lay(
            column().width(120.0).child(label(words.clone())),
            500.0,
            500.0,
        );
        let one_line = lay(column().child(label("word")), 500.0, 500.0);
        let label_rect = root.children[0].rect;
        assert!(label_rect.width <= 120.0);
        assert!(label_rect.height > 3.0 * one_line.children[0].rect.height);
    }

    #[test]
    fn a_label_in_a_growing_child_wraps_to_its_share() {
        let words = "word ".repeat(40);
        let root = lay(
            row()
                .child(div().width(100.0))
                .child(column().grow(1.0).child(label(words))),
            300.0,
            500.0,
        );
        assert!(root.children[1].children[0].rect.width <= 200.0);
        assert!(root.children[1].rect.height > 40.0);
    }

    #[test]
    fn a_row_sized_by_its_content_makes_room_for_growing_children() {
        let root = lay(
            column().align(Align::Start).child(
                row()
                    .child(div().width(3.0))
                    .child(label("quoted words").grow(1.0)),
            ),
            300.0,
            100.0,
        );
        let quote = &root.children[0];
        assert!(quote.children[1].rect.width > 50.0);
        assert_eq!(quote.rect.width, 3.0 + quote.children[1].rect.width);
    }

    #[test]
    fn absolute_children_sit_at_their_insets_outside_the_flow() {
        let root = lay(
            div()
                .padding(10.0)
                .child(div().height(20.0))
                .child(
                    div()
                        .size(10.0, 10.0)
                        .inset(None, Some(5.0), Some(5.0), None),
                )
                .child(div().height(20.0)),
            100.0,
            100.0,
        );
        assert_eq!(root.children[1].rect, Rect::new(75.0, 75.0, 10.0, 10.0));
        assert_eq!(root.children[2].rect.y, 30.0);
    }

    #[test]
    fn scroll_offsets_are_clamped_to_the_content() {
        let mut scroll = Kept::default();
        scroll.insert(ElementId::new("list"), 1000.0, 0);
        let mut root = column()
            .id("list")
            .height(100.0)
            .overflow(Overflow::Scroll)
            .children((0..10).map(|_| div().height(30.0).shrink(0.0)));
        layout(&mut root, Size::new(100.0, 300.0), text(), &scroll);
        assert_eq!(root.content_length, 300.0);
        assert_eq!(root.scroll_offset, 200.0);
        assert_eq!(root.children[9].rect.y, 70.0);
    }

    #[test]
    fn a_row_scrolls_sideways_and_its_children_keep_their_width() {
        let mut scroll = Kept::default();
        scroll.insert(ElementId::new("tabs"), 1000.0, 0);
        let mut root = crate::scroll_x("tabs")
            .width(100.0)
            .children((0..10).map(|_| div().width(30.0)));
        layout(&mut root, Size::new(100.0, 40.0), text(), &scroll);
        assert_eq!((root.content_length, root.scroll_offset), (300.0, 200.0));
        let last = root.children[9].rect;
        assert_eq!((last.x, last.y, last.width), (70.0, 0.0, 30.0));
    }

    #[test]
    fn rows_in_rows_are_measured_once_each() {
        // Were each measured twice by its parent, this would take 2^40 steps.
        let nested = (0..40).fold(label("deep"), |inner, _| row().child(inner));
        let alone = lay(row().child(label("deep")), 300.0, 100.0);
        let root = lay(column().child(nested), 300.0, 100.0);
        assert_eq!(root.children[0].measured, alone.measured);
    }

    #[test]
    fn min_and_max_bound_sizes() {
        let root = lay(
            row()
                .child(div().grow(1.0).max_width(50.0))
                .child(div().width(10.0).min_width(40.0)),
            300.0,
            10.0,
        );
        assert_eq!(root.children[0].rect.width, 50.0);
        assert_eq!(root.children[1].rect.width, 40.0);
    }
}
