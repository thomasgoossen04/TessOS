//! What is behind a box: `background` and its longhands, with images and gradients in layers.

use std::rc::Rc;

use g1_ui::{Color, Point};

use crate::css::value::{self, Length, Units, length, urls};
use crate::css::{Sheet, color, declarations, split_top, words};
use crate::html::{Dom, NodeId};

use super::apply::size;
use super::hints::hints;
use super::{Size, Style};

/// The images behind a box, the first one on top. Each list is started over when it has fewer
/// entries than there are images.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Backdrop {
    pub(crate) images: Vec<BackgroundImage>,
    /// Where the first tile is, with parts of the room it has.
    pub(crate) places: Vec<(Length, Length)>,
    pub(crate) sizes: Vec<BackgroundSize>,
    /// Whether the tiles go on across and down.
    pub(crate) repeats: Vec<(bool, bool)>,
    pub(crate) origins: Vec<Edge>,
    pub(crate) clips: Vec<Edge>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum BackgroundImage {
    None,
    /// By its address, as the page asked for it.
    Picture(Rc<str>),
    Gradient(Rc<Gradient>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum BackgroundSize {
    Cover,
    Contain,
    Sides(Size, Size),
}

/// An outline of a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    Border,
    Padding,
    Content,
    Text,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Gradient {
    pub(crate) shape: GradientShape,
    pub(crate) stops: Vec<(Length, Color)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum GradientShape {
    /// Degrees clockwise from up, the direction it runs in.
    Linear(f32),
    /// From its center to the farthest corner.
    Radial {
        circle: bool,
        center: (Length, Length),
    },
}

const HALF: Length = Length { px: 0.0, part: 0.5 };

impl Backdrop {
    pub(crate) fn shows(&self) -> bool {
        self.images.iter().any(|i| *i != BackgroundImage::None)
    }
}

/// The entry of `list` for layer `index`.
pub(crate) fn of_layer<T: Copy>(list: &[T], index: usize, missing: T) -> T {
    match list.len() {
        0 => missing,
        count => list[index % count],
    }
}

impl Gradient {
    /// Its stops as parts of `length` pixels, none before the one ahead of it.
    pub(crate) fn places(&self, length: f32) -> Vec<(f32, Color)> {
        let mut least = f32::MIN;
        let stops = self.stops.iter().map(|&(at, color)| {
            least = least.max(at.part + at.px / length.max(1e-3));
            (least, color)
        });
        stops.collect()
    }

    /// Where a linear one starts and ends in a box of this size.
    pub(crate) fn line(angle: f32, (w, h): (f32, f32)) -> (Point, Point) {
        let (sin, cos) = angle.to_radians().sin_cos();
        let half = ((w * sin).abs() + (h * cos).abs()) / 2.0;
        let (x, y) = (sin * half, -cos * half);
        (
            Point::new(w / 2.0 - x, h / 2.0 - y),
            Point::new(w / 2.0 + x, h / 2.0 + y),
        )
    }
}

impl Style {
    /// `background-clip: text` with transparent text shows the background through the letters;
    /// here they take a color of it.
    pub(super) fn show_text_in_its_backdrop(&mut self) {
        if !self.backdrop.clips.contains(&Edge::Text) {
            return;
        }
        let first = self.backdrop.images.iter().find_map(|image| match image {
            BackgroundImage::Gradient(gradient) => gradient.stops.first().map(|s| s.1),
            _ => None,
        });
        if self.color.a == 0.0 {
            let color = first.unwrap_or(self.background);
            self.color = if color.a > 0.0 { color } else { Color::BLACK };
        }
        self.background = Color::TRANSPARENT;
        self.backdrop = Rc::default();
    }
}

pub(super) fn background(style: &mut Style, name: &str, value: &str, units: &Units) -> Option<()> {
    let current = style.color;
    let lower = value.to_ascii_lowercase();
    if name == "background-color" {
        style.background = color::parse(&lower, current)?;
        return Some(());
    }
    if name == "background" {
        let mut backdrop = Backdrop::default();
        style.background = Color::TRANSPARENT;
        for layer in split_top(value, ',') {
            if let Some(color) = add_layer(&mut backdrop, layer, current, units) {
                style.background = color;
            }
        }
        style.backdrop = Rc::new(backdrop);
        return Some(());
    }
    let parts = split_top(value, ',');
    let lower = split_top(&lower, ',');
    let backdrop = Rc::make_mut(&mut style.backdrop);
    match name {
        "background-image" => {
            let images = parts.iter().map(|p| image(p, current, units));
            backdrop.images = images.map(|i| i.unwrap_or(BackgroundImage::None)).collect();
        }
        "background-position" => backdrop.places = all(&lower, |p| place(&words(p), units))?,
        "background-position-x" => {
            let x = place(&words(lower.first()?), units)?.0;
            backdrop.places = vec![(x, of_layer(&backdrop.places, 0, START).1)];
        }
        "background-position-y" => {
            let y = match *lower.first()? {
                "top" => Length::ZERO,
                "bottom" => Length { px: 0.0, part: 1.0 },
                other => place(&[other], units)?.0,
            };
            backdrop.places = vec![(of_layer(&backdrop.places, 0, START).0, y)];
        }
        "background-size" => backdrop.sizes = all(&lower, |p| sides(&words(p), units))?,
        "background-repeat" => backdrop.repeats = all(&lower, |p| repeat(&words(p)))?,
        "background-origin" => backdrop.origins = all(&lower, edge)?,
        "background-clip" => backdrop.clips = all(&lower, edge)?,
        _ => {}
    }
    Some(())
}

pub(crate) const START: (Length, Length) = (Length::ZERO, Length::ZERO);

fn all<T>(parts: &[&str], read: impl Fn(&str) -> Option<T>) -> Option<Vec<T>> {
    parts.iter().map(|part| read(part)).collect()
}

/// Adds one layer of the shorthand, and returns its color if it has one.
fn add_layer(to: &mut Backdrop, layer: &str, current: Color, units: &Units) -> Option<Color> {
    let (mut picture, mut color) = (BackgroundImage::None, None);
    let (mut at, mut repeats, mut edges) = (Vec::new(), Vec::new(), Vec::new());
    let halves = split_top(layer, '/');
    let lower = layer.to_ascii_lowercase();
    let lower_halves = split_top(&lower, '/');
    let mut after: Vec<&str> = Vec::new();
    for (i, (half, lower)) in halves.iter().zip(&lower_halves).enumerate() {
        for (part, lower) in words(half).into_iter().zip(words(lower)) {
            let is_size = matches!(lower, "auto" | "cover" | "contain");
            if repeat(&[lower]).is_some() {
                repeats.push(lower);
            } else if let Some(edge) = edge(lower) {
                edges.push(edge);
            } else if is_size || length(lower, units).is_some() {
                let list = if i == 0 { &mut at } else { &mut after };
                list.push(lower);
            } else if place(&[lower], units).is_some() {
                at.push(lower);
            } else if let Some(found) = image(part, current, units) {
                picture = found;
            } else if let Some(found) = color::parse(lower, current) {
                color = Some(found);
            }
        }
    }
    to.images.push(picture);
    to.places.push(place(&at, units).unwrap_or(START));
    let auto = BackgroundSize::Sides(Size::Auto, Size::Auto);
    to.sizes.push(sides(&after, units).unwrap_or(auto));
    to.repeats.push(repeat(&repeats).unwrap_or((true, true)));
    to.origins
        .push(edges.first().copied().unwrap_or(Edge::Padding));
    to.clips.push(edges.last().copied().unwrap_or(Edge::Border));
    color
}

fn edge(word: &str) -> Option<Edge> {
    Some(match word {
        "border-box" => Edge::Border,
        "padding-box" => Edge::Padding,
        "content-box" => Edge::Content,
        "text" => Edge::Text,
        _ => return None,
    })
}

fn repeat(words: &[&str]) -> Option<(bool, bool)> {
    let one = |word: &str| match word {
        "repeat" | "round" | "space" => Some(true),
        "no-repeat" => Some(false),
        _ => None,
    };
    match words {
        ["repeat-x"] => Some((true, false)),
        ["repeat-y"] => Some((false, true)),
        [both] => one(both).map(|r| (r, r)),
        [x, y] => Some((one(x)?, one(y)?)),
        _ => None,
    }
}

fn sides(words: &[&str], units: &Units) -> Option<BackgroundSize> {
    match words {
        ["cover"] => Some(BackgroundSize::Cover),
        ["contain"] => Some(BackgroundSize::Contain),
        [w] => Some(BackgroundSize::Sides(size(w, units)?, Size::Auto)),
        [w, h] => Some(BackgroundSize::Sides(size(w, units)?, size(h, units)?)),
        _ => None,
    }
}

/// A position: words for edges, each perhaps with a distance from it, or two lengths.
fn place(words: &[&str], units: &Units) -> Option<(Length, Length)> {
    let part = |part: f32| Length { px: 0.0, part };
    let (mut x, mut y): (Option<Length>, Option<Length>) = (None, None);
    let mut centered = false;
    let mut i = 0;
    if words.is_empty() || words.len() > 4 {
        return None;
    }
    while let Some(&word) = words.get(i) {
        i += 1;
        let (across, far) = match word {
            "left" => (true, false),
            "right" => (true, true),
            "top" => (false, false),
            "bottom" => (false, true),
            "center" => {
                if x.is_none() {
                    (x, centered) = (Some(HALF), true);
                } else {
                    y = Some(HALF);
                }
                continue;
            }
            other => {
                let length = length(other, units)?;
                if x.is_none() {
                    x = Some(length);
                } else {
                    y = Some(length);
                }
                continue;
            }
        };
        let mut at = part(if far { 1.0 } else { 0.0 });
        if words.len() > 2
            && let Some(by) = words.get(i).and_then(|w| length(w, units))
        {
            i += 1;
            let sign = if far { -1.0 } else { 1.0 };
            at = Length {
                px: by.px * sign,
                part: at.part + by.part * sign,
            };
        }
        if !across {
            y = Some(at);
        } else if centered {
            (x, y) = (Some(at), Some(HALF));
        } else {
            x = Some(at);
        }
    }
    Some((x.unwrap_or(HALF), y.unwrap_or(HALF)))
}

fn image(text: &str, current: Color, units: &Units) -> Option<BackgroundImage> {
    let (function, _) = text.split_once('(')?;
    let function = function.to_ascii_lowercase();
    if function == "url" {
        return Some(BackgroundImage::Picture(value::url(text).into()));
    }
    if function.ends_with("image-set") {
        let (_, first) = urls(text).into_iter().next()?;
        return Some(BackgroundImage::Picture(first.into()));
    }
    let gradient = gradient(&text.to_ascii_lowercase(), current, units)?;
    Some(BackgroundImage::Gradient(Rc::new(gradient)))
}

/// A `linear-gradient()` or `radial-gradient()`.
fn gradient(word: &str, current: Color, units: &Units) -> Option<Gradient> {
    let (function, inner) = word.split_once('(')?;
    let inner = inner.strip_suffix(')')?;
    let linear = function.ends_with("linear-gradient");
    if !linear && !function.ends_with("radial-gradient") {
        return None;
    }
    let mut parts = split_top(inner, ',');
    let mut shape = if linear {
        GradientShape::Linear(180.0)
    } else {
        GradientShape::Radial {
            circle: false,
            center: (HALF, HALF),
        }
    };
    let direction = *parts.first()?;
    if color::parse(words(direction).first()?, current).is_none() {
        shape = if linear {
            GradientShape::Linear(angle(direction)?)
        } else {
            let (kind, center) = match direction.split_once("at ") {
                Some((kind, center)) => (kind, place(&words(center), units)?),
                None => (direction, (HALF, HALF)),
            };
            GradientShape::Radial {
                circle: kind.contains("circle"),
                center,
            }
        };
        parts.remove(0);
    }
    let mut stops: Vec<(Option<Length>, Color)> = Vec::new();
    for part in &parts {
        let words = words(part);
        let Some(color) = words.first().and_then(|w| color::parse(w, current)) else {
            continue;
        };
        let place = |i: usize| words.get(i).and_then(|w| length(w, units));
        stops.push((place(1), color));
        if let Some(second) = place(2) {
            stops.push((Some(second), color));
        }
    }
    if stops.len() < 2 {
        return None;
    }
    let last = stops.len() - 1;
    stops[0].0 = stops[0].0.or(Some(Length::ZERO));
    stops[last].0 = stops[last].0.or(Some(Length { px: 0.0, part: 1.0 }));
    let mut out: Vec<(Length, Color)> = Vec::new();
    for (i, &(place, color)) in stops.iter().enumerate() {
        let place = place.unwrap_or_else(|| {
            let before = out.last().map_or(Length::ZERO, |s| s.0);
            let next = (i..=last).find_map(|j| Some((j, stops[j].0?)));
            next.map_or(before, |(j, at)| {
                let steps = (j - i + 1) as f32;
                Length {
                    px: before.px + (at.px - before.px) / steps,
                    part: before.part + (at.part - before.part) / steps,
                }
            })
        });
        out.push((place, color));
    }
    Some(Gradient { shape, stops: out })
}

fn angle(direction: &str) -> Option<f32> {
    if let Some(corner) = direction.strip_prefix("to ") {
        let (x, y) = corner
            .split(' ')
            .fold((0.0f32, 0.0f32), |(x, y), w| match w {
                "left" => (-1.0, y),
                "right" => (1.0, y),
                "top" => (x, 1.0),
                _ => (x, -1.0),
            });
        return Some(x.atan2(y).to_degrees());
    }
    let units = [
        ("deg", 1.0),
        ("grad", 0.9),
        ("rad", 57.295_78),
        ("turn", 360.0),
    ];
    units
        .iter()
        .find_map(|(unit, by)| Some(direction.strip_suffix(unit)?.parse::<f32>().ok()? * by))
}

/// The addresses of the background images in rules that apply to something on the page and in its
/// attributes. A variable may hold one too.
pub(crate) fn background_addresses(dom: &Dom, author: &Sheet, base: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |name: &str, value: &str| {
        if !name.contains("background") && !name.starts_with("--") {
            return;
        }
        for (_, url) in urls(value) {
            if !url.is_empty() && !url.starts_with('#') && !out.contains(&url) {
                out.push(url);
            }
        }
    };
    let ids = 0..dom.nodes.len() as NodeId;
    for rule in &author.rules {
        if rule.media.iter().any(|&m| author.media[m] == "print")
            || !rule.declarations.iter().any(|d| d.value.contains("url("))
        {
            continue;
        }
        let used = |id| rule.selectors.iter().any(|s| s.matches(dom, id));
        if ids.clone().any(used) {
            rule.declarations
                .iter()
                .for_each(|d| add(&d.name, &d.value));
        }
    }
    for id in ids {
        let Some(element) = dom.element(id) else {
            continue;
        };
        let style = element.attribute("style").filter(|s| s.contains("url("));
        for d in style.map_or(Vec::new(), |s| declarations(s, base)) {
            add(&d.name, &d.value);
        }
        if element.attribute("background").is_some() {
            for d in declarations(&hints(dom, id, element), base) {
                add(&d.name, &d.value);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNITS: Units = Units {
        em: 10.0,
        rem: 10.0,
        ch: 5.0,
        viewport: (100.0, 100.0),
    };

    #[test]
    fn reads_positions() {
        for (text, x, y) in [
            ("center", 50.0, 50.0),
            ("top", 50.0, 0.0),
            ("right", 100.0, 50.0),
            ("bottom left", 0.0, 100.0),
            ("center left", 0.0, 50.0),
            ("center top", 50.0, 0.0),
            ("10px", 10.0, 50.0),
            ("25% 1em", 25.0, 10.0),
            ("right 10px bottom 20%", 90.0, 80.0),
            ("right 10px center", 90.0, 50.0),
        ] {
            let found = place(&words(text), &UNITS).expect(text);
            assert_eq!((found.0.of(100.0), found.1.of(100.0)), (x, y), "{text}");
        }
        assert_eq!(place(&["nowhere"], &UNITS), None);
    }

    #[test]
    fn reads_the_shorthand() {
        let mut style = Style::default();
        let value = "url(A.png) no-repeat right/50% auto, #fff url('b c.png') center / cover fixed content-box";
        background(&mut style, "background", value, &UNITS);
        let backdrop = &style.backdrop;
        let picture = |url: &str| BackgroundImage::Picture(url.into());
        assert_eq!(backdrop.images, [picture("A.png"), picture("b c.png")]);
        assert_eq!(backdrop.repeats, [(false, false), (true, true)]);
        assert_eq!(backdrop.places[0].0.of(100.0), 100.0);
        assert_eq!(backdrop.sizes[1], BackgroundSize::Cover);
        assert_eq!(backdrop.clips, [Edge::Border, Edge::Content]);
        assert_eq!(style.background, Color::WHITE);
        background(&mut style, "background-size", "10px", &UNITS);
        assert_eq!(style.backdrop.sizes.len(), 1);
        background(&mut style, "background", "none", &UNITS);
        assert!(!style.backdrop.shows());
    }

    #[test]
    fn gradient_stops_can_be_in_pixels() {
        let text = "radial-gradient(circle at 5px 5px, red 1px, blue 1px, white)";
        let found = gradient(text, Color::BLACK, &UNITS).expect("a gradient");
        let places: Vec<f32> = found.places(10.0).iter().map(|s| s.0).collect();
        assert_eq!(places, [0.1, 0.1, 1.0]);
        assert!(matches!(
            found.shape,
            GradientShape::Radial { circle: true, .. }
        ));
    }
}
