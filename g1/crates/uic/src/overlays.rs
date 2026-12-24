//! Overlays and multi-step indicators: command palette, menus, drawer, tooltip, pagination, stepper.

use crate::tr;
use g1_ui::{
    Color, Element, ElementId, Justify, Key, OverlayOptions, Side, TextField, Visual, column, div,
    label, row, scroll_y, spacer, with_cx,
};

use crate::button::{btn, kbd};
use crate::data::scrim;
use crate::icons::{UiIcon, ui_icon_styled};
use crate::inputs::search_input;
use crate::motion::{dismiss, phase, take_escape, travel};
use crate::theme::current_theme;
use crate::tokens::{Size, Variant};

const PALETTE_ROW: f32 = 34.0;
const PALETTE_GAP: f32 = 2.0;
const PALETTE_PAD: f32 = 6.0;
const PALETTE_HEIGHT: f32 = 320.0;

/// Filterable command palette overlay. Up, Down and Tab move the highlight and Enter picks it;
/// Escape or a click outside closes it. Reports the picked item index via [`Element::selected`].
pub fn command_palette(
    id: &str,
    query: &mut TextField,
    items: &[&str],
    shortcuts: &[&str],
    open: &mut bool,
) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let base = ElementId::new(id);
    let list_id = base.child(1);
    let backdrop_id = base.child(2);
    let highlight_key = base.child(3);
    let needle_key = base.child(4);

    // A palette on its way out no longer listens.
    let leaving = phase("uic-palette").leaving;
    with_cx(|cx| {
        if !leaving && cx.focused() != query.id() {
            cx.focus(query.id());
        }
    });
    let input = search_input(&format!("{id}-search"), query, "Esc");

    let needle = query.text.to_lowercase();
    let matches: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.to_lowercase().contains(&needle))
        .map(|(i, _)| i)
        .collect();
    let last = matches.len().saturating_sub(1);

    // Folded to the integers an `f32` holds exactly, to notice that the query changed.
    let needle_tag = (ElementId::new(&needle).0 % (1 << 24)) as f32;
    let (old_tag, old_highlight, keys) = with_cx(|cx| {
        (
            cx.get_state(needle_key, needle_tag),
            cx.get_state(highlight_key, 0.0) as usize,
            cx.key_presses(),
        )
    })
    .unwrap_or((needle_tag, 0, Vec::new()));
    let keys = if leaving { Vec::new() } else { keys };
    let retyped = old_tag != needle_tag;
    let mut highlight = if retyped { 0 } else { old_highlight.min(last) };

    let mut picked = None;
    let mut close = with_cx(|cx| cx.is_clicked(backdrop_id)).unwrap_or(false);
    let mut moved = retyped;
    close |= !leaving && take_escape();
    for press in keys {
        let back = press.key == Key::Up || press.key == Key::Tab && press.modifiers.shift;
        match press.key {
            Key::Up | Key::Down | Key::Tab if !matches.is_empty() => {
                highlight = if back {
                    highlight.checked_sub(1).unwrap_or(last)
                } else if highlight == last {
                    0
                } else {
                    highlight + 1
                };
                moved = true;
            }
            Key::Enter => picked = matches.get(highlight).copied(),
            _ => {}
        }
    }

    let row_height = t.dense(PALETTE_ROW);
    let mut list = scroll_y(list_id)
        .padding(PALETTE_PAD)
        .gap(PALETTE_GAP)
        .max_height(PALETTE_HEIGHT);
    if matches.is_empty() {
        list = list.child(
            row()
                .height(t.dense(48.0))
                .shrink(0.0)
                .align_center()
                .justify(Justify::Center)
                .child(
                    label(tr!("No matching commands"))
                        .text_size(13.0)
                        .text_color(p.muted),
                ),
        );
    }
    let selected_fill = p.selection.unwrap_or_else(|| p.accent.with_alpha(0.18));
    for (position, &index) in matches.iter().enumerate() {
        let item_id = base.child(index as u64 + 10);
        if with_cx(|cx| cx.is_clicked(item_id)).unwrap_or(false) {
            picked = Some(index);
        }
        let fill = if position == highlight {
            selected_fill
        } else {
            Color::TRANSPARENT
        };
        let mut entry = row()
            .id(item_id)
            .height(row_height)
            .shrink(0.0)
            .padding_xy(t.dense(10.0), 0.0)
            .gap(8.0)
            .align_center()
            .rounded((t.style.radius - 2.0).max(0.0))
            .background(fill)
            .hover(Visual::background(p.field))
            .interactive()
            .child(
                label(items[index])
                    .text_size(13.0)
                    .text_color(p.text)
                    .truncate()
                    .grow(1.0),
            );
        if let Some(&keys) = shortcuts.get(index)
            && !keys.is_empty()
        {
            entry = entry.child(kbd(keys));
        }
        list = list.child(entry);
    }

    close |= picked.is_some();
    if close {
        *open = false;
    }
    with_cx(|cx| {
        if moved {
            let top = PALETTE_PAD + highlight as f32 * (row_height + PALETTE_GAP);
            let bottom = top + row_height + PALETTE_PAD;
            let offset = cx.scroll_offset(list_id);
            let lowest = top - PALETTE_PAD;
            cx.set_scroll_offset(list_id, offset.min(lowest).max(bottom - PALETTE_HEIGHT));
        }
        // A closed palette forgets its place, so it opens at the top again.
        if close {
            cx.set_scroll_offset(list_id, 0.0);
            cx.request_redraw();
        }
        let kept = if close { 0 } else { highlight };
        cx.set_state(highlight_key, kept as f32);
        cx.set_state(needle_key, needle_tag);
    });

    let mut panel = column()
        .width(520.0)
        .background(t.surface_fill())
        .backdrop_blur(t.surface_blur())
        .border(bw, p.border)
        .rounded(t.style.panel_radius)
        .clip()
        .interactive()
        .child(column().padding(t.dense(10.0)).child(input))
        .child(div().full_width().height(bw).background(p.line))
        .child(list);
    panel = panel.shadows(p.panel_shadow);

    scrim(panel)
        .id(backdrop_id)
        .mark_selected(picked)
        .mark_changed(picked.is_some())
}

/// Clickable row inside a [`popover_menu`]. Check [`Element::clicked`].
pub fn menu_item(id: &str, text: &str, shortcut: &str, danger: bool) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let eid = with_cx(|cx| cx.named_id(id)).unwrap_or_else(|| id.into());
    let fg = if danger { p.danger } else { p.text };
    let hover_bg = if danger {
        p.danger.with_alpha(0.12)
    } else {
        p.field
    };
    let mut r = row()
        .id(eid)
        .height(t.dense(30.0))
        .padding_xy(t.dense(10.0), 0.0)
        .gap(8.0)
        .align_center()
        .rounded((t.style.radius - 2.0).max(0.0))
        .hover(Visual::background(hover_bg))
        .focusable()
        .child(label(text).text_size(13.0).text_color(fg).grow(1.0));
    if !shortcut.is_empty() {
        r = r.child(kbd(shortcut));
    }
    r
}

/// Bordered vertical container for menu items.
pub fn popover_menu(width: f32, items: Vec<Element>) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let mut el = column()
        .width(width)
        .padding(4.0)
        .gap(2.0)
        .background(t.surface_fill())
        .backdrop_blur(t.surface_blur())
        .border(bw, p.border)
        .rounded(t.style.radius)
        .interactive()
        .children(items);
    el = el.shadows(p.panel_shadow);
    el
}

/// Full-height slide-over sheet anchored to the left or right edge inside a dimmed backdrop.
/// Escape or a click on the backdrop sets `open` to `false`, unless it is built inside
/// [`persistent`](crate::persistent).
pub fn drawer(
    title: &str,
    subtitle: &str,
    from_right: bool,
    body: Element,
    footer: Element,
    open: &mut bool,
) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);

    let mut header = column()
        .padding(t.dense(18.0))
        .gap(4.0)
        .child(label(title).text_size(16.0).text_color(p.text).medium());
    if !subtitle.is_empty() {
        header = header.child(label(subtitle).text_size(12.5).text_color(p.muted));
    }

    let mut sheet = column()
        .width(360.0)
        .full_height()
        .background(t.surface_fill())
        .backdrop_blur(t.surface_blur())
        .border(bw, t.panel_border())
        .child(header)
        .child(div().full_width().height(bw).background(p.line))
        .child(
            column()
                .padding(t.dense(18.0))
                .gap(12.0)
                .grow(1.0)
                .child(body),
        )
        .child(div().full_width().height(bw).background(p.line))
        .child(
            row()
                .padding(t.dense(14.0))
                .justify(Justify::End)
                .gap(8.0)
                .child(footer),
        );
    sheet = sheet.shadows(p.panel_shadow);

    let in_ = phase("uic-drawer");
    let shown = in_.progress.clamp(0.0, 1.0);
    // Never past the edge it is anchored to, so an overshooting spring leaves no gap.
    let away = (1.0 - in_.progress).max(0.0) * travel(56.0, 360.0);
    let sheet = sheet
        .offset(if from_right { away } else { -away }, 0.0)
        .opacity(shown);
    let backdrop_id = with_cx(|cx| cx.named_id("uic-drawer-backdrop")).unwrap_or_default();
    dismiss(backdrop_id, in_.leaving, open);
    let sheet = sheet.interactive();
    let backdrop = row()
        .id(backdrop_id)
        .absolute(0.0, 0.0)
        .full_size()
        .background(Color::rgba(0.0, 0.0, 0.0, 0.56 * shown))
        .interactive();
    if from_right {
        backdrop.child(spacer()).child(sheet)
    } else {
        backdrop.child(sheet).child(spacer())
    }
}

/// Wraps `child` and reveals a floating tooltip bubble above it while hovered.
pub fn tooltip(id: &str, tip: &str, shortcut: &str, child: Element) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let eid = ElementId::new(id);
    let hovered = child.hovered() || with_cx(|cx| cx.is_hovered(eid)).unwrap_or(false);
    let opacity = with_cx(|cx| cx.animate(eid.child(99), if hovered { 1.0 } else { 0.0 }))
        .unwrap_or(if hovered { 1.0 } else { 0.0 });

    let mut wrap = div().id(eid).interactive().child(child);
    if opacity > 0.02 {
        let mut bubble = row()
            .height(t.dense(26.0))
            .padding_xy(8.0, 0.0)
            .gap(6.0)
            .align_center()
            .background(p.surface)
            .border(bw, p.border)
            .rounded((t.style.radius * 0.7).min(6.0))
            .opacity(opacity)
            .child(label(tip).text_size(11.5).text_color(p.text).nowrap());
        if !shortcut.is_empty() {
            bubble = bubble.child(kbd(shortcut));
        }
        bubble = bubble.shadows(p.panel_shadow);
        let options = OverlayOptions {
            side: Side::Above,
            gap: 6.0,
            ..Default::default()
        };
        wrap = wrap.child(bubble.overlay(eid, options));
    }
    wrap
}

/// Zero-indexed page switcher. Reports changes via [`Element::changed`].
pub fn pagination(id: &str, page: &mut usize, total_pages: usize) -> Element {
    let total = total_pages.max(1);
    *page = (*page).min(total - 1);
    let mut changed = false;

    let mut bar = row().id(ElementId::new(id)).gap(6.0).align_center();
    let prev = btn(&tr!("Prev"), Variant::Outline, Size::Sm).disabled(*page == 0);
    if prev.clicked() && *page > 0 {
        *page -= 1;
        changed = true;
    }
    bar = bar.child(prev);

    for i in 0..total {
        let active = i == *page;
        let num = btn(
            &(i + 1).to_string(),
            if active {
                Variant::Primary
            } else {
                Variant::Ghost
            },
            Size::Sm,
        );
        if num.clicked() && !active {
            *page = i;
            changed = true;
        }
        bar = bar.child(num);
    }

    let next = btn(&tr!("Next"), Variant::Outline, Size::Sm).disabled(*page + 1 >= total);
    if next.clicked() && *page + 1 < total {
        *page += 1;
        changed = true;
    }
    bar.child(next).mark_changed(changed)
}

/// Horizontal numbered step progress indicator.
pub fn stepper(steps: &[&str], current_step: usize) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let mut bar = row().gap(10.0).align_center().full_width();
    for (i, &name) in steps.iter().enumerate() {
        let done = i < current_step;
        let active = i == current_step;
        let circle_bg = if done || active { p.accent } else { p.field };
        let circle_fg = if done || active { p.on_accent } else { p.muted };
        let circle_border = if done || active { p.accent } else { p.border };
        let inner = if done {
            ui_icon_styled(UiIcon::Check, 12.0, circle_fg)
        } else {
            label((i + 1).to_string())
                .text_size(11.5)
                .text_color(circle_fg)
                .medium()
                .nowrap()
        };
        let node = row()
            .gap(8.0)
            .align_center()
            .shrink(0.0)
            .child(
                row()
                    .size(24.0, 24.0)
                    .rounded(999.0)
                    .background(circle_bg)
                    .border(bw, circle_border)
                    .align_center()
                    .justify(Justify::Center)
                    .shrink(0.0)
                    .child(inner),
            )
            .child(
                label(name)
                    .text_size(12.5)
                    .text_color(if active || done { p.text } else { p.muted })
                    .medium()
                    .nowrap(),
            );
        bar = bar.child(node);
        if i + 1 < steps.len() {
            bar = bar.child(
                div()
                    .height(2.0)
                    .grow(1.0)
                    .min_width(16.0)
                    .background(if done { p.accent } else { p.line }),
            );
        }
    }
    bar
}
