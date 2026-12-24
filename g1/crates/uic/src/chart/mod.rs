//! Charts: `Chart` collects data and options, `build` turns it into an element with a legend,
//! tooltips and keyboard access. `plot` lays the data out and draws it, `scale` picks ticks and
//! colors. See `docs/uic/index.md`.

mod plot;
mod scale;

use std::sync::Arc;

use g1_ui::{
    Align, Color, Element, ElementId, InputEvent, Key, Length, Motion, OverlayOptions, Point, Side,
    Size as Area, canvas_with, column, div, label, row, with_cx,
};

use crate::theme::current_theme;
use crate::tr;
use plot::{Hit, Ink, Layout};

/// The price range of one period, for [`candlestick_chart`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Candle {
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Line,
    Area,
    Bar,
    Points,
}

#[derive(Clone, Debug)]
struct Series {
    name: String,
    mark: Mark,
    values: Vec<f64>,
    /// Positions on a numeric x axis; without them values belong to the labels in order.
    xs: Option<Vec<f64>>,
    /// Bubble sizes.
    sizes: Option<Vec<f64>>,
    /// Chosen by the caller.
    own_color: Option<Color>,
    color: Color,
    shown: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Axes,
    /// Each series is a slice with one value.
    Pie {
        donut: bool,
    },
    Radar,
    /// Each series is a row.
    Heatmap,
    Candles,
}

type Format = Arc<dyn Fn(f64) -> String + Send + Sync>;

/// Everything about a chart but its size.
struct Data {
    kind: Kind,
    labels: Vec<String>,
    series: Vec<Series>,
    candles: Vec<Candle>,
    references: Vec<(f64, String)>,
    format: Option<Format>,
    range: Option<(f64, f64)>,
    x_title: String,
    y_title: String,
    center: String,
    stacked: bool,
    horizontal: bool,
    smooth: bool,
    markers: bool,
    value_labels: bool,
    /// Bars touch, as in a histogram.
    dense: bool,
    /// The first position the category axis shows, and how many values it spans.
    window: Option<(f64, f64)>,
    /// What stands under the axis in place of labels, and where: `0..1` across the plot.
    ticks: Option<Vec<(f64, String)>>,
    /// Nothing but marks.
    bare: bool,
}

impl Data {
    /// A value as tooltips and labels show it.
    fn value(&self, v: f64) -> String {
        match &self.format {
            Some(format) if v.is_finite() => format(v),
            _ => scale::full(v),
        }
    }
}

/// A chart being put together. Start one with [`chart`], [`pie_chart`], [`donut_chart`],
/// [`radar_chart`], [`heatmap_chart`] or [`candlestick_chart`], add series and options, and end
/// with [`Chart::build`].
pub struct Chart {
    id: String,
    data: Data,
    height: f32,
    legend: bool,
}

/// A chart with axes, for any mix of [`Chart::line`], [`Chart::area`] and [`Chart::bar`] over
/// [`Chart::labels`], or of [`Chart::points`], [`Chart::bubbles`] and [`Chart::xy_line`] over a
/// numeric x axis. The id keeps its state from frame to frame.
pub fn chart(id: &str) -> Chart {
    Chart::new(id, Kind::Axes)
}

/// Shares of a whole. Past eight slices, the smallest are put together as "Other".
pub fn pie_chart(id: &str, slices: &[(&str, f64)]) -> Chart {
    Chart::new(id, Kind::Pie { donut: false }).slices(slices)
}

/// A [`pie_chart`] with a hole, which shows the total; see [`Chart::center_label`].
pub fn donut_chart(id: &str, slices: &[(&str, f64)]) -> Chart {
    Chart::new(id, Kind::Pie { donut: true }).slices(slices)
}

/// Compares series, added with [`Chart::area`] or [`Chart::line`], over several `axes` that share
/// one scale.
pub fn radar_chart(id: &str, axes: &[&str]) -> Chart {
    Chart::new(id, Kind::Radar).labels(axes)
}

/// A grid of cells colored by value, one slice of `values` per row. Values on both sides of zero
/// get a color for each side.
pub fn heatmap_chart<R: AsRef<[f64]>>(
    id: &str,
    columns: &[&str],
    rows: &[&str],
    values: &[R],
) -> Chart {
    let mut chart = Chart::new(id, Kind::Heatmap).labels(columns);
    for (name, values) in rows.iter().zip(values) {
        chart = chart.series(name, Mark::Bar, values.as_ref().to_vec());
    }
    chart
}

/// Open, high, low and close per label. Rising periods are hollow, falling ones filled.
pub fn candlestick_chart(id: &str, labels: &[&str], candles: &[Candle]) -> Chart {
    let mut chart = Chart::new(id, Kind::Candles).labels(labels);
    chart.data.candles = candles.to_vec();
    chart
}

impl Chart {
    fn new(id: &str, kind: Kind) -> Chart {
        Chart {
            id: id.to_owned(),
            data: Data {
                kind,
                labels: Vec::new(),
                series: Vec::new(),
                candles: Vec::new(),
                references: Vec::new(),
                format: None,
                range: None,
                x_title: String::new(),
                y_title: String::new(),
                center: String::new(),
                stacked: false,
                horizontal: false,
                smooth: false,
                markers: false,
                value_labels: false,
                dense: false,
                window: None,
                ticks: None,
                bare: false,
            },
            height: 260.0,
            legend: true,
        }
    }

    fn series(mut self, name: &str, mark: Mark, values: Vec<f64>) -> Chart {
        self.data.series.push(Series {
            name: name.to_owned(),
            mark,
            values,
            xs: None,
            sizes: None,
            own_color: None,
            color: Color::TRANSPARENT,
            shown: true,
        });
        self
    }

    fn xy(self, name: &str, mark: Mark, points: impl Iterator<Item = (f64, f64)>) -> Chart {
        let (xs, ys) = points.unzip();
        let mut chart = self.series(name, mark, ys);
        if let Some(series) = chart.data.series.last_mut() {
            series.xs = Some(xs);
        }
        chart
    }

    fn slices(mut self, slices: &[(&str, f64)]) -> Chart {
        let size = |v: f64| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let mut order: Vec<usize> = (0..slices.len()).collect();
        order.sort_by(|&a, &b| size(slices[b].1).total_cmp(&size(slices[a].1)));
        let kept = if slices.len() > scale::HUES {
            &order[..scale::HUES - 1]
        } else {
            &order[..]
        };
        let mut other = 0.0;
        for (i, &(name, value)) in slices.iter().enumerate() {
            if kept.contains(&i) {
                self = self.series(name, Mark::Bar, vec![size(value)]);
            } else {
                other += size(value);
            }
        }
        if kept.len() < slices.len() {
            self = self.series(&tr!("Other"), Mark::Bar, vec![other]);
        }
        self
    }

    /// The names along the category axis, one per value.
    pub fn labels<S: AsRef<str>>(mut self, labels: &[S]) -> Chart {
        self.data.labels = labels.iter().map(|l| l.as_ref().to_owned()).collect();
        self
    }

    /// A line through one value per label; `f64::NAN` leaves a gap.
    pub fn line(self, name: &str, values: &[f64]) -> Chart {
        self.series(name, Mark::Line, values.to_vec())
    }

    /// A line with the area under it filled.
    pub fn area(self, name: &str, values: &[f64]) -> Chart {
        self.series(name, Mark::Area, values.to_vec())
    }

    /// Bars, side by side with those of other series unless [`Chart::stacked`].
    pub fn bar(self, name: &str, values: &[f64]) -> Chart {
        self.series(name, Mark::Bar, values.to_vec())
    }

    /// Dots at `(x, y)`.
    pub fn points(self, name: &str, points: &[(f64, f64)]) -> Chart {
        self.xy(name, Mark::Points, points.iter().copied())
    }

    /// Dots at `(x, y)` whose areas are in proportion to the third number.
    pub fn bubbles(self, name: &str, points: &[(f64, f64, f64)]) -> Chart {
        let sizes = points.iter().map(|p| p.2).collect();
        let mut chart = self.xy(name, Mark::Points, points.iter().map(|p| (p.0, p.1)));
        if let Some(series) = chart.data.series.last_mut() {
            series.sizes = Some(sizes);
        }
        chart
    }

    /// A line through `(x, y)` points, in the order given.
    pub fn xy_line(self, name: &str, points: &[(f64, f64)]) -> Chart {
        self.xy(name, Mark::Line, points.iter().copied())
    }

    /// How often `values` fall into each of about `bins` equal ranges with round ends, as touching
    /// bars. It sets the labels too, so it is a chart's only series.
    pub fn histogram(mut self, name: &str, values: &[f64], bins: usize) -> Chart {
        let finite = || values.iter().copied().filter(|v| v.is_finite());
        let lo = finite().fold(f64::INFINITY, f64::min);
        let hi = finite().fold(f64::NEG_INFINITY, f64::max);
        let mut counts = Vec::new();
        if lo <= hi {
            let ranges = scale::Scale::new(lo, hi, bins.clamp(1, 1000) as f64, false);
            let count = ((ranges.hi - ranges.lo) / ranges.step).round().max(1.0) as usize;
            counts = vec![0.0; count];
            for v in finite() {
                let bin = (v - ranges.lo) / ranges.step + 1e-9;
                counts[(bin as usize).min(count - 1)] += 1.0;
            }
            let edge = |i: usize| scale::full(ranges.lo + i as f64 * ranges.step);
            self.data.labels = (0..count)
                .map(|i| format!("{}–{}", edge(i), edge(i + 1)))
                .collect();
        }
        self.data.dense = true;
        self.series(name, Mark::Bar, counts)
    }

    /// The color of the series or slice added last, in place of one from the palette.
    pub fn color(mut self, color: Color) -> Chart {
        if let Some(series) = self.data.series.last_mut() {
            series.own_color = Some(color);
        }
        self
    }

    /// The chart's height without the legend, 260 unless set and at least 40 unless
    /// [`Chart::bare`].
    pub fn height(mut self, height: f32) -> Chart {
        self.height = height;
        self
    }

    /// Piles bars on bars and areas on areas.
    pub fn stacked(mut self) -> Chart {
        self.data.stacked = true;
        self
    }

    /// Lays bars on their side, for long labels. Charts with other marks stay upright.
    pub fn horizontal(mut self) -> Chart {
        self.data.horizontal = true;
        self
    }

    /// Rounds lines and areas without going past their values.
    pub fn smooth(mut self) -> Chart {
        self.data.smooth = true;
        self
    }

    /// Puts a dot on every value of a line.
    pub fn markers(mut self) -> Chart {
        self.data.markers = true;
        self
    }

    /// Writes values on bars and heatmap cells, where they fit.
    pub fn value_labels(mut self) -> Chart {
        self.data.value_labels = true;
        self
    }

    /// Fixes the ends of the value axis, which otherwise follow the data.
    pub fn range(mut self, min: f64, max: f64) -> Chart {
        self.data.range = Some((min, max));
        self
    }

    /// Shows positions `from..from + len` of the category axis, counted in values, so that `0.0` is
    /// the first value and `1.5` halfway between the second and the third. Raise `from` a little
    /// each frame to scroll; to drop the first value unseen, lower `from` by one with it while it is
    /// at least one, or two with [`Chart::smooth`]. Marks are cut off at the plot's edges, only values inside answer the
    /// pointer and the keyboard, and an automatic value axis fits the ones outside too. Pies, radars
    /// and charts with a numeric x axis have no such positions and ignore it, as they do a `len`
    /// that isn't above zero.
    pub fn window(mut self, from: f64, len: f64) -> Chart {
        let valid = from.is_finite() && len.is_finite() && len > 0.0;
        self.data.window = valid.then_some((from, len.max(1e-3)));
        self
    }

    /// Writes these texts under the plot in place of labels, `0.0` being its left edge and `1.0` its
    /// right one, wherever [`Chart::window`] is. One that would overlap another is left out, but
    /// never the last. Tooltips go on showing [`Chart::labels`]. Horizontal bars, pies and radars
    /// have no axis there and ignore it.
    pub fn ticks<S: AsRef<str>>(mut self, ticks: &[(f64, S)]) -> Chart {
        let mut ticks: Vec<(f64, String)> = ticks
            .iter()
            .filter(|(at, _)| at.is_finite())
            .map(|(at, text)| (at.clamp(0.0, 1.0), text.as_ref().to_owned()))
            .collect();
        ticks.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.data.ticks = Some(ticks);
        self
    }

    /// Draws the marks alone, over the whole element: no axes, grid, text, reference lines or
    /// legend, and no answer to the pointer or the keyboard. For small charts in lists and buttons,
    /// of any [`Chart::height`].
    pub fn bare(mut self) -> Chart {
        self.data.bare = true;
        self
    }

    /// Formats values in tooltips, labels and the value axis.
    pub fn format(mut self, format: impl Fn(f64) -> String + Send + Sync + 'static) -> Chart {
        self.data.format = Some(Arc::new(format));
        self
    }

    pub fn x_title(mut self, title: &str) -> Chart {
        title.clone_into(&mut self.data.x_title);
        self
    }

    pub fn y_title(mut self, title: &str) -> Chart {
        title.clone_into(&mut self.data.y_title);
        self
    }

    /// A dashed line across the chart at `value`, such as a target or a limit.
    pub fn reference(mut self, value: f64, name: &str) -> Chart {
        self.data.references.push((value, name.to_owned()));
        self
    }

    /// The text under the total in a donut.
    pub fn center_label(mut self, text: &str) -> Chart {
        text.clone_into(&mut self.data.center);
        self
    }

    /// Whether the legend shows when there is more than one series; it does unless set.
    pub fn legend(mut self, legend: bool) -> Chart {
        self.legend = legend;
        self
    }

    /// The chart as an element as wide as its parent. [`Element::selected`] is the index of the
    /// label, slice, cell (row by row) or point (series by series) clicked this frame.
    pub fn build(self) -> Element {
        let Chart {
            id,
            mut data,
            height,
            legend,
        } = self;
        let bare = data.bare;
        let height = height.max(if bare { 1.0 } else { 40.0 });
        if bare {
            data.references.clear();
            data.value_labels = false;
        }
        let t = current_theme();
        let base = ElementId::new(&id);
        let canvas_id = base.child(1);

        let scatter = data.series.iter().any(|s| s.mark == Mark::Points);
        let palette = scale::colors(&t, data.series.len().max(1), !scatter);
        for (series, color) in data.series.iter_mut().zip(palette) {
            series.color = series.own_color.unwrap_or(color);
        }
        let toggles = matches!(data.kind, Kind::Axes | Kind::Radar | Kind::Pie { .. })
            && data.series.len() > 1
            && legend
            && !bare;
        let mut focus_series = None;
        if toggles {
            for i in 0..data.series.len() {
                let key = base.child(100 + i as u64);
                let (clicked, hovered, hidden) = with_cx(|cx| {
                    let hidden = cx.get_state(key, 0.0) > 0.5;
                    (cx.is_clicked(key), cx.is_hovered(key), hidden)
                })
                .unwrap_or_default();
                data.series[i].shown = hidden == clicked;
                if hovered {
                    focus_series = Some(i);
                }
            }
            if data.series.iter().all(|s| !s.shown) {
                for (i, series) in data.series.iter_mut().enumerate() {
                    series.shown = true;
                    with_cx(|cx| cx.set_state(base.child(100 + i as u64), 0.0));
                }
            }
            for (i, series) in data.series.iter().enumerate() {
                let hidden = if series.shown { 0.0 } else { 1.0 };
                with_cx(|cx| cx.set_state(base.child(100 + i as u64), hidden));
            }
            focus_series = focus_series.filter(|&i| data.series[i].shown);
        }

        let progress = match t.motion {
            Motion::Off => 1.0,
            _ => with_cx(|cx| cx.appear(canvas_id))
                .unwrap_or(1.0)
                .clamp(0.0, 1.0),
        };
        let ink = Ink::new(&t, data.kind, progress, focus_series);
        let data = Arc::new(data);

        let cursor_key = base.child(2);
        // Only a chart that is pointed at or has the focus is laid out here as well as when drawn.
        let rect = with_cx(|cx| {
            let used = !bare && (cx.is_hovered(canvas_id) || cx.focused() == canvas_id);
            if !used && !bare && cx.get_state(cursor_key, -1.0) >= 0.0 {
                cx.set_state(cursor_key, -1.0);
            }
            cx.rect_of(canvas_id).filter(|_| used)
        })
        .flatten();
        let mut active = None;
        let mut clicked = None;
        if let Some(rect) = rect {
            let layout = Layout::new(&data, &ink, Area::new(rect.width, rect.height), 1.0);
            let (hovered, pressed, moved, mouse, focused, keys, cursor) = with_cx(|cx| {
                let moves = |e: &InputEvent| matches!(e, InputEvent::MouseMoved(_));
                (
                    cx.is_hovered(canvas_id),
                    cx.is_clicked(canvas_id),
                    cx.events().iter().any(moves),
                    cx.mouse_position(),
                    cx.focused() == canvas_id,
                    cx.key_presses(),
                    cx.get_state(cursor_key, -1.0),
                )
            })
            .unwrap_or((
                false,
                false,
                false,
                Point::default(),
                false,
                Vec::new(),
                -1.0,
            ));
            let mut cursor = (cursor >= 0.0).then_some(cursor as usize);
            let count = layout.targets();
            let places = if focused { layout.places() } else { Vec::new() };
            if let Some(last) = places.len().checked_sub(1) {
                let mut at = cursor.map(|i| places.partition_point(|&p| p < i).min(last));
                for press in &keys {
                    at = match (press.key, at) {
                        (Key::Right | Key::Down, None) | (Key::Home, _) => Some(0),
                        (Key::Left | Key::Up, None) | (Key::End, _) => Some(last),
                        (Key::Right | Key::Down, Some(i)) => Some((i + 1).min(last)),
                        (Key::Left | Key::Up, Some(i)) => Some(i.saturating_sub(1)),
                        (Key::Escape, _) => None,
                        _ => at,
                    };
                }
                if data.window.is_some() || !keys.is_empty() {
                    cursor = at.map(|i| places[i]);
                }
            } else {
                cursor = None;
            }
            let at = Point::new(mouse.x - rect.x, mouse.y - rect.y);
            if hovered
                && (moved || cursor.is_none())
                && let Some(hit) = layout.hit(at)
            {
                cursor = None;
                active = Some((hit, layout.beside(hit, at)));
            }
            if let Some(i) = cursor.filter(|&i| i < count) {
                let hit = layout.target(i);
                active = Some((hit, layout.anchor(hit)));
            }
            if pressed {
                clicked = active.map(|(hit, _)| layout.index(hit));
            }
            with_cx(|cx| cx.set_state(cursor_key, cursor.map_or(-1.0, |i| i as f32)));
        }

        let hit = active.map(|(hit, _)| hit);
        let drawn = (data.clone(), ink.clone());
        let picture = canvas_with(move |size, scale| {
            let (data, ink) = &drawn;
            Layout::new(data, ink, size, scale).draw(hit)
        })
        .id(canvas_id)
        .full_size();
        let picture = if bare { picture } else { picture.focusable() };
        let mut plot = div().full_width().height(height).child(picture);
        if let (Some((hit, at)), Some(rect)) = (active, rect) {
            let layout = Layout::new(&data, &ink, Area::new(rect.width, rect.height), 1.0);
            plot = plot.children(tip(&layout, hit, at, base.child(3), rect.width));
        }

        let mut out = column().id(base).full_width().gap(10.0);
        let pie = matches!(data.kind, Kind::Pie { .. });
        if pie && toggles {
            out = out.child(
                row()
                    .full_width()
                    .gap(20.0)
                    .align_center()
                    .child(plot.width(Length::Auto).grow(1.0))
                    .child(slice_legend(&data, &ink, base)),
            );
        } else {
            if toggles {
                let width = with_cx(|cx| match cx.rect_of(base) {
                    Some(rect) => rect.width,
                    None => {
                        cx.request_redraw();
                        cx.viewport().width
                    }
                })
                .unwrap_or(f32::INFINITY);
                out = out.child(series_legend(&data, &ink, base, width));
            } else if data.kind == Kind::Heatmap && legend && !bare {
                out = out.children(ramp_legend(&data, &ink));
            }
            out = out.child(plot);
        }
        out.mark_selected(clicked)
    }
}

const LEGEND_TEXT: f32 = 12.0;

/// The sample of a series' mark beside its name.
fn swatch(series: &Series, color: Color) -> Element {
    let sample = match series.mark {
        Mark::Line | Mark::Area => div().size(14.0, 3.0).rounded(1.5),
        Mark::Bar => div().size(10.0, 10.0).rounded(2.5),
        Mark::Points => div().size(9.0, 9.0).rounded(4.5),
    };
    sample.background(color).shrink(0.0)
}

fn legend_item(data: &Data, ink: &Ink, base: ElementId, i: usize) -> Element {
    let series = &data.series[i];
    let dim = if series.shown { 1.0 } else { 0.4 };
    row()
        .id(base.child(100 + i as u64))
        .gap(6.0)
        .align_center()
        .focusable()
        .opacity(dim)
        .child(swatch(series, series.color))
        .child(
            label(&series.name)
                .text_size(LEGEND_TEXT)
                .text_color(ink.muted)
                .nowrap(),
        )
}

/// Series names above the chart, on as many lines as they need.
fn series_legend(data: &Data, ink: &Ink, base: ElementId, width: f32) -> Element {
    const GAP: f32 = 16.0;
    let mut lines = column().gap(6.0);
    let mut line = row().gap(GAP);
    let mut used = 0.0;
    for (i, series) in data.series.iter().enumerate() {
        let item = 20.0 + ink.font.measure_width(LEGEND_TEXT, &series.name) + GAP;
        if used > 0.0 && used + item - GAP > width {
            lines = lines.child(std::mem::replace(&mut line, row().gap(GAP)));
            used = 0.0;
        }
        used += item;
        line = line.child(legend_item(data, ink, base, i));
    }
    lines.child(line)
}

/// Slice names beside a pie, with their shares.
fn slice_legend(data: &Data, ink: &Ink, base: ElementId) -> Element {
    let total: f64 = data
        .series
        .iter()
        .filter(|s| s.shown)
        .map(|s| s.values[0])
        .sum();
    let mut list = column().gap(8.0).shrink(0.0);
    for (i, series) in data.series.iter().enumerate() {
        let share = if series.shown && total > 0.0 {
            percent(series.values[0] / total)
        } else {
            "–".into()
        };
        list = list.child(
            legend_item(data, ink, base, i)
                .child(div().grow(1.0).min_width(12.0))
                .child(
                    label(share)
                        .text_size(LEGEND_TEXT)
                        .text_color(ink.text)
                        .medium_of(ink)
                        .nowrap(),
                ),
        );
    }
    list
}

/// The colors of a heatmap from its lowest value to its highest.
fn ramp_legend(data: &Data, ink: &Ink) -> Option<Element> {
    let (lo, hi) = plot::heat_range(data)?;
    let text = |v: f64| {
        label(data.value(v))
            .text_size(11.0)
            .text_color(ink.muted)
            .nowrap()
    };
    let mut steps = row().gap(1.0).align_center();
    for i in 0..9 {
        let v = lo + (hi - lo) * f64::from(i) / 8.0;
        steps = steps.child(div().size(14.0, 8.0).background(ink.heat(v, lo, hi)));
    }
    Some(
        row()
            .gap(8.0)
            .align(Align::Center)
            .child(text(lo))
            .child(steps)
            .child(text(hi)),
    )
}

fn percent(share: f64) -> String {
    let points = share * 100.0;
    if points > 0.0 && points < 10.0 {
        format!("{points:.1}%")
    } else {
        format!("{points:.0}%")
    }
}

trait MediumOf {
    fn medium_of(self, ink: &Ink) -> Element;
}

impl MediumOf for Element {
    /// The theme's own font has no medium weight to ask for, so only the built-in one gets it.
    fn medium_of(self, ink: &Ink) -> Element {
        self.font(ink.strong)
    }
}

/// The bubble naming the values at `hit`, beside `at` on the side with room, and the element it
/// hangs from.
fn tip(layout: &Layout, hit: Hit, at: Point, anchor: ElementId, width: f32) -> Vec<Element> {
    const TITLE: f32 = 11.5;
    const TEXT: f32 = 12.0;
    const PAD: f32 = 10.0;
    let ink = layout.ink;
    let t = current_theme();
    let p = &t.palette;
    let (title, rows) = layout.describe(hit);
    if title.is_empty() && rows.is_empty() {
        return Vec::new();
    }
    let mut bubble_width = ink.font.measure_width(TITLE, &title);
    for (_, name, value) in &rows {
        let row = 15.0
            + ink.font.measure_width(TEXT, name)
            + 18.0
            + ink.strong.measure_width(TEXT, value);
        bubble_width = bubble_width.max(row);
    }
    let bw = t.style.border_width.max(1.0);
    let bubble_width = bubble_width.ceil() + 2.0 * (PAD + bw) + 1.0;
    let mut body = column()
        .width(bubble_width)
        .padding_xy(PAD + bw, 8.0)
        .gap(4.0)
        .background(scale::surface(&t))
        .border(bw, p.border)
        .rounded(t.style.radius.min(8.0))
        .shadows(p.panel_shadow);
    if !title.is_empty() {
        body = body.child(label(title).text_size(TITLE).text_color(ink.muted).nowrap());
    }
    for (color, name, value) in rows {
        let key = div()
            .size(9.0, 3.0)
            .rounded(1.5)
            .background(color)
            .shrink(0.0);
        body = body.child(
            row()
                .gap(6.0)
                .align_center()
                .child(key)
                .child(
                    label(name)
                        .text_size(TEXT)
                        .text_color(ink.muted)
                        .nowrap()
                        .grow(1.0),
                )
                .child(
                    label(value)
                        .text_size(TEXT)
                        .text_color(ink.text)
                        .medium_of(ink)
                        .nowrap(),
                ),
        );
    }
    let x = if at.x + 14.0 + bubble_width > width && at.x > bubble_width + 14.0 {
        at.x - 14.0 - bubble_width
    } else {
        at.x + 14.0
    };
    let options = OverlayOptions {
        side: Side::Below,
        gap: 0.0,
        ..Default::default()
    };
    vec![
        div().id(anchor).absolute(x, at.y).size(0.0, 0.0),
        body.overlay(anchor, options),
    ]
}
