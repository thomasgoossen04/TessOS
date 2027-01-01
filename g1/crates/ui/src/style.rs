//! How an element is laid out and drawn: plain data that `Element`'s builder methods fill in.

use crate::color::Color;
use crate::geom::{Edges, Point};
use crate::text::Font;

/// A size along one axis.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Length {
    /// Sized by the content (or by `grow`).
    #[default]
    Auto,
    /// Logical pixels.
    Px(f32),
    /// A fraction of the parent's content box (`1.0` is all of it).
    Fraction(f32),
}

impl From<f32> for Length {
    fn from(px: f32) -> Length {
        Length::Px(px)
    }
}

impl Length {
    /// The length in pixels against `available` (negative when the parent is unconstrained).
    pub(crate) fn resolve(self, available: f32) -> Option<f32> {
        match self {
            Length::Auto => None,
            Length::Px(px) => Some(px),
            Length::Fraction(f) => (available >= 0.0).then_some(available * f),
        }
    }

    pub(crate) fn is_auto(self) -> bool {
        self == Length::Auto
    }
}

/// How `Cx::animate` and `Cx::appear` move, set by `Theme::motion`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Motion {
    /// Values jump to their target.
    Off,
    /// Quick springs that barely overshoot.
    #[default]
    Subtle,
    /// Slower, softer springs that overshoot a little and settle.
    Fluid,
}

impl Motion {
    /// Stiffness and damping of its spring; `None` when nothing moves.
    pub(crate) fn spring(self) -> Option<(f32, f32)> {
        match self {
            Motion::Off => None,
            Motion::Subtle => Some((520.0, 42.0)),
            Motion::Fluid => Some((210.0, 19.0)),
        }
    }
}

/// The axis children are placed along.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    #[default]
    Column,
    Row,
}

/// Placement across the main axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    /// Fill the cross axis (when the child's cross size is `Auto`).
    #[default]
    Stretch,
    Start,
    Center,
    End,
}

/// Distribution of free space along the main axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Justify {
    #[default]
    Start,
    Center,
    End,
    SpaceBetween,
    SpaceAround,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overflow {
    #[default]
    Visible,
    /// Children outside the element's box are cut off.
    Clip,
    /// Clipped, and the content scrolls with the mouse wheel: sideways in a row, vertically in a column.
    Scroll,
}

/// Where a floating overlay sits relative to its anchor rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    /// Below the anchor, flipping above when there is not enough room below.
    #[default]
    Below,
    /// Above the anchor, flipping below when there is not enough room above.
    Above,
}

/// How an [`Element::overlay`](crate::Element::overlay) is placed relative to its anchor element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayOptions {
    /// Preferred side of the anchor; flips to the opposite side when there is not enough room.
    pub side: Side,
    /// Space between the anchor and the overlay.
    pub gap: f32,
    /// Matches the overlay's width to the anchor's width.
    pub match_width: bool,
    /// Keeps the overlay at least this far from the viewport edges.
    pub viewport_margin: f32,
}

impl Default for OverlayOptions {
    fn default() -> OverlayOptions {
        OverlayOptions {
            side: Side::Below,
            gap: 4.0,
            match_width: false,
            viewport_margin: 4.0,
        }
    }
}

/// Placement metadata for an element painted in the top layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Overlay {
    pub(crate) anchor: crate::event::ElementId,
    pub(crate) options: OverlayOptions,
}

/// Where an element sits: in the flow of its siblings, or at offsets from its parent's content box.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Position {
    #[default]
    Flow,
    Absolute {
        top: Option<f32>,
        right: Option<f32>,
        bottom: Option<f32>,
        left: Option<f32>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shadow {
    pub offset: Point,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
    /// Cast inward from the element's edges, over its background, instead of behind it.
    pub inset: bool,
}

/// The shadow layers of an element, the first one drawn on top, as in CSS `box-shadow`.
pub type Shadows = [Option<Shadow>; 6];

/// Overrides applied while an element is hovered, pressed, focused or disabled.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Visual {
    pub background: Option<Color>,
    pub border_color: Option<Color>,
    pub text_color: Option<Color>,
}

impl Visual {
    pub fn background(color: Color) -> Visual {
        Visual {
            background: Some(color),
            ..Visual::default()
        }
    }

    pub fn with_border(self, color: Color) -> Visual {
        Visual {
            border_color: Some(color),
            ..self
        }
    }

    pub fn with_text(self, color: Color) -> Visual {
        Visual {
            text_color: Some(color),
            ..self
        }
    }

    pub(crate) fn apply(&self, style: &mut Style, text: &mut TextStyle) {
        if self.background.is_some() {
            style.background = self.background;
        }
        if self.border_color.is_some() {
            style.border_color = self.border_color;
        }
        if self.text_color.is_some() {
            text.color = self.text_color;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub direction: Direction,
    pub width: Length,
    pub height: Length,
    pub min_width: Length,
    pub min_height: Length,
    pub max_width: Length,
    pub max_height: Length,
    pub padding: Edges,
    pub margin: Edges,
    pub gap: f32,
    pub grow: f32,
    pub shrink: f32,
    pub align_items: Align,
    pub align_self: Option<Align>,
    pub justify: Justify,
    pub position: Position,
    pub overflow: Overflow,
    pub background: Option<Color>,
    pub border_width: f32,
    pub border_color: Option<Color>,
    pub corner_radius: f32,
    /// Moves the element and everything in it from where layout put it.
    pub offset: Point,
    /// Draws the border as dashes.
    pub dashed: bool,
    /// A second line around the outside, `outline_offset` away from the box.
    pub outline_width: f32,
    pub outline_offset: f32,
    pub outline_color: Option<Color>,
    /// The size of the pixel-art corner steps drawn instead of rounding; `0.0` for none.
    pub corner_step: f32,
    pub shadows: Shadows,
    pub backdrop_blur: f32,
    pub opacity: f32,
}

impl Default for Style {
    fn default() -> Style {
        Style {
            direction: Direction::Column,
            width: Length::Auto,
            height: Length::Auto,
            min_width: Length::Auto,
            min_height: Length::Auto,
            max_width: Length::Auto,
            max_height: Length::Auto,
            padding: Edges::default(),
            margin: Edges::default(),
            gap: 0.0,
            grow: 0.0,
            shrink: 1.0,
            align_items: Align::Stretch,
            align_self: None,
            justify: Justify::Start,
            position: Position::Flow,
            overflow: Overflow::Visible,
            background: None,
            border_width: 0.0,
            border_color: None,
            corner_radius: 0.0,
            offset: Point::default(),
            dashed: false,
            outline_width: 0.0,
            outline_offset: 0.0,
            outline_color: None,
            corner_step: 0.0,
            shadows: Shadows::default(),
            backdrop_blur: 0.0,
            opacity: 1.0,
        }
    }
}

/// Text settings an element passes on to its descendants; `None` inherits.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextStyle {
    pub size: Option<f32>,
    pub color: Option<Color>,
    pub font: Option<Font>,
    /// Line height as a multiple of the size.
    pub line_height: Option<f32>,
    /// One line, cut with an ellipsis when it doesn't fit. Applies to this element only.
    pub truncate: bool,
    /// One line, never broken. Applies to this element only.
    pub nowrap: bool,
}

/// Text settings after inheritance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ResolvedText {
    pub(crate) size: f32,
    pub(crate) color: Color,
    pub(crate) font: Font,
    pub(crate) line_height: f32,
}

impl ResolvedText {
    pub(crate) fn inherit(&self, style: &TextStyle) -> ResolvedText {
        ResolvedText {
            size: style.size.unwrap_or(self.size),
            color: style.color.unwrap_or(self.color),
            font: style.font.unwrap_or(self.font),
            line_height: style.line_height.unwrap_or(self.line_height),
        }
    }

    pub(crate) fn line_px(&self) -> f32 {
        (self.size * self.line_height).round()
    }
}
