//! Navigation controls: tabs, segmented control, sidebar items, accordion, and breadcrumb.

use g1_ui::{Color, Element, ElementId, Justify, Visual, column, div, label, row, spacer, with_cx};

use crate::badge::badge;
use crate::icons::{LucideIcon, UiIcon, icon_styled, ui_icon_muted, ui_icon_styled};
use crate::motion::reveal;
use crate::theme::{Material, current_theme};
use crate::tokens::Tone;

/// Tab bar with underline indicator. Reports the picked tab via [`Element::selected`].
pub fn tabs(id: &str, labels: &[&str], active: usize) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let base = ElementId::new(id);
    let mut picked = None;

    let mut bar = row().id(base).gap(4.0).align_center();
    for (i, &text) in labels.iter().enumerate() {
        let item_id = base.child(i as u64 + 1);
        if with_cx(|cx| cx.is_clicked(item_id)).unwrap_or(false) && i != active {
            picked = Some(i);
        }
        let is_active = i == active;
        let fg = if is_active { p.text } else { p.muted };
        let tab = column()
            .id(item_id)
            .padding_xy(t.dense(12.0), 0.0)
            .height(t.dense(34.0))
            .justify(Justify::SpaceBetween)
            .align_center()
            .hover(Visual::background(p.field.with_alpha(0.6)))
            .rounded((t.style.radius * 0.6).min(6.0))
            .focusable()
            .child(div().height(2.0))
            .child(label(text).text_size(13.0).text_color(fg).medium().nowrap())
            .child(
                div()
                    .full_width()
                    .height(2.0)
                    .rounded(1.0)
                    .background(if is_active {
                        p.accent
                    } else {
                        Color::TRANSPARENT
                    }),
            );
        bar = bar.child(tab);
    }

    column()
        .child(bar)
        .child(div().full_width().height(bw).background(p.line))
        .mark_selected(picked)
        .mark_changed(picked.is_some())
}

/// Segmented control with a sliding active pill. Reports selection via [`Element::selected`].
pub fn segmented(id: &str, labels: &[&str], active: usize) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let base = ElementId::new(id);
    let mut picked = None;

    let mat = t.style.material;
    let bar_radius = match mat {
        Material::Glass => 20.0,
        Material::Android => 28.0,
        _ => t.style.radius,
    };
    let bar_bg = match mat {
        Material::Glass => {
            if t.mode.is_dark() {
                Color::rgba(0.0, 0.0, 0.0, 0.22)
            } else {
                Color::rgba(0.07, 0.09, 0.13, 0.08)
            }
        }
        Material::Zen => Color::TRANSPARENT,
        Material::Adwaita => p.line,
        _ => p.field,
    };
    let (pill_bg, pill_fg) = match mat {
        Material::Glass => (
            if t.mode.is_dark() {
                Color::rgba(1.0, 1.0, 1.0, 0.20)
            } else {
                Color::rgba(1.0, 1.0, 1.0, 0.94)
            },
            p.text,
        ),
        Material::Android => (p.secondary, p.on_secondary),
        Material::Zen => (Color::TRANSPARENT, p.text),
        _ => (
            p.segment_fill.unwrap_or(p.accent),
            p.segment_text.unwrap_or(p.on_accent),
        ),
    };

    let bar_rect = with_cx(|cx| cx.rect_of(base)).flatten();
    let active_rect = with_cx(|cx| cx.rect_of(base.child(active as u64 + 1))).flatten();

    let mut bar = row()
        .id(base)
        .padding(3.0)
        .gap(2.0)
        .background(bar_bg)
        .border(
            if matches!(
                mat,
                Material::Glass | Material::Adwaita | Material::Clay | Material::Zen
            ) {
                0.0
            } else {
                bw
            },
            p.line,
        )
        .shadows(p.field_shadow)
        .rounded(bar_radius);

    if let (Some(br), Some(ar)) = (bar_rect, active_rect) {
        let target_x = ar.x - br.x - 3.0;
        let target_w = ar.width;
        let ax = with_cx(|cx| cx.animate(base.child(900), target_x)).unwrap_or(target_x);
        let aw = with_cx(|cx| cx.animate(base.child(901), target_w)).unwrap_or(target_w);
        let mut pill = div();
        if mat == Material::Clay {
            pill = pill.shadows(p.button_shadow);
        }
        bar = bar.child(
            pill.absolute(ax, 0.0)
                .size(aw.max(4.0), ar.height)
                .background(pill_bg)
                .rounded((bar_radius - 2.0).max(0.0)),
        );
    }

    for (i, &text) in labels.iter().enumerate() {
        let item_id = base.child(i as u64 + 1);
        if with_cx(|cx| cx.is_clicked(item_id)).unwrap_or(false) && i != active {
            picked = Some(i);
        }
        let is_active = i == active;
        let mut item = row()
            .id(item_id)
            .height(t.dense(26.0))
            .padding_xy(t.dense(10.0), 0.0)
            .align_center()
            .justify(Justify::Center)
            .rounded((t.style.radius - 2.0).max(0.0))
            .focusable()
            .child(
                label(text)
                    .text_size(12.0)
                    .text_color(if is_active { pill_fg } else { p.muted })
                    .medium()
                    .nowrap(),
            );
        if is_active && bar_rect.is_none() {
            item = item.background(pill_bg);
        }
        bar = bar.child(item);
    }

    bar.mark_selected(picked).mark_changed(picked.is_some())
}

enum SidebarGlyph {
    Lucide(LucideIcon),
    Ui(UiIcon),
}

/// Selectable sidebar navigation row with an animated left accent bar and optional badge.
pub fn sidebar_item(id: &str, text: &str, active: bool, badge_text: &str) -> Element {
    sidebar_item_inner(id, None, text, active, badge_text)
}

/// Selectable sidebar navigation row with a Lucide icon before the text that matches the text
/// color and animation.
pub fn sidebar_item_icon(
    id: &str,
    icon: LucideIcon,
    text: &str,
    active: bool,
    badge_text: &str,
) -> Element {
    sidebar_item_inner(
        id,
        Some(SidebarGlyph::Lucide(icon)),
        text,
        active,
        badge_text,
    )
}

/// Selectable sidebar navigation row with a theme-aware [`UiIcon`] before the text that matches
/// the text color and animation.
pub fn sidebar_item_ui_icon(
    id: &str,
    icon: UiIcon,
    text: &str,
    active: bool,
    badge_text: &str,
) -> Element {
    sidebar_item_inner(id, Some(SidebarGlyph::Ui(icon)), text, active, badge_text)
}

fn sidebar_item_inner(
    id: &str,
    icon: Option<SidebarGlyph>,
    text: &str,
    active: bool,
    badge_text: &str,
) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let eid = ElementId::new(id);
    let anim = with_cx(|cx| cx.animate(eid.child(99), if active { 1.0 } else { 0.0 }))
        .unwrap_or(if active { 1.0 } else { 0.0 });
    let mat = t.style.material;
    let bar_w = if mat == Material::Bauhaus { 8.0 } else { 2.5 };
    let bar_col = if mat == Material::Bauhaus {
        p.danger
    } else {
        p.accent
    };
    let sel_bg = if matches!(mat, Material::Bauhaus | Material::Android) {
        p.secondary
    } else {
        p.selection.unwrap_or_else(|| p.accent.with_alpha(0.14))
    };
    let bg = Color::TRANSPARENT.lerp(sel_bg, anim);
    let fg = p.muted.lerp(
        if matches!(mat, Material::Bauhaus | Material::Android) {
            p.on_secondary
        } else {
            p.text
        },
        anim,
    );
    let item_radius = match mat {
        Material::Glass => 12.0,
        Material::Android => 28.0,
        _ => (t.style.radius - 1.0).max(0.0),
    };

    let mut item = row()
        .id(eid)
        .height(t.dense(30.0))
        .padding_xy(t.dense(10.0), 0.0)
        .gap(8.0)
        .align_center()
        .rounded(item_radius)
        .background(bg)
        .hover(Visual::background(if active { sel_bg } else { p.field }))
        .focusable()
        .child(
            div()
                .size(bar_w, 14.0)
                .rounded(if mat == Material::Bauhaus { 0.0 } else { 2.0 })
                .background(bar_col)
                .opacity(anim)
                .shrink(0.0),
        );
    if let Some(glyph) = icon {
        let img = match glyph {
            SidebarGlyph::Lucide(ic) => icon_styled(ic, 15.0, fg, 1.8),
            SidebarGlyph::Ui(ic) => ui_icon_styled(ic, 15.0, fg),
        };
        item = item.child(img);
    }
    item = item.child(
        label(text)
            .text_size(13.0)
            .text_color(fg)
            .truncate()
            .grow(1.0),
    );

    if !badge_text.is_empty() {
        item = item.child(badge(
            badge_text,
            if active { Tone::Accent } else { Tone::Neutral },
        ));
    }
    item
}

/// Collapsible disclosure panel. Toggles `open` on click and reports via [`Element::changed`].
pub fn accordion(id: &str, title: &str, open: &mut bool, body: Element) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let base = ElementId::new(id);
    let header_id = base.child(1);
    let mut changed = false;

    if with_cx(|cx| cx.is_clicked(header_id)).unwrap_or(false) {
        *open = !*open;
        changed = true;
    }

    let chevron = if *open {
        UiIcon::ChevronDown
    } else {
        UiIcon::ChevronRight
    };
    let header = row()
        .id(header_id)
        .height(t.dense(40.0))
        .padding_xy(t.dense(14.0), 0.0)
        .gap(8.0)
        .align_center()
        .hover(Visual::background(p.field))
        .focusable()
        .child(
            label(title)
                .text_size(13.5)
                .text_color(p.text)
                .medium()
                .grow(1.0),
        )
        .child(spacer())
        .child(ui_icon_muted(chevron, 15.0));

    let mut box_col = column()
        .id(base)
        .background(p.surface)
        .border(bw, t.panel_border())
        .rounded(t.style.radius)
        .clip()
        .child(header);
    let inner = column()
        .child(div().full_width().height(bw).background(p.line))
        .child(column().padding(t.dense(14.0)).child(body));
    if let Some(panel) = reveal(base.child(2), *open, inner) {
        box_col = box_col.child(panel);
    }
    box_col.mark_changed(changed)
}

/// Slash-separated breadcrumb trail.
pub fn breadcrumb(parts: &[&str]) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let last = parts.len().saturating_sub(1);
    let mut bar = row().gap(6.0).align_center();
    for (i, &part) in parts.iter().enumerate() {
        if i > 0 {
            bar = bar.child(
                label("/")
                    .text_size(12.0)
                    .text_color(p.muted.with_alpha(0.6)),
            );
        }
        let color = if i == last { p.text } else { p.muted };
        bar = bar.child(label(part).text_size(12.0).text_color(color).nowrap());
    }
    bar
}
