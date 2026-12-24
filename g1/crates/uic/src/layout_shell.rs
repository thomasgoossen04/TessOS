//! Application layout shells: `app_shell`, `split_pane`, settings groups, status bar, sidebars.

use g1_ui::{
    Align, Color, Cursor, Element, Justify, Key, Point, Visual, column, div, label, row, scroll_y,
    spacer, with_cx,
};

use crate::backdrop::theme_backdrop;
use crate::icons::{UiIcon, ui_icon_muted};
use crate::theme::{current_theme, is_ornate};

/// Full-viewport frame with optional sidebar, topbar, scrollable content, bottom bar, and overlay.
/// Inside [`ornate`](crate::ornate) it paints the material's backdrop.
pub fn app_shell(
    sidebar: Option<Element>,
    topbar: Option<Element>,
    content: Element,
    bottom_bar: Option<Element>,
    overlay: Option<Element>,
) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);

    let mut main_col = column().grow(1.0).full_height();
    if let Some(tb) = topbar {
        main_col = main_col.child(tb);
    }
    main_col = main_col.child(scroll_y("uic-app-shell-content").grow(1.0).child(content));
    if let Some(bb) = bottom_bar {
        main_col = main_col.child(bb);
    }

    let mut frame = row().full_size();
    if let Some(sb) = sidebar {
        frame = frame
            .child(sb.shrink(0.0))
            .child(div().width(bw).full_height().background(p.line).shrink(0.0));
    }
    frame = frame.child(main_col);

    let backdrop = theme_backdrop(&t).filter(|_| is_ornate());
    let bg = if backdrop.is_some() {
        Color::TRANSPARENT
    } else {
        p.canvas
    };
    let mut root = column().full_size().background(bg);
    if let Some(bd) = backdrop {
        root = root.child(bd);
    }
    root = root.child(frame);
    if let Some(ov) = overlay {
        root = root.child(ov);
    }
    root
}

/// Two-pane layout split by a fixed `ratio` clamped to `0.15..=0.85`.
pub fn split_pane(ratio: f32, vertical: bool, first: Element, second: Element) -> Element {
    let t = current_theme();
    let bw = t.style.border_width.max(1.0);
    let r = ratio.clamp(0.15, 0.85);
    if vertical {
        column()
            .full_size()
            .child(first.grow(r))
            .child(
                div()
                    .full_width()
                    .height(bw)
                    .background(t.palette.line)
                    .shrink(0.0),
            )
            .child(second.grow(1.0 - r))
    } else {
        row()
            .full_size()
            .child(first.grow(r))
            .child(
                div()
                    .width(bw)
                    .full_height()
                    .background(t.palette.line)
                    .shrink(0.0),
            )
            .child(second.grow(1.0 - r))
    }
}

/// How wide the strip along the line of a [`resizable_split`] is that takes the mouse.
const GRIP: f32 = 9.0;
/// The least a pane of a [`resizable_split`] can be dragged to.
const MIN_PANE: f32 = 48.0;

/// Two panes with a line between them that can be dragged, or moved with the arrow keys while it
/// has focus. `ratio` is the first pane's share and `vertical` puts the second pane below it, as in
/// [`split_pane`]. Reports a move through [`Element::changed`].
pub fn resizable_split(
    id: &str,
    ratio: &mut f32,
    vertical: bool,
    first: Element,
    second: Element,
) -> Element {
    let t = current_theme();
    let bw = t.style.border_width.max(1.0);
    let root = with_cx(|cx| cx.named_id(id)).unwrap_or_else(|| id.into());
    let grip = root.child(1);
    let along = |x: f32, y: f32| if vertical { y } else { x };

    if !ratio.is_finite() {
        *ratio = 0.5;
    }
    let before = *ratio;
    let drag = with_cx(|cx| cx.drag(grip)).flatten();
    if let Some(rect) = with_cx(|cx| cx.rect_of(root)).flatten() {
        let length = (along(rect.width, rect.height) - bw).max(1.0);
        if let Some(drag) = drag {
            let from = along(drag.from.x - rect.x, drag.from.y - rect.y) + (GRIP - bw) * 0.5;
            let moved = drag.moved();
            if moved != Point::default() {
                *ratio = (from + along(moved.x, moved.y)) / length;
            }
        }
        let (back, forward) = if vertical {
            (Key::Up, Key::Down)
        } else {
            (Key::Left, Key::Right)
        };
        if with_cx(|cx| cx.focused() == grip).unwrap_or(false) {
            for press in with_cx(|cx| cx.key_presses()).unwrap_or_default() {
                if press.key == back {
                    *ratio -= 0.02;
                } else if press.key == forward {
                    *ratio += 0.02;
                }
            }
        }
        if *ratio != before {
            let least = (MIN_PANE / length).min(0.5);
            *ratio = ratio.clamp(least, 1.0 - least);
        }
    }
    let share = ratio.clamp(0.01, 0.99);

    let axis = || if vertical { column() } else { row() };
    let pane = |share: f32, content: Element| {
        column()
            .grow(share)
            .clip()
            .child(content.grow(1.0).shrink(1.0))
    };
    let line = |thickness: f32| {
        let line = div().shrink(0.0);
        if vertical {
            line.full_width().height(thickness)
        } else {
            line.width(thickness).full_height()
        }
    };
    let held = drag.is_some_and(|d| !d.released);
    let lit = held || with_cx(|cx| cx.is_hovered(grip) || cx.focused() == grip).unwrap_or(false);
    let mark = if lit { 3.0 } else { 0.0 };
    let offset = (bw - GRIP) * 0.5;
    let handle = axis()
        .id(grip)
        .align(Align::Stretch)
        .justify(Justify::Center)
        .focusable()
        .cursor(if vertical {
            Cursor::ResizeRow
        } else {
            Cursor::ResizeColumn
        })
        .child(line(mark).background(t.palette.accent));
    let handle = if vertical {
        handle.absolute(0.0, offset).full_width().height(GRIP)
    } else {
        handle.absolute(offset, 0.0).width(GRIP).full_height()
    };
    let layer = axis()
        .absolute(0.0, 0.0)
        .full_size()
        .child(div().grow(share))
        .child(line(bw).child(handle))
        .child(div().grow(1.0 - share));
    axis()
        .id(root)
        .full_size()
        .child(pane(share, first))
        .child(line(bw).background(t.palette.line))
        .child(pane(1.0 - share, second))
        .child(layer)
        .mark_changed(*ratio != before)
}

/// Single setting row with label, optional hint, and trailing control.
pub fn settings_row(title: &str, hint: &str, control: Element) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let mut left = column()
        .gap(2.0)
        .grow(1.0)
        .child(label(title).text_size(13.0).text_color(p.text).medium());
    if !hint.is_empty() {
        left = left.child(label(hint).text_size(12.0).text_color(p.muted));
    }
    row()
        .padding_xy(t.dense(16.0), t.dense(12.0))
        .gap(16.0)
        .align_center()
        .child(left)
        .child(control.shrink(0.0))
}

/// Titled card grouping [`settings_row`] entries separated by hairline dividers.
pub fn settings_section(title: &str, description: &str, rows: Vec<Element>) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let mut list = column()
        .background(t.surface_fill())
        .backdrop_blur(t.surface_blur())
        .border(bw, t.panel_border())
        .rounded(t.style.panel_radius)
        .clip();
    for (i, item) in rows.into_iter().enumerate() {
        if i > 0 {
            list = list.child(div().full_width().height(bw).background(p.line));
        }
        list = list.child(item);
    }
    let mut header = column()
        .gap(2.0)
        .child(label(title).text_size(14.5).text_color(p.text).medium());
    if !description.is_empty() {
        header = header.child(label(description).text_size(12.5).text_color(p.muted));
    }
    column().gap(10.0).child(header).child(list)
}

/// Slim 26px bottom status bar.
pub fn status_bar(left_items: Vec<Element>, right_items: Vec<Element>) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    column()
        .child(div().full_width().height(bw).background(p.line))
        .child(
            row()
                .height(t.dense(26.0))
                .padding_xy(t.dense(12.0), 0.0)
                .gap(12.0)
                .align_center()
                .background(t.surface_fill())
                .backdrop_blur(t.surface_blur())
                .children(left_items)
                .child(spacer())
                .children(right_items),
        )
}

/// Fixed-width list pane paired with a growing detail pane.
pub fn master_detail(list_width: f32, list_panel: Element, detail_panel: Element) -> Element {
    let t = current_theme();
    let bw = t.style.border_width.max(1.0);
    row()
        .full_width()
        .border(bw, t.panel_border())
        .rounded(t.style.panel_radius)
        .background(t.surface_fill())
        .backdrop_blur(t.surface_blur())
        .clip()
        .child(list_panel.width(list_width).shrink(0.0))
        .child(div().width(bw).background(t.palette.line).shrink(0.0))
        .child(detail_panel.grow(1.0))
}

/// 28×28 icon button toggling a sidebar's `collapsed` flag.
pub fn sidebar_toggle(id: &str, collapsed: &mut bool) -> Element {
    let t = current_theme();
    let eid = with_cx(|cx| cx.named_id(id)).unwrap_or_else(|| id.into());
    let mut changed = false;
    if with_cx(|cx| cx.is_clicked(eid)).unwrap_or(false) {
        *collapsed = !*collapsed;
        changed = true;
        with_cx(|cx| cx.request_redraw());
    }
    let glyph = if *collapsed {
        UiIcon::PanelLeftOpen
    } else {
        UiIcon::PanelLeftClose
    };
    row()
        .id(eid)
        .size(28.0, 28.0)
        .align_center()
        .justify(Justify::Center)
        .rounded((t.style.radius - 1.0).max(0.0))
        .hover(Visual::background(t.palette.field))
        .focusable()
        .child(ui_icon_muted(glyph, 16.0))
        .mark_changed(changed)
}

/// Animated sidebar container transitioning between `expanded_width` and `collapsed_width`.
pub fn collapsible_sidebar(
    id: &str,
    collapsed: bool,
    expanded_width: f32,
    collapsed_width: f32,
    expanded_content: Element,
    collapsed_content: Option<Element>,
) -> Element {
    let t = current_theme();
    let target = if collapsed {
        collapsed_width
    } else {
        expanded_width
    };
    let width = with_cx(|cx| cx.animate(id, target)).unwrap_or(target);
    let content = if collapsed {
        collapsed_content.unwrap_or_else(div)
    } else {
        expanded_content
    };
    column()
        .width(width)
        .full_height()
        .background(t.palette.surface)
        .clip()
        .child(content)
}
