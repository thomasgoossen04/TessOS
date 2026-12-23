//! What the owner draws on a capture, as shapes for the overlay and for the finished picture.

use g1::ui::{Color, DrawCommand, DrawList, Image, Point, Rect, Shape, Size, SoftwareRenderer};
use g1::uic::UiIcon;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    Pen,
    Highlighter,
    Arrow,
    Box,
    /// A filled box over what nobody should read.
    Cover,
}

impl Tool {
    pub(crate) const ALL: [Tool; 5] = [
        Tool::Pen,
        Tool::Highlighter,
        Tool::Arrow,
        Tool::Box,
        Tool::Cover,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Tool::Pen => "Pen",
            Tool::Highlighter => "Highlighter",
            Tool::Arrow => "Arrow",
            Tool::Box => "Box",
            Tool::Cover => "Cover up",
        }
    }

    pub(crate) fn icon(self) -> UiIcon {
        match self {
            Tool::Pen => UiIcon::Pencil,
            Tool::Highlighter => UiIcon::Highlighter,
            Tool::Arrow => UiIcon::ArrowUpRight,
            Tool::Box => UiIcon::Square,
            Tool::Cover => UiIcon::EyeOff,
        }
    }

    /// Whether it follows the mouse, instead of going straight from the press to the mouse.
    fn freehand(self) -> bool {
        matches!(self, Tool::Pen | Tool::Highlighter)
    }
}

pub(crate) const COLORS: [(&str, Color); 6] = [
    ("Red", Color::hex(0xE5_39_35)),
    ("Yellow", Color::hex(0xFD_D8_35)),
    ("Green", Color::hex(0x43_A0_47)),
    ("Blue", Color::hex(0x1E_88_E5)),
    ("Black", Color::BLACK),
    ("White", Color::WHITE),
];

/// The width of lines, in logical pixels.
const LINE: f32 = 4.0;
const MARKER: f32 = 18.0;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Mark {
    tool: Tool,
    color: Color,
    /// In logical pixels of the monitor: the path, or both ends.
    points: Vec<Point>,
}

/// The rectangle between two corners.
pub(crate) fn between(a: Point, b: Point) -> Rect {
    Rect::new(
        a.x.min(b.x),
        a.y.min(b.y),
        (a.x - b.x).abs(),
        (a.y - b.y).abs(),
    )
}

impl Mark {
    pub(crate) fn new(tool: Tool, color: Color, at: Point) -> Mark {
        Mark {
            tool,
            color,
            points: vec![at],
        }
    }

    pub(crate) fn extend(&mut self, to: Point) {
        if self.points.last() == Some(&to) {
            return;
        }
        if !self.tool.freehand() {
            self.points.truncate(1);
        }
        self.points.push(to);
    }

    /// Whether there is anything to see: a click makes a dot of the pen, but no arrow or box.
    pub(crate) fn shows(&self) -> bool {
        self.tool.freehand() || self.points.len() > 1
    }

    /// Draws it with `origin` at the corner, `scale` times as large.
    pub(crate) fn draw(&self, origin: Point, scale: f32, clip: Rect, out: &mut Vec<DrawCommand>) {
        let points: Vec<Point> = self
            .points
            .iter()
            .map(|p| Point::new((p.x - origin.x) * scale, (p.y - origin.y) * scale))
            .collect();
        let (Some(&from), Some(&to)) = (points.first(), points.last()) else {
            return;
        };
        let mut lines = |points: &[Point], width: f32, color: Color| {
            let shapes = if points.len() == 1 {
                vec![Shape::disc(points[0], width / 2.0)]
            } else {
                Shape::polyline(points, width)
            };
            out.extend(
                shapes
                    .into_iter()
                    .map(|shape| DrawCommand::Shape { shape, color, clip }),
            );
        };
        let line = LINE * scale;
        match self.tool {
            Tool::Pen => lines(&points, line, self.color),
            Tool::Highlighter => lines(&points, MARKER * scale, self.color.with_alpha(0.4)),
            Tool::Arrow if points.len() > 1 => {
                let (dx, dy) = (to.x - from.x, to.y - from.y);
                let length = dx.hypot(dy).max(1e-3);
                let head = (20.0 * scale).min(length * 0.6);
                let (ux, uy) = (dx / length * head, dy / length * head);
                let side = |s: f32| {
                    Point::new(
                        to.x - ux * 0.8 - uy * 0.6 * s,
                        to.y - uy * 0.8 + ux * 0.6 * s,
                    )
                };
                lines(&[from, to], line, self.color);
                lines(&[side(1.0), to, side(-1.0)], line, self.color);
            }
            Tool::Box | Tool::Cover if points.len() > 1 => out.push(DrawCommand::Rect {
                rect: between(from, to),
                clip,
                color: if self.tool == Tool::Cover {
                    self.color
                } else {
                    Color::TRANSPARENT
                },
                corner_radius: 0.0,
                border_width: if self.tool == Tool::Box { line } else { 0.0 },
                border_color: self.color,
            }),
            _ => {}
        }
    }
}

/// The part `area` of `image`, both in logical pixels of a monitor `viewport` large, with `marks`.
/// It keeps the monitor's own pixels.
pub(crate) fn compose(image: &Image, viewport: Size, area: Rect, marks: &[Mark]) -> Image {
    let (wide, high) = (image.width(), image.height());
    let scale = (
        wide as f32 / viewport.width.max(1.0),
        high as f32 / viewport.height.max(1.0),
    );
    let pixel = |at: f32, scale: f32, most: u32| ((at * scale).round().max(0.0) as u32).min(most);
    let left = pixel(area.x, scale.0, wide - 1);
    let top = pixel(area.y, scale.1, high - 1);
    let width = pixel(area.right(), scale.0, wide)
        .saturating_sub(left)
        .max(1);
    let height = pixel(area.bottom(), scale.1, high)
        .saturating_sub(top)
        .max(1);

    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for row in top..top + height {
        let start = (row as usize * wide as usize + left as usize) * 4;
        pixels.extend_from_slice(&image.pixels()[start..start + width as usize * 4]);
    }
    let part = Image::from_rgba(width, height, pixels);
    if marks.is_empty() {
        return part;
    }
    let whole = Rect::new(0.0, 0.0, width as f32, height as f32);
    let mut commands = vec![DrawCommand::Image {
        image: part,
        rect: whole,
        clip: whole,
        corner_radius: 0.0,
        opacity: 1.0,
    }];
    let origin = Point::new(left as f32 / scale.0, top as f32 / scale.1);
    for mark in marks {
        mark.draw(origin, scale.0, whole, &mut commands);
    }
    let list = DrawList {
        size: Size::new(whole.width, whole.height),
        scale: 1.0,
        commands,
        ..DrawList::default()
    };
    SoftwareRenderer::new().image(&list, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 40 by 20 pixels whose red is the column and green the row.
    fn monitor() -> Image {
        let pixels = (0..20u8)
            .flat_map(|y| (0..40u8).flat_map(move |x| [x, y, 7, 255]))
            .collect();
        Image::from_rgba(40, 20, pixels)
    }

    fn at(image: &Image, x: usize, y: usize) -> [u8; 3] {
        let start = (y * image.width() as usize + x) * 4;
        let p = &image.pixels()[start..start + 3];
        [p[0], p[1], p[2]]
    }

    #[test]
    fn an_area_keeps_the_pixels_of_a_scaled_monitor() {
        let area = Rect::new(5.0, 2.0, 10.0, 4.0);
        let part = compose(&monitor(), Size::new(20.0, 10.0), area, &[]);
        assert_eq!((part.width(), part.height()), (20, 8));
        assert_eq!(at(&part, 0, 0), [10, 4, 7]);
        assert_eq!(at(&part, 19, 7), [29, 11, 7]);
        let outside = Rect::new(19.0, 9.0, 50.0, 50.0);
        let part = compose(&monitor(), Size::new(20.0, 10.0), outside, &[]);
        assert_eq!((part.width(), part.height()), (2, 2));
    }

    #[test]
    fn marks_are_drawn_where_they_were_on_the_monitor() {
        let mut cover = Mark::new(Tool::Cover, Color::WHITE, Point::new(6.0, 3.0));
        cover.extend(Point::new(18.0, 9.0));
        cover.extend(Point::new(8.0, 5.0));
        let area = Rect::new(5.0, 2.0, 10.0, 4.0);
        let part = compose(&monitor(), Size::new(20.0, 10.0), area, &[cover]);
        assert_eq!((part.width(), part.height()), (20, 8));
        assert_eq!(at(&part, 0, 0), [10, 4, 7]);
        assert_eq!(at(&part, 3, 3), [255, 255, 255]);
        assert_eq!(at(&part, 8, 3), [18, 7, 7]);
    }

    #[test]
    fn every_tool_draws() {
        for tool in Tool::ALL {
            let mut mark = Mark::new(tool, Color::WHITE, Point::new(2.0, 2.0));
            assert_eq!(mark.shows(), tool.freehand(), "{tool:?}");
            mark.extend(Point::new(30.0, 15.0));
            assert!(mark.shows());
            let area = Rect::new(0.0, 0.0, 40.0, 20.0);
            let image = compose(&monitor(), Size::new(40.0, 20.0), area, &[mark]);
            assert_ne!(image.pixels(), monitor().pixels(), "{tool:?}");
        }
    }
}
