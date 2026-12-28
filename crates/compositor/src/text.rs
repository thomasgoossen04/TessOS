//! Lines of text as pictures, for title bars, tabs and messages.

use g1::ui::{Color, DrawCommand, DrawList, Font, Point, Rect, Size, SoftwareRenderer};

/// Premultiplied BGRA rows.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Picture {
    pub(crate) w: i32,
    pub(crate) h: i32,
    pub(crate) pixels: Vec<u8>,
}

pub(crate) struct Text {
    pub(crate) font: Font,
    /// In pixels of the picture.
    pub(crate) size: f32,
    /// Premultiplied.
    pub(crate) color: [f32; 4],
    /// Longer text ends in dots.
    pub(crate) most: f32,
}

/// The font of the first of these families that is there, or the one built in.
pub(crate) fn font(families: &str, bold: bool, italic: bool) -> Font {
    let names: Vec<&str> = families
        .split(',')
        .map(|name| name.trim().trim_matches('"'))
        .collect();
    if !italic
        && matches!(
            names.first(),
            Some(&"Inter" | &"sans-serif" | &"Sans" | &"")
        )
    {
        return if bold { Font::MEDIUM } else { Font::REGULAR };
    }
    Font::load_system(&names, bold, italic).unwrap_or(Font::REGULAR)
}

fn width(text: &str, look: &Text) -> f32 {
    look.font.measure_width(look.size, text)
}

fn shorten(text: &str, look: &Text) -> String {
    if width(text, look) <= look.most {
        return text.into();
    }
    let ends: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    let cut = |chars: usize| format!("{}…", text[..ends[chars]].trim_end());
    let fits = ends.partition_point(|at| {
        let short = format!("{}…", text[..*at].trim_end());
        width(&short, look) <= look.most
    });
    if fits == 0 {
        String::new()
    } else {
        cut(fits - 1)
    }
}

/// `None` when nothing of it fits.
pub(crate) fn line(brush: &mut SoftwareRenderer, text: &str, look: &Text) -> Option<Picture> {
    let text: String = text.chars().filter(|c| !c.is_control()).take(400).collect();
    let text = shorten(&text, look);
    let (up, down) = look.font.line_metrics(look.size);
    let (w, h) = (width(&text, look).ceil() + 2., (up + down).ceil());
    if text.is_empty() || w > 8192. || !(1. ..=512.).contains(&h) {
        return None;
    }
    // White on black, so that every pixel says how much of it the letters cover.
    let white = Color::rgba(1., 1., 1., 1.);
    let all = Rect::new(0., 0., w, h);
    let mut commands = Vec::new();
    let mut x = 1.;
    for c in text.chars() {
        if let Some((font, glyph)) = look.font.resolve_glyph(c) {
            commands.push(DrawCommand::Glyph {
                font,
                glyph,
                size: look.size,
                origin: Point::new(x, up.round()),
                color: white,
                clip: all,
            });
        }
        x += look.font.advance(look.size, c);
    }
    let list = DrawList {
        size: Size::new(w, h),
        scale: 1.,
        time: 0.,
        background: Color::rgba(0., 0., 0., 1.),
        commands,
    };
    let (w, h) = (w as u32, h as u32);
    let mut covered = vec![0u32; (w * h) as usize];
    brush.draw(&list, w, h, &mut covered);
    let [r, g, b, a] = look.color;
    let pixels = covered.iter().flat_map(|pixel| {
        let part = (pixel & 0xff) as f32;
        [b, g, r, a].map(|c| (c * part).round() as u8)
    });
    Some(Picture {
        w: w as i32,
        h: h as i32,
        pixels: pixels.collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_ends_in_dots() {
        let mut look = Text {
            font: Font::REGULAR,
            size: 14.,
            color: [0.5, 0., 0., 0.5],
            most: 1000.,
        };
        let text = "A title that is quite long";
        let mut brush = SoftwareRenderer::new();
        let whole = line(&mut brush, text, &look).expect("a picture");
        assert_eq!(whole.pixels.len(), (whole.w * whole.h * 4) as usize);
        // Half red, premultiplied, where a letter covers the pixel.
        let most = whole.pixels.chunks(4).map(|p| p[2]).max();
        assert!(most.is_some_and(|most| (120..=128).contains(&most)));
        assert!(whole.pixels.chunks(4).all(|p| p[2] == p[3] && p[0] == 0));
        look.most = 60.;
        assert!(line(&mut brush, text, &look).expect("a picture").w <= 62);
        look.most = 2.;
        assert_eq!(line(&mut brush, text, &look), None);
    }
}
