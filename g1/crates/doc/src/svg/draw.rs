//! A `Drawing` into pixels.

use g1_ui::{Image, Point, Rect};

use crate::image::{Picture, shrink};

use super::path::{Matrix, Step, flatten};
use super::raster::{Area, Canvas, Cover, Shade, faded, pixel, table};
use super::{Drawing, Group, Node, Paint, PaintSource, Shape, bounds};

/// How many pixels may be looked at for one picture, which ends drawings made to take forever.
const MOST_WORK: usize = 1 << 29;
const LARGEST_TILE: f32 = 2048.0;

impl Drawing {
    /// The drawing at `size` CSS pixels, in an image of `pixels`.
    pub(crate) fn render(&self, size: (f32, f32), pixels: (u32, u32)) -> Image {
        let mut canvas = Canvas::new(Area {
            x: 0,
            y: 0,
            w: pixels.0 as usize,
            h: pixels.1 as usize,
        });
        let zoom = Matrix::place(
            0.0,
            0.0,
            pixels.0 as f32 / size.0.max(1e-3),
            pixels.1 as f32 / size.1.max(1e-3),
        );
        let fit = self.view.map_or(Matrix::IDENTITY, |view| view.fit(size));
        let mut painter = Painter { left: MOST_WORK };
        painter.nodes(&self.nodes, &zoom.after(&fit), &mut canvas);
        canvas.into_image()
    }
}

struct Painter {
    left: usize,
}

impl Painter {
    /// Takes the work for an area off what may be done; `false` when that is too much.
    fn afford(&mut self, area: Area) -> bool {
        match self.left.checked_sub(area.size() + 64) {
            Some(left) => self.left = left,
            None => self.left = 0,
        }
        self.left > 0 && area.size() > 0
    }

    fn nodes(&mut self, nodes: &[Node], to: &Matrix, canvas: &mut Canvas) {
        for node in nodes {
            match node {
                Node::Shape(shape) => self.shape(shape, to, canvas),
                Node::Image { picture, at, shown } => {
                    self.image(picture, &to.after(at), shown, to, canvas);
                }
                Node::Group(group) => self.group(group, to, canvas),
            }
        }
    }

    fn shape(&mut self, shape: &Shape, to: &Matrix, canvas: &mut Canvas) {
        let at = to.after(&shape.at);
        if let Some(paint) = &shape.fill
            && let Some((area, cover)) = self.filled(shape, &at, canvas.area)
        {
            self.paint(paint, to, area, &cover, canvas);
        }
        if let Some((pen, paint)) = &shape.stroke {
            let area = area_of(shape, &at).intersect(canvas.area);
            if !self.afford(area) {
                return;
            }
            let mut cover = Cover::new(area);
            cover.left = self.left;
            let scale = at.scale();
            for line in flatten(&shape.steps, scale) {
                pen.draw(&line, scale, &mut |polygon| {
                    let points = polygon.iter().map(|&p| at.apply(p));
                    // All go around the same way, so where they overlap they add up.
                    if winding(points.clone()) >= 0.0 {
                        cover.polygon(points);
                    } else {
                        cover.polygon(points.rev());
                    }
                });
            }
            self.left = cover.left;
            self.paint(paint, to, area, &cover.finish(false), canvas);
        }
    }

    fn filled(&mut self, shape: &Shape, at: &Matrix, within: Area) -> Option<(Area, Vec<u8>)> {
        let lines = flatten(&shape.steps, at.scale());
        let points = lines.iter().flat_map(|l| &l.points);
        let around = bounds(points.map(|p| at.apply(p.0)))?;
        let area = area_around(around).intersect(within);
        if !self.afford(area) {
            return None;
        }
        let mut cover = Cover::new(area);
        cover.left = self.left;
        for line in &lines {
            cover.polygon(line.points.iter().map(|p| at.apply(p.0)));
        }
        self.left = cover.left;
        Some((area, cover.finish(shape.even_odd)))
    }

    fn paint(&mut self, paint: &Paint, to: &Matrix, area: Area, cover: &[u8], canvas: &mut Canvas) {
        let opacity = (paint.opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        match &paint.source {
            PaintSource::Color(color) => {
                let shade = Shade::Plain(faded(pixel(*color), opacity));
                canvas.paint(area, cover, &shade);
            }
            PaintSource::Gradient(gradient) => {
                let mut colors = table(&gradient.stops);
                colors.iter_mut().for_each(|c| *c = faded(*c, opacity));
                if let Some(back) = to.after(&gradient.at).inverse() {
                    let shade = Shade::Gradient {
                        back,
                        run: gradient.run,
                        spread: gradient.spread,
                        table: colors,
                    };
                    canvas.paint(area, cover, &shade);
                }
            }
            PaintSource::Pattern(pattern) => {
                let at = to.after(&pattern.at);
                let [a, b, c, d, ..] = at.0;
                let side = |size: f32, scale: f32| (size * scale).round().clamp(1.0, LARGEST_TILE);
                let (w, h) = (
                    side(pattern.size.0, a.hypot(b)),
                    side(pattern.size.1, c.hypot(d)),
                );
                let tile = Area {
                    x: 0,
                    y: 0,
                    w: w as usize,
                    h: h as usize,
                };
                let Some(back) = at.inverse().filter(|_| self.afford(tile)) else {
                    return;
                };
                let mut drawn = Canvas::new(tile);
                let scale = Matrix::place(0.0, 0.0, w / pattern.size.0, h / pattern.size.1);
                self.nodes(&pattern.nodes, &scale, &mut drawn);
                drawn
                    .pixels
                    .iter_mut()
                    .for_each(|p| *p = faded(*p, opacity));
                let shade = Shade::Tile {
                    back,
                    canvas: &drawn,
                    size: pattern.size,
                    repeat: true,
                };
                canvas.paint(area, cover, &shade);
            }
        }
    }

    fn image(
        &mut self,
        picture: &Picture,
        at: &Matrix,
        shown: &Shape,
        to: &Matrix,
        canvas: &mut Canvas,
    ) {
        let Some((area, cover)) = self.filled(shown, &to.after(&shown.at), canvas.area) else {
            return;
        };
        let Some(back) = at.inverse() else { return };
        let [a, b, c, d, ..] = at.0;
        let (w, h) = (a.hypot(b).round(), c.hypot(d).round());
        let side = |size: f32, most: f32| size.clamp(1.0, most) as u32;
        let source = match picture {
            Picture::Pixels(image) => {
                let (w, h) = (
                    side(w, image.width() as f32),
                    side(h, image.height() as f32),
                );
                let small = (w < image.width() || h < image.height()).then(|| shrink(image, w, h));
                Canvas::from_image(small.as_ref().unwrap_or(image))
            }
            Picture::Drawing(drawing) => {
                let pixels = (side(w, LARGEST_TILE), side(h, LARGEST_TILE));
                Canvas::from_image(&drawing.render(drawing.size, pixels))
            }
        };
        let shade = Shade::Tile {
            back,
            canvas: &source,
            size: (1.0, 1.0),
            repeat: false,
        };
        canvas.paint(area, &cover, &shade);
    }

    fn group(&mut self, group: &Group, to: &Matrix, canvas: &mut Canvas) {
        let around = group_area(&group.nodes, to).intersect(canvas.area);
        let area = group.clips.iter().fold(around, |area, clip| {
            let clip = clip.iter().map(|s| area_of(s, &to.after(&s.at)));
            area.intersect(clip.reduce(union).unwrap_or_default())
        });
        if !self.afford(area) {
            return;
        }
        let mut layer = Canvas::new(area);
        self.nodes(&group.nodes, to, &mut layer);
        for clip in &group.clips {
            let mut open = vec![0u8; area.size()];
            for shape in clip {
                let Some((part, cover)) = self.filled(shape, &to.after(&shape.at), area) else {
                    continue;
                };
                let (left, top) = ((part.x - area.x) as usize, (part.y - area.y) as usize);
                for (y, row) in cover.chunks_exact(part.w).enumerate() {
                    let start = (top + y) * area.w + left;
                    let to = &mut open[start..start + part.w];
                    to.iter_mut()
                        .zip(row)
                        .for_each(|(to, &c)| *to = (*to).max(c));
                }
            }
            let pixels = layer.pixels.iter_mut().zip(open);
            pixels.for_each(|(p, open)| *p = faded(*p, open));
        }
        if let Some(mask) = &group.mask {
            if !self.afford(area) {
                return;
            }
            let mut shown = Canvas::new(area);
            self.nodes(&mask.nodes, to, &mut shown);
            for (p, [r, g, b, a]) in layer.pixels.iter_mut().zip(shown.pixels) {
                let bright = (u32::from(r) * 54 + u32::from(g) * 183 + u32::from(b) * 19) >> 8;
                *p = faded(*p, if mask.alpha { a } else { bright.min(255) as u8 });
            }
        }
        let opacity = (group.opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        layer
            .pixels
            .iter_mut()
            .for_each(|p| *p = faded(*p, opacity));
        canvas.draw(&layer);
    }
}

fn winding(points: impl Iterator<Item = Point> + Clone) -> f32 {
    let next = points.clone().cycle().skip(1);
    points.zip(next).map(|(a, b)| a.x * b.y - b.x * a.y).sum()
}

fn area_around(rect: Rect) -> Area {
    Area::around(
        Point::new(rect.x, rect.y),
        Point::new(rect.right(), rect.bottom()),
    )
}

/// The pixels a shape may touch, its stroke included.
fn area_of(shape: &Shape, at: &Matrix) -> Area {
    let mut points = Vec::with_capacity(shape.steps.len());
    for step in &shape.steps {
        match *step {
            Step::Move(p) | Step::Line(p) => points.push(p),
            Step::Curve(a, b, p) => points.extend([a, b, p]),
            Step::Close => {}
        }
    }
    let around = bounds(points.into_iter().map(|p| at.apply(p))).unwrap_or_default();
    let reach = shape.stroke.as_ref().map_or(0.0, |(pen, _)| {
        pen.width / 2.0 * pen.miter.max(1.5) * at.scale() + 1.0
    });
    area_around(around.outset(reach))
}

fn union(a: Area, b: Area) -> Area {
    if a.size() == 0 || b.size() == 0 {
        return if a.size() == 0 { b } else { a };
    }
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let end = |at: i32, size: usize| i64::from(at) + size as i64;
    let side = |low: i32, high: i64| (high - i64::from(low)) as usize;
    Area {
        x,
        y,
        w: side(x, end(a.x, a.w).max(end(b.x, b.w))),
        h: side(y, end(a.y, a.h).max(end(b.y, b.h))),
    }
}

fn group_area(nodes: &[Node], to: &Matrix) -> Area {
    let areas = nodes.iter().map(|node| match node {
        Node::Shape(shape) | Node::Image { shown: shape, .. } => {
            area_of(shape, &to.after(&shape.at))
        }
        Node::Group(group) => group_area(&group.nodes, to),
    });
    areas.reduce(union).unwrap_or_default()
}
