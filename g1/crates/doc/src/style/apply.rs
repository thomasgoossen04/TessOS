//! One declaration at a time into a `Style`. A value that makes no sense changes nothing.

use std::borrow::Cow;
use std::rc::Rc;

use g1_ui::Color;

use crate::css::value::{Length, Units, length, number, unquote};
use crate::css::{color, split_top, words};

use super::background::background;
use super::ink::ink;
use super::{
    BOTTOM, Border, BoxShadow, Case, Decoration, Display, Flex, LEFT, Line, LineHeight, ListStyle,
    NO_BORDER, Overflow, Place, Position, RIGHT, Side, Size, Stroke, Style, TOP, TextAlign, Track,
    Tracks, VerticalAlign, WhiteSpace,
};

pub(crate) struct Context<'a> {
    pub(crate) parent: &'a Style,
    pub(crate) defaults: &'a Style,
    pub(crate) units: Units,
}

pub(crate) fn apply(style: &mut Style, name: &str, value: &str, context: &Context) {
    let name = &*plain_name(name);
    let word = value.trim().to_ascii_lowercase();
    let from = match word.as_str() {
        "inherit" => context.parent,
        "initial" => context.defaults,
        "unset" | "revert" | "revert-layer" if is_inherited(name) => context.parent,
        "unset" | "revert" | "revert-layer" => context.defaults,
        _ => {
            let _ = set(style, name, value.trim(), &word, context);
            return;
        }
    };
    copy(style, name, from);
}

/// The name this property is handled by: without a browser's prefix, and with left and right for
/// the start and end of a line.
fn plain_name(name: &str) -> Cow<'_, str> {
    let name = name
        .strip_prefix("-webkit-")
        .or_else(|| name.strip_prefix("-moz-"))
        .unwrap_or(name);
    if let Some((edge, side)) = name.split_once('-')
        && matches!(edge, "margin" | "padding")
        && matches!(side, "start" | "end")
    {
        let side = if side == "start" { "left" } else { "right" };
        return format!("{edge}-{side}").into();
    }
    if !name.contains("inline-") && !name.contains("block-") {
        return name.into();
    }
    name.replace("inline-start", "left")
        .replace("inline-end", "right")
        .replace("block-start", "top")
        .replace("block-end", "bottom")
        .into()
}

fn is_inherited(name: &str) -> bool {
    name.starts_with("font")
        || name.starts_with("list-style")
        || matches!(
            name,
            "color"
                | "line-height"
                | "text-align"
                | "text-indent"
                | "text-transform"
                | "white-space"
                | "letter-spacing"
                | "visibility"
                | "border-collapse"
                | "border-spacing"
                | "overflow-wrap"
                | "word-break"
                | "word-wrap"
        )
}

/// Takes over the value of property `name` from another style.
fn copy(style: &mut Style, name: &str, from: &Style) {
    match name {
        "color" => style.color = from.color,
        "font-family" => style.families = from.families.clone(),
        "font-size" => (style.font_size, style.size_set) = (from.font_size, from.size_set),
        "font-weight" => style.weight = from.weight,
        "font-style" => style.italic = from.italic,
        "font" => {
            for part in [
                "font-family",
                "font-size",
                "font-weight",
                "font-style",
                "line-height",
            ] {
                copy(style, part, from);
            }
        }
        "line-height" => style.line_height = from.line_height,
        "text-align" => (style.align, style.align_blocks) = (from.align, from.align_blocks),
        "text-indent" => style.indent = from.indent,
        "text-transform" => style.case = from.case,
        "text-decoration" | "text-decoration-line" => style.decoration = from.decoration,
        "white-space" => style.white_space = from.white_space,
        "letter-spacing" => style.letter_spacing = from.letter_spacing,
        "visibility" => style.visible = from.visible,
        "vertical-align" => style.vertical = from.vertical,
        "list-style" | "list-style-type" => style.list = from.list,
        "border-collapse" => style.collapse_borders = from.collapse_borders,
        "border-spacing" => style.border_spacing = from.border_spacing,
        "overflow-wrap" | "word-break" | "word-wrap" => {
            (style.break_words, style.narrow_words) = (from.break_words, from.narrow_words);
        }
        "background" | "background-color" | "background-image" => {
            style.backdrop = from.backdrop.clone();
            style.background = from.background;
        }
        "display" => {
            (style.display, style.inline) = (from.display, from.inline);
            style.list_item = from.list_item;
        }
        "position" => style.position = from.position,
        "float" => style.float = from.float,
        "margin" => style.margin = from.margin,
        "padding" => style.padding = from.padding,
        "border" => style.border = from.border,
        "border-color" => {
            for (own, other) in style.border.iter_mut().zip(&from.border) {
                own.color = other.color.or(Some(from.color));
            }
        }
        "border-radius" => style.radius = from.radius,
        "box-shadow" => style.shadows = from.shadows.clone(),
        "box-sizing" => style.border_box = from.border_box,
        "width" => style.width = from.width,
        "height" => style.height = from.height,
        "min-width" => style.min_width = from.min_width,
        "max-width" => style.max_width = from.max_width,
        "min-height" => style.min_height = from.min_height,
        "max-height" => style.max_height = from.max_height,
        "overflow" => style.overflow = from.overflow,
        "opacity" => style.opacity = from.opacity,
        _ => {}
    }
}

fn side(name: &str) -> Option<usize> {
    match name {
        "top" | "block-start" => Some(TOP),
        "right" | "inline-end" => Some(RIGHT),
        "bottom" | "block-end" => Some(BOTTOM),
        "left" | "inline-start" => Some(LEFT),
        _ => None,
    }
}

/// One to four values for the sides in CSS's order.
fn sides<T: Copy>(value: &str, parse: impl Fn(&str) -> Option<T>) -> Option<[T; 4]> {
    let values: Vec<T> = words(value).into_iter().map(parse).collect::<Option<_>>()?;
    Some(match values.as_slice() {
        [all] => [*all; 4],
        [y, x] => [*y, *x, *y, *x],
        [top, x, bottom] => [*top, *x, *bottom, *x],
        [top, right, bottom, left] => [*top, *right, *bottom, *left],
        _ => return None,
    })
}

pub(super) fn size(text: &str, units: &Units) -> Option<Size> {
    Some(match text {
        "auto" | "none" | "normal" | "content" => Size::Auto,
        "min-content" => Size::MinContent,
        "max-content" => Size::MaxContent,
        "fit-content" | "-moz-fit-content" => Size::FitContent,
        "-webkit-fill-available" | "stretch" => Size::Fixed(Length { px: 0.0, part: 1.0 }),
        _ => Size::Fixed(length(text, units)?),
    })
}

/// Sets `name`; `None` when the value is not one it takes.
fn set(style: &mut Style, name: &str, value: &str, word: &str, context: &Context) -> Option<()> {
    let units = &context.units;
    let len = |text: &str| length(text, units);
    match name {
        "color" => style.color = color::parse(word, context.parent.color)?,
        "display" => display(style, word)?,
        "position" => {
            style.position = match word {
                "static" => Position::Static,
                "relative" | "sticky" | "-webkit-sticky" => Position::Relative,
                "absolute" => Position::Absolute,
                "fixed" => Position::Fixed,
                _ => return None,
            };
            if word.ends_with("sticky") {
                style.position = Position::Static;
            }
        }
        "float" => {
            style.float = match word {
                "left" | "inline-start" => Side::Left,
                "right" | "inline-end" => Side::Right,
                "none" => Side::None,
                _ => return None,
            }
        }
        "clear" => {
            style.clear = match word {
                "left" | "inline-start" => Side::Left,
                "right" | "inline-end" => Side::Right,
                "both" => Side::Both,
                "none" => Side::None,
                _ => return None,
            }
        }
        "width" | "inline-size" => style.width = size(word, units)?,
        "height" | "block-size" => style.height = size(word, units)?,
        "min-width" | "min-inline-size" => style.min_width = size(word, units)?,
        "max-width" | "max-inline-size" => style.max_width = size(word, units)?,
        "min-height" | "min-block-size" => style.min_height = size(word, units)?,
        "max-height" | "max-block-size" => style.max_height = size(word, units)?,
        "box-sizing" => style.border_box = word == "border-box",
        "aspect-ratio" => {
            let numbers: Vec<f32> = word
                .split(['/', ' '])
                .filter_map(|n| n.trim().parse().ok())
                .collect();
            style.ratio = match numbers.as_slice() {
                [w] => Some(*w),
                [w, h] => Some(w / h),
                _ => None,
            }
            .filter(|r| r.is_finite() && *r > 0.0);
        }
        "opacity" => {
            let percent = word.strip_suffix('%').and_then(|p| p.parse::<f32>().ok());
            let opacity = percent.map(|p| p / 100.0).or_else(|| number(word, units))?;
            style.opacity = opacity.clamp(0.0, 1.0);
        }
        "visibility" => style.visible = word == "visible",
        "overflow" => {
            let values: Vec<Overflow> = words(word).into_iter().filter_map(overflow).collect();
            let &first = values.first()?;
            style.overflow = (first, values.get(1).copied().unwrap_or(first));
        }
        "overflow-x" => style.overflow.0 = overflow(word)?,
        "overflow-y" => style.overflow.1 = overflow(word)?,
        "vertical-align" => {
            style.vertical = match word {
                "baseline" => VerticalAlign::Baseline,
                "top" | "text-top" => VerticalAlign::Top,
                "middle" | "center" | "absmiddle" => VerticalAlign::Middle,
                "bottom" | "text-bottom" => VerticalAlign::Bottom,
                "sub" => VerticalAlign::Shift(-0.2 * context.parent.font_size),
                "super" => VerticalAlign::Shift(0.35 * context.parent.font_size),
                _ => VerticalAlign::Shift(len(word)?.of(style.font_size * 1.2)),
            }
        }
        "content" => {
            style.content = match word {
                "none" | "normal" => None,
                _ => Some(generated(value)),
            }
        }
        _ if name.starts_with("margin") => {
            let values = |text: &str| sides(text, |v| size(v, units));
            each_side(&mut style.margin, name, "margin", word, values)?;
        }
        _ if name.starts_with("padding") => {
            let values = |text: &str| {
                sides(text, |v| {
                    len(v).map(|l| Length {
                        px: l.px.max(0.0),
                        part: l.part.max(0.0),
                    })
                })
            };
            each_side(&mut style.padding, name, "padding", word, values)?;
        }
        "top" | "right" | "bottom" | "left" => style.inset[side(name)?] = size(word, units)?,
        _ if name.starts_with("inset") => {
            let values = |text: &str| sides(text, |v| size(v, units));
            each_side(&mut style.inset, name, "inset", word, values)?;
        }
        _ if name.starts_with("border") => border(style, name, word, context)?,
        _ if name.starts_with("background") => background(style, name, value, units)?,
        "box-shadow" => style.shadows = shadows(word, style.color, units)?,
        "outline" => {}
        _ if name.starts_with("list-style") => list_style(style, word),
        _ if name.starts_with("font") => font(style, name, value, word, context)?,
        "line-height" => style.line_height = line_height(word, style.font_size, units)?,
        _ => {
            return text(style, name, word, units)
                .or_else(|| flex(style, name, word, value, units))
                .or_else(|| ink(style, name, value, word, units));
        }
    }
    Some(())
}

fn text(style: &mut Style, name: &str, word: &str, units: &Units) -> Option<()> {
    match name {
        "text-align" => {
            style.align_blocks = word.starts_with("-webkit-") || word.starts_with("-moz-");
            style.align = match word {
                "left" | "start" | "-webkit-left" => TextAlign::Left,
                "center" | "-webkit-center" | "-moz-center" => TextAlign::Center,
                "right" | "end" | "-webkit-right" => TextAlign::Right,
                "justify" => TextAlign::Justify,
                _ => return None,
            };
        }
        "text-indent" => style.indent = length(word, units)?,
        "text-transform" => {
            style.case = match word {
                "uppercase" => Case::Upper,
                "lowercase" => Case::Lower,
                "capitalize" => Case::Capitalize,
                _ => Case::AsIs,
            }
        }
        "letter-spacing" => {
            style.letter_spacing = if word == "normal" {
                0.0
            } else {
                length(word, units)?.px
            }
        }
        "text-decoration" | "text-decoration-line" => {
            let mut none = false;
            let mut found = Decoration::default();
            for part in words(word) {
                match part {
                    "none" => none = true,
                    "underline" => found.underline = true,
                    "line-through" => found.strike = true,
                    "overline" => found.overline = true,
                    _ => {
                        if let Some(color) = color::parse(part, style.color) {
                            style.decoration_color = Some(color);
                        }
                    }
                }
            }
            if none || found != Decoration::default() {
                style.decoration = found;
            }
        }
        "text-decoration-color" => {
            style.decoration_color = Some(color::parse(word, style.color)?);
        }
        "white-space" => {
            let (collapse, keep_lines, wrap) = match word {
                "normal" => (true, false, true),
                "nowrap" => (true, false, false),
                "pre" => (false, true, false),
                "pre-wrap" | "break-spaces" => (false, true, true),
                "pre-line" => (true, true, true),
                _ => return None,
            };
            style.white_space = WhiteSpace {
                collapse,
                keep_lines,
                wrap,
            };
        }
        "text-wrap" | "text-wrap-mode" => style.white_space.wrap = word != "nowrap",
        "overflow-wrap" | "word-wrap" => {
            style.break_words = matches!(word, "break-word" | "anywhere");
            style.narrow_words = word == "anywhere";
        }
        "word-break" => {
            style.break_words = matches!(word, "break-all" | "break-word");
            style.narrow_words = style.break_words;
        }
        "border-collapse" => style.collapse_borders = word == "collapse",
        "border-spacing" => {
            let values: Vec<f32> = words(word)
                .into_iter()
                .filter_map(|v| length(v, units))
                .map(|l| l.px.max(0.0))
                .collect();
            let &x = values.first()?;
            style.border_spacing = (x, values.get(1).copied().unwrap_or(x));
        }
        _ => return None,
    }
    Some(())
}

fn each_side<T: Copy>(
    sides: &mut [T; 4],
    name: &str,
    base: &str,
    word: &str,
    values: impl Fn(&str) -> Option<[T; 4]>,
) -> Option<()> {
    let found = values(word)?;
    match name.strip_prefix(base)?.trim_start_matches('-') {
        "" => *sides = found,
        "inline" => (sides[LEFT], sides[RIGHT]) = (found[TOP], found[RIGHT]),
        "block" => (sides[TOP], sides[BOTTOM]) = (found[TOP], found[RIGHT]),
        name => sides[side(name)?] = found[TOP],
    }
    Some(())
}

fn display(style: &mut Style, word: &str) -> Option<()> {
    let mut inline = false;
    style.list_item = false;
    let display = match word {
        "none" => Display::None,
        "contents" => Display::Contents,
        "inline" | "ruby" | "ruby-text" => {
            inline = true;
            Display::Inline
        }
        "block" => Display::Flow,
        "list-item" => {
            style.list_item = true;
            Display::Flow
        }
        "flow-root" => Display::FlowRoot,
        "inline-block" => {
            inline = true;
            Display::FlowRoot
        }
        "flex" | "-webkit-box" | "-webkit-flex" => Display::Flex,
        "inline-flex" | "-webkit-inline-flex" | "-webkit-inline-box" => {
            inline = true;
            Display::Flex
        }
        "grid" => Display::Grid,
        "inline-grid" => {
            inline = true;
            Display::Grid
        }
        "table" => Display::Table,
        "inline-table" => {
            inline = true;
            Display::Table
        }
        "table-row-group" => Display::RowGroup,
        "table-header-group" => Display::HeadGroup,
        "table-footer-group" => Display::FootGroup,
        "table-row" => Display::Row,
        "table-cell" => Display::Cell,
        "table-caption" => Display::Caption,
        "table-column" | "table-column-group" => Display::None,
        _ => return None,
    };
    (style.display, style.inline) = (display, inline);
    Some(())
}

fn overflow(word: &str) -> Option<Overflow> {
    Some(match word {
        "visible" => Overflow::Visible,
        "hidden" | "clip" => Overflow::Clip,
        "auto" | "scroll" | "overlay" => Overflow::Scroll,
        _ => return None,
    })
}

/// The strings of a `content` value, one after another. Counters and images have no text.
fn generated(value: &str) -> String {
    words(value)
        .into_iter()
        .filter(|part| part.starts_with(['"', '\'']))
        .map(unquote)
        .collect()
}

fn border_width(word: &str, units: &Units) -> Option<f32> {
    match word {
        "thin" => Some(1.0),
        "medium" => Some(3.0),
        "thick" => Some(5.0),
        _ => Some(length(word, units)?.px.max(0.0)),
    }
}

/// The outer `None` when the word is no border style, the inner when it draws nothing.
fn stroke(word: &str) -> Option<Option<Stroke>> {
    Some(match word {
        "none" | "hidden" => None,
        "solid" | "inset" | "outset" | "groove" | "ridge" => Some(Stroke::Solid),
        "dashed" => Some(Stroke::Dashed),
        "dotted" => Some(Stroke::Dotted),
        "double" => Some(Stroke::Double),
        _ => return None,
    })
}

fn border(style: &mut Style, name: &str, word: &str, context: &Context) -> Option<()> {
    let units = &context.units;
    let current = style.color;
    if name == "border-collapse" || name == "border-spacing" {
        return text(style, name, word, units);
    }
    if name.ends_with("radius") {
        let radius = length(words(word.split('/').next()?).first()?, units)?;
        if name == "border-radius" {
            let all = words(word.split('/').next()?);
            let values = all.iter().filter_map(|w| length(w, units));
            style.radius = values.fold(Length::ZERO, |a, b| Length {
                px: a.px.max(b.px),
                part: a.part.max(b.part),
            });
        } else if style.radius == Length::ZERO {
            style.radius = radius;
        }
        return Some(());
    }
    let rest = name.strip_prefix("border")?.trim_start_matches('-');
    let (which, property): (Vec<usize>, &str) = match rest {
        "" | "width" | "style" | "color" => (vec![TOP, RIGHT, BOTTOM, LEFT], rest),
        _ => {
            let (place, property) = ["width", "style", "color"]
                .iter()
                .find_map(|p| Some((rest.strip_suffix(p)?.trim_end_matches('-'), *p)))
                .unwrap_or((rest, ""));
            let which = match place {
                "inline" => vec![LEFT, RIGHT],
                "block" => vec![TOP, BOTTOM],
                _ => vec![side(place)?],
            };
            (which, property)
        }
    };
    match property {
        "width" => {
            let widths = sides(word, |w| border_width(w, units))?;
            which
                .iter()
                .for_each(|&i| style.border[i].width = widths[i]);
        }
        "style" => {
            let strokes = sides(word, stroke)?;
            which
                .iter()
                .for_each(|&i| style.border[i].stroke = strokes[i]);
        }
        "color" => {
            let colors = sides(word, |w| color::parse(w, current))?;
            which
                .iter()
                .for_each(|&i| style.border[i].color = Some(colors[i]));
        }
        _ => {
            let mut border: Border = NO_BORDER;
            for part in words(word) {
                if let Some(stroke) = stroke(part) {
                    border.stroke = stroke;
                } else if let Some(width) = border_width(part, units) {
                    border.width = width;
                } else {
                    border.color = Some(color::parse(part, current)?);
                }
            }
            which.iter().for_each(|&i| style.border[i] = border);
        }
    }
    Some(())
}

fn shadows(word: &str, current: Color, units: &Units) -> Option<Rc<[BoxShadow]>> {
    if word == "none" {
        return Some(Rc::new([]));
    }
    let mut out = Vec::new();
    for layer in split_top(word, ',') {
        let (mut lengths, mut color, mut inset) = (Vec::new(), current, false);
        for part in words(layer) {
            if part == "inset" {
                inset = true;
            } else if let Some(length) = length(part, units) {
                lengths.push(length.px);
            } else {
                color = color::parse(part, current)?;
            }
        }
        let at = |i: usize| lengths.get(i).copied().unwrap_or(0.0);
        if lengths.len() < 2 {
            return None;
        }
        out.push(BoxShadow {
            x: at(0),
            y: at(1),
            blur: at(2).max(0.0),
            spread: at(3),
            color,
            inset,
        });
    }
    Some(out.into())
}

fn list_style(style: &mut Style, word: &str) {
    for part in words(word) {
        style.list = match part {
            "none" => ListStyle::None,
            "disc" => ListStyle::Disc,
            "circle" => ListStyle::Circle,
            "square" => ListStyle::Square,
            "decimal" => ListStyle::Decimal,
            "decimal-leading-zero" => ListStyle::DecimalZero,
            "lower-alpha" | "lower-latin" => ListStyle::Alpha { upper: false },
            "upper-alpha" | "upper-latin" => ListStyle::Alpha { upper: true },
            "lower-roman" => ListStyle::Roman { upper: false },
            "upper-roman" => ListStyle::Roman { upper: true },
            "inside" | "outside" => {
                style.list_inside = part == "inside";
                continue;
            }
            _ => continue,
        };
    }
}

fn line_height(word: &str, font_size: f32, units: &Units) -> Option<LineHeight> {
    if word == "normal" {
        return Some(LineHeight::Normal);
    }
    if let Some(times) = number(word, units) {
        return (times >= 0.0).then_some(LineHeight::Times(times));
    }
    Some(LineHeight::Px(length(word, units)?.of(font_size).max(0.0)))
}

/// A font size, and whether it goes back to one in pixels.
fn font_size(word: &str, context: &Context) -> Option<(f32, bool)> {
    let parent = context.parent.font_size;
    let size = match word {
        "xx-small" => 9.0,
        "x-small" => 10.0,
        "small" => 13.0,
        "medium" => 16.0,
        "large" => 18.0,
        "x-large" => 24.0,
        "xx-large" => 32.0,
        "xxx-large" => 48.0,
        "smaller" => parent / 1.2,
        "larger" => parent * 1.2,
        _ => length(word, &context.units)?.of(parent),
    };
    let set = match word {
        "smaller" | "larger" => context.parent.size_set,
        _ if word.ends_with('%') => context.parent.size_set,
        _ if word.ends_with("em") && !word.ends_with("rem") => context.parent.size_set,
        _ => word.starts_with(|c: char| !c.is_ascii_alphabetic()) || word.contains('('),
    };
    Some((size.clamp(0.0, 1000.0), set))
}

fn font_weight(word: &str, parent: u16) -> Option<u16> {
    Some(match word {
        "normal" => 400,
        "bold" => 700,
        "bolder" => match parent {
            0..350 => 400,
            350..600 => 700,
            _ => 900,
        },
        "lighter" => match parent {
            0..600 => 100,
            600..800 => 400,
            _ => 700,
        },
        _ => {
            let weight: f32 = word.parse().ok()?;
            (1.0..=1000.0).contains(&weight).then_some(weight as u16)?
        }
    })
}

fn font(style: &mut Style, name: &str, value: &str, word: &str, context: &Context) -> Option<()> {
    match name {
        "font-family" => style.families = word.into(),
        "font-size" => (style.font_size, style.size_set) = font_size(word, context)?,
        "font-weight" => style.weight = font_weight(word, context.parent.weight)?,
        "font-style" => style.italic = word.starts_with("italic") || word.starts_with("oblique"),
        "font" => {
            let (mut weight, mut italic, mut size) = (400, false, None);
            let mut rest = value.trim();
            while size.is_none() {
                let part = *words(rest).first()?;
                rest = rest[part.len()..].trim_start();
                let part = part.to_ascii_lowercase();
                let (first, height) = match part.split_once('/') {
                    Some((size, height)) => (size, Some(height)),
                    None => (part.as_str(), None),
                };
                if part == "italic" || part == "oblique" {
                    italic = true;
                } else if let Some(found) = font_weight(&part, context.parent.weight) {
                    weight = found;
                } else if let Some((found, set)) = font_size(first, context) {
                    size = Some(found);
                    style.size_set = set;
                    style.line_height = height
                        .and_then(|h| line_height(h, found, &context.units))
                        .unwrap_or(LineHeight::Normal);
                }
            }
            if rest.is_empty() {
                return None;
            }
            style.font_size = size?;
            (style.weight, style.italic) = (weight, italic);
            style.families = rest.to_ascii_lowercase().into();
        }
        _ => {}
    }
    Some(())
}

fn place(word: &str) -> Option<Place> {
    let word = words(word)
        .into_iter()
        .find(|w| !matches!(*w, "safe" | "unsafe" | "first"));
    Some(match word? {
        "auto" | "normal" => Place::Auto,
        "start" | "flex-start" | "left" | "self-start" => Place::Start,
        "center" => Place::Center,
        "end" | "flex-end" | "right" | "self-end" => Place::End,
        "stretch" => Place::Stretch,
        "baseline" => Place::Baseline,
        "space-between" => Place::Between,
        "space-around" => Place::Around,
        "space-evenly" => Place::Evenly,
        _ => return None,
    })
}

fn flex(style: &mut Style, name: &str, word: &str, value: &str, units: &Units) -> Option<()> {
    let len = |text: &str| match text {
        "normal" => Some(Length::ZERO),
        _ => length(text, units),
    };
    let mut flex: Flex = (*style.flex).clone();
    match name {
        "flex-direction" => {
            flex.column = word.starts_with("column");
            flex.reverse = word.ends_with("reverse");
        }
        "flex-wrap" => flex.wrap = word != "nowrap",
        "flex-flow" => {
            flex.column = word.contains("column");
            flex.reverse = word.contains("-reverse") && !word.contains("wrap-reverse");
            flex.wrap = word.contains("wrap") && !word.contains("nowrap");
        }
        "flex-grow" => flex.grow = number(word, units)?.max(0.0),
        "flex-shrink" => flex.shrink = number(word, units)?.max(0.0),
        "flex-basis" => flex.basis = size(word, units)?,
        "flex" => {
            (flex.grow, flex.shrink, flex.basis) = match word {
                "none" => (0.0, 0.0, Size::Auto),
                "auto" => (1.0, 1.0, Size::Auto),
                _ => {
                    let mut numbers = Vec::new();
                    let mut basis = Size::Fixed(Length::ZERO);
                    for part in words(word) {
                        match number(part, units) {
                            Some(n) if numbers.len() < 2 => numbers.push(n.max(0.0)),
                            _ => basis = size(part, units)?,
                        }
                    }
                    let at = |i: usize| numbers.get(i).copied().unwrap_or(1.0);
                    (at(0), at(1), basis)
                }
            }
        }
        "order" => flex.order = number(word, units)? as i32,
        "justify-content" => flex.justify = place(word)?,
        "align-items" => flex.align = place(word)?,
        "align-content" => flex.content = place(word)?,
        "justify-items" => flex.justify_items = place(word)?,
        "align-self" => flex.align_self = place(word)?,
        "justify-self" => flex.justify_self = place(word)?,
        "place-items" | "place-content" | "place-self" => {
            let parts = words(word);
            let first = place(parts.first()?)?;
            let second = parts.get(1).map_or(Some(first), |w| place(w))?;
            match name {
                "place-items" => (flex.align, flex.justify_items) = (first, second),
                "place-content" => (flex.content, flex.justify) = (first, second),
                _ => (flex.align_self, flex.justify_self) = (first, second),
            }
        }
        "gap" | "grid-gap" => {
            let parts = words(word);
            let row = len(parts.first()?)?;
            flex.gap = (parts.get(1).map_or(Some(row), |w| len(w))?, row);
        }
        "column-gap" | "grid-column-gap" => flex.gap.0 = len(word)?,
        "row-gap" | "grid-row-gap" => flex.gap.1 = len(word)?,
        "grid-template-columns" => flex.columns = tracks(word, units),
        "grid-template-rows" => flex.rows = tracks(word, units),
        "grid-template-areas" => flex.areas = areas(value),
        "grid-template" | "grid" if word.contains('/') => {
            let (rows, columns) = word.rsplit_once('/')?;
            flex.columns = tracks(columns, units);
            if rows.contains(['"', '\'']) {
                flex.areas = areas(rows);
                let sizes = words(rows)
                    .into_iter()
                    .filter(|w| !w.starts_with(['"', '\'']));
                flex.rows = tracks(&sizes.collect::<Vec<_>>().join(" "), units);
            } else {
                flex.rows = tracks(rows, units);
            }
        }
        "grid-area" => {
            let parts: Vec<&str> = word.split('/').map(str::trim).collect();
            if parts.len() == 1 && word.parse::<i32>().is_err() {
                flex.area = value.trim().to_ascii_lowercase();
            } else {
                let at = |i: usize| parts.get(i).map_or(Line::Auto, |p| line(p));
                flex.row_lines = (at(0), at(2));
                flex.column_lines = (at(1), at(3));
            }
        }
        "grid-column" => flex.column_lines = lines(word),
        "grid-row" => flex.row_lines = lines(word),
        "grid-column-start" => flex.column_lines.0 = line(word),
        "grid-column-end" => flex.column_lines.1 = line(word),
        "grid-row-start" => flex.row_lines.0 = line(word),
        "grid-row-end" => flex.row_lines.1 = line(word),
        _ => return None,
    }
    style.flex = Rc::new(flex);
    Some(())
}

const MOST_TRACKS: usize = 200;

fn tracks(word: &str, units: &Units) -> Tracks {
    let mut out = Tracks::default();
    for part in words(word) {
        if part.starts_with('[') {
            continue;
        }
        let repeated = part
            .strip_prefix("repeat(")
            .and_then(|p| p.strip_suffix(')')?.split_once(','));
        let Some((count, pattern)) = repeated else {
            out.list.push(track(part, units));
            continue;
        };
        let pattern = tracks(pattern, units).list;
        match count.trim() {
            "auto-fill" => out.fill = Some((pattern, false)),
            "auto-fit" => out.fill = Some((pattern, true)),
            count => {
                for _ in 0..count.parse().unwrap_or(1usize).min(MOST_TRACKS) {
                    out.list.extend(pattern.iter().cloned());
                }
            }
        }
        out.list.truncate(MOST_TRACKS);
    }
    if word == "none" {
        out.list.clear();
    }
    out
}

fn track(word: &str, units: &Units) -> Track {
    let share = |w: &str| w.strip_suffix("fr").and_then(|n| n.parse::<f32>().ok());
    if let Some(share) = share(word) {
        return Track::Share(share.max(0.0));
    }
    let bounds = word
        .strip_prefix("minmax(")
        .and_then(|w| w.strip_suffix(')')?.split_once(','));
    if let Some((least, most)) = bounds {
        let (least, most) = (least.trim(), most.trim());
        let least = length(least, units);
        return match (least, share(most)) {
            (Some(least), Some(share)) => Track::AtLeast(least, share),
            (None, Some(share)) => Track::Share(share),
            _ => length(most, units).map_or(Track::Auto, Track::Fixed),
        };
    }
    length(word, units).map_or(Track::Auto, Track::Fixed)
}

fn areas(value: &str) -> Vec<Vec<String>> {
    words(value)
        .into_iter()
        .filter(|row| row.starts_with(['"', '\'']))
        .map(|row| {
            let row = unquote(row).to_ascii_lowercase();
            row.split_ascii_whitespace().map(str::to_owned).collect()
        })
        .collect()
}

fn line(word: &str) -> Line {
    let word = word.trim();
    if let Some(span) = word.strip_prefix("span") {
        return Line::Span(
            span.trim()
                .parse()
                .unwrap_or(1)
                .clamp(1, MOST_TRACKS as u32),
        );
    }
    let most = MOST_TRACKS as i32;
    word.parse()
        .map_or(Line::Auto, |n: i32| Line::At(n.clamp(-most, most)))
}

fn lines(word: &str) -> (Line, Line) {
    let (start, end) = word.split_once('/').unwrap_or((word, "auto"));
    (line(start), line(end))
}
