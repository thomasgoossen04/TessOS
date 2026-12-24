//! Shapes as steps of a pen: path data, transforms, curves into lines, and lines with a width into
//! polygons.

use g1_ui::Point;

/// Maps `x, y` to `a*x + c*y + e, b*x + d*y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Matrix(pub(crate) [f32; 6]);

impl Matrix {
    pub(crate) const IDENTITY: Matrix = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub(crate) fn place(x: f32, y: f32, scale_x: f32, scale_y: f32) -> Matrix {
        Matrix([scale_x, 0.0, 0.0, scale_y, x, y])
    }

    /// First `inner`, then `self`.
    pub(crate) fn after(&self, inner: &Matrix) -> Matrix {
        let ([a, b, c, d, e, f], i) = (self.0, inner.0);
        Matrix([
            a * i[0] + c * i[1],
            b * i[0] + d * i[1],
            a * i[2] + c * i[3],
            b * i[2] + d * i[3],
            a * i[4] + c * i[5] + e,
            b * i[4] + d * i[5] + f,
        ])
    }

    pub(crate) fn apply(&self, p: Point) -> Point {
        let [a, b, c, d, e, f] = self.0;
        Point::new(a * p.x + c * p.y + e, b * p.x + d * p.y + f)
    }

    pub(crate) fn inverse(&self) -> Option<Matrix> {
        let [a, b, c, d, e, f] = self.0;
        let area = a * d - b * c;
        let out = Matrix([
            d / area,
            -b / area,
            -c / area,
            a / area,
            (c * f - d * e) / area,
            (b * e - a * f) / area,
        ]);
        out.0.iter().all(|v| v.is_finite()).then_some(out)
    }

    /// How much longer lines get in the direction they grow the most.
    pub(crate) fn scale(&self) -> f32 {
        let [a, b, c, d, ..] = self.0;
        a.hypot(b).max(c.hypot(d))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Step {
    Move(Point),
    Line(Point),
    Curve(Point, Point, Point),
    Close,
}

/// Reads numbers and names from an attribute.
pub(crate) struct Scanner<'a> {
    rest: &'a str,
}

impl<'a> Scanner<'a> {
    pub(crate) fn new(text: &'a str) -> Scanner<'a> {
        Scanner { rest: text }
    }

    fn skip(&mut self) {
        let blank = |c: char| c.is_ascii_whitespace() || c == ',';
        self.rest = self.rest.trim_start_matches(blank);
    }

    pub(crate) fn number(&mut self) -> Option<f32> {
        self.skip();
        let bytes = self.rest.as_bytes();
        let digits = |mut at: usize| {
            while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                at += 1;
            }
            at
        };
        let sign = |at: usize| at + usize::from(matches!(bytes.get(at), Some(b'+' | b'-')));
        let mut end = digits(sign(0));
        if bytes.get(end) == Some(&b'.') {
            end = digits(end + 1);
        }
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            let power = digits(sign(end + 1));
            if bytes[power - 1].is_ascii_digit() {
                end = power;
            }
        }
        let value: f32 = self.rest[..end].parse().ok()?;
        self.rest = &self.rest[end..];
        value.is_finite().then_some(value.clamp(-1e7, 1e7))
    }

    /// A `0` or `1`, which needs nothing between it and the next number.
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let flag = self
            .rest
            .chars()
            .next()
            .filter(|c| matches!(c, '0' | '1'))?;
        self.rest = &self.rest[1..];
        Some(flag == '1')
    }

    fn command(&mut self) -> Option<char> {
        self.skip();
        let c = self.rest.chars().next()?;
        if !c.is_ascii_alphabetic() {
            return None;
        }
        self.rest = &self.rest[1..];
        Some(c)
    }

    fn numbers<const N: usize>(&mut self) -> Option<[f32; N]> {
        let mut out = [0.0; N];
        for value in &mut out {
            *value = self.number()?;
        }
        Some(out)
    }

    pub(crate) fn all(mut self) -> Vec<f32> {
        std::iter::from_fn(|| self.number()).collect()
    }
}

/// The steps of path data, up to the first mistake in it.
pub(crate) fn parse(data: &str) -> Vec<Step> {
    let mut reader = PathReader {
        scanner: Scanner::new(data),
        out: Vec::new(),
        at: Point::default(),
        start: Point::default(),
        control: Point::default(),
        last: ' ',
    };
    while reader.step().is_some() {}
    reader.out
}

struct PathReader<'a> {
    scanner: Scanner<'a>,
    out: Vec<Step>,
    at: Point,
    start: Point,
    /// The second control point of the curve before, which a smooth curve mirrors.
    control: Point,
    last: char,
}

impl PathReader<'_> {
    fn step(&mut self) -> Option<()> {
        let command = match self.scanner.command() {
            Some(command) => command,
            None => match self.last {
                ' ' | 'z' | 'Z' => return None,
                'm' => 'l',
                'M' => 'L',
                last => last,
            },
        };
        if self.out.is_empty() && !matches!(command, 'm' | 'M') {
            return None;
        }
        let from = if command.is_ascii_lowercase() {
            self.at
        } else {
            Point::default()
        };
        let to = |x: f32, y: f32| Point::new(from.x + x, from.y + y);
        let before = self.last.to_ascii_lowercase();
        let mirrored = Point::new(
            2.0 * self.at.x - self.control.x,
            2.0 * self.at.y - self.control.y,
        );
        let kind = command.to_ascii_lowercase();
        if self.last.eq_ignore_ascii_case(&'z') && !matches!(kind, 'm' | 'z') {
            self.out.push(Step::Move(self.start));
        }
        match kind {
            'm' => {
                let [x, y] = self.scanner.numbers()?;
                (self.at, self.start) = (to(x, y), to(x, y));
                self.out.push(Step::Move(self.at));
            }
            'l' => {
                let [x, y] = self.scanner.numbers()?;
                self.line(to(x, y));
            }
            'h' => {
                let x = self.scanner.number()?;
                self.line(Point::new(from.x + x, self.at.y));
            }
            'v' => {
                let y = self.scanner.number()?;
                self.line(Point::new(self.at.x, from.y + y));
            }
            'c' => {
                let [a, b, c, d, x, y] = self.scanner.numbers()?;
                self.curve(to(a, b), to(c, d), to(x, y));
            }
            's' => {
                let [c, d, x, y] = self.scanner.numbers()?;
                let smooth = matches!(before, 'c' | 's');
                let first = if smooth { mirrored } else { self.at };
                self.curve(first, to(c, d), to(x, y));
            }
            'q' => {
                let [a, b, x, y] = self.scanner.numbers()?;
                self.quadratic(to(a, b), to(x, y));
            }
            't' => {
                let [x, y] = self.scanner.numbers()?;
                let smooth = matches!(before, 'q' | 't');
                self.quadratic(if smooth { mirrored } else { self.at }, to(x, y));
            }
            'a' => {
                let [rx, ry, turn] = self.scanner.numbers()?;
                let (large, sweep) = (self.scanner.flag()?, self.scanner.flag()?);
                let [x, y] = self.scanner.numbers()?;
                arc(
                    &mut self.out,
                    self.at,
                    (rx.abs(), ry.abs(), turn.to_radians()),
                    (large, sweep),
                    to(x, y),
                );
                self.at = to(x, y);
            }
            'z' => {
                self.out.push(Step::Close);
                self.at = self.start;
            }
            _ => return None,
        }
        self.last = command;
        Some(())
    }

    fn line(&mut self, to: Point) {
        self.out.push(Step::Line(to));
        self.at = to;
    }

    fn curve(&mut self, first: Point, second: Point, to: Point) {
        self.out.push(Step::Curve(first, second, to));
        (self.at, self.control) = (to, second);
    }

    fn quadratic(&mut self, control: Point, to: Point) {
        self.out.push(quadratic(self.at, control, to));
        (self.at, self.control) = (to, control);
    }
}

/// A curve with one control point as one with two.
pub(crate) fn quadratic(from: Point, control: Point, to: Point) -> Step {
    let part = |end: Point| {
        Point::new(
            end.x + (control.x - end.x) * 2.0 / 3.0,
            end.y + (control.y - end.y) * 2.0 / 3.0,
        )
    };
    Step::Curve(part(from), part(to), to)
}

/// An arc of an ellipse as curves of at most a quarter turn; see "Elliptical arc implementation
/// notes" in the SVG specification.
fn arc(
    out: &mut Vec<Step>,
    from: Point,
    (rx, ry, turn): (f32, f32, f32),
    (large, sweep): (bool, bool),
    to: Point,
) {
    if from == to {
        return;
    }
    if rx < 1e-6 || ry < 1e-6 {
        out.push(Step::Line(to));
        return;
    }
    let (sin, cos) = turn.sin_cos();
    let (dx, dy) = ((from.x - to.x) / 2.0, (from.y - to.y) / 2.0);
    let (x, y) = ((cos * dx + sin * dy) / rx, (cos * dy - sin * dx) / ry);
    let far = x * x + y * y;
    let grow = far.sqrt().max(1.0);
    let (rx, ry, x, y) = (rx * grow, ry * grow, x / grow, y / grow);
    let far = far.min(1.0);
    let mut off = ((1.0 - far) / far.max(1e-12)).max(0.0).sqrt();
    if large == sweep {
        off = -off;
    }
    let (cx, cy) = (off * y, -off * x);
    let start = (y - cy).atan2(x - cx);
    let mut angle = (-y - cy).atan2(-x - cx) - start;
    let whole = std::f32::consts::TAU;
    if sweep && angle < 0.0 {
        angle += whole;
    } else if !sweep && angle > 0.0 {
        angle -= whole;
    }
    let middle = ((from.x + to.x) / 2.0, (from.y + to.y) / 2.0);
    let place = |x: f32, y: f32| {
        let (x, y) = ((x + cx) * rx, (y + cy) * ry);
        Point::new(cos * x - sin * y + middle.0, sin * x + cos * y + middle.1)
    };
    let count = (angle.abs() / std::f32::consts::FRAC_PI_2 - 1e-3)
        .ceil()
        .max(1.0) as usize;
    let step = angle / count as f32;
    let reach = 4.0 / 3.0 * (step / 4.0).tan();
    for i in 0..count {
        let a = start + step * i as f32;
        let ((s0, c0), (s1, c1)) = (a.sin_cos(), (a + step).sin_cos());
        let end = if i + 1 == count { to } else { place(c1, s1) };
        out.push(Step::Curve(
            place(c0 - reach * s0, s0 + reach * c0),
            place(c1 + reach * s1, s1 - reach * c1),
            end,
        ));
    }
}

pub(crate) fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<Step> {
    let point = |x: f32| Point::new(cx + x, cy);
    let mut out = vec![Step::Move(point(rx))];
    arc(
        &mut out,
        point(rx),
        (rx, ry, 0.0),
        (false, true),
        point(-rx),
    );
    arc(
        &mut out,
        point(-rx),
        (rx, ry, 0.0),
        (false, true),
        point(rx),
    );
    out.push(Step::Close);
    out
}

pub(crate) fn rectangle(x: f32, y: f32, w: f32, h: f32, (rx, ry): (f32, f32)) -> Vec<Step> {
    let (rx, ry) = (rx.clamp(0.0, w / 2.0), ry.clamp(0.0, h / 2.0));
    let (right, bottom) = (x + w, y + h);
    if rx <= 0.0 || ry <= 0.0 {
        return vec![
            Step::Move(Point::new(x, y)),
            Step::Line(Point::new(right, y)),
            Step::Line(Point::new(right, bottom)),
            Step::Line(Point::new(x, bottom)),
            Step::Close,
        ];
    }
    let mut out = vec![Step::Move(Point::new(x + rx, y))];
    for (line, corner) in [
        ((right - rx, y), (right, y + ry)),
        ((right, bottom - ry), (right - rx, bottom)),
        ((x + rx, bottom), (x, bottom - ry)),
        ((x, y + ry), (x + rx, y)),
    ] {
        let (line, corner) = (Point::new(line.0, line.1), Point::new(corner.0, corner.1));
        out.push(Step::Line(line));
        arc(&mut out, line, (rx, ry, 0.0), (false, true), corner);
    }
    out.push(Step::Close);
    out
}

/// The matrix of a `transform`, in the syntax of the attribute or of CSS.
pub(crate) fn transform(text: &str) -> Matrix {
    let mut out = Matrix::IDENTITY;
    let mut rest = text;
    while let Some((name, after)) = rest.split_once('(') {
        let Some((inner, after)) = after.split_once(')') else {
            break;
        };
        rest = after;
        let name = name.trim_matches(|c: char| c == ',' || c.is_ascii_whitespace());
        let values: Vec<f32> = inner
            .split(|c: char| c == ',' || c.is_ascii_whitespace())
            .filter(|v| !v.is_empty())
            .flat_map(|v| match angle_or_length(v) {
                Some(value) => vec![value],
                None => Scanner::new(v).all(),
            })
            .collect();
        let at = |i: usize, missing: f32| values.get(i).copied().unwrap_or(missing);
        let turn = |degrees: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            Matrix([cos, sin, -sin, cos, 0.0, 0.0])
        };
        let next = match name.to_ascii_lowercase().as_str() {
            "matrix" => match *values.as_slice() {
                [a, b, c, d, e, f] => Matrix([a, b, c, d, e, f]),
                _ => return out,
            },
            "translate" => Matrix::place(at(0, 0.0), at(1, 0.0), 1.0, 1.0),
            "translatex" => Matrix::place(at(0, 0.0), 0.0, 1.0, 1.0),
            "translatey" => Matrix::place(0.0, at(0, 0.0), 1.0, 1.0),
            "scale" => Matrix::place(0.0, 0.0, at(0, 1.0), at(1, at(0, 1.0))),
            "scalex" => Matrix::place(0.0, 0.0, at(0, 1.0), 1.0),
            "scaley" => Matrix::place(0.0, 0.0, 1.0, at(0, 1.0)),
            "rotate" => {
                let (x, y) = (at(1, 0.0), at(2, 0.0));
                let turned = turn(at(0, 0.0)).after(&Matrix::place(-x, -y, 1.0, 1.0));
                Matrix::place(x, y, 1.0, 1.0).after(&turned)
            }
            "skewx" => Matrix([1.0, 0.0, at(0, 0.0).to_radians().tan(), 1.0, 0.0, 0.0]),
            "skewy" => Matrix([1.0, at(0, 0.0).to_radians().tan(), 0.0, 1.0, 0.0, 0.0]),
            _ => return out,
        };
        out = out.after(&next);
    }
    out
}

/// Degrees or pixels, with or without their unit.
fn angle_or_length(text: &str) -> Option<f32> {
    let units = [
        ("deg", 1.0),
        ("grad", 0.9),
        ("rad", 57.295_78),
        ("turn", 360.0),
        ("px", 1.0),
        ("", 1.0),
    ];
    units
        .iter()
        .find_map(|(unit, by)| Some(text.strip_suffix(unit)?.parse::<f32>().ok()? * by))
}

/// A line through points; for each whether it goes on smoothly there, as inside a curve.
#[derive(Clone, Debug, Default)]
pub(crate) struct Polyline {
    pub(crate) points: Vec<(Point, bool)>,
    pub(crate) closed: bool,
}

/// Curves into lines that stay within a tenth of a pixel, at `scale` pixels per unit.
pub(crate) fn flatten(steps: &[Step], scale: f32) -> Vec<Polyline> {
    let mut out: Vec<Polyline> = Vec::new();
    for step in steps {
        if let Step::Move(to) = step {
            out.push(Polyline {
                points: vec![(*to, false)],
                closed: false,
            });
            continue;
        }
        let Some(line) = out.last_mut() else { continue };
        let from = line.points.last().map_or(Point::default(), |p| p.0);
        match *step {
            Step::Line(to) => line.points.push((to, false)),
            Step::Curve(a, b, to) => {
                let bend = |p: Point, q: Point, r: Point| {
                    (p.x - 2.0 * q.x + r.x).hypot(p.y - 2.0 * q.y + r.y)
                };
                let bent = bend(from, a, b).max(bend(a, b, to)) * scale;
                let count = (7.5 * bent).sqrt().ceil().clamp(1.0, 200.0) as usize;
                for i in 1..count {
                    let t = i as f32 / count as f32;
                    let m = 1.0 - t;
                    let (p, q, r, s) = (m * m * m, 3.0 * m * m * t, 3.0 * m * t * t, t * t * t);
                    let point = Point::new(
                        p * from.x + q * a.x + r * b.x + s * to.x,
                        p * from.y + q * a.y + r * b.y + s * to.y,
                    );
                    line.points.push((point, true));
                }
                line.points.push((to, false));
            }
            Step::Close => line.closed = true,
            Step::Move(_) => {}
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Join {
    Miter,
    Round,
    Bevel,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pen {
    pub(crate) width: f32,
    pub(crate) cap: Cap,
    pub(crate) join: Join,
    pub(crate) miter: f32,
    pub(crate) dashes: Vec<f32>,
    pub(crate) offset: f32,
}

type Emit<'a> = dyn FnMut(&[Point]) + 'a;

impl Pen {
    /// Hands `emit` the polygons that together cover `line` drawn with this pen. Those next to
    /// each other share an edge; `scale` is as for `flatten`.
    pub(crate) fn draw(&self, line: &Polyline, scale: f32, emit: &mut Emit) {
        let mut points: Vec<(Point, bool)> = Vec::with_capacity(line.points.len());
        for &point in &line.points {
            if points.last().is_none_or(|last| last.0 != point.0) {
                points.push(point);
            }
        }
        if line.closed && points.len() > 1 && points[0].0 == points[points.len() - 1].0 {
            points.pop();
        }
        let line = Polyline {
            points,
            closed: line.closed,
        };
        match self.dashed(&line) {
            Some(dashes) => dashes.iter().for_each(|dash| self.solid(dash, scale, emit)),
            None => self.solid(&line, scale, emit),
        }
    }

    /// The parts of `line` that are drawn; `None` when all of it is.
    fn dashed(&self, line: &Polyline) -> Option<Vec<Polyline>> {
        const MOST: f32 = 20_000.0;
        let whole: f32 = self.dashes.iter().sum();
        let mut points = line.points.clone();
        if line.closed {
            points.extend(line.points.first().copied());
        }
        let length = |w: &[(Point, bool)]| (w[1].0.x - w[0].0.x).hypot(w[1].0.y - w[0].0.y);
        let total: f32 = points.windows(2).map(length).sum();
        let count = total / whole * self.dashes.len() as f32;
        if whole <= 0.0 || !count.is_finite() || count > MOST {
            return None;
        }
        let mut index = 0;
        let mut left = self.offset.rem_euclid(whole * 2.0);
        while left >= self.dashes[index % self.dashes.len()] {
            left -= self.dashes[index % self.dashes.len()];
            index += 1;
            if index > 4 * self.dashes.len() {
                return None;
            }
        }
        left = self.dashes[index % self.dashes.len()] - left;
        let mut out = Vec::new();
        let mut dash = Polyline::default();
        dash.points.extend(points.first().copied());
        for w in points.windows(2) {
            let size = length(w);
            let mut done = 0.0;
            while size - done > left {
                done += left;
                let t = done / size;
                let at = Point::new(
                    w[0].0.x + (w[1].0.x - w[0].0.x) * t,
                    w[0].0.y + (w[1].0.y - w[0].0.y) * t,
                );
                if index % 2 == 0 {
                    dash.points.push((at, false));
                    out.push(std::mem::take(&mut dash));
                }
                dash.points = vec![(at, false)];
                index += 1;
                left = self.dashes[index % self.dashes.len()];
                if out.len() as f32 > MOST {
                    return None;
                }
            }
            left -= size - done;
            if index % 2 == 0 {
                dash.points.push(w[1]);
            }
        }
        if index % 2 == 0 {
            out.push(dash);
        }
        Some(out)
    }

    fn solid(&self, line: &Polyline, scale: f32, emit: &mut Emit) {
        let points = &line.points;
        let half = self.width / 2.0;
        let add = |p: Point, d: Point, by: f32| Point::new(p.x + d.x * by, p.y + d.y * by);
        let fine = (1.0 - 0.1 / (half * scale).max(0.2)).acos() * 2.0;
        // A part of a disc: from `p` toward `out`, turned by `angle`.
        let sector = |p: Point, out: Point, angle: f32, emit: &mut Emit| {
            let count = (angle.abs() / fine).ceil().clamp(1.0, 100.0) as usize;
            let mut polygon = vec![p];
            for i in 0..=count {
                let (sin, cos) = (angle * i as f32 / count as f32).sin_cos();
                let turned = Point::new(out.x * cos - out.y * sin, out.x * sin + out.y * cos);
                polygon.push(add(p, turned, half));
            }
            emit(&polygon);
        };
        let first = match points.as_slice() {
            [] => return,
            [(p, _)] => {
                if self.cap == Cap::Round {
                    sector(*p, Point::new(1.0, 0.0), std::f32::consts::TAU, emit);
                } else if self.cap == Cap::Square {
                    let corner = |x: f32, y: f32| Point::new(p.x + x * half, p.y + y * half);
                    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
                    emit(&corners.map(|(x, y)| corner(x, y)));
                }
                return;
            }
            [(p, _), ..] => *p,
        };
        let count = points.len();
        let pieces = if line.closed { count } else { count - 1 };
        let directions: Vec<Point> = (0..pieces)
            .map(|i| {
                let (a, b) = (points[i].0, points[(i + 1) % count].0);
                let length = (b.x - a.x).hypot(b.y - a.y).max(f32::MIN_POSITIVE);
                Point::new((b.x - a.x) / length, (b.y - a.y) / length)
            })
            .collect();
        let side = |d: Point| Point::new(d.y, -d.x);
        for (i, &d) in directions.iter().enumerate() {
            let (mut a, mut b) = (points[i].0, points[(i + 1) % count].0);
            if self.cap == Cap::Square && !line.closed {
                if i == 0 {
                    a = add(a, d, -half);
                }
                if i + 1 == pieces {
                    b = add(b, d, half);
                }
            }
            let n = side(d);
            emit(&[
                add(a, n, half),
                add(b, n, half),
                add(b, n, -half),
                add(a, n, -half),
            ]);
        }
        if !line.closed && self.cap == Cap::Round {
            let last = directions[pieces - 1];
            let back = Point::new(-directions[0].x, -directions[0].y);
            let turn = std::f32::consts::PI;
            sector(first, side(back), turn, emit);
            sector(points[count - 1].0, side(last), turn, emit);
        }
        let corners = if line.closed { 0..count } else { 1..count - 1 };
        for i in corners {
            let (p, smooth) = points[i];
            let (d0, d1) = (
                directions[(i + pieces - 1) % pieces],
                directions[i % pieces],
            );
            let cross = d0.x * d1.y - d0.y * d1.x;
            let dot = d0.x * d1.x + d0.y * d1.y;
            if cross.abs() < 1e-5 && dot > 0.0 {
                continue;
            }
            let out = if cross < 0.0 { -half } else { half };
            let (n0, n1) = (side(d0), side(d1));
            let (a, b) = (add(p, n0, out), add(p, n1, out));
            let join = if smooth { Join::Bevel } else { self.join };
            let sharp = 2.0 / (1.0 + dot).max(1e-6);
            if join == Join::Round {
                let out = Point::new(n0.x * out.signum(), n0.y * out.signum());
                sector(p, out, cross.atan2(dot), emit);
            } else if join == Join::Miter && sharp <= self.miter * self.miter {
                let tip = add(p, Point::new(n0.x + n1.x, n0.y + n1.y), out / (1.0 + dot));
                emit(&[p, a, tip, b]);
            } else {
                emit(&[p, a, b]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(data: &str) -> (f32, f32) {
        let lines = flatten(&parse(data), 1.0);
        let p = lines
            .last()
            .and_then(|l| l.points.last())
            .expect("a point")
            .0;
        ((p.x * 10.0).round() / 10.0, (p.y * 10.0).round() / 10.0)
    }

    #[test]
    fn reads_path_data() {
        for (data, expected) in [
            ("M1 2", (1.0, 2.0)),
            ("m1,2 3,4", (4.0, 6.0)),
            ("M1 2 3 4 5 6", (5.0, 6.0)),
            ("M10-5.5.5.5l1-1", (1.5, -0.5)),
            ("M0 0h5v3H1", (1.0, 3.0)),
            ("M0 0h5v3zl1 1", (1.0, 1.0)),
            ("M0 0c0 1 2 3 4 5s1 1 2 2", (6.0, 7.0)),
            ("M0 0q1 1 2 0t2 0", (4.0, 0.0)),
            ("M0 0a5 5 0 0110 0", (10.0, 0.0)),
            ("M0 0L5 5 x 9 9", (5.0, 5.0)),
            ("M1e1 2E-1", (10.0, 0.2)),
        ] {
            assert_eq!(end(data), expected, "{data}");
        }
        assert!(parse("L5 5").is_empty());
        assert!(parse("").is_empty());
    }

    #[test]
    fn arcs_keep_their_radius() {
        for flags in ["0 0", "0 1", "1 0", "1 1"] {
            let steps = parse(&format!("M10 0A10 10 0 {flags} 0 10"));
            let line = &flatten(&steps, 10.0)[0];
            let small = flags.starts_with('0');
            let center = if small == flags.ends_with('1') {
                (0.0, 0.0)
            } else {
                (10.0, 10.0)
            };
            for (p, _) in &line.points {
                let radius = (p.x - center.0).hypot(p.y - center.1);
                assert!((radius - 10.0).abs() < 0.02, "{flags}: {p:?}");
            }
        }
    }

    #[test]
    fn reads_transforms() {
        let at = |text: &str| {
            let p = transform(text).apply(Point::new(1.0, 2.0));
            (p.x.round(), p.y.round())
        };
        assert_eq!(at("translate(10 20)"), (11.0, 22.0));
        assert_eq!(at("translate(10),scale(2)"), (12.0, 4.0));
        assert_eq!(at("matrix(1 0 0 1 5,6)"), (6.0, 8.0));
        assert_eq!(at("rotate(90)"), (-2.0, 1.0));
        assert_eq!(at("rotate(180 1 2)"), (1.0, 2.0));
        assert_eq!(at("translateX(5px) rotate(0.25turn)"), (3.0, 1.0));
        assert_eq!(at("nonsense(1"), (1.0, 2.0));
    }

    #[test]
    fn an_inverse_undoes_its_matrix() {
        let matrix = transform("translate(3 4) rotate(30) scale(2 5)");
        let back = matrix.inverse().expect("has one");
        let p = back.apply(matrix.apply(Point::new(7.0, -2.0)));
        assert!((p.x - 7.0).abs() < 1e-3 && (p.y + 2.0).abs() < 1e-3);
        assert!(transform("scale(0)").inverse().is_none());
    }

    #[test]
    fn dashes_cover_their_share() {
        let pen = Pen {
            width: 2.0,
            cap: Cap::Butt,
            join: Join::Miter,
            miter: 4.0,
            dashes: vec![3.0, 1.0],
            offset: 1.0,
        };
        let line = &flatten(&parse("M0 0H12"), 1.0)[0];
        let mut lengths = Vec::new();
        pen.draw(line, 1.0, &mut |p| lengths.push(p[1].x - p[0].x));
        assert_eq!(lengths, [2.0, 3.0, 3.0, 1.0]);
    }
}
