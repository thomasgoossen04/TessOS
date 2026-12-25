//! The chart on the Fans page: the curves of one fan over the temperature, with where each one is
//! now. The points of the selected curve are dragged, added with a click and removed with a
//! right-click.

use g1::ui::{Color, Cursor, Cx, DrawCommand, Element, Rect, Shape, canvas_with, div, label};
use g1::uic::current_theme;
use tess_settings::fans::{Curve, Point};

use crate::view::CONTENT_MIN;

const CHART: &str = "fan-chart";
const PLOT: &str = "fan-plot";
const HEIGHT: f32 = 270.0;
const LEFT: f32 = 44.0;
const RIGHT: f32 = 16.0;
const TOP: f32 = 14.0;
const BOTTOM: f32 = 28.0;
/// The temperatures the chart shows, in °C.
pub(crate) const LOW: u32 = 20;
pub(crate) const HIGH: u32 = 105;
/// The size of what takes the mouse around a point.
const HANDLE: f32 = 24.0;
/// How near a click has to be to another curve to select it.
const NEAR: f32 = 9.0;
pub(crate) const MOST_POINTS: usize = 32;

/// The plot's width and height, and the way between it and the values.
#[derive(Clone, Copy)]
struct Scale {
    width: f32,
    height: f32,
}

impl Scale {
    fn x(self, temperature: f32) -> f32 {
        let along = (temperature - LOW as f32) / (HIGH - LOW) as f32;
        along.clamp(0.0, 1.0) * self.width
    }

    fn y(self, speed: f32) -> f32 {
        (1.0 - speed.clamp(0.0, 100.0) / 100.0) * self.height
    }

    fn temperature(self, x: f32) -> f32 {
        LOW as f32 + (x / self.width).clamp(0.0, 1.0) * (HIGH - LOW) as f32
    }

    fn speed(self, y: f32) -> f32 {
        (1.0 - (y / self.height).clamp(0.0, 1.0)) * 100.0
    }

    /// The corners of `curve` from the left edge to the right one.
    fn line(self, curve: &Curve) -> Vec<(f32, f32)> {
        let mut line = Vec::new();
        for point in &curve.points {
            let (x, y) = (self.x(point.at as f32), self.y(point.speed as f32));
            match line.last() {
                None => line.push((0.0, y)),
                Some((_, before)) if curve.steps => line.push((x, *before)),
                Some(_) => {}
            }
            line.push((x, y));
        }
        if let Some((_, y)) = line.last().copied() {
            line.push((self.width, y));
        }
        line.dedup();
        line
    }
}

/// The color of the curve at `index`, on the chart and beside its name.
pub(crate) fn color(index: usize) -> Color {
    let p = current_theme().palette;
    [p.accent, p.warning, p.success, p.danger, p.emphasis][index % 5]
}

/// The room that the point at `index` has between its neighbours, in °C.
pub(crate) fn room(points: &[Point], index: usize) -> (u32, u32) {
    let low = index.checked_sub(1).map_or(LOW, |i| points[i].at + 1);
    let high = points.get(index + 1).map_or(HIGH, |next| next.at - 1);
    (low, high.max(low))
}

/// Adds a point, or moves the one that is at this temperature, and returns its index.
pub(crate) fn put(points: &mut Vec<Point>, point: Point) -> usize {
    let index = points.partition_point(|other| other.at < point.at);
    if points.get(index).is_some_and(|there| there.at == point.at) {
        points[index] = point;
    } else if points.len() < MOST_POINTS {
        points.insert(index, point);
    }
    index.min(points.len() - 1)
}

/// Draws `curves` and changes them with the mouse. `now` is each one's temperature, and `speed`
/// what they ask for together.
pub(crate) fn chart(
    cx: &mut Cx,
    curves: &mut [Curve],
    selected: &mut usize,
    point: &mut usize,
    now: &[Option<f32>],
    speed: Option<f32>,
) -> Element {
    let width = cx.rect_of(CHART).map(|r| r.width).unwrap_or_else(|| {
        cx.request_redraw();
        CONTENT_MIN - 58.0
    });
    let scale = Scale {
        width: (width - LEFT - RIGHT).max(50.0),
        height: HEIGHT - TOP - BOTTOM,
    };
    *selected = (*selected).min(curves.len().saturating_sub(1));
    mouse(cx, scale, curves, selected, point);

    let theme = current_theme();
    let p = theme.palette;
    let text = |text: String, x: f32, y: f32| {
        label(text)
            .text_size(11.0)
            .text_color(p.muted)
            .absolute(x, y)
    };
    let mut root = div()
        .id(CHART)
        .full_width()
        .height(HEIGHT)
        .child(canvas_with(drawing(scale, curves, *selected, now, speed)).full_size());
    for percent in [0, 25, 50, 75, 100] {
        let y = TOP + scale.y(percent as f32) - 7.0;
        root = root.child(text(format!("{percent}%"), 8.0, y));
    }
    for at in (LOW..=HIGH).step_by(20) {
        let x = LEFT + scale.x(at as f32) - 12.0;
        root = root.child(text(format!("{at} °C"), x, HEIGHT - BOTTOM + 8.0));
    }
    let mut plot = div()
        .id(PLOT)
        .absolute(LEFT, TOP)
        .size(scale.width, scale.height)
        .cursor(Cursor::Crosshair);
    let Some(curve) = curves.get(*selected) else {
        return root.child(plot);
    };
    let mut removed = None;
    for (i, at) in curve.points.iter().enumerate() {
        let (x, y) = (scale.x(at.at as f32), scale.y(at.speed as f32));
        let grip = div()
            .id(handle(i).as_str())
            .absolute(x - HANDLE / 2.0, y - HANDLE / 2.0)
            .size(HANDLE, HANDLE)
            .cursor(Cursor::Grab);
        if grip.right_clicked() {
            removed = Some(i);
        }
        plot = plot.child(grip);
    }
    // What the selected point is, beside it and inside the plot.
    if let Some(at) = curve.points.get(*point) {
        let x = (scale.x(at.at as f32) - 34.0).clamp(0.0, scale.width - 72.0);
        let y = scale.y(at.speed as f32);
        let y = if y < 34.0 { y + 14.0 } else { y - 32.0 };
        plot = plot.child(
            label(format!("{} °C: {}%", at.at, at.speed))
                .text_size(11.0)
                .text_color(p.text)
                .absolute(x, y),
        );
    }
    let curve = &mut curves[*selected];
    if let Some(i) = removed
        && curve.points.len() > 1
    {
        curve.points.remove(i);
        *point = i.saturating_sub(1);
    }
    root.child(plot)
}

fn handle(index: usize) -> String {
    format!("fan-point-{index}")
}

fn mouse(cx: &mut Cx, scale: Scale, curves: &mut [Curve], selected: &mut usize, point: &mut usize) {
    let Some(curve) = curves.get_mut(*selected) else {
        return;
    };
    *point = (*point).min(curve.points.len().saturating_sub(1));
    for i in 0..curve.points.len() {
        let id = handle(i);
        if let Some(drag) = cx.drag(id.as_str()) {
            *point = i;
            let moved = drag.moved();
            // A press alone moves nothing, also not to a whole degree.
            if moved.x == 0.0 && moved.y == 0.0 {
                return;
            }
            let Some(plot) = cx.rect_of(PLOT) else { return };
            let x = drag.from.x + HANDLE / 2.0 + moved.x - plot.x;
            let y = drag.from.y + HANDLE / 2.0 + moved.y - plot.y;
            let (low, high) = room(&curve.points, i);
            curve.points[i] = Point {
                at: (scale.temperature(x).round() as u32).clamp(low, high),
                speed: scale.speed(y).round() as u32,
            };
            return;
        }
    }
    if !cx.is_clicked(PLOT) {
        return;
    }
    let (Some(plot), mouse) = (cx.rect_of(PLOT), cx.mouse_position()) else {
        return;
    };
    let (x, y) = (mouse.x - plot.x, mouse.y - plot.y);
    let temperature = scale.temperature(x);
    let far = |curve: &Curve| (scale.y(curve.speed(temperature)) - y).abs();
    let own = far(&curves[*selected]);
    let other = (0..curves.len())
        .filter(|i| i != selected && far(&curves[*i]) < NEAR.min(own))
        .min_by(|a, b| far(&curves[*a]).total_cmp(&far(&curves[*b])));
    if let Some(other) = other {
        *selected = other;
        *point = 0;
        return;
    }
    let new = Point {
        at: temperature.round() as u32,
        speed: scale.speed(y).round() as u32,
    };
    *point = put(&mut curves[*selected].points, new);
}

fn drawing(
    scale: Scale,
    curves: &[Curve],
    selected: usize,
    now: &[Option<f32>],
    speed: Option<f32>,
) -> impl Fn(g1::ui::Size, f32) -> Vec<DrawCommand> + Send + Sync + 'static {
    let p = current_theme().palette;
    let at = |x: f32, y: f32| g1::ui::Point::new(LEFT + x, TOP + y);
    let mut shapes: Vec<(Shape, Color)> = Vec::new();
    let mut line = |points: &[g1::ui::Point], width: f32, color: Color| {
        shapes.extend(
            Shape::polyline(points, width)
                .into_iter()
                .map(|s| (s, color)),
        );
    };
    for percent in [0.0, 25.0, 50.0, 75.0, 100.0] {
        let y = scale.y(percent);
        line(&[at(0.0, y), at(scale.width, y)], 1.0, p.line);
    }
    for temperature in (LOW..=HIGH).step_by(20) {
        let x = scale.x(temperature as f32);
        line(&[at(x, 0.0), at(x, scale.height)], 1.0, p.line);
    }
    if let Some(speed) = speed {
        // Dashed, so that it isn't taken for a curve.
        let y = scale.y(speed);
        let mut x = 0.0;
        while x < scale.width {
            let end = (x + 6.0).min(scale.width);
            line(&[at(x, y), at(end, y)], 1.5, p.text.with_alpha(0.55));
            x += 12.0;
        }
    }
    // The selected one is drawn last, over the others.
    let order = (0..curves.len()).filter(|i| *i != selected);
    for i in order.chain((selected < curves.len()).then_some(selected)) {
        let (curve, own) = (&curves[i], color(i));
        let corners = scale.line(curve);
        if i == selected {
            for pair in corners.windows(2).filter(|pair| pair[1].0 > pair[0].0) {
                shapes.push((
                    Shape::Slice {
                        x: (LEFT + pair[0].0, LEFT + pair[1].0),
                        top: (TOP + pair[0].1, TOP + pair[1].1),
                        bottom: (TOP + scale.height, TOP + scale.height),
                        fade: (TOP, TOP + scale.height, 0.3),
                    },
                    own.with_alpha(0.16),
                ));
            }
        }
        let points: Vec<_> = corners.iter().map(|(x, y)| at(*x, *y)).collect();
        let (width, shade) = if i == selected {
            (2.5, own)
        } else {
            (1.5, own.with_alpha(0.7))
        };
        shapes.extend(
            Shape::polyline(&points, width)
                .into_iter()
                .map(|s| (s, shade)),
        );
        if i == selected {
            for point in &curve.points {
                let center = at(scale.x(point.at as f32), scale.y(point.speed as f32));
                shapes.push((Shape::disc(center, 6.5), own));
                shapes.push((Shape::disc(center, 3.5), p.surface.with_alpha(1.0)));
            }
        }
        if let Some(temperature) = now.get(i).copied().flatten() {
            let (x, y) = (scale.x(temperature), scale.y(curve.speed(temperature)));
            shapes.extend(
                Shape::polyline(&[at(x, y), at(x, scale.height)], 1.0)
                    .into_iter()
                    .map(|s| (s, own.with_alpha(0.5))),
            );
            shapes.push((Shape::disc(at(x, y), 5.0), p.text));
            shapes.push((Shape::disc(at(x, y), 3.5), own));
        }
    }
    move |size, _| {
        let clip = Rect::new(0.0, 0.0, size.width, size.height);
        shapes
            .iter()
            .map(|(shape, color)| DrawCommand::Shape {
                shape: *shape,
                color: *color,
                clip,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(all: &[(u32, u32)]) -> Vec<Point> {
        all.iter()
            .map(|(at, speed)| Point {
                at: *at,
                speed: *speed,
            })
            .collect()
    }

    #[test]
    fn points_stay_in_order() {
        let mut all = points(&[(30, 10), (60, 50)]);
        assert_eq!(room(&all, 0), (LOW, 59));
        assert_eq!(room(&all, 1), (31, HIGH));
        assert_eq!(put(&mut all, Point { at: 45, speed: 20 }), 1);
        assert_eq!(put(&mut all, Point { at: 60, speed: 90 }), 2);
        assert_eq!(all, points(&[(30, 10), (45, 20), (60, 90)]));
    }

    #[test]
    fn a_line_reaches_both_edges() {
        let scale = Scale {
            width: 85.0,
            height: 100.0,
        };
        let mut curve = Curve {
            sensor: String::new(),
            points: points(&[(30, 0), (60, 50)]),
            steps: false,
            conditions: Vec::new(),
        };
        let line = scale.line(&curve);
        assert_eq!(
            line,
            [(0.0, 100.0), (10.0, 100.0), (40.0, 50.0), (85.0, 50.0)]
        );
        curve.steps = true;
        assert!(scale.line(&curve).contains(&(40.0, 100.0)));
        assert_eq!(scale.temperature(scale.x(47.0)).round(), 47.0);
        assert_eq!(scale.speed(scale.y(33.0)).round(), 33.0);
    }
}
