//! Badges, status dots, and initials avatars.

use g1_ui::{Element, Justify, div, label, row};

use crate::theme::{Material, current_theme};
use crate::tokens::{Size, Tone, tone_border, tone_color, tone_surface, tone_text};

/// Compact pill badge in a semantic `Tone`.
pub fn badge(text: &str, tone: Tone) -> Element {
    let t = current_theme();
    let fg = tone_text(&t, tone);
    row()
        .height(22.0)
        .padding_xy(8.0, 0.0)
        .align_center()
        .justify(Justify::Center)
        .background(tone_surface(&t, tone))
        .border(t.style.border_width.max(1.0), tone_border(&t, tone))
        .rounded(if t.style.radius == 0.0 { 0.0 } else { 999.0 })
        .shrink(0.0)
        .child(label(text).text_size(11.5).text_color(fg).medium().nowrap())
}

/// Colored status indicator dot paired with a label.
pub fn status_dot(text: &str, tone: Tone) -> Element {
    let t = current_theme();
    row()
        .gap(8.0)
        .align_center()
        .child(
            div()
                .size(7.0, 7.0)
                .rounded(999.0)
                .background(tone_color(&t, tone))
                .shrink(0.0),
        )
        .child(
            label(text)
                .text_size(13.0)
                .text_color(t.palette.text)
                .nowrap(),
        )
}

/// Circular avatar displaying short initials.
pub fn avatar(initials: &str, tone: Tone, size: Size) -> Element {
    let t = current_theme();
    let (side, text_sz) = match size {
        Size::Sm => (24.0, 10.5),
        Size::Md => (30.0, 12.0),
        Size::Lg => (40.0, 14.5),
    };
    let fg = tone_text(&t, tone);
    let step = if t.style.material == Material::Pixel {
        3.0
    } else {
        0.0
    };
    row()
        .stepped(step)
        .size(side, side)
        .rounded(if t.style.radius == 0.0 { 0.0 } else { 999.0 })
        .background(tone_surface(&t, tone))
        .border(t.style.border_width.max(1.0), tone_border(&t, tone))
        .align_center()
        .justify(Justify::Center)
        .shrink(0.0)
        .child(
            label(initials)
                .text_size(text_sz)
                .text_color(fg)
                .medium()
                .nowrap(),
        )
}
