//! Form inputs and selection controls.

use g1_ui::{
    Color, Element, ElementId, Justify, Length, OverlayOptions, Side, TextField, Visual, column,
    div, label, row, scroll_y, with_cx,
};

use crate::backdrop::hatching;
use crate::button::kbd;
use crate::icons::{UiIcon, ui_icon_muted, ui_icon_styled};
use crate::motion::{reveal, take_escape};
use crate::theme::{Material, current_theme};
use crate::tokens::{Tone, tone_border, tone_color, tone_surface, tone_text};

/// Wraps a control with a label and an optional hint below it.
pub fn field(title: &str, hint: &str, control: Element) -> Element {
    let t = current_theme();
    let mut col = column()
        .gap(6.0)
        .child(
            label(title)
                .text_size(12.5)
                .text_color(t.palette.text)
                .medium(),
        )
        .child(control);
    if !hint.is_empty() {
        col = col.child(label(hint).text_size(11.5).text_color(t.palette.muted));
    }
    col
}

pub fn text_field(state: &mut TextField) -> Element {
    g1_ui::text_input(state)
}

pub fn checkbox(text: &str, checked: &mut bool) -> Element {
    g1_ui::checkbox(text, checked)
}

pub fn switch_toggle(text: &str, enabled: &mut bool) -> Element {
    g1_ui::switch(text, enabled)
}

pub fn slider(id: &str, value: &mut f32, min: f32, max: f32) -> Element {
    g1_ui::slider(id, value, min..max)
}

/// Horizontal progress bar with `fraction` clamped to `0.0..=1.0`.
pub fn progress_bar(fraction: f32, tone: Tone) -> Element {
    let t = current_theme();
    let clamped = fraction.clamp(0.0, 1.0);
    let fill = match tone {
        Tone::Neutral => t.palette.accent,
        _ => tone_color(&t, tone),
    };
    let radius = if t.style.radius == 0.0 { 0.0 } else { 999.0 };
    let h = match t.style.material {
        Material::Zen => 3.0,
        Material::Glass => 5.0,
        Material::Terminal | Material::Bauhaus | Material::Clay | Material::Blueprint => 12.0,
        Material::Pixel => 15.0,
        _ => 6.0,
    };
    let bw = if matches!(t.style.material, Material::Pixel | Material::Blueprint) {
        t.style.border_width.max(1.0)
    } else {
        0.0
    };
    row()
        .height(h)
        .full_width()
        .background(t.palette.field)
        .border(bw, t.palette.border)
        .shadows(t.palette.field_shadow)
        .rounded(radius)
        .clip()
        .child({
            let bar = row().width(Length::Fraction(clamped)).full_height();
            if t.style.material == Material::Pixel {
                // Blocks of 10 pixels, 2 apart, as far as the value reaches.
                let block = || div().width(10.0).shrink(0.0).background(fill);
                bar.gap(2.0).clip().children((0..160).map(|_| block()))
            } else if t.style.material == Material::Blueprint
                && matches!(tone, Tone::Accent | Tone::Neutral)
            {
                bar.child(hatching(&t))
            } else {
                bar.background(fill).rounded(radius)
            }
        })
}

const SELECT_PAD: f32 = 4.0;
const SELECT_GAP: f32 = 2.0;

/// Floating dropdown selector, closed by Escape or a press outside it. Reports changes through [`Element::changed`].
pub fn select(id: &str, options: &[&str], selected: &mut usize, open: &mut bool) -> Element {
    select_inner(id, options, selected, open, None)
}

/// Floating dropdown selector whose menu shows at most `max_rows` rows before scrolling,
/// keeping the selected option in view when opened. Reports changes through [`Element::changed`].
pub fn select_scrolling(
    id: &str,
    options: &[&str],
    selected: &mut usize,
    open: &mut bool,
    max_rows: usize,
) -> Element {
    select_inner(id, options, selected, open, Some(max_rows.max(1)))
}

fn select_inner(
    id: &str,
    options: &[&str],
    selected: &mut usize,
    open: &mut bool,
    max_rows: Option<usize>,
) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let base = ElementId::new(id);
    let trigger_id = base.child(0);
    let was_open_key = base.child(901);
    let list_id = base.child(902);
    let menu_id = base.child(903);
    let mut changed = false;

    if with_cx(|cx| cx.is_clicked(trigger_id)).unwrap_or(false) {
        *open = !*open;
    }

    // A press anywhere else, or Escape, closes the menu.
    let outside = with_cx(|cx| {
        let pos = cx.mouse_position();
        let in_trigger = cx.rect_of(base).is_some_and(|r| r.contains(pos));
        let in_menu = cx.rect_of(menu_id).is_some_and(|r| r.contains(pos));
        cx.mouse_just_pressed() && !in_trigger && !in_menu
    })
    .unwrap_or(false);
    if *open && (outside || take_escape()) {
        *open = false;
    }

    let was_open = with_cx(|cx| cx.get_state(was_open_key, 0.0) > 0.5).unwrap_or(false);
    let just_opened = *open && !was_open;

    let current_label = options.get(*selected).copied().unwrap_or("");
    let chevron = if *open {
        UiIcon::ChevronUp
    } else {
        UiIcon::ChevronDown
    };
    let trigger = row()
        .id(trigger_id)
        .height(t.style.height)
        .padding_xy(t.dense(12.0), 0.0)
        .justify(Justify::SpaceBetween)
        .align_center()
        .gap(8.0)
        .background(p.field)
        .border(bw, if *open { t.focus_color() } else { p.border })
        .shadows(p.field_shadow)
        .rounded(t.style.radius)
        .focusable()
        .hover(Visual::default().with_border(p.accent.with_alpha(0.6)))
        .child(
            label(current_label)
                .text_size(13.0)
                .text_color(p.text)
                .truncate()
                .grow(1.0),
        )
        .child(ui_icon_muted(chevron, 14.0));

    let row_height = t.dense(30.0);
    let max_height = max_rows
        .map(|rows| SELECT_PAD * 2.0 + rows as f32 * row_height + (rows - 1) as f32 * SELECT_GAP);
    let mut wrapper = column().id(base).gap(4.0).child(trigger);
    // Built while closed too, so that it can animate out.
    {
        let mut list = if let Some(h) = max_height {
            scroll_y(list_id)
                .padding(SELECT_PAD)
                .gap(SELECT_GAP)
                .max_height(h)
        } else {
            column().padding(SELECT_PAD).gap(SELECT_GAP)
        };
        for (i, &opt) in options.iter().enumerate() {
            let item_id = base.child(i as u64 + 1);
            if *open && with_cx(|cx| cx.is_clicked(item_id)).unwrap_or(false) {
                if *selected != i {
                    *selected = i;
                    changed = true;
                }
                *open = false;
            }
            let active = *selected == i;
            let mut item = row()
                .id(item_id)
                .height(row_height)
                .shrink(0.0)
                .padding_xy(t.dense(10.0), 0.0)
                .justify(Justify::SpaceBetween)
                .align_center()
                .gap(8.0)
                .rounded((t.style.radius - 2.0).max(0.0))
                .background(if active {
                    p.selection.unwrap_or_else(|| p.accent.with_alpha(0.14))
                } else {
                    Color::TRANSPARENT
                })
                .child(label(opt).text_size(13.0).text_color(p.text).nowrap());
            if *open {
                item = item.hover(Visual::background(p.field)).interactive();
            }
            if active {
                item = item.child(ui_icon_styled(
                    UiIcon::Check,
                    14.0,
                    tone_text(&t, Tone::Accent),
                ));
            }
            list = list.child(item);
        }
        let mut menu = column()
            .background(t.surface_fill())
            .backdrop_blur(t.surface_blur())
            .border(bw, p.border)
            .rounded(t.style.radius)
            .shadows(p.panel_shadow)
            .child(list);
        if *open {
            menu = menu.interactive();
        }
        if let Some(panel) = reveal(base.child(900), *open, menu) {
            let side = with_cx(|cx| {
                let anchor = cx.rect_of(trigger_id)?;
                let natural = cx.rect_of(base.child(900).child(1))?.height;
                let margin = 4.0;
                let gap = 4.0;
                let space_below =
                    (cx.viewport().height - margin - (anchor.bottom() + gap)).max(0.0);
                let space_above = (anchor.y - gap - margin).max(0.0);
                Some(if natural > space_below && space_above > space_below {
                    Side::Above
                } else {
                    Side::Below
                })
            })
            .flatten()
            .unwrap_or(Side::Below);
            let options = OverlayOptions {
                side,
                gap: 4.0,
                match_width: true,
                viewport_margin: 4.0,
            };
            wrapper = wrapper.child(panel.id(menu_id).overlay(trigger_id, options));
        }
    }
    with_cx(|cx| {
        if let Some(h) = max_height
            && just_opened
            && !options.is_empty()
        {
            let idx = (*selected).min(options.len() - 1);
            let top = SELECT_PAD + idx as f32 * (row_height + SELECT_GAP);
            let bottom = top + row_height + SELECT_PAD;
            let offset = cx.scroll_offset(list_id);
            let lowest = top - SELECT_PAD;
            cx.set_scroll_offset(list_id, offset.min(lowest).max(bottom - h));
        }
        cx.set_state(was_open_key, if *open { 1.0 } else { 0.0 });
    });
    wrapper.mark_changed(changed)
}

/// Vertical radio button group. Reports changes through [`Element::changed`].
pub fn radio_group(id: &str, options: &[&str], selected: &mut usize) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let base = ElementId::new(id);
    let mut changed = false;
    let mut col = column().id(base).gap(8.0);

    for (i, &opt) in options.iter().enumerate() {
        let item_id = base.child(i as u64 + 1);
        if with_cx(|cx| cx.is_clicked(item_id)).unwrap_or(false) && *selected != i {
            *selected = i;
            changed = true;
        }
        let active = *selected == i;
        let anim = with_cx(|cx| cx.animate(item_id.child(99), if active { 1.0 } else { 0.0 }))
            .unwrap_or(if active { 1.0 } else { 0.0 });
        let ring_color = p.border.lerp(p.accent, anim);
        let dot = div()
            .size(8.0, 8.0)
            .rounded(999.0)
            .background(p.accent)
            .opacity(anim);
        let ring = row()
            .size(16.0, 16.0)
            .rounded(999.0)
            .border(1.5, ring_color)
            .background(p.field)
            .shadows(p.field_shadow)
            .align_center()
            .justify(Justify::Center)
            .shrink(0.0)
            .child(dot);
        col = col.child(
            row()
                .id(item_id)
                .gap(10.0)
                .align_center()
                .focusable()
                .child(ring)
                .child(label(opt).text_size(13.0).text_color(p.text)),
        );
    }
    col.mark_changed(changed)
}

/// Integer stepper clamped to `min..=max`. Reports changes through [`Element::changed`].
pub fn number_stepper(id: &str, value: &mut i64, min: i64, max: i64, step: i64) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let base = ElementId::new(id);
    let dec_id = base.child(1);
    let inc_id = base.child(2);
    let mut changed = false;

    if with_cx(|cx| cx.is_clicked(dec_id)).unwrap_or(false) {
        let next = value.saturating_sub(step).clamp(min, max);
        if next != *value {
            *value = next;
            changed = true;
        }
    }
    if with_cx(|cx| cx.is_clicked(inc_id)).unwrap_or(false) {
        let next = value.saturating_add(step).clamp(min, max);
        if next != *value {
            *value = next;
            changed = true;
        }
    }

    let h = t.style.height;
    let can_dec = *value > min;
    let can_inc = *value < max;
    let dec = row()
        .id(dec_id)
        .size(h, h)
        .align_center()
        .justify(Justify::Center)
        .background(t.control_fill())
        .hover(Visual::background(p.field))
        .focusable()
        .disabled(!can_dec)
        .opacity(if can_dec { 1.0 } else { 0.45 })
        .child(ui_icon_styled(UiIcon::Minus, 14.0, p.text));
    let inc = row()
        .id(inc_id)
        .size(h, h)
        .align_center()
        .justify(Justify::Center)
        .background(t.control_fill())
        .hover(Visual::background(p.field))
        .focusable()
        .disabled(!can_inc)
        .opacity(if can_inc { 1.0 } else { 0.45 })
        .child(ui_icon_styled(UiIcon::Plus, 14.0, p.text));
    let readout = row()
        .min_width(48.0)
        .height(h)
        .padding_xy(t.dense(12.0), 0.0)
        .align_center()
        .justify(Justify::Center)
        .background(p.field)
        .child(
            label(value.to_string())
                .text_size(13.0)
                .text_color(p.text)
                .medium()
                .nowrap(),
        );

    row()
        .id(base)
        .height(h)
        .border(bw, p.border)
        .rounded(t.style.radius)
        .clip()
        .child(dec)
        .child(div().width(bw).full_height().background(p.line))
        .child(readout)
        .child(div().width(bw).full_height().background(p.line))
        .child(inc)
        .mark_changed(changed)
}

/// Search field with leading icon, clear button when non-empty, or optional shortcut hint.
pub fn search_input(id: &str, state: &mut TextField, shortcut_hint: &str) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let base = ElementId::new(id);
    let clear_id = base.child(1);
    let mut changed = false;

    if with_cx(|cx| cx.is_clicked(clear_id)).unwrap_or(false) && !state.text.is_empty() {
        state.set_text("");
        changed = true;
    }

    let input = g1_ui::text_input(state)
        .border_width(0.0)
        .background(Color::TRANSPARENT)
        .shadows(Default::default())
        .grow(1.0);
    if input.changed() {
        changed = true;
    }

    let mut box_row = row()
        .id(base)
        .height(t.style.height)
        .padding_xy(t.dense(10.0), 0.0)
        .gap(6.0)
        .align_center()
        .background(p.field)
        .border(bw, p.border)
        .shadows(p.field_shadow)
        .rounded(t.style.radius)
        .child(ui_icon_muted(UiIcon::Search, 14.0))
        .child(input);

    if !state.text.is_empty() {
        box_row = box_row.child(
            row()
                .id(clear_id)
                .size(20.0, 20.0)
                .align_center()
                .justify(Justify::Center)
                .rounded(4.0)
                .hover(Visual::background(t.control_fill()))
                .interactive()
                .child(ui_icon_muted(UiIcon::Close, 12.0)),
        );
    } else if !shortcut_hint.is_empty() {
        box_row = box_row.child(kbd(shortcut_hint));
    }
    box_row.mark_changed(changed)
}

/// Dismissible pill chip; check [`Element::clicked`].
pub fn tag_chip(id: &str, text: &str, tone: Tone) -> Element {
    let t = current_theme();
    let eid = with_cx(|cx| cx.named_id(id)).unwrap_or_else(|| id.into());
    let fg = tone_text(&t, tone);
    row()
        .id(eid)
        .height(t.dense(26.0))
        .padding_xy(t.dense(10.0), 0.0)
        .gap(6.0)
        .align_center()
        .background(tone_surface(&t, tone))
        .border(t.style.border_width.max(1.0), tone_border(&t, tone))
        .rounded(if t.style.radius == 0.0 { 0.0 } else { 999.0 })
        .hover(Visual::default().with_border(fg.with_alpha(0.7)))
        .focusable()
        .child(label(text).text_size(12.0).text_color(fg).medium().nowrap())
        .child(ui_icon_styled(UiIcon::Close, 12.0, fg))
}

/// Multi-select toolbar of toggle buttons. Reports changes through [`Element::changed`].
pub fn toggle_group(id: &str, labels: &[&str], states: &mut [bool]) -> Element {
    let t = current_theme();
    let p = &t.palette;
    let bw = t.style.border_width.max(1.0);
    let base = ElementId::new(id);
    let mut changed = false;
    let count = labels.len().min(states.len());

    let mut bar = row()
        .id(base)
        .padding(3.0)
        .gap(2.0)
        .background(p.field)
        .border(bw, p.line)
        .shadows(p.field_shadow)
        .rounded(t.style.radius);

    for i in 0..count {
        let item_id = base.child(i as u64 + 1);
        if with_cx(|cx| cx.is_clicked(item_id)).unwrap_or(false) {
            states[i] = !states[i];
            changed = true;
        }
        let active = states[i];
        let anim = with_cx(|cx| cx.animate(item_id.child(99), if active { 1.0 } else { 0.0 }))
            .unwrap_or(if active { 1.0 } else { 0.0 });
        let bg = Color::TRANSPARENT.lerp(p.accent, anim);
        let fg = p.muted.lerp(p.on_accent, anim);
        bar = bar.child(
            row()
                .id(item_id)
                .height((t.style.height - 8.0).max(24.0))
                .padding_xy(t.dense(10.0), 0.0)
                .align_center()
                .justify(Justify::Center)
                .rounded((t.style.radius - 2.0).max(0.0))
                .background(bg)
                .hover(Visual::background(if active {
                    p.accent
                } else {
                    t.control_fill()
                }))
                .focusable()
                .child(
                    label(labels[i])
                        .text_size(12.5)
                        .text_color(fg)
                        .medium()
                        .nowrap(),
                ),
        );
    }
    bar.mark_changed(changed)
}
