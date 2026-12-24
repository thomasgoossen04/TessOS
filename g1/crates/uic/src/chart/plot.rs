//! Where a chart's marks go (`Layout`), what is under the pointer, and the commands drawing it.

use std::f32::consts::{FRAC_PI_2, TAU};
use std::ops::Range;

use g1_ui::{Color, DrawCommand, Font, Point, Rect, Shape, Size as Area};

use super::scale::{self, Scale};
use super::{Data, Kind, Mark, Series, percent};
use crate::seed::contrast;
use crate::theme::UicTheme;
use crate::tr;

const TEXT: f32 = 11.0;
/// Bars and candles don't grow past these widths, however much room they have.
const BAR: f32 = 24.0;
const CANDLE: f32 = 14.0;
/// Free space between marks that would touch.
const GAP: f32 = 2.0;

/// The theme as a chart uses it, and how the chart shows this frame.
#[derive(Clone)]
pub(super) struct Ink {
    pub(super) text: Color,
    pub(super) muted: Color,
    pub(super) font: Font,
    pub(super) strong: Font,
    surface: Color,
    grid: Color,
    axis: Color,
    accent: Color,
    /// The end of a heatmap below zero.
    below: Color,
    rise: Color,
    fall: Color,
    radius: f32,
    /// How far the chart has come in, `0..1`.
    progress: f32,
    /// The series whose legend entry is under the pointer; the others step back.
    focus: Option<usize>,
}

impl Ink {
    pub(super) fn new(t: &UicTheme, kind: Kind, progress: f32, focus: Option<usize>) -> Ink {
        let p = &t.palette;
        let surface = scale::surface(t);
        let accent = scale::colors(t, 1, false)[0];
        Ink {
            text: p.text,
            muted: p.muted,
            font: t.style.font,
            strong: if t.style.font == Font::REGULAR {
                Font::MEDIUM
            } else {
                t.style.font
            },
            surface,
            grid: surface.lerp(p.text, 0.1),
            axis: surface.lerp(p.text, 0.28),
            accent,
            below: match kind {
                Kind::Heatmap => scale::colors(t, 8, false)[7],
                _ => accent,
            },
            rise: p.success,
            fall: p.danger,
            radius: t.style.radius.min(4.0),
            progress,
            focus,
        }
    }

    /// The color of a heatmap cell.
    pub(super) fn heat(&self, v: f64, lo: f64, hi: f64) -> Color {
        if !v.is_finite() {
            return Color::TRANSPARENT;
        }
        if lo < 0.0 && hi > 0.0 {
            let middle = self.surface.lerp(self.text, 0.08);
            let share = (v / hi.max(-lo)) as f32;
            let end = if v < 0.0 { self.below } else { self.accent };
            return middle.lerp(end, share.abs());
        }
        let share = if hi > lo {
            ((v - lo) / (hi - lo)) as f32
        } else {
            1.0
        };
        self.surface.lerp(self.accent, 0.1 + 0.9 * share)
    }
}

/// The lowest and highest cell of a heatmap.
pub(super) fn heat_range(data: &Data) -> Option<(f64, f64)> {
    if let Some(range) = data.range {
        return Some(range);
    }
    let values = || {
        data.series
            .iter()
            .flat_map(|s| s.values.iter().copied())
            .filter(|v| v.is_finite())
    };
    let lo = values().fold(f64::INFINITY, f64::min);
    let hi = values().fold(f64::NEG_INFINITY, f64::max);
    (lo <= hi).then_some((lo, hi))
}

/// What the pointer or the keyboard is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    /// A label with every series' value.
    Label(usize),
    /// Point `.1` of series `.0`.
    Point(usize, usize),
    Slice(usize),
    /// Row `.0`, column `.1`.
    Cell(usize, usize),
}

/// A chart laid out at a size.
pub(super) struct Layout<'a> {
    data: &'a Data,
    pub(super) ink: &'a Ink,
    size: Area,
    /// Target pixels per logical pixel, which straight edges are placed on.
    px: f32,
    /// Inside the axes.
    area: Rect,
    values: Scale,
    /// The numeric x axis, when there is one.
    xs: Option<Scale>,
    /// How many labels the category axis has.
    count: usize,
    /// Labels stand in the middle of equal bands instead of from edge to edge.
    banded: bool,
    horizontal: bool,
    /// `Data::window`, in charts that have one.
    window: Option<(f64, f64)>,
    /// The two ends of every value of every series, stacked if asked.
    spans: Vec<Vec<(f64, f64)>>,
}

type Commands = Vec<DrawCommand>;

#[derive(Clone, Copy)]
enum Anchor {
    Start,
    Middle,
    End,
}

fn finite(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

/// Which end of a bar is rounded.
#[derive(Clone, Copy)]
enum Tip {
    None,
    Up,
    Down,
    Left,
    Right,
}

/// The two ends of every value. In a pile, bars below zero go downward from it, while areas have
/// one edge to follow.
fn spans(data: &Data) -> Vec<Vec<(f64, f64)>> {
    let mut piles: Vec<[(f64, f64); 2]> = Vec::new();
    let mut out = Vec::new();
    for series in &data.series {
        let piled = data.stacked && series.shown && matches!(series.mark, Mark::Bar | Mark::Area);
        let spans = series.values.iter().enumerate().map(|(i, &v)| {
            if !piled {
                return (0.0, v);
            }
            if piles.len() <= i {
                piles.resize(i + 1, [(0.0, 0.0); 2]);
            }
            let pile = &mut piles[i][usize::from(series.mark == Mark::Area)];
            let v = finite(v);
            let base = if v < 0.0 && series.mark == Mark::Bar {
                &mut pile.1
            } else {
                &mut pile.0
            };
            let from = *base;
            *base += v;
            (from, *base)
        });
        out.push(spans.collect());
    }
    out
}

impl<'a> Layout<'a> {
    pub(super) fn new(data: &'a Data, ink: &'a Ink, size: Area, px: f32) -> Layout<'a> {
        let spans = spans(data);
        let shown = || data.series.iter().filter(|s| s.shown);
        let numeric = data.kind == Kind::Axes && shown().any(|s| s.xs.is_some());
        let count = match data.kind {
            Kind::Candles => data.candles.len(),
            Kind::Radar => data.labels.len(),
            _ => data
                .series
                .iter()
                .filter(|s| s.xs.is_none())
                .map(|s| s.values.len())
                .max()
                .unwrap_or(0),
        };
        let bars = shown().any(|s| s.mark == Mark::Bar);
        let mut layout = Layout {
            data,
            ink,
            size,
            px: px.max(0.1),
            area: Rect::new(0.0, 0.0, size.width, size.height),
            values: Scale::new(0.0, 1.0, 4.0, false),
            xs: None,
            count,
            banded: bars || data.kind == Kind::Candles,
            horizontal: data.horizontal
                && data.kind == Kind::Axes
                && data.series.iter().all(|s| s.mark == Mark::Bar),
            window: data.window.filter(|_| {
                let on_labels = data.series.iter().all(|s| s.xs.is_none());
                match data.kind {
                    Kind::Axes => on_labels,
                    Kind::Candles | Kind::Heatmap => true,
                    Kind::Pie { .. } | Kind::Radar => false,
                }
            }),
            spans,
        };
        match data.kind {
            Kind::Pie { .. } => {}
            Kind::Radar => {
                let hi = shown()
                    .flat_map(|s| s.values.iter().copied())
                    .filter(|v| v.is_finite())
                    .fold(0.0, f64::max);
                let (lo, hi) = data.range.unwrap_or((0.0, hi));
                layout.values = Scale::new(lo, hi, 4.0, data.bare || data.range.is_some());
            }
            Kind::Heatmap if data.bare => {}
            Kind::Heatmap => {
                let names = data.series.iter().map(|s| layout.width(&s.name));
                let left = names.fold(0.0, f32::max).min(size.width * 0.35).ceil() + 9.0;
                layout.area =
                    Rect::new(left, 0.0, size.width - left, (size.height - 20.0).max(1.0));
            }
            Kind::Axes | Kind::Candles => layout.axes(numeric),
        }
        layout
    }

    /// Fits the scales and the room their labels take. Lines may start above zero, unless zero is
    /// nearly in sight. Reference lines are named where they end: right of the plot, or above it.
    fn axes(&mut self, numeric: bool) {
        let data = self.data;
        let size = self.size;
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut include = |v: f64| {
            if v.is_finite() {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        };
        for (series, spans) in data.series.iter().zip(&self.spans) {
            if !series.shown {
                continue;
            }
            let filled = matches!(series.mark, Mark::Bar | Mark::Area);
            for &(from, to) in spans {
                include(to);
                if filled {
                    include(from);
                }
            }
        }
        for candle in &data.candles {
            include(candle.low);
            include(candle.high);
        }
        for &(value, _) in &data.references {
            include(value);
        }
        if lo > 0.0 && lo < hi * 0.4 && !numeric {
            lo = 0.0;
        }
        let steps = if self.horizontal {
            size.width / 90.0
        } else {
            size.height / 48.0
        };
        let steps = f64::from(steps.clamp(2.0, 8.0));
        let (lo, hi) = data.range.unwrap_or((lo, hi));
        self.values = Scale::new(lo, hi, steps, data.bare || data.range.is_some());
        self.area = if data.bare {
            self.bare_area()
        } else {
            self.area_beside_labels()
        };
        if numeric {
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for x in data
                .series
                .iter()
                .filter(|s| s.shown)
                .flat_map(|s| s.xs.iter().flatten())
                .filter(|x| x.is_finite())
            {
                lo = lo.min(*x);
                hi = hi.max(*x);
            }
            let steps = f64::from((self.area.width / 90.0).clamp(2.0, 10.0));
            self.xs = Some(Scale::new(lo, hi, steps, data.bare));
        }
    }

    /// The whole chart, less what lines and dots at the ends of the scales take beyond them.
    fn bare_area(&self) -> Rect {
        let size = self.size;
        let shown = || self.data.series.iter().filter(|s| s.shown);
        let has = |mark: Mark| shown().any(|s| s.mark == mark);
        let least = size.width.min(size.height);
        let mut across = 0.0f32;
        let mut top = 0.0f32;
        if has(Mark::Line) || has(Mark::Area) {
            top = if self.data.markers { 3.5 } else { 1.0 };
        }
        if has(Mark::Points) {
            across = if shown().any(|s| s.sizes.is_some()) {
                (least * 0.11).clamp(8.0, 30.0)
            } else {
                5.0
            };
            top = top.max(across);
        }
        let across = across.min(least * 0.25);
        let top = top.min(least * 0.25);
        let bottom = if self.banded { 0.0 } else { top };
        Rect::new(
            across,
            top,
            size.width - 2.0 * across,
            size.height - top - bottom,
        )
    }

    /// What axis labels, titles and the names of reference lines leave.
    fn area_beside_labels(&self) -> Rect {
        let data = self.data;
        let size = self.size;
        let ticks = self.values.ticks();
        let tick_width = ticks
            .iter()
            .map(|&v| self.width(&self.tick(v)))
            .fold(0.0, f32::max);
        let left = if self.horizontal {
            let names = (0..self.count).map(|i| self.width(self.name(i)));
            names.fold(0.0, f32::max).min(size.width * 0.35).ceil()
        } else {
            tick_width.ceil()
        } + 9.0;
        let names = data
            .references
            .iter()
            .map(|r| self.width(&self.reference_name(r)))
            .fold(0.0, f32::max)
            .min(size.width * 0.3)
            .ceil();
        let named = if names > 0.0 { names + 8.0 } else { 0.0 };
        let top = if data.y_title.is_empty() { 8.0 } else { 24.0 }
            + if self.horizontal && named > 0.0 {
                12.0
            } else {
                0.0
            }
            + if data.value_labels && !self.horizontal {
                10.0
            } else {
                0.0
            };
        let bottom = if data.x_title.is_empty() { 22.0 } else { 40.0 };
        let right = if self.horizontal {
            let label = if data.value_labels { 34.0 } else { 0.0 };
            (tick_width * 0.5).max(label) + 2.0
        } else {
            named.max(8.0)
        };
        let snap = |v: f32| (v * self.px).round() / self.px;
        let (x, y) = (snap(left), snap(top));
        Rect::new(
            x,
            y,
            (snap(size.width - right) - x).max(1.0),
            (snap(size.height - bottom) - y).max(1.0),
        )
    }

    fn width(&self, text: &str) -> f32 {
        self.ink.font.measure_width(TEXT, text)
    }

    /// A tick of the value axis.
    fn tick(&self, v: f64) -> String {
        match &self.data.format {
            Some(format) => format(v),
            None => self.values.label(v),
        }
    }

    fn reference_name(&self, (value, name): &(f64, String)) -> String {
        format!("{name} {}", self.data.value(*value))
    }

    fn name(&self, i: usize) -> &str {
        self.data.labels.get(i).map_or("", String::as_str)
    }

    fn snap(&self, v: f32) -> f32 {
        (v * self.px).round() / self.px
    }

    /// `width` in whole target pixels, at least one.
    fn line_width(&self, width: f32) -> f32 {
        (width * self.px).round().max(1.0) / self.px
    }

    /// The length of a value axis up to `v`, from its start.
    fn along(&self, v: f64) -> f32 {
        let length = if self.horizontal {
            self.area.width
        } else {
            self.area.height
        };
        self.values.at(v) * length
    }

    fn y(&self, v: f64) -> f32 {
        self.area.bottom() - self.along(v)
    }

    /// Whether no part of `rect` is outside the window.
    fn is_whole(&self, rect: Rect) -> bool {
        const ROUNDING: f32 = 0.01;
        let shown = self.in_window(rect);
        shown.width >= rect.width - ROUNDING && shown.height >= rect.height - ROUNDING
    }

    /// The length of the category axis.
    fn across(&self) -> f32 {
        if self.horizontal {
            self.area.height
        } else {
            self.area.width
        }
    }

    fn band(&self) -> f32 {
        match self.window {
            Some((_, len)) => (f64::from(self.across()) / len) as f32,
            None => self.across() / self.count.max(1) as f32,
        }
    }

    /// The values the category axis shows, whose marks are at least half in sight.
    fn reach(&self) -> Range<usize> {
        const ROUNDING: f64 = 1e-6;
        let Some((from, len)) = self.window else {
            return 0..self.count;
        };
        let first = (from - ROUNDING).ceil().max(0.0) as usize;
        let end = (from + len + ROUNDING).floor() + 1.0;
        let end = (end.max(0.0) as usize).min(self.count);
        first.min(end)..end
    }

    /// The values that have a part in the picture: those in reach, and as many around them as shape
    /// what is cut off at the edges.
    fn drawn(&self) -> Range<usize> {
        let Some((from, len)) = self.window else {
            return 0..self.count;
        };
        let around = 1.0 + f64::from(4.0 / self.band().max(1e-3)).ceil();
        let first = (from - around).floor().max(0.0) as usize;
        let end = (from + len + around).ceil() + 1.0;
        let end = (end.max(0.0) as usize).min(self.count);
        first.min(end)..end
    }

    /// The value nearest to `at` pixels along a category axis with a window.
    fn nearest(&self, (from, len): (f64, f64), at: f32) -> usize {
        let place = from + f64::from(at / self.across()) * len;
        place.round().max(0.0) as usize
    }

    /// `rect` as far as the window lets it show.
    fn in_window(&self, rect: Rect) -> Rect {
        let area = self.area;
        match self.window {
            None => rect,
            Some(_) if self.horizontal => {
                rect.intersect(Rect::new(rect.x, area.y, rect.width, area.height))
            }
            Some(_) => rect.intersect(Rect::new(area.x, rect.y, area.width, rect.height)),
        }
    }

    /// The middle of label `i` on the category axis.
    fn category(&self, i: usize) -> f32 {
        let start = if self.horizontal {
            self.area.y
        } else {
            self.area.x
        };
        if let Some((from, len)) = self.window {
            let share = (i as f64 - from) / len;
            return (f64::from(start) + share * f64::from(self.across())) as f32;
        }
        if self.banded || self.count < 2 {
            start + (i as f32 + 0.5) * self.band()
        } else {
            start + i as f32 * self.area.width / (self.count - 1) as f32
        }
    }

    fn point(&self, series: usize, i: usize) -> Option<Point> {
        let s = &self.data.series[series];
        let v = self.spans[series].get(i)?.1;
        let x = match (&s.xs, self.xs) {
            (Some(xs), Some(scale)) => self.area.x + scale.at(*xs.get(i)?) * self.area.width,
            _ => self.category(i),
        };
        (v.is_finite() && x.is_finite()).then(|| Point::new(x, self.y(v)))
    }

    /// The radius of a dot.
    fn dot(&self, series: &Series, i: usize) -> f32 {
        let Some(sizes) = &series.sizes else {
            return 4.0;
        };
        let largest = self
            .data
            .series
            .iter()
            .flat_map(|s| s.sizes.iter().flatten())
            .copied()
            .filter(|v| v.is_finite())
            .fold(0.0, f64::max);
        let most = (self.area.width.min(self.area.height) * 0.11).clamp(8.0, 30.0);
        let share = finite(sizes.get(i).copied().unwrap_or(0.0)).max(0.0) / largest.max(1e-300);
        (share.sqrt() as f32 * most).max(2.5)
    }

    fn circle(&self) -> (Point, f32) {
        let labels = match (self.data.kind, self.data.bare) {
            (Kind::Radar, true) => 1.0,
            (Kind::Radar, false) => 20.0,
            (_, true) => 0.0,
            (_, false) => 6.0,
        };
        let center = Point::new(self.size.width * 0.5, self.size.height * 0.5);
        let radius = self.size.width.min(self.size.height) * 0.5 - labels;
        (center, radius.max(4.0))
    }

    /// The angles between which each slice lies.
    fn slices(&self) -> Vec<(f32, f32)> {
        let value = |s: &Series| if s.shown { s.values[0] } else { 0.0 };
        let total: f64 = self.data.series.iter().map(value).sum();
        let mut from = 0.0;
        self.data
            .series
            .iter()
            .map(|s| {
                let start = from;
                from += value(s) / total.max(1e-300);
                let angle = |share: f64| share as f32 * TAU * self.ink.progress - FRAC_PI_2;
                (angle(start), angle(from))
            })
            .collect()
    }

    fn spoke(&self, i: usize, share: f32) -> Point {
        let (center, radius) = self.circle();
        let angle = i as f32 / self.count.max(1) as f32 * TAU - FRAC_PI_2;
        Point::new(
            center.x + angle.cos() * radius * share,
            center.y + angle.sin() * radius * share,
        )
    }

    fn cell(&self, r: usize, c: usize) -> Rect {
        let (rows, columns) = (self.data.series.len().max(1), self.count.max(1));
        let edge = |start: f32, length: f32, i: usize, n: usize| {
            self.snap(start + length * i as f32 / n as f32)
        };
        let column = |c: usize| match self.window {
            Some(_) => self.snap(self.category(c) - self.band() * 0.5),
            None => edge(self.area.x, self.area.width, c, columns),
        };
        let x = column(c);
        let y = edge(self.area.y, self.area.height, r, rows);
        let right = column(c + 1);
        let bottom = edge(self.area.y, self.area.height, r + 1, rows);
        let gap = self.line_width(GAP);
        Rect::new(
            x,
            y,
            (right - x - gap).max(1.0 / self.px),
            (bottom - y - gap).max(1.0 / self.px),
        )
    }

    fn is_empty(&self) -> bool {
        match self.data.kind {
            Kind::Pie { .. } => self.data.series.iter().all(|s| s.values[0] <= 0.0),
            Kind::Radar => self.count < 3 || self.data.series.is_empty(),
            Kind::Candles => self.count == 0,
            Kind::Axes | Kind::Heatmap => self
                .data
                .series
                .iter()
                .all(|s| s.values.iter().all(|v| !v.is_finite())),
        }
    }

    /// Every place the keyboard can go to, in order.
    fn all_targets(&self) -> Vec<Hit> {
        if self.is_empty() {
            return Vec::new();
        }
        let series = self.data.series.iter().enumerate();
        match self.data.kind {
            Kind::Pie { .. } => series.map(|(i, _)| Hit::Slice(i)).collect(),
            Kind::Heatmap => series
                .flat_map(|(r, _)| (0..self.count).map(move |c| Hit::Cell(r, c)))
                .collect(),
            Kind::Axes if self.xs.is_some() => series
                .flat_map(|(s, d)| (0..d.values.len()).map(move |i| Hit::Point(s, i)))
                .collect(),
            _ => (0..self.count).map(Hit::Label).collect(),
        }
    }

    pub(super) fn targets(&self) -> usize {
        match self.data.kind {
            _ if self.is_empty() => 0,
            Kind::Pie { .. } => self.data.series.len(),
            Kind::Heatmap => self.data.series.len() * self.count,
            Kind::Axes if self.xs.is_some() => {
                self.data.series.iter().map(|s| s.values.len()).sum()
            }
            _ => self.count,
        }
    }

    /// The targets inside the window, in order.
    pub(super) fn places(&self) -> Vec<usize> {
        let mut places: Vec<usize> = (0..self.targets()).collect();
        if self.window.is_some() {
            let reach = self.reach();
            places.retain(|i| reach.contains(&(i % self.count.max(1))));
        }
        places
    }

    pub(super) fn target(&self, i: usize) -> Hit {
        self.all_targets()[i]
    }

    pub(super) fn index(&self, hit: Hit) -> usize {
        match hit {
            Hit::Label(i) | Hit::Slice(i) => i,
            Hit::Cell(r, c) => r * self.count + c,
            Hit::Point(s, i) => {
                let before = self.data.series[..s].iter();
                before.map(|s| s.values.len()).sum::<usize>() + i
            }
        }
    }

    pub(super) fn hit(&self, p: Point) -> Option<Hit> {
        if self.is_empty() {
            return None;
        }
        match self.data.kind {
            Kind::Pie { .. } => {
                let (center, radius) = self.circle();
                let (x, y) = (p.x - center.x, p.y - center.y);
                let r = x.hypot(y);
                if r > radius + 4.0 || r < self.hole(radius) {
                    return None;
                }
                let angle = (y.atan2(x) + FRAC_PI_2).rem_euclid(TAU) - FRAC_PI_2;
                self.slices()
                    .iter()
                    .position(|&(from, to)| angle >= from && angle < to)
                    .map(Hit::Slice)
            }
            Kind::Radar => {
                let (center, radius) = self.circle();
                let (x, y) = (p.x - center.x, p.y - center.y);
                if x.hypot(y) > radius + 16.0 {
                    return None;
                }
                let turn = (y.atan2(x) + FRAC_PI_2).rem_euclid(TAU) / TAU;
                let i = (turn * self.count as f32).round() as usize % self.count;
                Some(Hit::Label(i))
            }
            Kind::Heatmap => {
                if !self.area.contains(p) {
                    return None;
                }
                let part = |v: f32, n: usize| ((v * n as f32) as usize).min(n - 1);
                let rows = self.data.series.len();
                let column = match self.window {
                    Some(window) => self.nearest(window, p.x - self.area.x),
                    None => part((p.x - self.area.x) / self.area.width, self.count),
                };
                self.reach().contains(&column).then(|| {
                    let row = part((p.y - self.area.y) / self.area.height, rows);
                    Hit::Cell(row, column)
                })
            }
            Kind::Axes if self.xs.is_some() => {
                let mut best = None;
                for (s, series) in self.data.series.iter().enumerate() {
                    if !series.shown {
                        continue;
                    }
                    for i in 0..series.values.len() {
                        let Some(at) = self.point(s, i) else { continue };
                        let away = (at.x - p.x).hypot(at.y - p.y);
                        if away <= self.dot(series, i).max(16.0)
                            && best.is_none_or(|(least, _)| away < least)
                        {
                            best = Some((away, Hit::Point(s, i)));
                        }
                    }
                }
                best.map(|(_, hit)| hit)
            }
            Kind::Axes | Kind::Candles => {
                let reach = self.area.outset(8.0);
                if !reach.contains(p) {
                    return None;
                }
                let at = if self.horizontal {
                    p.y - self.area.y
                } else {
                    p.x - self.area.x
                };
                if let Some(window) = self.window {
                    let reach = self.reach();
                    let last = reach.end.checked_sub(1).filter(|_| !reach.is_empty())?;
                    let i = self.nearest(window, at).clamp(reach.start, last);
                    return Some(Hit::Label(i));
                }
                let i = if self.banded || self.count < 2 {
                    (at / self.band()).floor()
                } else {
                    (at / self.area.width * (self.count - 1) as f32).round()
                };
                Some(Hit::Label((i.max(0.0) as usize).min(self.count - 1)))
            }
        }
    }

    /// Where a tooltip for `hit` belongs when the pointer didn't choose.
    pub(super) fn anchor(&self, hit: Hit) -> Point {
        match hit {
            Hit::Label(i) if self.data.kind == Kind::Radar => self.spoke(i, 0.6),
            Hit::Label(i) if self.horizontal => {
                Point::new(self.area.x + self.area.width * 0.5, self.category(i))
            }
            Hit::Label(i) => Point::new(self.category(i), self.area.y + self.area.height * 0.3),
            Hit::Point(s, i) => self.point(s, i).unwrap_or_default(),
            Hit::Slice(i) => {
                let (center, radius) = self.circle();
                let (from, to) = self.slices()[i];
                let middle = (from + to) * 0.5;
                Point::new(
                    center.x + middle.cos() * radius * 0.8,
                    center.y + middle.sin() * radius * 0.8,
                )
            }
            Hit::Cell(r, c) => {
                let cell = self.cell(r, c);
                Point::new(cell.x + cell.width * 0.5, cell.y + cell.height * 0.5)
            }
        }
    }

    /// Where a tooltip for `hit` belongs with the pointer at `at`: at its height, but beside the
    /// label's line or bars instead of over them.
    pub(super) fn beside(&self, hit: Hit, at: Point) -> Point {
        match hit {
            Hit::Label(i) if !self.horizontal && self.data.kind != Kind::Radar => {
                Point::new(self.category(i), at.y)
            }
            _ => at,
        }
    }

    /// The title of a tooltip and its rows: color, name and value.
    pub(super) fn describe(&self, hit: Hit) -> (String, Vec<(Color, String, String)>) {
        let data = self.data;
        match hit {
            Hit::Label(i) if data.kind == Kind::Candles => {
                let candle = data.candles[i];
                let color = if candle.close >= candle.open {
                    self.ink.rise
                } else {
                    self.ink.fall
                };
                let rows = [
                    (tr!("Open"), candle.open),
                    (tr!("High"), candle.high),
                    (tr!("Low"), candle.low),
                    (tr!("Close"), candle.close),
                ];
                let rows = rows.map(|(name, v)| (color, name, data.value(v)));
                (self.name(i).to_owned(), rows.to_vec())
            }
            Hit::Label(i) => {
                let series = data.series.iter().filter(|s| s.shown);
                let mut rows: Vec<_> = series
                    .filter_map(|s| Some((s.color, s.name.clone(), data.value(*s.values.get(i)?))))
                    .collect();
                for (value, name) in &data.references {
                    rows.push((self.ink.muted, name.clone(), data.value(*value)));
                }
                (self.name(i).to_owned(), rows)
            }
            Hit::Point(s, i) => {
                let series = &data.series[s];
                let x = series.xs.as_ref().map_or(f64::NAN, |xs| xs[i]);
                let or = |title: &str, name: &str| {
                    if title.is_empty() { name } else { title }.to_owned()
                };
                let color = series.color;
                let mut rows = vec![
                    (color, or(&data.x_title, "x"), scale::full(x)),
                    (color, or(&data.y_title, "y"), data.value(series.values[i])),
                ];
                if let Some(size) = series.sizes.as_ref().and_then(|sizes| sizes.get(i)) {
                    rows.push((color, tr!("Size"), scale::full(*size)));
                }
                (series.name.clone(), rows)
            }
            Hit::Slice(i) => {
                let shown = data.series.iter().filter(|s| s.shown);
                let total: f64 = shown.map(|s| s.values[0]).sum();
                let series = &data.series[i];
                let share = percent(series.values[0] / total.max(1e-300));
                let row = (series.color, share, data.value(series.values[0]));
                (series.name.clone(), vec![row])
            }
            Hit::Cell(r, c) => {
                let series = &data.series[r];
                let v = series.values.get(c).copied().unwrap_or(f64::NAN);
                let color = heat_range(data)
                    .map_or(Color::TRANSPARENT, |(lo, hi)| self.ink.heat(v, lo, hi));
                let row = (color, self.name(c).to_owned(), data.value(v));
                (series.name.clone(), vec![row])
            }
        }
    }

    fn all(&self) -> Rect {
        Rect::new(0.0, 0.0, self.size.width, self.size.height)
    }

    fn rect(&self, out: &mut Commands, rect: Rect, color: Color) {
        self.bar(out, rect, color, Tip::None, 0.0, rect);
    }

    /// A box with the two corners at its `tip` rounded: the rest of the rounding is cut off, as is
    /// what isn't in `clip`.
    fn bar(&self, out: &mut Commands, rect: Rect, color: Color, tip: Tip, radius: f32, clip: Rect) {
        let r = radius.min(rect.width.min(rect.height) * 0.5).max(0.0);
        let mut whole = rect;
        match tip {
            Tip::None => {}
            Tip::Up => whole.height += r,
            Tip::Down => {
                whole.y -= r;
                whole.height += r;
            }
            Tip::Left => whole.width += r,
            Tip::Right => {
                whole.x -= r;
                whole.width += r;
            }
        }
        out.push(DrawCommand::Rect {
            rect: whole,
            clip,
            color,
            corner_radius: if matches!(tip, Tip::None) { radius } else { r },
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        });
    }

    fn shapes(
        &self,
        out: &mut Commands,
        shapes: impl IntoIterator<Item = Shape>,
        color: Color,
        clip: Rect,
    ) {
        out.extend(
            shapes
                .into_iter()
                .map(|shape| DrawCommand::Shape { shape, color, clip }),
        );
    }

    /// One line of text, the height of its capitals and digits centered on `y`.
    fn text(
        &self,
        out: &mut Commands,
        text: &str,
        (x, y): (f32, f32),
        anchor: Anchor,
        (font, size, color): (Font, f32, Color),
    ) {
        let width = font.measure_width(size, text);
        let mut x = match anchor {
            Anchor::Start => x,
            Anchor::Middle => x - width * 0.5,
            Anchor::End => x - width,
        };
        let baseline = y + size * 0.36;
        for c in text.chars() {
            if let Some((font, glyph)) = font.resolve_glyph(c) {
                out.push(DrawCommand::Glyph {
                    font,
                    glyph,
                    size,
                    origin: Point::new(x, baseline),
                    color,
                    clip: self.all(),
                });
            }
            x += font.advance(size, c);
        }
    }

    fn small(&self) -> (Font, f32, Color) {
        (self.ink.font, TEXT, self.ink.muted)
    }

    /// `text`, cut with an ellipsis to fit `width`.
    fn fitted(&self, text: &str, width: f32) -> String {
        if self.width(text) <= width {
            return text.to_owned();
        }
        let mut kept = text.to_owned();
        while kept.pop().is_some() {
            let cut = format!("{}…", kept.trim_end());
            if self.width(&cut) <= width {
                return cut;
            }
        }
        String::new()
    }

    /// A series' color, stepped back while the legend points at another one.
    fn color(&self, i: usize) -> Color {
        let color = self.data.series[i].color;
        match self.ink.focus {
            Some(focus) if focus != i => color.with_alpha(color.a * 0.2),
            _ => color,
        }
    }

    pub(super) fn draw(&self, hit: Option<Hit>) -> Commands {
        let mut out = Vec::new();
        if self.size.width < 1.0 || self.size.height < 1.0 {
            return out;
        }
        if self.is_empty() {
            if self.data.bare {
                return out;
            }
            let middle = (self.size.width * 0.5, self.size.height * 0.5);
            let style = (self.ink.font, 12.0, self.ink.muted);
            self.text(&mut out, &tr!("No data"), middle, Anchor::Middle, style);
            return out;
        }
        match self.data.kind {
            Kind::Pie { donut } => self.draw_pie(&mut out, donut, hit),
            Kind::Radar => self.draw_radar(&mut out, hit),
            Kind::Heatmap => self.draw_heatmap(&mut out, hit),
            Kind::Axes | Kind::Candles => {
                if !self.data.bare {
                    self.draw_axes(&mut out);
                }
                self.draw_highlight(&mut out, hit);
                if self.data.kind == Kind::Candles {
                    self.draw_candles(&mut out);
                } else {
                    self.draw_bars(&mut out);
                    self.draw_lines(&mut out);
                    self.draw_points(&mut out, hit);
                }
                self.draw_references(&mut out);
                self.draw_focus_dots(&mut out, hit);
            }
        }
        out
    }

    fn draw_axes(&self, out: &mut Commands) {
        let (area, ink) = (self.area, self.ink);
        let hair = self.line_width(1.0);
        let base = if self.values.lo <= 0.0 && self.values.hi >= 0.0 {
            0.0
        } else {
            self.values.lo
        };
        let mut last = f32::NEG_INFINITY;
        for v in self.values.ticks() {
            let color = if (v - base).abs() < self.values.step * 1e-6 {
                ink.axis
            } else {
                ink.grid
            };
            let text = self.tick(v);
            if self.horizontal {
                let x = self.snap(area.x + self.along(v));
                self.rect(out, Rect::new(x, area.y, hair, area.height), color);
                let half = self.width(&text) * 0.5;
                if x - half > last {
                    let at = (x, area.bottom() + 13.0);
                    self.text(out, &text, at, Anchor::Middle, self.small());
                    last = x + half + 8.0;
                }
            } else {
                let y = self.snap(self.y(v));
                self.rect(out, Rect::new(area.x, y, area.width, hair), color);
                self.text(out, &text, (area.x - 8.0, y), Anchor::End, self.small());
            }
        }
        if let Some(ticks) = self.data.ticks.as_ref().filter(|_| !self.horizontal) {
            self.draw_ticks(out, ticks);
        } else if let Some(xs) = self.xs {
            for v in xs.ticks() {
                let x = self.snap(area.x + xs.at(v) * area.width);
                self.rect(out, Rect::new(x, area.y, hair, area.height), ink.grid);
                self.below_axis(out, &xs.label(v), x);
            }
        } else if self.horizontal {
            let every = (15.0 / self.band()).ceil().max(1.0) as usize;
            for i in self.reach().filter(|i| i % every == 0) {
                let text = self.fitted(self.name(i), area.x - 8.0);
                let at = (area.x - 8.0, self.category(i));
                self.text(out, &text, at, Anchor::End, self.small());
            }
        } else {
            let widest = (0..self.count)
                .map(|i| self.width(self.name(i)))
                .fold(0.0, f32::max);
            let step = if self.banded || self.window.is_some() {
                self.band()
            } else {
                area.width / self.count.saturating_sub(1).max(1) as f32
            };
            let every = ((widest + 12.0) / step).ceil().max(1.0) as usize;
            self.draw_names(out, every);
        }
        if !self.data.y_title.is_empty() {
            self.text(
                out,
                &self.data.y_title,
                (0.0, 7.0),
                Anchor::Start,
                self.small(),
            );
        }
        if !self.data.x_title.is_empty() {
            let at = (area.x + area.width * 0.5, self.size.height - 7.0);
            self.text(out, &self.data.x_title, at, Anchor::Middle, self.small());
        }
    }

    /// Every `every`th label under the plot. One that scrolls out goes once it reaches the chart's
    /// edge, instead of waiting there for the next to run into it.
    fn draw_names(&self, out: &mut Commands, every: usize) {
        for i in self.reach().filter(|i| i % every == 0) {
            let (name, x) = (self.name(i), self.category(i));
            let half = self.width(name) * 0.5;
            if self.window.is_none() || (x >= half && x <= self.size.width - half) {
                self.below_axis(out, name, x);
            }
        }
    }

    /// Texts at fixed places under the plot, those that have room before the next and the last.
    fn draw_ticks(&self, out: &mut Commands, ticks: &[(f64, String)]) {
        const FREE: f32 = 8.0;
        let ends = |(at, text): &(f64, String)| {
            let width = self.width(text);
            let x = self.area.x + *at as f32 * self.area.width - width * 0.5;
            let x = x.min(self.size.width - width).max(0.0);
            (x, x + width)
        };
        let y = self.area.bottom() + 13.0;
        let Some((last, others)) = ticks.split_last() else {
            return;
        };
        let (limit, _) = ends(last);
        let mut free_from = f32::NEG_INFINITY;
        for tick in others {
            let (from, to) = ends(tick);
            if from >= free_from && to + FREE <= limit {
                self.text(out, &tick.1, (from, y), Anchor::Start, self.small());
                free_from = to + FREE;
            }
        }
        self.text(out, &last.1, (limit, y), Anchor::Start, self.small());
    }

    /// A label under the plot, kept inside the chart.
    fn below_axis(&self, out: &mut Commands, text: &str, x: f32) {
        let half = self.width(text) * 0.5;
        let x = x.min(self.size.width - half).max(half);
        let y = self.area.bottom() + 13.0;
        self.text(out, text, (x, y), Anchor::Middle, self.small());
    }

    /// A band behind the bars the pointer is on, or a line through the values.
    fn draw_highlight(&self, out: &mut Commands, hit: Option<Hit>) {
        let Some(Hit::Label(i)) = hit else { return };
        let area = self.area;
        if self.banded {
            let band = self.band();
            let from = self.snap(self.category(i) - band * 0.5);
            let to = self.snap(self.category(i) + band * 0.5);
            let rect = if self.horizontal {
                Rect::new(area.x, from, area.width, to - from)
            } else {
                Rect::new(from, area.y, to - from, area.height)
            };
            self.rect(out, self.in_window(rect), self.ink.text.with_alpha(0.06));
        } else {
            let hair = self.line_width(1.0);
            let x = self.snap(self.category(i) - hair * 0.5);
            let rect = Rect::new(x, area.y, hair, area.height);
            self.rect(out, rect, self.ink.axis);
        }
    }

    fn draw_bars(&self, out: &mut Commands) {
        let data = self.data;
        let bars: Vec<usize> = (0..data.series.len())
            .filter(|&i| data.series[i].shown && data.series[i].mark == Mark::Bar)
            .collect();
        let slots = if data.stacked { 1 } else { bars.len() };
        if slots == 0 {
            return;
        }
        let gap = self.line_width(if data.dense { 1.0 } else { GAP });
        let share = if data.dense { 1.0 } else { 0.76 };
        let room = (self.band() * share - gap * (slots - 1) as f32) / slots as f32;
        let mut width = if data.dense {
            room - gap
        } else {
            room.min(BAR)
        };
        width = (width * self.px).floor().max(1.0) / self.px;
        let gap = if room < gap * 1.5 { 0.0 } else { gap };
        let group = width * slots as f32 + gap * (slots - 1) as f32;
        let place = |v: f64| {
            let v = v.clamp(self.values.lo, self.values.hi);
            if self.horizontal {
                self.snap(self.area.x + self.along(v))
            } else {
                self.snap(self.y(v))
            }
        };
        for i in self.drawn() {
            let start = self.snap(self.category(i) - group * 0.5);
            let ends = [1.0, -1.0].map(|sign: f64| {
                bars.iter().rev().copied().find(|&s| {
                    let span = self.spans[s].get(i);
                    span.is_some_and(|&(from, to)| (to - from) * sign > 0.0)
                })
            });
            for (n, &s) in bars.iter().enumerate() {
                let Some(&(from, to)) = self.spans[s].get(i) else {
                    continue;
                };
                if !to.is_finite() || from == to {
                    continue;
                }
                let grown = f64::from(self.ink.progress);
                let (mut a, b) = (place(from * grown), place(to * grown));
                if data.stacked && from != 0.0 {
                    let direction = (b - a).signum();
                    if (b - a).abs() > gap * 1.5 {
                        a += gap * direction;
                    }
                }
                let slot = if data.stacked { 0 } else { n };
                let across = start + slot as f32 * (width + gap);
                let least = 1.0 / self.px;
                let (low, long) = (a.min(b), (a - b).abs().max(least));
                let positive = to >= from;
                let is_end = !data.stacked || ends[usize::from(!positive)] == Some(s);
                let (rect, tip) = if self.horizontal {
                    let tip = if positive { Tip::Right } else { Tip::Left };
                    (Rect::new(low, across, long, width), tip)
                } else {
                    let tip = if positive { Tip::Up } else { Tip::Down };
                    (Rect::new(across, low, width, long), tip)
                };
                let tip = if is_end { tip } else { Tip::None };
                let radius = if matches!(tip, Tip::None) {
                    0.0
                } else {
                    self.ink.radius
                };
                let clip = self.in_window(rect);
                self.bar(out, rect, self.color(s), tip, radius, clip);
                if data.value_labels && is_end && self.is_whole(rect) && self.ink.progress >= 0.999
                {
                    self.bar_label(out, rect, to, positive, group + 8.0);
                }
            }
        }
    }

    fn bar_label(&self, out: &mut Commands, rect: Rect, v: f64, positive: bool, room: f32) {
        let text = self.data.value(v);
        let style = (self.ink.font, TEXT, self.ink.text);
        let middle = (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
        if self.horizontal {
            let (x, anchor) = if positive {
                (rect.right() + 6.0, Anchor::Start)
            } else {
                (rect.x - 6.0, Anchor::End)
            };
            if rect.height >= 9.0 {
                self.text(out, &text, (x, middle.1), anchor, style);
            }
        } else {
            let single = self.data.stacked || self.data.series.len() == 1;
            let room = if single {
                room.max(self.band() - 4.0)
            } else {
                rect.width + GAP
            };
            if self.width(&text) <= room {
                let y = if positive {
                    rect.y - 9.0
                } else {
                    rect.bottom() + 9.0
                };
                self.text(out, &text, (middle.0, y), Anchor::Middle, style);
            }
        }
    }

    fn draw_lines(&self, out: &mut Commands) {
        let data = self.data;
        let mut reveal = self.area.outset(3.0);
        reveal.width *= self.ink.progress;
        let lines = |mark: Mark| {
            (0..data.series.len())
                .filter(move |&i| data.series[i].shown && data.series[i].mark == mark)
        };
        for s in lines(Mark::Area) {
            for (top, bottom) in self.runs(s) {
                let color = self.color(s);
                let (strength, end) = if data.stacked {
                    (0.5, 1.0)
                } else {
                    (0.3, 0.08)
                };
                let high = match self.window {
                    Some(_) => self.area.y,
                    None => top.iter().map(|p| p.y).fold(f32::INFINITY, f32::min),
                };
                let low = bottom.iter().map(|p| p.y).fold(high, f32::max);
                let slices = top
                    .windows(2)
                    .zip(bottom.windows(2))
                    .map(|(t, b)| Shape::Slice {
                        x: (t[0].x, t[1].x),
                        top: (t[0].y, t[1].y),
                        bottom: (b[0].y, b[1].y),
                        fade: (high, low, end),
                    });
                let fill = color.with_alpha(color.a * strength);
                self.shapes(out, slices, fill, reveal.intersect(self.plot_clip()));
            }
        }
        for s in lines(Mark::Area).chain(lines(Mark::Line)) {
            let clip = reveal.intersect(self.plot_clip());
            for (top, _) in self.runs(s) {
                if let [only] = top[..] {
                    self.shapes(out, [Shape::disc(only, 3.0)], self.color(s), clip);
                }
                self.shapes(out, Shape::polyline(&top, 2.0), self.color(s), clip);
            }
            if data.markers {
                for i in self.values_drawn(s) {
                    if let Some(at) = self.point(s, i) {
                        self.marker(out, at, 3.5, self.color(s), clip);
                    }
                }
            }
        }
    }

    /// The plot, and room for half a line at its edges, but not where a window cuts lines off.
    fn plot_clip(&self) -> Rect {
        self.in_window(self.area.outset(3.0))
    }

    /// The values of a series that have a part in the picture.
    fn values_drawn(&self, s: usize) -> Range<usize> {
        let count = self.spans[s].len();
        match self.window {
            Some(_) => {
                let drawn = self.drawn();
                drawn.start.min(count)..drawn.end.min(count)
            }
            None => 0..count,
        }
    }

    /// The edge of an area that ends at `v`. Without axes, one at the bottom of the scale goes all the
    /// way down.
    fn floor(&self, v: f64) -> f32 {
        if self.data.bare && v <= self.values.lo {
            self.size.height
        } else {
            self.y(v)
        }
    }

    /// The unbroken stretches of a line, each with the edge its area ends at. A line given as points
    /// may turn back, so it is neither thinned nor smoothed.
    fn runs(&self, s: usize) -> Vec<(Vec<Point>, Vec<Point>)> {
        let zero = 0f64.clamp(self.values.lo, self.values.hi);
        let mut runs = Vec::new();
        let mut run: (Vec<Point>, Vec<Point>) = Default::default();
        for i in self.values_drawn(s) {
            let from = self.spans[s][i].0;
            match self.point(s, i) {
                Some(p) => {
                    run.0.push(p);
                    let base = if from == 0.0 { zero } else { from };
                    run.1.push(Point::new(p.x, self.floor(base)));
                }
                None if !run.0.is_empty() => runs.push(std::mem::take(&mut run)),
                None => {}
            }
        }
        if !run.0.is_empty() {
            runs.push(run);
        }
        let ordered = self.data.series[s].xs.is_none();
        for (top, bottom) in &mut runs {
            if ordered && top.len() as f32 > self.area.width * self.px * 2.0 && !self.data.stacked {
                *top = thinned(top, self.px);
                let y = self.floor(zero);
                *bottom = top.iter().map(|p| Point::new(p.x, y)).collect();
            } else if ordered && self.data.smooth {
                *top = smooth(top, self.px);
                *bottom = smooth(bottom, self.px);
            }
            if ordered {
                straighten(top, bottom, self.px);
            }
        }
        runs
    }

    /// A dot with a ring of the surface around it, so that it stays legible over lines.
    fn marker(&self, out: &mut Commands, at: Point, radius: f32, color: Color, clip: Rect) {
        self.shapes(out, [Shape::disc(at, radius + GAP)], self.ink.surface, clip);
        self.shapes(out, [Shape::disc(at, radius)], color, clip);
    }

    fn draw_points(&self, out: &mut Commands, hit: Option<Hit>) {
        for (s, series) in self.data.series.iter().enumerate() {
            if !series.shown || series.mark != Mark::Points {
                continue;
            }
            let mut order: Vec<usize> = (0..series.values.len()).collect();
            if series.sizes.is_some() {
                order.sort_by(|&a, &b| self.dot(series, b).total_cmp(&self.dot(series, a)));
            }
            let color = self.color(s);
            for i in order {
                let Some(at) = self.point(s, i) else { continue };
                let radius = self.dot(series, i) * self.ink.progress;
                let clip = self.all();
                if series.sizes.is_some() {
                    let fill = color.with_alpha(color.a * 0.45);
                    self.shapes(out, [Shape::disc(at, radius)], fill, clip);
                    let ring = Shape::Sector {
                        center: at,
                        inner: (radius - 1.5).max(0.5),
                        outer: radius,
                        start: 0.0,
                        end: TAU,
                        gap: 0.0,
                        corner_radius: 0.0,
                    };
                    self.shapes(out, [ring], color, clip);
                } else {
                    let ring = self.ink.surface;
                    self.shapes(out, [Shape::disc(at, radius + 1.0)], ring, clip);
                    self.shapes(out, [Shape::disc(at, radius)], color, clip);
                }
                if hit == Some(Hit::Point(s, i)) {
                    let halo = Shape::disc(at, radius + 5.0);
                    self.shapes(out, [halo], color.with_alpha(0.25), clip);
                }
            }
        }
    }

    /// Dots where the crosshair meets the lines.
    fn draw_focus_dots(&self, out: &mut Commands, hit: Option<Hit>) {
        for (s, series) in self.data.series.iter().enumerate() {
            let line = matches!(series.mark, Mark::Line | Mark::Area);
            let i = match hit {
                Some(Hit::Label(i)) if series.xs.is_none() => i,
                Some(Hit::Point(on, i)) if on == s => i,
                _ => continue,
            };
            if series.shown
                && line
                && let Some(at) = self.point(s, i)
            {
                self.marker(out, at, 4.5, series.color, self.all());
            }
        }
    }

    fn draw_references(&self, out: &mut Commands) {
        const DASH: f32 = 6.0;
        const FREE: f32 = 4.0;
        let area = self.area;
        let thick = self.line_width(1.5);
        for reference in &self.data.references {
            let value = &reference.0;
            if *value < self.values.lo || *value > self.values.hi {
                continue;
            }
            let color = self.ink.muted;
            let text = self.reference_name(reference);
            let style = (self.ink.font, TEXT, self.ink.text);
            let length = if self.horizontal {
                area.height
            } else {
                area.width
            };
            let dashes = (0..(length / (DASH + FREE)).ceil() as usize).map(|i| {
                let from = i as f32 * (DASH + FREE);
                (from, DASH.min(length - from))
            });
            if self.horizontal {
                let x = self.snap(area.x + self.along(*value) - thick * 0.5);
                for (from, long) in dashes {
                    self.rect(out, Rect::new(x, area.y + from, thick, long), color);
                }
                let half = self.width(&text) * 0.5;
                let x = x.min(self.size.width - half).max(half);
                self.text(out, &text, (x, area.y - 8.0), Anchor::Middle, style);
            } else {
                let y = self.snap(self.y(*value) - thick * 0.5);
                for (from, long) in dashes {
                    self.rect(out, Rect::new(area.x + from, y, long, thick), color);
                }
                let text = self.fitted(&text, self.size.width - area.right() - 7.0);
                self.text(out, &text, (area.right() + 7.0, y), Anchor::Start, style);
            }
        }
    }

    fn draw_candles(&self, out: &mut Commands) {
        let width = (self.band() * 0.64).min(CANDLE);
        let width = (width * self.px).floor().max(1.0) / self.px;
        let stem = self.line_width(1.0);
        let mut reveal = self.all();
        reveal.width *= self.ink.progress;
        let reveal = self.in_window(reveal);
        for i in self.drawn() {
            let candle = &self.data.candles[i];
            let values = [candle.open, candle.high, candle.low, candle.close];
            if values.iter().any(|v| !v.is_finite()) {
                continue;
            }
            let [open, high, low, close] = values.map(|v| self.snap(self.y(v)));
            let rising = candle.close >= candle.open;
            let color = if rising { self.ink.rise } else { self.ink.fall };
            let x = self.snap(self.category(i) - width * 0.5);
            let middle = self.snap(x + (width - stem) * 0.5);
            let (top, bottom) = (open.min(close), open.max(close));
            let mut boxed = |rect: Rect, fill: Color, border: f32, radius: f32| {
                out.push(DrawCommand::Rect {
                    rect,
                    clip: reveal,
                    color: fill,
                    corner_radius: radius,
                    border_width: border,
                    border_color: color,
                });
            };
            boxed(
                Rect::new(middle, high, stem, (top - high).max(0.0)),
                color,
                0.0,
                0.0,
            );
            boxed(
                Rect::new(middle, bottom, stem, (low - bottom).max(0.0)),
                color,
                0.0,
                0.0,
            );
            let body = Rect::new(x, top, width, (bottom - top).max(stem));
            let radius = self.ink.radius.min(1.5);
            if rising && width > 4.0 * stem && body.height > 3.0 * stem {
                boxed(body, self.ink.surface, self.line_width(1.25), radius);
            } else {
                boxed(body, color, 0.0, radius.min(body.height * 0.5));
            }
        }
    }

    fn hole(&self, radius: f32) -> f32 {
        if self.data.kind == (Kind::Pie { donut: true }) {
            radius * 0.64
        } else {
            0.0
        }
    }

    fn draw_pie(&self, out: &mut Commands, donut: bool, hit: Option<Hit>) {
        let (center, radius) = self.circle();
        let shown = self.data.series.iter().filter(|s| s.shown);
        let parts = shown.filter(|s| s.values[0] > 0.0).count();
        for (i, (start, end)) in self.slices().into_iter().enumerate() {
            if end - start <= 0.0 {
                continue;
            }
            let grown = if hit == Some(Hit::Slice(i)) { 4.0 } else { 0.0 };
            let arc = (end - start) * radius;
            let whole = Shape::Sector {
                center,
                inner: self.hole(radius),
                outer: radius + grown,
                start,
                end,
                gap: if parts > 1 && arc > 2.0 * GAP {
                    GAP
                } else {
                    0.0
                },
                corner_radius: self.ink.radius.min(arc * 0.2),
            };
            self.shapes(out, [whole], self.color(i), self.all());
        }
        if donut && !self.data.bare {
            let shown = self.data.series.iter().filter(|s| s.shown);
            let total = self.data.value(shown.map(|s| s.values[0]).sum());
            let room = self.hole(radius) * 1.5;
            let mut size = (radius * 0.3).clamp(12.0, 30.0);
            size *= (room / self.ink.strong.measure_width(size, &total)).min(1.0);
            let labelled = !self.data.center.is_empty();
            let up = if labelled { size * 0.32 } else { 0.0 };
            let style = (self.ink.strong, size, self.ink.text);
            let at = (center.x, center.y - up);
            self.text(out, &total, at, Anchor::Middle, style);
            if labelled {
                let text = self.fitted(&self.data.center, room);
                let at = (center.x, center.y + size * 0.32 + 9.0);
                self.text(out, &text, at, Anchor::Middle, self.small());
            }
        }
    }

    fn draw_radar(&self, out: &mut Commands, hit: Option<Hit>) {
        let all = self.all();
        let hair = self.line_width(1.0);
        let n = self.count;
        let ticks = if self.data.bare {
            Vec::new()
        } else {
            self.values.ticks()
        };
        for v in ticks {
            let share = self.values.at(v);
            if share <= 0.0 {
                continue;
            }
            let ring: Vec<Point> = (0..n).map(|i| self.spoke(i, share)).collect();
            let color = if share > 0.999 {
                self.ink.axis
            } else {
                self.ink.grid
            };
            self.shapes(out, closed(&ring, hair), color, all);
        }
        let spokes = if self.data.bare { 0 } else { n };
        for i in 0..spokes {
            let on = hit == Some(Hit::Label(i));
            let color = if on { self.ink.axis } else { self.ink.grid };
            let spoke = Shape::polyline(&[self.spoke(i, 0.0), self.spoke(i, 1.0)], hair);
            self.shapes(out, spoke, color, all);
            let (center, radius) = self.circle();
            let at = self.spoke(i, 1.0 + 11.0 / radius);
            let anchor = match at.x - center.x {
                x if x > 2.0 => Anchor::Start,
                x if x < -2.0 => Anchor::End,
                _ => Anchor::Middle,
            };
            let text = match anchor {
                Anchor::Start => self.fitted(self.name(i), self.size.width - at.x),
                Anchor::End => self.fitted(self.name(i), at.x),
                Anchor::Middle => self.name(i).to_owned(),
            };
            let ink = if on { self.ink.text } else { self.ink.muted };
            let style = (self.ink.font, TEXT, ink);
            self.text(out, &text, (at.x, at.y), anchor, style);
        }
        for (s, series) in self.data.series.iter().enumerate() {
            if !series.shown {
                continue;
            }
            let color = self.color(s);
            let corners: Vec<Point> = (0..n)
                .map(|i| {
                    let v = finite(series.values.get(i).copied().unwrap_or(0.0));
                    let share = self.values.at(v).clamp(0.0, 1.0);
                    self.spoke(i, share * self.ink.progress)
                })
                .collect();
            if series.mark == Mark::Area {
                let apex = self.spoke(0, 0.0);
                let fans = (0..n).map(|i| Shape::Fan {
                    apex,
                    from: corners[i],
                    to: corners[(i + 1) % n],
                });
                self.shapes(out, fans, color.with_alpha(color.a * 0.18), all);
            }
            self.shapes(out, closed(&corners, 2.0), color, all);
            for (i, &corner) in corners.iter().enumerate() {
                let on = hit == Some(Hit::Label(i));
                if on || self.data.markers {
                    self.marker(out, corner, if on { 4.5 } else { 3.0 }, color, all);
                }
            }
        }
    }

    fn draw_heatmap(&self, out: &mut Commands, hit: Option<Hit>) {
        let Some((lo, hi)) = heat_range(self.data) else {
            return;
        };
        let every = (15.0 / (self.area.height / self.data.series.len() as f32))
            .ceil()
            .max(1.0) as usize;
        for (r, series) in self.data.series.iter().enumerate() {
            for c in self.drawn() {
                let v = series.values.get(c).copied().unwrap_or(f64::NAN);
                if !v.is_finite() {
                    continue;
                }
                let cell = self.cell(r, c);
                let color = self.ink.heat(v, lo, hi);
                let radius = self.ink.radius.min(3.0);
                let on = hit == Some(Hit::Cell(r, c));
                out.push(DrawCommand::Rect {
                    rect: cell,
                    clip: self.in_window(self.all()),
                    color: color.with_alpha(color.a * self.ink.progress),
                    corner_radius: radius.min(cell.width.min(cell.height) * 0.5),
                    border_width: if on { self.line_width(2.0) } else { 0.0 },
                    border_color: self.ink.text,
                });
                if self.data.value_labels && self.is_whole(cell) {
                    let text = self.data.value(v);
                    if self.width(&text) + 6.0 <= cell.width && cell.height >= 14.0 {
                        let ink = if contrast(self.ink.text, color)
                            >= contrast(self.ink.surface, color)
                        {
                            self.ink.text
                        } else {
                            self.ink.surface
                        };
                        let at = (cell.x + cell.width * 0.5, cell.y + cell.height * 0.5);
                        self.text(out, &text, at, Anchor::Middle, (self.ink.font, TEXT, ink));
                    }
                }
            }
            if r % every == 0 && !self.data.bare {
                let cell = self.cell(r, 0);
                let text = self.fitted(&series.name, self.area.x - 8.0);
                let at = (self.area.x - 8.0, cell.y + cell.height * 0.5);
                self.text(out, &text, at, Anchor::End, self.small());
            }
        }
        if self.data.bare {
            return;
        }
        if let Some(ticks) = &self.data.ticks {
            self.draw_ticks(out, ticks);
            return;
        }
        let widest = (0..self.count)
            .map(|i| self.width(self.name(i)))
            .fold(0.0, f32::max);
        let every = ((widest + 6.0) / self.band()).ceil().max(1.0) as usize;
        if self.window.is_some() {
            self.draw_names(out, every);
            return;
        }
        for c in (0..self.count).step_by(every) {
            let cell = self.cell(0, c);
            self.below_axis(out, self.name(c), cell.x + cell.width * 0.5);
        }
    }
}

/// The outline of a polygon: a line around it once, with a neighbour at either end that only shapes
/// the joins and is dropped.
fn closed(corners: &[Point], width: f32) -> Vec<Shape> {
    let n = corners.len();
    if n < 3 {
        return Vec::new();
    }
    let path: Vec<Point> = (0..n + 3).map(|i| corners[(i + n - 1) % n]).collect();
    let mut line = Shape::polyline(&path, width);
    if line.len() == n + 2 {
        line.pop();
        line.remove(0);
    }
    line
}

/// The highest and lowest point of every pixel column, in order: more can't be seen.
fn thinned(points: &[Point], px: f32) -> Vec<Point> {
    let column = |p: &Point| (p.x * px).floor();
    let mut out = Vec::new();
    for column in points.chunk_by(|a, b| column(a) == column(b)) {
        let by_y = |a: &&Point, b: &&Point| a.y.total_cmp(&b.y);
        let (Some(low), Some(high)) = (column.iter().min_by(by_y), column.iter().max_by(by_y))
        else {
            continue;
        };
        let mut pair = [*low, *high];
        pair.sort_by(|a, b| a.x.total_cmp(&b.x));
        out.extend(pair);
    }
    out
}

/// Leaves out the points of a line and of its area's edge that lie on the straight way between their
/// neighbours, to a fraction of a pixel no eye or display tells apart. Idle stretches of a history
/// are then one piece instead of one per value.
fn straighten(top: &mut Vec<Point>, bottom: &mut Vec<Point>, px: f32) {
    let off = 1.0 / (256.0 * px);
    let open = [(f32::NEG_INFINITY, f32::INFINITY); 2];
    let mut kept = 1;
    // The slopes, from the latest point kept, that pass close enough to every one since.
    let mut slopes = open;
    for i in 1..top.len() {
        let slope = |edge: &[Point], from: usize, by: f32| {
            (edge[i].y + by - edge[from].y) / (edge[i].x - edge[from].x).max(1e-6)
        };
        let reached = [&top[..], &bottom[..]]
            .iter()
            .zip(slopes)
            .all(|(edge, (low, high))| (low..=high).contains(&slope(edge, kept - 1, 0.0)));
        if !reached {
            // Points move down in place, so the one before `i` is still where it was.
            top[kept] = top[i - 1];
            bottom[kept] = bottom[i - 1];
            kept += 1;
            slopes = open;
        }
        for (edge, (low, high)) in [&top[..], &bottom[..]].iter().zip(&mut slopes) {
            *low = low.max(slope(edge, kept - 1, -off));
            *high = high.min(slope(edge, kept - 1, off));
        }
    }
    if let Some(last) = top.len().checked_sub(1).filter(|&last| last >= kept) {
        top[kept] = top[last];
        bottom[kept] = bottom[last];
        kept += 1;
    }
    top.truncate(kept);
    bottom.truncate(kept);
}

/// A curve through `points` that never rises or falls where they don't (monotone cubic), as
/// short straight pieces. Points at the same places give pieces at the same places.
fn smooth(points: &[Point], px: f32) -> Vec<Point> {
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    let slope: Vec<f32> = points
        .windows(2)
        .map(|p| (p[1].y - p[0].y) / (p[1].x - p[0].x).max(1e-6))
        .collect();
    let mut tangent = vec![0.0; n];
    tangent[0] = slope[0];
    tangent[n - 1] = slope[n - 2];
    for i in 1..n - 1 {
        let (a, b) = (slope[i - 1], slope[i]);
        tangent[i] = if a * b <= 0.0 {
            0.0
        } else {
            2.0 * a * b / (a + b)
        };
    }
    let mut out = vec![points[0]];
    for i in 0..n - 1 {
        let (p, q) = (points[i], points[i + 1]);
        let width = q.x - p.x;
        let steps = (width * px / 2.0).ceil().clamp(1.0, 64.0) as usize;
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            let (t2, t3) = (t * t, t * t * t);
            let y = (2.0 * t3 - 3.0 * t2 + 1.0) * p.y
                + (t3 - 2.0 * t2 + t) * width * tangent[i]
                + (3.0 * t2 - 2.0 * t3) * q.y
                + (t3 - t2) * width * tangent[i + 1];
            out.push(Point::new(p.x + width * t, y));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(ys: &[f32]) -> Vec<Point> {
        let at = |(i, &y): (usize, &f32)| Point::new(i as f32 * 20.0, y);
        ys.iter().enumerate().map(at).collect()
    }

    #[test]
    fn straight_stretches_become_one_piece() {
        let ys = [5.0, 5.0, 5.0, 5.0, 9.0, 13.0, 17.0, 2.0, 5.0, 5.0];
        let mut top = points(&ys);
        let mut bottom = points(&[20.0; 10]);
        straighten(&mut top, &mut bottom, 1.0);
        let places: Vec<f32> = top.iter().map(|p| p.x / 20.0).collect();
        assert_eq!(places, [0.0, 3.0, 6.0, 7.0, 8.0, 9.0]);
        assert!(top.iter().zip(&bottom).all(|(a, b)| a.x == b.x));
        // A gentle curve must not drift away one tiny step at a time.
        let ys: Vec<f32> = (0..200).map(|i| (i * i) as f32 * 1e-4).collect();
        let curve = points(&ys);
        let mut top = curve.clone();
        straighten(&mut top, &mut points(&[20.0; 200]), 1.0);
        assert!(top.len() < 200);
        for p in &curve {
            let i = top.partition_point(|q| q.x < p.x).max(1);
            let (a, b) = (top[i - 1], top[i]);
            let y = a.y + (b.y - a.y) * (p.x - a.x) / (b.x - a.x);
            assert!((y - p.y).abs() < 0.01, "{p:?} became {y}");
        }
        for few in 0..3 {
            let mut top = points(&[1.0; 2][..few.min(2)]);
            let mut bottom = top.clone();
            straighten(&mut top, &mut bottom, 1.0);
            assert_eq!(top.len(), few.min(2));
        }
    }

    #[test]
    fn smoothing_stays_between_its_points() {
        let ys = [0.0, 10.0, 10.0, 80.0, 5.0];
        let curve = smooth(&points(&ys), 2.0);
        for (i, pair) in ys.windows(2).enumerate() {
            let (lo, hi) = (pair[0].min(pair[1]) - 1e-3, pair[0].max(pair[1]) + 1e-3);
            let (from, to) = (i as f32 * 20.0, (i + 1) as f32 * 20.0);
            for p in curve.iter().filter(|p| p.x >= from && p.x <= to) {
                assert!(p.y >= lo && p.y <= hi, "{p:?}");
            }
        }
    }

    #[test]
    fn thinning_keeps_peaks() {
        let mut line: Vec<Point> = (0..10_000)
            .map(|i| Point::new(i as f32 * 0.01, 5.0))
            .collect();
        line[5_003].y = -40.0;
        let thin = thinned(&line, 1.0);
        assert!(thin.len() <= 202, "{}", thin.len());
        assert!(thin.iter().any(|p| p.y == -40.0));
    }
}
