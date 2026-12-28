//! The title bars of floating windows, in the look that `tess-ui` writes to
//! `~/.config/tessos/titlebar/`, the same files the Hyprland plugin `tess-titlebars` reads.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use g1::ui::Font;
use smithay::backend::renderer::gles::GlesTexture;

use crate::config::parse_color;
use crate::desk::Rect;
use crate::paint::{Clip, Part, What};
use crate::render::{Canvas, Gfx, Look, mark};
use crate::text::{self, Text};

const BUTTON: i32 = 18;
const GAP: i32 = 8;
const PADDING: i32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Button {
    Close,
    Maximize,
    Minimize,
}

impl Button {
    const ALL: [Button; 3] = [Button::Close, Button::Maximize, Button::Minimize];

    fn file(self, hover: bool) -> &'static str {
        match (self, hover) {
            (Button::Close, false) => "close",
            (Button::Close, true) => "close-hover",
            (Button::Maximize, false) => "maximize",
            (Button::Maximize, true) => "maximize-hover",
            (Button::Minimize, false) => "minimize",
            (Button::Minimize, true) => "minimize-hover",
        }
    }
}

/// What the file `style` says. Colors are premultiplied.
#[derive(Debug, Clone, PartialEq)]
struct Style {
    height: i32,
    fill: [f32; 4],
    text: [f32; 4],
    inactive: [f32; 4],
    font: String,
    /// Points.
    size: i32,
    weight: i32,
    italic: bool,
    center: bool,
    left: bool,
    blur: bool,
}

impl Default for Style {
    fn default() -> Style {
        let color = |hex: &str| parse_color(&hex.into()).unwrap_or_default();
        Style {
            height: 30,
            fill: color("#1c1c28"),
            text: color("#e8e4f0"),
            inactive: color("#c4c0d4"),
            font: "Sans".into(),
            size: 11,
            weight: 400,
            italic: false,
            center: false,
            left: false,
            blur: false,
        }
    }
}

fn parse(text: &str) -> Style {
    let mut style = Style::default();
    let number = |value: &str, old: i32, low: i32, high: i32| {
        value
            .trim()
            .parse::<i32>()
            .map_or(old, |n| n.clamp(low, high))
    };
    for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
        let color = |old: [f32; 4]| parse_color(&value.into()).unwrap_or(old);
        match key {
            "height" => style.height = number(value, style.height, 16, 96),
            "text_size" => style.size = number(value, style.size, 6, 48),
            "weight" => style.weight = number(value, style.weight, 100, 1000),
            "italic" => style.italic = value == "true",
            "fill" => style.fill = color(style.fill),
            "text" => style.text = color(style.text),
            "inactive_text" => style.inactive = color(style.inactive),
            "font" => style.font = value.into(),
            "align" => style.center = value == "center",
            "buttons" => style.left = value == "left",
            "blur" => style.blur = value == "true",
            _ => {}
        }
    }
    style
}

/// A picture and its size.
type Image = (GlesTexture, (i32, i32));

#[derive(Default)]
pub(crate) struct Titlebars {
    style: Style,
    font: Option<Font>,
    /// Monitors on which windows without focus have dark bars.
    dim: Vec<String>,
    images: BTreeMap<&'static str, Option<Image>>,
    /// Counts the times it was read, so that bars know when to change.
    version: u64,
}

/// The title bar of one window.
#[derive(Default)]
pub(crate) struct Bar {
    title: Option<(Title, Option<Image>)>,
    pub(crate) hover: Option<Button>,
    pub(crate) pressed: Option<Duration>,
}

#[derive(Debug, Clone, PartialEq)]
struct Title {
    text: String,
    color: [f32; 4],
    most: i32,
    scale: f64,
    version: u64,
}

fn folder() -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    home.join(".config/tessos/titlebar")
}

/// `width height\n` and then premultiplied BGRA rows, at twice the logical size.
fn read_image(file: &[u8]) -> Option<((i32, i32), &[u8])> {
    let end = file.iter().take(32).position(|c| *c == b'\n')?;
    let (w, h) = std::str::from_utf8(&file[..end]).ok()?.split_once(' ')?;
    let (w, h): (i32, i32) = (w.trim().parse().ok()?, h.trim().parse().ok()?);
    if !(1..=4096).contains(&w) || !(1..=512).contains(&h) {
        return None;
    }
    let pixels = file[end + 1..].get(..(w * h * 4) as usize)?;
    let shows = pixels.chunks(4).any(|pixel| pixel[3] != 0);
    shows.then_some(((w, h), pixels))
}

impl Titlebars {
    pub(crate) fn height(&self) -> i32 {
        self.style.height
    }

    pub(crate) fn blurs(&self) -> bool {
        self.style.blur && self.style.fill[3] < 1.
    }

    pub(crate) fn load(&mut self) {
        let read = |name: &str| std::fs::read_to_string(folder().join(name)).unwrap_or_default();
        self.style = parse(&read("style"));
        let lines = read("dim");
        self.dim = lines
            .lines()
            .filter(|l| !l.is_empty())
            .take(32)
            .map(Into::into)
            .collect();
        self.font = None;
        self.images.clear();
        self.version += 1;
    }

    fn image(&mut self, gfx: &mut Gfx, name: &'static str) -> Option<Image> {
        let load = || {
            let file = std::fs::read(folder().join(name)).ok()?;
            let (size, pixels) = read_image(&file)?;
            Some((gfx.image(pixels, size)?, size))
        };
        self.images.entry(name).or_insert_with(load).clone()
    }

    /// From the left top corner of a bar of this width.
    fn button_rect(&self, button: Button, width: i32) -> Rect {
        // Close is outermost on both sides; the other two change places.
        let at = match (button, self.style.left) {
            (Button::Close, _) => 0,
            (Button::Maximize, false) | (Button::Minimize, true) => 1,
            (Button::Minimize, false) | (Button::Maximize, true) => 2,
        };
        let offset = PADDING + at * (BUTTON + GAP);
        let x = if self.style.left {
            offset
        } else {
            width - offset - BUTTON
        };
        Rect::new(x, (self.style.height - BUTTON) / 2, BUTTON, BUTTON)
    }

    pub(crate) fn button_at(&self, width: i32, x: f64, y: f64) -> Option<Button> {
        Button::ALL.into_iter().find(|button| {
            let rect = self.button_rect(*button, width);
            let (left, right) = (rect.x - GAP / 2, rect.right() + GAP / 2);
            x >= left.into() && x < right.into() && y >= 0. && y < self.style.height.into()
        })
    }

    /// The bar as parts, the front first. `rect` is where it goes on the desktop.
    #[expect(
        clippy::too_many_arguments,
        reason = "all of it differs from window to window"
    )]
    pub(crate) fn parts(
        &mut self,
        gfx: &mut Gfx,
        canvas: &Canvas,
        look: &Look,
        bar: &mut Bar,
        rect: Rect,
        clip: Clip,
        title: &str,
        focused: bool,
    ) -> Vec<Part> {
        let light = if !focused && self.dim.contains(&canvas.name) {
            0.4
        } else {
            1.
        };
        let mut parts = Vec::new();
        let within = |r: Rect| Rect::new(rect.x + r.x, rect.y + r.y, r.w, r.h);
        for (at, button) in Button::ALL.into_iter().enumerate() {
            let hover = bar.hover == Some(button);
            let own = self.button_rect(button, rect.w);
            let picture = if hover {
                self.image(gfx, button.file(true))
            } else {
                None
            };
            let picture = picture.or_else(|| self.image(gfx, button.file(false)));
            let which = mark::BUTTON + at as u8;
            if let Some((texture, _)) = picture {
                let what = What::Image(texture);
                parts.push(gfx.part(look, which, hover, canvas.px(within(own)), light, what));
            } else {
                // A line in the color of the text says minimize; the others are rarely missing.
                let middle = own.y + own.h / 2;
                let line = Rect::new(own.x + 4, middle - 1, own.w - 8, 2);
                let color = self.style.text;
                let what = What::Fill(color);
                parts.push(gfx.part(look, which, hover, canvas.px(within(line)), light, what));
            }
        }
        let buttons = PADDING * 2 + 3 * BUTTON + 2 * GAP;
        let style = &self.style;
        let most = if style.center {
            rect.w - buttons * 2
        } else {
            rect.w - buttons - PADDING * 2
        };
        let key = Title {
            text: title.into(),
            color: if focused { style.text } else { style.inactive },
            most: most.max(0),
            scale: canvas.scale,
            version: self.version,
        };
        if bar.title.as_ref().is_none_or(|(old, _)| *old != key) {
            let font = *self
                .font
                .get_or_insert_with(|| text::font(&style.font, style.weight >= 550, style.italic));
            let look = Text {
                font,
                size: (f64::from(style.size) * 4. / 3. * canvas.scale) as f32,
                color: key.color,
                most: (f64::from(key.most) * canvas.scale) as f32,
            };
            let picture = text::line(&mut gfx.brush, title, &look);
            let made = picture.and_then(|p| Some((gfx.image(&p.pixels, (p.w, p.h))?, (p.w, p.h))));
            bar.title = Some((key.clone(), made));
        }
        let area = canvas.px(rect);
        if let Some((_, Some((texture, (w, h))))) = &bar.title {
            let left = if style.left { buttons } else { PADDING };
            let x = if style.center {
                area.loc.x + (area.size.w - w) / 2
            } else {
                area.loc.x + (f64::from(left) * canvas.scale).round() as i32
            };
            let y = area.loc.y + (area.size.h - h) / 2;
            let place = smithay::utils::Rectangle::new((x, y).into(), (*w, *h).into());
            let what = What::Image(texture.clone());
            let of = (title, key.color.map(f32::to_bits), self.version);
            parts.push(gfx.part(look, mark::TITLE, of, place, light, what));
        }
        if let Some((texture, _)) = self.image(gfx, "background") {
            let what = What::Image(texture);
            parts.push(gfx.part(look, mark::STRIP, self.version, area, light, what));
        }
        let what = What::Fill(self.style.fill);
        let of = self.style.fill.map(f32::to_bits);
        let mut fill = gfx.part(look, mark::BAR, of, area, 1., what);
        if light < 1. {
            // Darker, but as solid as before.
            let [r, g, b, a] = self.style.fill;
            fill.what = What::Fill([r * light, g * light, b * light, a]);
        }
        parts.push(fill);
        for part in &mut parts {
            part.clip = Some(clip);
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_and_images_are_read_with_care() {
        let style = parse("height=200\nfill=#ff000080\nbuttons=left\ntext_size=x\nnonsense\n");
        assert_eq!((style.height, style.left, style.size), (96, true, 11));
        assert!((style.fill[0] - 0.502).abs() < 0.001 && style.fill[3] < 1.);
        let mut file = b"2 1\n".to_vec();
        file.extend([0, 0, 0, 0, 9, 9, 9, 255]);
        assert_eq!(read_image(&file).map(|(size, _)| size), Some((2, 1)));
        assert!(read_image(&file[..8]).is_none());
        assert!(read_image(b"2 1\n\0\0\0\0\0\0\0\0").is_none());
        assert!(read_image(b"99999 1\n").is_none());
    }

    #[test]
    fn close_is_outermost_on_both_sides() {
        let mut bars = Titlebars::default();
        let order = |bars: &Titlebars| {
            let mut all = Button::ALL;
            all.sort_by_key(|b| bars.button_rect(*b, 300).x);
            all
        };
        use Button::{Close, Maximize, Minimize};
        assert_eq!(order(&bars), [Minimize, Maximize, Close]);
        assert_eq!(bars.button_at(300, 290. - 5., 10.), Some(Close));
        bars.style.left = true;
        assert_eq!(order(&bars), [Close, Minimize, Maximize]);
        assert_eq!(bars.button_at(300, 200., 10.), None);
    }
}
