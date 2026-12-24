//! Computed styles: which declarations apply to an element, in which order, and what they come to
//! once inheritance, variables and relative units are worked out.

mod apply;
mod background;
mod cascade;
mod hints;
mod ink;

use std::rc::Rc;

use g1_core::HashMap;
use g1_ui::Color;

use crate::css::value::Length;

pub(crate) use background::{
    Backdrop, BackgroundImage, BackgroundSize, Edge, Gradient, GradientShape, START,
    background_addresses, of_layer,
};
pub(crate) use cascade::{Cascade, Sheets, StyleTree, Watched, compute};
pub(crate) use ink::{Anchor, Baseline, Effects, Fill, Ink};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Display {
    None,
    Contents,
    Inline,
    Flow,
    /// Block content that keeps its floats and margins to itself.
    FlowRoot,
    Flex,
    Grid,
    Table,
    RowGroup,
    HeadGroup,
    FootGroup,
    Row,
    Cell,
    Caption,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Size {
    Auto,
    Fixed(Length),
    MinContent,
    MaxContent,
    FitContent,
}

impl Size {
    pub(crate) fn of(self, whole: f32) -> Option<f32> {
        match self {
            Size::Fixed(length) => Some(length.of(whole)),
            _ => None,
        }
    }

    /// The size when it does not depend on the container.
    pub(crate) fn absolute(self) -> Option<f32> {
        match self {
            Size::Fixed(Length { px, part: 0.0 }) => Some(px),
            _ => None,
        }
    }

    pub(crate) fn has_part(self) -> bool {
        matches!(self, Size::Fixed(l) if l.part != 0.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LineHeight {
    Normal,
    Times(f32),
    Px(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextAlign {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum VerticalAlign {
    Baseline,
    Top,
    Middle,
    Bottom,
    /// Raised by this many pixels.
    Shift(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WhiteSpace {
    /// Runs of spaces become one.
    pub(crate) collapse: bool,
    pub(crate) keep_lines: bool,
    pub(crate) wrap: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Case {
    AsIs,
    Upper,
    Lower,
    Capitalize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListStyle {
    None,
    Disc,
    Circle,
    Square,
    Decimal,
    DecimalZero,
    Alpha { upper: bool },
    Roman { upper: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Position {
    Static,
    Relative,
    Absolute,
    Fixed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    None,
    Left,
    Right,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Overflow {
    Visible,
    Clip,
    Scroll,
}

/// How items or lines share the space left over, for flex and grid containers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Auto,
    Start,
    Center,
    End,
    Stretch,
    Baseline,
    Between,
    Around,
    Evenly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stroke {
    Solid,
    Dashed,
    Dotted,
    Double,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Border {
    pub(crate) width: f32,
    /// `None` is the text color.
    pub(crate) color: Option<Color>,
    /// `None` draws no border whatever its width.
    pub(crate) stroke: Option<Stroke>,
}

impl Border {
    pub(crate) fn used(&self) -> f32 {
        if self.stroke.is_some() {
            self.width
        } else {
            0.0
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BoxShadow {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) blur: f32,
    pub(crate) spread: f32,
    pub(crate) color: Color,
    pub(crate) inset: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Decoration {
    pub(crate) underline: bool,
    pub(crate) strike: bool,
    pub(crate) overline: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Track {
    Fixed(Length),
    Share(f32),
    /// Sized by content; at least and at most this much.
    Auto,
    /// `minmax()` with a share as its maximum.
    AtLeast(Length, f32),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Tracks {
    pub(crate) list: Vec<Track>,
    /// The pattern of `repeat(auto-fill, ...)`, and whether empty tracks fold up.
    pub(crate) fill: Option<(Vec<Track>, bool)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Line {
    #[default]
    Auto,
    At(i32),
    Span(u32),
}

/// What flex and grid items and containers ask for, apart from `Style` since few boxes have any.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Flex {
    pub(crate) column: bool,
    pub(crate) reverse: bool,
    pub(crate) wrap: bool,
    pub(crate) grow: f32,
    pub(crate) shrink: f32,
    pub(crate) basis: Size,
    pub(crate) order: i32,
    pub(crate) justify: Place,
    pub(crate) align: Place,
    pub(crate) content: Place,
    pub(crate) justify_items: Place,
    pub(crate) align_self: Place,
    pub(crate) justify_self: Place,
    pub(crate) gap: (Length, Length),
    pub(crate) columns: Tracks,
    pub(crate) rows: Tracks,
    pub(crate) areas: Vec<Vec<String>>,
    pub(crate) area: String,
    pub(crate) column_lines: (Line, Line),
    pub(crate) row_lines: (Line, Line),
}

#[derive(Clone, Debug)]
pub(crate) struct Style {
    // Inherited.
    pub(crate) color: Color,
    pub(crate) families: Rc<str>,
    pub(crate) font_size: f32,
    /// Whether the size goes back to one in pixels, which `monospace` doesn't make smaller.
    pub(crate) size_set: bool,
    pub(crate) weight: u16,
    pub(crate) italic: bool,
    pub(crate) line_height: LineHeight,
    pub(crate) align: TextAlign,
    /// Whether `align` moves blocks too, as `<center>` does.
    pub(crate) align_blocks: bool,
    pub(crate) white_space: WhiteSpace,
    /// Whether a word is broken when it doesn't fit.
    pub(crate) break_words: bool,
    /// Whether a box may get narrower than its longest word because of that.
    pub(crate) narrow_words: bool,
    pub(crate) case: Case,
    pub(crate) letter_spacing: f32,
    pub(crate) indent: Length,
    pub(crate) list: ListStyle,
    pub(crate) list_inside: bool,
    pub(crate) visible: bool,
    pub(crate) collapse_borders: bool,
    pub(crate) border_spacing: (f32, f32),
    pub(crate) variables: Rc<HashMap<String, String>>,
    /// Lines through this text, of this element and those around it.
    pub(crate) decoration: Decoration,
    pub(crate) decoration_color: Option<Color>,
    /// How the shapes of an SVG are filled and drawn.
    pub(crate) ink: Rc<Ink>,

    // Not inherited.
    pub(crate) display: Display,
    /// Placed in lines of text rather than below what comes before.
    pub(crate) inline: bool,
    pub(crate) list_item: bool,
    pub(crate) position: Position,
    pub(crate) float: Side,
    pub(crate) clear: Side,
    /// These are in the order top, right, bottom, left.
    pub(crate) margin: [Size; 4],
    pub(crate) padding: [Length; 4],
    pub(crate) border: [Border; 4],
    pub(crate) inset: [Size; 4],
    pub(crate) radius: Length,
    pub(crate) background: Color,
    pub(crate) backdrop: Rc<Backdrop>,
    pub(crate) shadows: Rc<[BoxShadow]>,
    pub(crate) width: Size,
    pub(crate) height: Size,
    pub(crate) min_width: Size,
    pub(crate) max_width: Size,
    pub(crate) min_height: Size,
    pub(crate) max_height: Size,
    pub(crate) border_box: bool,
    pub(crate) ratio: Option<f32>,
    pub(crate) overflow: (Overflow, Overflow),
    pub(crate) opacity: f32,
    pub(crate) vertical: VerticalAlign,
    pub(crate) content: Option<String>,
    pub(crate) flex: Rc<Flex>,
    pub(crate) effects: Rc<Effects>,
}

pub(crate) const TOP: usize = 0;
pub(crate) const RIGHT: usize = 1;
pub(crate) const BOTTOM: usize = 2;
pub(crate) const LEFT: usize = 3;

const NO_BORDER: Border = Border {
    width: 3.0,
    color: None,
    stroke: None,
};

impl Default for Flex {
    fn default() -> Flex {
        Flex {
            column: false,
            reverse: false,
            wrap: false,
            grow: 0.0,
            shrink: 1.0,
            basis: Size::Auto,
            order: 0,
            justify: Place::Auto,
            align: Place::Auto,
            content: Place::Auto,
            justify_items: Place::Auto,
            align_self: Place::Auto,
            justify_self: Place::Auto,
            gap: (Length::ZERO, Length::ZERO),
            columns: Tracks::default(),
            rows: Tracks::default(),
            areas: Vec::new(),
            area: String::new(),
            column_lines: (Line::Auto, Line::Auto),
            row_lines: (Line::Auto, Line::Auto),
        }
    }
}

impl Default for Style {
    fn default() -> Style {
        Style {
            color: Color::BLACK,
            families: "serif".into(),
            font_size: 16.0,
            size_set: false,
            weight: 400,
            italic: false,
            line_height: LineHeight::Normal,
            align: TextAlign::Left,
            align_blocks: false,
            white_space: WhiteSpace {
                collapse: true,
                keep_lines: false,
                wrap: true,
            },
            break_words: false,
            narrow_words: false,
            case: Case::AsIs,
            letter_spacing: 0.0,
            indent: Length::ZERO,
            list: ListStyle::Disc,
            list_inside: false,
            visible: true,
            collapse_borders: false,
            border_spacing: (0.0, 0.0),
            variables: Rc::default(),
            decoration: Decoration::default(),
            decoration_color: None,
            display: Display::Inline,
            inline: true,
            list_item: false,
            position: Position::Static,
            float: Side::None,
            clear: Side::None,
            margin: [Size::Fixed(Length::ZERO); 4],
            padding: [Length::ZERO; 4],
            border: [NO_BORDER; 4],
            inset: [Size::Auto; 4],
            radius: Length::ZERO,
            background: Color::TRANSPARENT,
            backdrop: Rc::default(),
            shadows: Rc::new([]),
            width: Size::Auto,
            height: Size::Auto,
            min_width: Size::Auto,
            max_width: Size::Auto,
            min_height: Size::Auto,
            max_height: Size::Auto,
            border_box: false,
            ratio: None,
            overflow: (Overflow::Visible, Overflow::Visible),
            opacity: 1.0,
            vertical: VerticalAlign::Baseline,
            content: None,
            flex: Rc::default(),
            ink: Rc::default(),
            effects: Rc::default(),
        }
    }
}

impl Style {
    /// The style of something in an element with this one that sets nothing itself.
    pub(crate) fn inherited(&self, defaults: &Style) -> Style {
        Style {
            color: self.color,
            families: self.families.clone(),
            font_size: self.font_size,
            size_set: self.size_set,
            weight: self.weight,
            italic: self.italic,
            line_height: self.line_height,
            align: self.align,
            align_blocks: self.align_blocks,
            white_space: self.white_space,
            break_words: self.break_words,
            narrow_words: self.narrow_words,
            case: self.case,
            letter_spacing: self.letter_spacing,
            indent: self.indent,
            list: self.list,
            list_inside: self.list_inside,
            visible: self.visible,
            collapse_borders: self.collapse_borders,
            border_spacing: self.border_spacing,
            variables: self.variables.clone(),
            decoration: self.decoration,
            decoration_color: self.decoration_color,
            ink: self.ink.clone(),
            ..defaults.clone()
        }
    }

    pub(crate) fn floats(&self) -> bool {
        self.float != Side::None && !self.leaves_flow()
    }

    /// Whether it takes no space where it stands.
    pub(crate) fn leaves_flow(&self) -> bool {
        matches!(self.position, Position::Absolute | Position::Fixed)
    }

    /// Whether anything is drawn for the box itself.
    pub(crate) fn has_look(&self) -> bool {
        self.background.a > 0.0
            || self.backdrop.shows()
            || !self.shadows.is_empty()
            || self.border.iter().any(|b| b.used() > 0.0)
    }
}
