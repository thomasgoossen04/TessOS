//! What the bar, its popup and the widget draw alike.

use g1::ui::{Align, Color, Cursor, Element, Image, Justify, div, image, row};
use g1::uic::{ThemeColors, UiIcon, ui_icon_styled};

/// The part of the longer side of `picture` that a box of `width` by `height` shows when the picture
/// fills it, as its size in the box.
fn filling(picture: (f32, f32), width: f32, height: f32) -> (f32, f32) {
    let scale = (width / picture.0).max(height / picture.1);
    (picture.0 * scale, picture.1 * scale)
}

/// The picture of what plays, filling its box, or a note without one.
pub fn cover(
    picture: Option<&Image>,
    width: f32,
    height: f32,
    radius: f32,
    colors: &ThemeColors,
) -> Element {
    let frame = row()
        .width(width)
        .height(height)
        .shrink(0.0)
        .rounded(radius)
        .clip()
        .align(Align::Center)
        .justify(Justify::Center);
    let Some(picture) = picture else {
        let size = (height * 0.5).min(40.0);
        return frame
            .background(colors.text.with_alpha(0.1))
            .child(ui_icon_styled(UiIcon::Music, size, colors.muted));
    };
    let (w, h) = filling(
        (picture.width() as f32, picture.height() as f32),
        width,
        height,
    );
    frame.child(
        image(picture)
            .size(w, h)
            .rounded(radius)
            .absolute((width - w) / 2.0, (height - h) / 2.0),
    )
}

/// A round button of `size` with an icon; `filled` is for the main one.
pub fn control(
    id: &str,
    icon: UiIcon,
    size: f32,
    color: Color,
    filled: bool,
    colors: &ThemeColors,
) -> Element {
    let (back, over, color) = if filled {
        let over = colors.accent.lerp(colors.on_accent, 0.14);
        (colors.accent, over, colors.on_accent)
    } else {
        (Color::TRANSPARENT, colors.text.with_alpha(0.1), color)
    };
    div()
        .id(id)
        .interactive()
        .cursor(Cursor::Pointer)
        .size(size, size)
        .shrink(0.0)
        .align(Align::Center)
        .justify(Justify::Center)
        .rounded(size / 2.0)
        .background(back)
        .hover_background(over)
        .child(ui_icon_styled(icon, size * 0.48, color))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fills_its_box() {
        assert_eq!(filling((160.0, 90.0), 90.0, 90.0), (160.0, 90.0));
        assert_eq!(filling((100.0, 100.0), 320.0, 180.0), (320.0, 320.0));
    }
}
