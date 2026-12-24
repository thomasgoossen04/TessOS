//! Composite widgets: color picker, alert dialog, sparkline, filter bar, notification item.

use crate::tr;
use g1_ui::{Align, Color, Element, ElementId, Justify, Visual, column, div, label, row, with_cx};

use crate::button::btn;
use crate::data::{dialog_card, modal_backdrop};
use crate::icons::{UiIcon, ui_icon_muted};
use crate::theme::current_theme;
use crate::tokens::{Size, Tone, Variant, tone_color};

/// Row of circular 24×24 color swatches. Reports changes via [`Element::changed`].
pub fn color_picker(id: &str, swatches: &[Color], selected: &mut usize) -> Element {
    let t = current_theme();
    let base = ElementId::new(id);
    let mut changed = false;
    let mut r = row().id(base).gap(8.0).align_center();

    for (i, &color) in swatches.iter().enumerate() {
        let item_id = base.child(i as u64 + 1);
        if with_cx(|cx| cx.is_clicked(item_id)).unwrap_or(false) && *selected != i {
            *selected = i;
            changed = true;
        }
        let active = *selected == i;
        let ring = if active {
            t.palette.text
        } else {
            t.palette.border
        };
        r = r.child(
            div()
                .id(item_id)
                .size(24.0, 24.0)
                .rounded(999.0)
                .background(color)
                .border(if active { 2.0 } else { 1.0 }, ring)
                .focusable(),
        );
    }
    r.mark_changed(changed)
}

/// Confirmation modal with Cancel and Confirm buttons. Reports confirmation via [`Element::changed`].
pub fn alert_dialog(
    id: &str,
    title: &str,
    description: &str,
    confirm_label: &str,
    danger: bool,
    open: &mut bool,
) -> Element {
    let cancel = btn(&tr!("Cancel"), Variant::Outline, Size::Md);
    let confirm = btn(
        confirm_label,
        if danger {
            Variant::Danger
        } else {
            Variant::Primary
        },
        Size::Md,
    );
    let mut confirmed = false;
    if cancel.clicked() {
        *open = false;
    }
    if confirm.clicked() {
        confirmed = true;
        *open = false;
    }
    modal_backdrop(
        dialog_card(
            title,
            description,
            div().height(2.0),
            row().gap(8.0).child(cancel).child(confirm),
        )
        .id(ElementId::new(id)),
        open,
    )
    .mark_changed(confirmed)
}

/// Compact bar sparkline normalized to the maximum value.
pub fn sparkline(values: &[f32], tone: Tone, height: f32) -> Element {
    let t = current_theme();
    let color = match tone {
        Tone::Neutral => t.palette.accent,
        _ => tone_color(&t, tone),
    };
    let max_val = values.iter().copied().fold(0.0_f32, f32::max).max(1e-6);
    let mut r = row().gap(3.0).height(height).align(Align::End);
    for &v in values {
        let bar_h = ((v.max(0.0) / max_val) * height).max(2.0);
        r = r.child(
            div()
                .width(6.0)
                .height(bar_h)
                .rounded(2.0)
                .background(color)
                .shrink(0.0),
        );
    }
    r
}

/// Search field + control row, with an optional row of filter chips underneath.
pub fn filter_bar(search: Element, controls: Vec<Element>, chips: Vec<Element>) -> Element {
    let mut col = column().gap(8.0).child(
        row()
            .gap(8.0)
            .align_center()
            .child(search.grow(1.0))
            .children(controls),
    );
    if !chips.is_empty() {
        col = col.child(row().gap(6.0).align_center().children(chips));
    }
    col
}

/// Notification card with unread dot and dismiss button. Reports dismissal via [`Element::changed`].
pub fn notification_item(
    id: &str,
    title: &str,
    body: &str,
    timestamp: &str,
    tone: Tone,
    unread: bool,
) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let base = ElementId::new(id);
    let dismiss_id = base.child(1);
    let dismissed = with_cx(|cx| cx.is_clicked(dismiss_id)).unwrap_or(false);

    let dismiss = row()
        .id(dismiss_id)
        .size(24.0, 24.0)
        .align_center()
        .justify(Justify::Center)
        .rounded(4.0)
        .hover(Visual::background(p.field))
        .interactive()
        .shrink(0.0)
        .child(ui_icon_muted(UiIcon::Close, 13.0));

    row()
        .id(base)
        .padding(t.dense(14.0))
        .gap(10.0)
        .align(Align::Start)
        .background(if unread {
            p.selection
                .map_or_else(|| p.accent.with_alpha(0.06), |s| s.with_alpha(0.28))
        } else {
            p.surface
        })
        .border(t.style.border_width.max(1.0), t.panel_border())
        .rounded(t.style.radius)
        .child(
            div()
                .margin_edges(g1_ui::Edges {
                    top: 5.0,
                    right: 0.0,
                    bottom: 0.0,
                    left: 0.0,
                })
                .size(7.0, 7.0)
                .rounded(999.0)
                .background(if unread {
                    tone_color(&t, tone)
                } else {
                    Color::TRANSPARENT
                })
                .shrink(0.0),
        )
        .child(
            column()
                .gap(3.0)
                .grow(1.0)
                .child(
                    row()
                        .justify(Justify::SpaceBetween)
                        .gap(8.0)
                        .child(label(title).text_size(13.0).text_color(p.text).medium())
                        .child(
                            label(timestamp)
                                .text_size(11.5)
                                .text_color(p.muted)
                                .nowrap(),
                        ),
                )
                .child(label(body).text_size(12.5).text_color(p.muted)),
        )
        .child(dismiss)
        .mark_changed(dismissed)
}
