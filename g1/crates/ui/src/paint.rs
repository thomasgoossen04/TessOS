//! Painting: turns a laid-out element tree into a `DrawList`, the backend-neutral description of a
//! frame that renderers draw, and records what the next frame's input needs (hit regions, element
//! rectangles, shortcuts, scroll ranges).

use crate::color::Color;
use crate::cx::{Hit, State, Thumb};
use crate::element::{Content, Element};
use crate::event::Cursor;
use crate::geom::{Edges, Point, Rect, Size};
use crate::image::Image;
use crate::shader::Shader;
use crate::shape::Shape;
use crate::style::{Overflow, ResolvedText, Style};
use crate::text::{Font, Sized};

/// One frame to draw, in logical pixels; `scale` converts them to the target's pixels.
#[derive(Clone, Debug, Default)]
pub struct DrawList {
    pub size: Size,
    pub scale: f32,
    pub time: f32,
    pub background: Color,
    pub commands: Vec<DrawCommand>,
}

/// One shape, in paint order. Every command is drawn only inside its `clip` rectangle.
#[derive(Clone, Debug, PartialEq)]
pub enum DrawCommand {
    /// Cuts the corners off every rectangle, shadow and image up to the matching `PopClip`: what
    /// lies outside `rect` rounded by `corner_radius` is not drawn. A nested one replaces it.
    PushClip { rect: Rect, corner_radius: f32 },
    /// Ends the latest `PushClip`.
    PopClip,
    /// A rounded rectangle with an optional border drawn inside its edge.
    Rect {
        rect: Rect,
        clip: Rect,
        color: Color,
        corner_radius: f32,
        border_width: f32,
        border_color: Color,
    },
    /// A blurred rounded rectangle; `rect` is the shape before blurring.
    Shadow {
        rect: Rect,
        clip: Rect,
        color: Color,
        corner_radius: f32,
        blur: f32,
    },
    /// A shadow cast inward from the edges of `rect`: the color fills it except for a hole of its
    /// shape, moved by `offset`, shrunk by `spread` and softened by `blur`.
    InsetShadow {
        rect: Rect,
        clip: Rect,
        color: Color,
        corner_radius: f32,
        offset: Point,
        blur: f32,
        spread: f32,
    },
    /// A glyph of `font` at `size`, its pen at `origin` on the baseline.
    Glyph {
        font: Font,
        glyph: u16,
        size: f32,
        origin: Point,
        color: Color,
        clip: Rect,
    },
    /// A piece of a curve, area or ring, anti-aliased at the target's resolution.
    Shape {
        shape: Shape,
        color: Color,
        clip: Rect,
    },
    Image {
        image: Image,
        rect: Rect,
        clip: Rect,
        corner_radius: f32,
        opacity: f32,
    },
    /// A custom GPU shader quad receiving `ShaderParams` push constants.
    Shader {
        shader: Shader,
        rect: Rect,
        clip: Rect,
        corner_radius: f32,
        opacity: f32,
        p0: [f32; 4],
        p1: [f32; 4],
    },
    /// Frosted-glass backdrop blur of pixels already drawn behind `rect`.
    BackdropBlur {
        rect: Rect,
        clip: Rect,
        corner_radius: f32,
        blur: f32,
        tint: Color,
        rim_color: Color,
    },
}

impl DrawCommand {
    /// The command moved by `origin`, cut to `clip` and faded by `opacity`.
    fn placed(&self, origin: Point, clip: Rect, opacity: f32) -> DrawCommand {
        let mut command = self.clone();
        let moved = |r: &mut Rect| {
            r.x += origin.x;
            r.y += origin.y;
        };
        let cut = |c: &mut Rect| {
            moved(c);
            *c = c.intersect(clip);
        };
        let fade = |c: &mut Color| c.a *= opacity;
        match &mut command {
            DrawCommand::PushClip { rect, .. } => moved(rect),
            DrawCommand::PopClip => {}
            DrawCommand::Rect {
                rect,
                clip,
                color,
                border_color,
                ..
            } => {
                moved(rect);
                cut(clip);
                fade(color);
                fade(border_color);
            }
            DrawCommand::Shadow {
                rect, clip, color, ..
            }
            | DrawCommand::InsetShadow {
                rect, clip, color, ..
            } => {
                moved(rect);
                cut(clip);
                fade(color);
            }
            DrawCommand::Glyph {
                origin: pen,
                clip,
                color,
                ..
            } => {
                pen.x += origin.x;
                pen.y += origin.y;
                cut(clip);
                fade(color);
            }
            DrawCommand::Shape { shape, color, clip } => {
                *shape = shape.moved(origin);
                cut(clip);
                fade(color);
            }
            DrawCommand::Image {
                rect,
                clip,
                opacity: own,
                ..
            }
            | DrawCommand::Shader {
                rect,
                clip,
                opacity: own,
                ..
            } => {
                moved(rect);
                cut(clip);
                *own *= opacity;
            }
            DrawCommand::BackdropBlur {
                rect,
                clip,
                tint,
                rim_color,
                ..
            } => {
                moved(rect);
                cut(clip);
                fade(tint);
                fade(rim_color);
            }
        }
        command
    }
}

const SCROLLBAR_WIDTH: f32 = 4.0;
/// How wide the strip at the container's edge is in which the mouse takes hold of the thumb.
const SCROLLBAR_GRAB: f32 = 10.0;
/// The child index a thumb's id has below its container's.
const THUMB: u64 = u64::from_be_bytes(*b"scrollth");

/// `radius` limited to what a box of this size can hold: half its shorter side.
fn fit_radius(radius: f32, rect: Rect) -> f32 {
    radius.min(rect.width.min(rect.height) * 0.5).max(0.0)
}

/// The five bands, top to bottom, that fill `r` with two steps of `step` missing at each corner.
fn stepped_bands(r: Rect, step: f32) -> [Rect; 5] {
    let s = step.min(r.width.min(r.height) * 0.25).max(0.0);
    let band =
        |inset: f32, y: f32, height: f32| Rect::new(r.x + inset, y, r.width - 2.0 * inset, height);
    [
        band(2.0 * s, r.y, s),
        band(s, r.y + s, s),
        band(0.0, r.y + 2.0 * s, r.height - 4.0 * s),
        band(s, r.bottom() - 2.0 * s, s),
        band(2.0 * s, r.bottom() - s, s),
    ]
}

const DASH: f32 = 4.0;
const DASH_GAP: f32 = 3.0;

/// The dashes of a border `width` wide inside `r`: top and bottom, then left and right.
fn dashes(r: Rect, width: f32) -> Vec<Rect> {
    let mut out = Vec::new();
    let step = DASH + DASH_GAP;
    for i in 0..(r.width / step).ceil() as usize {
        let x = r.x + i as f32 * step;
        let length = DASH.min(r.right() - x);
        out.push(Rect::new(x, r.y, length, width));
        out.push(Rect::new(x, r.bottom() - width, length, width));
    }
    for i in 0..(r.height / step).ceil() as usize {
        let y = r.y + i as f32 * step;
        let length = DASH.min(r.bottom() - y);
        out.push(Rect::new(r.x, y, width, length));
        out.push(Rect::new(r.right() - width, y, width, length));
    }
    out
}

struct Painter<'a> {
    state: &'a mut State,
    out: &'a mut DrawList,
    /// Whether the element being painted, or one around it, is disabled.
    disabled: bool,
}

/// Paints `root` into `out` and replaces the state's hit regions, rectangles and shortcuts.
pub(crate) fn paint(root: &Element, text: ResolvedText, state: &mut State, out: &mut DrawList) {
    state.hits.clear();
    state.rects.clear();
    state.shortcuts.clear();
    out.commands.clear();
    out.size = state.viewport;
    out.scale = state.scale;
    out.time = state.time as f32;
    out.background = state.theme.background;
    let viewport = Rect::new(0.0, 0.0, state.viewport.width, state.viewport.height);
    let mut overlays = Vec::new();
    let mut painter = Painter {
        state,
        out,
        disabled: false,
    };
    painter.element(root, viewport, 1.0, text, None, &mut overlays);
    let mut i = 0;
    while i < overlays.len() {
        let overlay = overlays[i];
        i += 1;
        painter.element(overlay, viewport, 1.0, text, None, &mut overlays);
    }
}

impl Painter<'_> {
    fn element<'el>(
        &mut self,
        el: &'el Element,
        clip: Rect,
        opacity: f32,
        parent_text: ResolvedText,
        scroll_parent: Option<usize>,
        overlays: &mut Vec<&'el Element>,
    ) {
        let rect = el.rect;
        self.state.rects.insert(el.id, rect);
        self.state.shortcuts.extend(el.shortcuts.iter().copied());
        let opacity = opacity * el.style.opacity;
        let mut style = el.style;
        let mut text_style = el.text_style;
        let visuals = [
            (el.hovered() && !el.disabled, el.hover),
            (el.pressed() && !el.disabled, el.active),
            (el.focused(), el.focus),
            (el.disabled, el.disabled_visual),
        ];
        for (on, visual) in visuals {
            if let (true, Some(visual)) = (on, visual) {
                visual.apply(&mut style, &mut text_style);
            }
        }
        let text = parent_text.inherit(&text_style);

        let scrolls = el.style.overflow == Overflow::Scroll;
        let sideways = el.style.direction == crate::Direction::Row;
        let length = if sideways { rect.width } else { rect.height };
        let mut inner_scroll_parent = scroll_parent;
        if el.interactive || scrolls {
            inner_scroll_parent = Some(self.state.hits.len());
            self.state.hits.push(Hit {
                parent: scroll_parent,
                id: el.id,
                rect: rect.intersect(clip),
                on_click: el.on_click,
                focusable: el.focusable,
                takes_text: el.takes_text,
                disabled: el.disabled,
                captures: el.captures,
                scroll_max: scrolls.then(|| (el.content_length - length).max(0.0)),
                sideways,
                thumb: None,
                cursor: el.cursor.or(el.takes_text.then_some(Cursor::Text)),
            });
        }
        if scrolls {
            let state = &mut *self.state;
            // One that was never scrolled needs no entry.
            if el.scroll_offset != 0.0 || state.scroll.peek(el.id).is_some() {
                state.scroll.insert(el.id, el.scroll_offset, state.frame);
            }
        }
        let around = self.disabled;
        self.disabled |= el.disabled;
        if !rect.intersect(clip).is_empty() {
            self.own_shapes(el, &style, clip, text, opacity);
        }

        let clips = el.style.overflow != Overflow::Visible;
        let border = match style.border_color {
            Some(_) => style.border_width,
            None => 0.0,
        };
        let inside = rect.inset(Edges::all(border));
        let child_clip = if clips { clip.intersect(inside) } else { clip };
        let radius = fit_radius(style.corner_radius, rect) - border;
        let has_inline_children = el.children.iter().any(|c| c.overlay.is_none());
        let rounds = clips && radius > 0.0 && has_inline_children;
        if rounds {
            self.out.commands.push(DrawCommand::PushClip {
                rect: inside,
                corner_radius: radius,
            });
        }
        for child in &el.children {
            if child.overlay.is_some() {
                overlays.push(child);
            } else {
                self.element(
                    child,
                    child_clip,
                    opacity,
                    text,
                    inner_scroll_parent,
                    overlays,
                );
            }
        }
        if scrolls && el.content_length > length {
            self.scrollbar(el, child_clip, opacity, inner_scroll_parent);
        }
        if rounds {
            self.out.commands.push(DrawCommand::PopClip);
        }
        self.disabled = around;
    }

    fn own_shapes(
        &mut self,
        el: &Element,
        style: &Style,
        clip: Rect,
        text: ResolvedText,
        opacity: f32,
    ) {
        let rect = el.rect;
        let corner_radius = fit_radius(style.corner_radius, rect);
        let fade = |c: Color| c.with_alpha(c.a * opacity);
        for shadow in style.shadows.iter().rev().flatten().filter(|s| !s.inset) {
            let shape = Rect::new(
                rect.x + shadow.offset.x,
                rect.y + shadow.offset.y,
                rect.width,
                rect.height,
            )
            .outset(shadow.spread);
            self.out.commands.push(DrawCommand::Shadow {
                rect: shape,
                clip,
                color: fade(shadow.color),
                corner_radius: fit_radius(corner_radius + shadow.spread, shape),
                blur: shadow.blur,
            });
        }
        let border = style.border_color.filter(|_| style.border_width > 0.0);
        if style.backdrop_blur > 0.0 {
            self.out.commands.push(DrawCommand::BackdropBlur {
                rect,
                clip,
                corner_radius,
                blur: style.backdrop_blur,
                tint: fade(style.background.unwrap_or(Color::TRANSPARENT)),
                rim_color: fade(border.unwrap_or(Color::TRANSPARENT)),
            });
            if let Some(bc) = border {
                self.out.commands.push(DrawCommand::Rect {
                    rect,
                    clip,
                    color: Color::TRANSPARENT,
                    corner_radius,
                    border_width: style.border_width,
                    border_color: fade(bc),
                });
            }
        } else if style.corner_step > 0.0 {
            // The border is the outline left around a second, smaller stepped shape.
            let width = border.map_or(0.0, |_| style.border_width);
            let layers = [
                (border, rect),
                (style.background, rect.inset(Edges::all(width))),
            ];
            for (color, shape) in layers {
                let Some(color) = color else { continue };
                for band in stepped_bands(shape, style.corner_step) {
                    self.out.commands.push(DrawCommand::Rect {
                        rect: band,
                        clip,
                        color: fade(color),
                        corner_radius: 0.0,
                        border_width: 0.0,
                        border_color: Color::TRANSPARENT,
                    });
                }
            }
        } else if style.dashed && border.is_some() {
            let solid = |rect: Rect, color: Color, corner_radius: f32| DrawCommand::Rect {
                rect,
                clip,
                color: fade(color),
                corner_radius,
                border_width: 0.0,
                border_color: Color::TRANSPARENT,
            };
            if let Some(background) = style.background {
                self.out
                    .commands
                    .push(solid(rect, background, corner_radius));
            }
            let color = border.unwrap_or(Color::TRANSPARENT);
            for dash in dashes(rect, style.border_width) {
                self.out.commands.push(solid(dash, color, 0.0));
            }
        } else if style.background.is_some() || border.is_some() {
            self.out.commands.push(DrawCommand::Rect {
                rect,
                clip,
                color: fade(style.background.unwrap_or(Color::TRANSPARENT)),
                corner_radius,
                border_width: if border.is_some() {
                    style.border_width
                } else {
                    0.0
                },
                border_color: fade(border.unwrap_or(Color::TRANSPARENT)),
            });
        }

        if let Some(color) = style.outline_color.filter(|_| style.outline_width > 0.0) {
            let grow = style.outline_offset + style.outline_width;
            self.out.commands.push(DrawCommand::Rect {
                rect: rect.outset(grow),
                clip,
                color: Color::TRANSPARENT,
                corner_radius: if corner_radius > 0.0 {
                    corner_radius + grow
                } else {
                    0.0
                },
                border_width: style.outline_width,
                border_color: fade(color),
            });
        }

        let width = border.map_or(0.0, |_| style.border_width);
        for shadow in style.shadows.iter().rev().flatten().filter(|s| s.inset) {
            self.out.commands.push(DrawCommand::InsetShadow {
                rect: rect.inset(Edges::all(width)),
                clip,
                color: fade(shadow.color),
                corner_radius: (corner_radius - width).max(0.0),
                offset: shadow.offset,
                blur: shadow.blur,
                spread: shadow.spread,
            });
        }

        let inner = rect.inset(el.style.padding);
        match &el.content {
            Content::Text(s) => self.text(s, el, inner, clip, text, opacity),
            Content::Image(image) => self.out.commands.push(DrawCommand::Image {
                image: el
                    .disabled_image
                    .as_ref()
                    .filter(|_| self.disabled)
                    .unwrap_or(image)
                    .clone(),
                rect: inner,
                clip,
                corner_radius,
                opacity,
            }),
            Content::Shader { shader, p0, p1 } => self.out.commands.push(DrawCommand::Shader {
                shader: *shader,
                rect: inner,
                clip,
                corner_radius,
                opacity,
                p0: *p0,
                p1: *p1,
            }),
            Content::Canvas(commands) => {
                let clip = clip.intersect(inner);
                let origin = Point::new(inner.x, inner.y);
                self.out
                    .commands
                    .extend(commands.iter().map(|c| c.placed(origin, clip, opacity)));
            }
            Content::Draw(draw) => {
                let clip = clip.intersect(inner);
                let origin = Point::new(inner.x, inner.y);
                let commands = (draw.0)(Size::new(inner.width, inner.height), self.out.scale);
                self.out
                    .commands
                    .extend(commands.iter().map(|c| c.placed(origin, clip, opacity)));
            }
            Content::None => {}
        }
    }

    fn text(
        &mut self,
        s: &str,
        el: &Element,
        area: Rect,
        clip: Rect,
        text: ResolvedText,
        opacity: f32,
    ) {
        let font = Sized::new(text.font, text.size);
        let truncated;
        let (source, lines) = if el.text_style.truncate {
            truncated = font.truncate(s, area.width + 0.5);
            (truncated.as_str(), font.lines(&truncated, None))
        } else if el.text_style.nowrap || font.measure(s) <= area.width + 0.5 {
            (s, font.lines(s, None))
        } else {
            (s, font.lines(s, Some(area.width + 0.5)))
        };
        let line_px = text.line_px();
        let baseline = ((line_px - font.ascent() - font.descent()) * 0.5 + font.ascent()).round();
        let color = text.color.with_alpha(text.color.a * opacity);
        for (i, line) in lines.iter().enumerate() {
            let y = area.y + i as f32 * line_px + baseline;
            if y - line_px > clip.bottom() || y + line_px < clip.y {
                continue;
            }
            let mut x = area.x;
            for c in source[line.start..line.end].chars() {
                let Some(glyph) = font.glyph(c) else { continue };
                if !c.is_whitespace() {
                    self.out.commands.push(DrawCommand::Glyph {
                        font: glyph.font,
                        glyph: glyph.id,
                        size: text.size,
                        origin: Point::new(x, y),
                        color,
                        clip,
                    });
                }
                x += glyph.advance;
            }
        }
    }

    fn scrollbar(&mut self, el: &Element, clip: Rect, opacity: f32, container: Option<usize>) {
        let rect = el.rect;
        let sideways = el.style.direction == crate::Direction::Row;
        let length = if sideways { rect.width } else { rect.height };
        let thumb = (length * length / el.content_length).max(24.0);
        let travel = length - thumb;
        let max = el.content_length - length;
        let at = travel * (el.scroll_offset / max);
        // The thumb in a strip `wide` across that starts `from_edge` before the container's edge.
        let strip = |from_edge: f32, wide: f32| {
            if sideways {
                Rect::new(rect.x + at, rect.bottom() - from_edge, thumb, wide)
            } else {
                Rect::new(rect.right() - from_edge, rect.y + at, wide, thumb)
            }
        };
        // Pushed after the children, so the thumb is on top of them.
        if travel > 0.0 {
            self.state.hits.push(Hit {
                parent: container,
                id: el.id.child(THUMB),
                rect: strip(SCROLLBAR_GRAB, SCROLLBAR_GRAB).intersect(clip),
                on_click: None,
                focusable: false,
                takes_text: false,
                disabled: false,
                captures: el.captures,
                scroll_max: None,
                sideways,
                thumb: Some(Thumb {
                    scroller: el.id,
                    ratio: max / travel,
                    max,
                }),
                cursor: Some(Cursor::Default),
            });
        }
        let color = self.state.theme.text_muted;
        self.out.commands.push(DrawCommand::Rect {
            rect: strip(SCROLLBAR_WIDTH + 2.0, SCROLLBAR_WIDTH),
            clip,
            color: color.with_alpha(color.a * 0.6 * opacity),
            corner_radius: SCROLLBAR_WIDTH * 0.5,
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disabled_element_shows_the_other_image_of_those_inside() {
        use crate::{Cx, Image, Size, Theme, Ui, View, column, image};

        struct One(Image, Image, bool);
        impl View for One {
            fn render(&mut self, _: &mut Cx) -> Element {
                let inside = image(&self.0).disabled_image(&self.1);
                column()
                    .child(column().disabled(self.2).child(inside))
                    .child(image(&self.0).disabled_image(&self.1))
            }
        }
        let on = Image::from_rgba(1, 1, vec![255; 4]);
        let off = Image::from_rgba(1, 1, vec![0; 4]);
        let drawn = |disabled| {
            let mut view = One(on.clone(), off.clone(), disabled);
            let mut ui = Ui::new(Theme::dark());
            let list = ui.frame(&mut view, Size::new(10.0, 10.0), 1.0, 0.0);
            let images = list.commands.iter().filter_map(|command| match command {
                DrawCommand::Image { image, .. } => Some(image.clone()),
                _ => None,
            });
            images.collect::<Vec<_>>()
        };
        assert!(drawn(false) == [on.clone(), on.clone()]);
        // The one outside the disabled element keeps its own.
        assert!(drawn(true) == [off.clone(), on.clone()]);
    }
}
