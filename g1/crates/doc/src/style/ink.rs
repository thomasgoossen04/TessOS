//! The properties only SVG has.

use std::rc::Rc;

use g1_ui::Color;

use crate::css::value::{self, Length, Units, length, number};
use crate::css::{color, words};
use crate::svg::{Cap, Join};

use super::Style;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Fill {
    None,
    /// The color of the text.
    Current,
    Color(Color),
    /// The element with this `id`, or else the color.
    Url(String, Option<Color>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Anchor {
    Start,
    Middle,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Baseline {
    Alphabetic,
    Middle,
    Central,
    Hanging,
    Top,
    Bottom,
}

/// How shapes are filled and drawn, which what is in an element inherits.
#[derive(Clone, Debug)]
pub(crate) struct Ink {
    pub(crate) fill: Fill,
    pub(crate) fill_opacity: f32,
    pub(crate) even_odd: bool,
    pub(crate) clip_even_odd: bool,
    pub(crate) stroke: Fill,
    pub(crate) stroke_opacity: f32,
    pub(crate) width: Length,
    pub(crate) cap: Cap,
    pub(crate) join: Join,
    pub(crate) miter: f32,
    pub(crate) dashes: Vec<Length>,
    pub(crate) offset: Length,
    /// The `id`s of what is drawn at the start, the corners and the end of lines.
    pub(crate) markers: [Option<String>; 3],
    pub(crate) anchor: Anchor,
    pub(crate) baseline: Baseline,
}

impl Default for Ink {
    fn default() -> Ink {
        Ink {
            fill: Fill::Color(Color::BLACK),
            fill_opacity: 1.0,
            even_odd: false,
            clip_even_odd: false,
            stroke: Fill::None,
            stroke_opacity: 1.0,
            width: Length::px(1.0),
            cap: Cap::Butt,
            join: Join::Miter,
            miter: 4.0,
            dashes: Vec::new(),
            offset: Length::ZERO,
            markers: [None, None, None],
            anchor: Anchor::Start,
            baseline: Baseline::Alphabetic,
        }
    }
}

/// What is done to an element as a whole.
#[derive(Clone, Debug)]
pub(crate) struct Effects {
    pub(crate) transform: Option<String>,
    /// The `id`s of its `<clipPath>` and `<mask>`.
    pub(crate) clip: Option<String>,
    pub(crate) mask: Option<String>,
    pub(crate) stop: Fill,
    pub(crate) stop_opacity: f32,
}

impl Default for Effects {
    fn default() -> Effects {
        Effects {
            transform: None,
            clip: None,
            mask: None,
            stop: Fill::Color(Color::BLACK),
            stop_opacity: 1.0,
        }
    }
}

fn reference(value: &str) -> Option<String> {
    let first = words(value).first().copied()?;
    let start = first.get(..4)?;
    if !start.eq_ignore_ascii_case("url(") {
        return None;
    }
    value::url(first).strip_prefix('#').map(str::to_owned)
}

fn fill(value: &str, word: &str) -> Option<Fill> {
    if let Some(id) = reference(value) {
        let rest = words(word).get(1).copied().unwrap_or("none");
        return Some(Fill::Url(id, color::parse(rest, Color::BLACK)));
    }
    Some(match word {
        "none" | "context-fill" | "context-stroke" => Fill::None,
        "currentcolor" => Fill::Current,
        _ => Fill::Color(color::parse(word, Color::BLACK)?),
    })
}

fn opacity(word: &str, units: &Units) -> Option<f32> {
    let percent = word.strip_suffix('%').and_then(|p| p.parse::<f32>().ok());
    let value = percent.map(|p| p / 100.0).or_else(|| number(word, units))?;
    Some(value.clamp(0.0, 1.0))
}

/// Sets one of these properties; `None` when it is none of them or the value makes no sense.
pub(super) fn ink(
    style: &mut Style,
    name: &str,
    value: &str,
    word: &str,
    units: &Units,
) -> Option<()> {
    let side = |text: &str| match number(text, units) {
        Some(px) => Some(Length::px(px)),
        None => length(text, units),
    };
    match name {
        "transform" | "clip-path" | "mask" | "stop-color" | "stop-opacity" => {
            let effects = Rc::make_mut(&mut style.effects);
            match name {
                "transform" => {
                    effects.transform = (word != "none").then(|| value.to_owned());
                }
                "clip-path" => effects.clip = reference(value),
                "mask" => effects.mask = reference(value),
                "stop-color" => effects.stop = fill(value, word)?,
                _ => effects.stop_opacity = opacity(word, units)?,
            }
            return Some(());
        }
        "fill" | "stroke" | "text-anchor" | "dominant-baseline" | "clip-rule" => {}
        _ if ["fill-", "stroke-", "marker"]
            .iter()
            .any(|p| name.starts_with(p)) => {}
        _ => return None,
    }
    let ink = Rc::make_mut(&mut style.ink);
    match name {
        "fill" => ink.fill = fill(value, word)?,
        "stroke" => ink.stroke = fill(value, word)?,
        "fill-opacity" => ink.fill_opacity = opacity(word, units)?,
        "stroke-opacity" => ink.stroke_opacity = opacity(word, units)?,
        "fill-rule" => ink.even_odd = word == "evenodd",
        "clip-rule" => ink.clip_even_odd = word == "evenodd",
        "stroke-width" => ink.width = side(word)?,
        "stroke-linecap" => {
            ink.cap = match word {
                "round" => Cap::Round,
                "square" => Cap::Square,
                _ => Cap::Butt,
            }
        }
        "stroke-linejoin" => {
            ink.join = match word {
                "round" => Join::Round,
                "bevel" => Join::Bevel,
                _ => Join::Miter,
            }
        }
        "stroke-miterlimit" => ink.miter = number(word, units)?.max(1.0),
        "stroke-dasharray" => {
            let parts = word.split(|c: char| c == ',' || c.is_ascii_whitespace());
            let parts = parts.filter(|p| !p.is_empty() && *p != "none");
            ink.dashes = parts.map(side).collect::<Option<_>>()?;
        }
        "stroke-dashoffset" => ink.offset = side(word)?,
        "marker" => ink.markers = [(); 3].map(|()| reference(value)),
        "marker-start" => ink.markers[0] = reference(value),
        "marker-mid" => ink.markers[1] = reference(value),
        "marker-end" => ink.markers[2] = reference(value),
        "text-anchor" => {
            ink.anchor = match word {
                "middle" => Anchor::Middle,
                "end" => Anchor::End,
                _ => Anchor::Start,
            }
        }
        "dominant-baseline" => {
            ink.baseline = match word {
                "middle" => Baseline::Middle,
                "central" | "mathematical" => Baseline::Central,
                "hanging" => Baseline::Hanging,
                "text-before-edge" | "text-top" => Baseline::Top,
                "text-after-edge" | "ideographic" | "text-bottom" => Baseline::Bottom,
                _ => Baseline::Alphabetic,
            }
        }
        _ => return None,
    }
    Some(())
}
