//! The files the title bar plugin draws from: a style file and the images of the buttons and the
//! theme's ornament, rendered with g1-uic.

use std::io;
use std::path::Path;

use g1::ui::{Align, Color, Cx, Element, ImageRenderer, Justify, Size, Ui, View, div, label, row};
use g1::uic::{Material, TitleStyle, UicTheme, apply_theme, card_header, ornate};

use crate::{Appearance, Titlebar};

/// The side of a button, in logical pixels, as the plugin draws it.
const BUTTON: f32 = 18.;
/// The images are this many times their logical size, so they stay sharp on scaled monitors.
const SCALE: f32 = 2.;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Close,
    Maximize,
}

struct Button {
    theme: UicTheme,
    kind: Kind,
    hover: bool,
}

impl View for Button {
    fn render(&mut self, cx: &mut Cx) -> Element {
        apply_theme(cx, self.theme);
        cx.set_zoom(1.);
        let p = self.theme.palette;
        let style = self.theme.style;
        let close = self.kind == Kind::Close;
        let face = || {
            row()
                .size(BUTTON, BUTTON)
                .align(Align::Center)
                .justify(Justify::Center)
        };
        // Traffic lights show their sign only under the pointer.
        if style.material == Material::Glass {
            let color = Color::hex(if close { 0xff5f57 } else { 0x28c840 });
            let mut dot = face().size(12., 12.).rounded(6.).background(color);
            if self.hover {
                dot = dot.child(
                    label(if close { "×" } else { "+" })
                        .text_size(10.)
                        .text_color(Color::hex(0x3a1010)),
                );
            }
            return face().child(dot);
        }
        let (fill, sign) = match (style.title_style == TitleStyle::Bar, self.hover) {
            (_, true) if close => (Some(p.danger), p.on_danger),
            (true, false) => (Some(p.secondary), p.on_secondary),
            (_, true) => (Some(p.secondary), p.on_secondary),
            (false, false) => (None, p.text),
        };
        let mut button = face().rounded(style.radius.min(BUTTON / 2.));
        if let Some(fill) = fill {
            button = button.background(fill);
        }
        button.child(if close {
            label("×").text_size(14.).text_color(sign)
        } else {
            div().size(8., 8.).border(1.5, sign)
        })
    }
}

/// The card header without its title, which leaves the theme's ornament.
struct Ornament(UicTheme);

impl View for Ornament {
    fn render(&mut self, cx: &mut Cx) -> Element {
        apply_theme(cx, self.0);
        cx.set_zoom(1.);
        ornate(|| card_header("", ""))
    }
}

/// Whether the theme's card header has an ornament that fits beside a window title.
fn has_ornament(theme: UicTheme) -> bool {
    match theme.style.material {
        Material::Fluent | Material::Bauhaus | Material::Zen | Material::Pixel => true,
        Material::Default => theme.style.title_style == TitleStyle::Stripe,
        _ => false,
    }
}

/// An image file as the plugin reads it: the size, then premultiplied BGRA rows of the part of
/// `rgba` inside `area` (left, top, width, height).
fn encode(rgba: &[u8], stride: usize, area: (usize, usize, usize, usize)) -> Vec<u8> {
    let (left, top, width, height) = area;
    let mut file = format!("{width} {height}\n").into_bytes();
    for y in top..top + height {
        let row = &rgba[(y * stride + left) * 4..][..width * 4];
        for pixel in row.as_chunks::<4>().0 {
            let a = u16::from(pixel[3]);
            let pre = |c: u8| ((u16::from(c) * a + 127) / 255) as u8;
            file.extend([pre(pixel[2]), pre(pixel[1]), pre(pixel[0]), pixel[3]]);
        }
    }
    file
}

/// The smallest area holding every pixel of `rgba` that shows.
fn visible(rgba: &[u8], stride: usize) -> Option<(usize, usize, usize, usize)> {
    let mut bounds: Option<(usize, usize, usize, usize)> = None;
    for (i, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
        if pixel[3] > 8 {
            let (x, y) = (i % stride, i / stride);
            let (l, t, r, b) = bounds.unwrap_or((x, y, x, y));
            bounds = Some((l.min(x), t.min(y), r.max(x), b.max(y)));
        }
    }
    bounds.map(|(l, t, r, b)| (l, t, r - l + 1, b - t + 1))
}

/// The plugin's style file.
fn style(theme: UicTheme) -> String {
    let p = theme.palette;
    let bar = theme.style.title_style == TitleStyle::Bar;
    let (fill, text, inactive) = if bar {
        (p.accent, p.on_accent, p.on_accent)
    } else {
        (p.surface, p.text, p.muted)
    };
    let hex = |color: Color| color.with_alpha(1.).to_hex();
    let align = if theme.style.title_style == TitleStyle::Center {
        "center"
    } else {
        "left"
    };
    let buttons = if theme.style.material == Material::Glass {
        "left"
    } else {
        "right"
    };
    format!(
        "height=30\nfill={}\ntext={}\ninactive_text={}\nfont=Sans\ntext_size=11\nalign={align}\nbuttons={buttons}\n",
        hex(fill),
        hex(text),
        hex(inactive),
    )
}

impl Appearance {
    /// The theme the title bars are drawn in; `None` when the owner turned them off.
    pub fn titlebar_theme(self) -> Option<UicTheme> {
        let preset = match self.titlebar {
            Titlebar::Theme => self.preset,
            Titlebar::Preset(preset) => preset,
            Titlebar::Off => return None,
        };
        Some(UicTheme::preset(preset, self.mode, self.seed))
    }

    /// Writes the title bar files into `~/.config/tessos/titlebar`. Needs a GPU to render with.
    pub fn write_titlebar(self, home: &Path) -> io::Result<()> {
        let Some(theme) = self.titlebar_theme() else {
            return Ok(());
        };
        let dir = home.join(".config/tessos/titlebar");
        std::fs::create_dir_all(&dir)?;
        let write = |name: &str, data: &[u8]| {
            g1::fs::write_atomic(dir.join(name), data).map_err(io::Error::other)
        };

        let mut renderer = ImageRenderer::new().map_err(io::Error::other)?;
        let mut draw = |view: &mut dyn View, size: Size| {
            let mut ui = Ui::new(theme.to_ui_theme());
            renderer
                .render(&mut ui, view, size, SCALE)
                .map_err(io::Error::other)
        };
        for (name, kind) in [("close", Kind::Close), ("maximize", Kind::Maximize)] {
            for (suffix, hover) in [("", false), ("-hover", true)] {
                let mut view = Button { theme, kind, hover };
                let image = draw(&mut view, Size::new(BUTTON, BUTTON))?;
                let (width, height) = (image.width() as usize, image.height() as usize);
                let file = encode(image.pixels(), width, (0, 0, width, height));
                write(&format!("{name}{suffix}"), &file)?;
            }
        }

        let mut ornament = None;
        if has_ornament(theme) {
            let image = draw(&mut Ornament(theme), Size::new(56., 48.))?;
            let width = image.width() as usize;
            ornament =
                visible(image.pixels(), width).map(|area| encode(image.pixels(), width, area));
        }
        match ornament {
            Some(file) => write("ornament", &file)?,
            None => match std::fs::remove_file(dir.join("ornament")) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            },
        }
        write("style", style(theme).as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::uic::{Mode, ThemePreset};

    #[test]
    fn images_are_trimmed_and_premultiplied() {
        // Two by two, only the bottom right pixel shows: half transparent white-red.
        let mut rgba = vec![0; 16];
        rgba[12..].copy_from_slice(&[255, 100, 0, 128]);
        let area = visible(&rgba, 2).expect("a pixel");
        assert_eq!(area, (1, 1, 1, 1));
        assert_eq!(encode(&rgba, 2, area), b"1 1\n\x00\x32\x80\x80");
        assert_eq!(visible(&[0; 16], 2), None);
    }

    #[test]
    fn the_style_follows_the_chosen_theme() {
        let look = Appearance {
            titlebar: Titlebar::Preset(ThemePreset::Glass),
            ..Default::default()
        };
        assert!(style(look.titlebar_theme().expect("on")).contains("buttons=left"));
        let off = Appearance {
            titlebar: Titlebar::Off,
            ..look
        };
        assert!(off.titlebar_theme().is_none());
    }

    #[test]
    fn every_theme_renders() {
        // Machines without a GPU have nothing to render with.
        if ImageRenderer::new().is_err() {
            return;
        }
        let home = std::env::temp_dir().join(format!("tess-ui-titlebar-{}", std::process::id()));
        for preset in ThemePreset::ALL {
            let look = Appearance {
                preset,
                mode: Mode::Dark,
                ..Default::default()
            };
            look.write_titlebar(&home).expect("render");
            let dir = home.join(".config/tessos/titlebar");
            let close = std::fs::read(dir.join("close")).expect("close button");
            assert!(close.starts_with(b"36 36\n"));
            assert_eq!(close.len(), 6 + 36 * 36 * 4);
            // Something shows in the button.
            assert!(
                close[6..]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| pixel[3] > 0)
            );
            let theme = look.titlebar_theme().expect("on");
            assert_eq!(
                dir.join("ornament").exists(),
                has_ornament(theme),
                "{preset:?}"
            );
        }
        std::fs::remove_dir_all(home).expect("remove scratch home");
    }
}
