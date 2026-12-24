//! Typography helpers styled from the active `UicTheme`.

use g1_ui::{Align, Element, Visual, div, label, row, with_cx};

use crate::theme::{Material, TitleStyle, current_theme, is_ornate};
use crate::tokens::{Tone, tone_text};

/// Heading at level 1 (26px), 2 (20px), 3 (16px), or 4+ (14px).
pub fn heading(text: &str, level: u8) -> Element {
    let t = current_theme();
    let size = match level {
        0 | 1 => match t.style.material {
            Material::Bauhaus => 32.0,
            Material::Zen => 29.0,
            _ => 26.0,
        },
        2 => 20.0,
        3 => 16.0,
        _ => 14.0,
    };
    let display = match t.style.material {
        _ if !is_ornate() => text.to_owned(),
        Material::Terminal if level <= 2 => format!("[ {} ]", text.to_uppercase()),
        Material::Bauhaus if level <= 2 => text.to_lowercase(),
        Material::Game | Material::Blueprint if level <= 2 => text.to_uppercase(),
        _ if t.style.title_style == TitleStyle::Stripe && level <= 2 => text.to_uppercase(),
        _ => text.to_owned(),
    };
    let font = if level <= 2
        && (t.style.title_style == TitleStyle::Double || t.style.material == Material::Game)
    {
        t.style.heading_italic
    } else {
        t.style.heading_font
    };
    let color = if t.style.material == Material::Game && level <= 2 {
        tone_text(&t, Tone::Accent)
    } else {
        t.palette.text
    };
    label(display).font(font).text_size(size).text_color(color)
}

/// Introductory muted paragraph below a page title.
pub fn lead(text: &str) -> Element {
    let t = current_theme();
    label(text)
        .text_size(15.5)
        .text_color(t.palette.muted)
        .line_height(1.5)
}

/// Standard body copy.
pub fn body_text(text: &str) -> Element {
    let t = current_theme();
    label(text)
        .text_size(t.style.size.max(13.0))
        .text_color(t.palette.text)
        .line_height(1.5)
}

/// Secondary muted text.
pub fn muted(text: &str) -> Element {
    let t = current_theme();
    label(text).text_size(12.0).text_color(t.palette.muted)
}

/// Small uppercase eyebrow label.
pub fn overline(text: &str) -> Element {
    let t = current_theme();
    label(text.to_uppercase())
        .text_size(10.5)
        .text_color(t.palette.muted)
        .medium()
}

/// Bordered inline code span.
pub fn inline_code(text: &str) -> Element {
    let t = current_theme();
    row()
        .padding_xy(6.0, 2.0)
        .background(t.palette.field)
        .border(t.style.border_width.max(1.0), t.palette.line)
        .rounded((t.style.radius * 0.6).min(6.0))
        .align_center()
        .child(
            label(text)
                .font(t.style.mono_font)
                .text_size(12.0)
                .text_color(t.palette.emphasis)
                .nowrap(),
        )
}

/// Quoted text with a left accent stripe.
pub fn blockquote(text: &str) -> Element {
    let t = current_theme();
    row()
        .gap(12.0)
        .align(Align::Stretch)
        .padding_xy(0.0, 2.0)
        .child(
            div()
                .width(3.0)
                .min_height(20.0)
                .shrink(0.0)
                .rounded(2.0)
                .background(t.palette.accent),
        )
        .child(
            label(text)
                .text_size(13.5)
                .text_color(t.palette.muted)
                .line_height(1.5)
                .grow(1.0),
        )
}

/// Clickable inline link; check [`Element::clicked`].
pub fn link_text(id: &str, text: &str) -> Element {
    let t = current_theme();
    let eid = with_cx(|cx| cx.named_id(id)).unwrap_or_else(|| id.into());
    let hover = if t.mode.is_dark() {
        t.palette.emphasis.lerp(g1_ui::Color::WHITE, 0.2)
    } else {
        t.palette.emphasis.lerp(g1_ui::Color::BLACK, 0.2)
    };
    row()
        .id(eid)
        .focusable()
        .hover(Visual::default().with_text(hover))
        .child(
            label(text)
                .text_size(13.5)
                .text_color(t.palette.emphasis)
                .nowrap(),
        )
}
