//! The Charts page (37).

use g1::ui::{Element, column, row, with_cx};
use g1::uic::{
    Candle, Chart, Tone, badge, candlestick_chart, chart, donut_chart, heatmap_chart, muted,
    pie_chart, radar_chart, segmented,
};

use crate::doc::{demo, p, page, props_table, sub};
use crate::state::Demo;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const PRO: [f64; 12] = [
    18.2, 21.5, 20.1, 26.4, 31.0, 29.3, 35.8, 41.2, 39.5, 46.9, 52.3, 58.1,
];
const TEAM: [f64; 12] = [
    9.4, 10.2, 13.8, 14.1, 13.2, 18.6, 21.9, 20.4, 25.7, 27.3, 31.8, 33.0,
];
const FREE: [f64; 12] = [
    4.1, 5.0, 4.6, 6.2, 7.9, 7.1, 8.8, 10.3, 9.7, 11.2, 12.9, 12.1,
];

/// Repeatable numbers in `0..1`, spread around the middle.
fn noise(seed: u32) -> impl Iterator<Item = f64> {
    let mut state = seed;
    let mut next = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(state >> 8) / f64::from(1u32 << 24)
    };
    std::iter::repeat_with(move || (next() + next() + next()) / 3.0)
}

/// The made-up load of core `core` in percent at a second.
fn load(core: u32, second: f64) -> f64 {
    let phase = f64::from(core) * 1.7;
    let slow = (second / 11.0 + phase).sin() * 26.0;
    let quick = (second * 1.9 + phase).sin() * (second * 0.37 + phase * 2.0).cos() * 18.0;
    (46.0 + slow + quick).clamp(0.0, 100.0)
}

/// The last minute, scrolling: 64 values starting two before the window, which `smooth` needs.
fn last_minute(id: &str, core: u32, time: f64) -> Chart {
    let first = time.floor();
    let seconds = || (0..64).map(|i| first + f64::from(i));
    let loads: Vec<f64> = seconds().map(|second| load(core, second)).collect();
    let labels: Vec<String> = seconds().map(|second| format!("Second {second}")).collect();
    chart(id)
        .labels(&labels)
        .area("Load", &loads)
        .smooth()
        .range(0.0, 100.0)
        .window(2.0 + time.fract(), 60.0)
}

fn live_charts() -> Element {
    let time = with_cx(|cx| {
        cx.request_redraw();
        cx.time()
    })
    .unwrap_or(0.0);
    let total = last_minute("chart-live", 0, time)
        .format(|v| format!("{v:.0}%"))
        .ticks(&[(0.0, "60 s"), (0.5, "30 s"), (1.0, "now")])
        .height(200.0)
        .build();
    let mut cores = row().gap(20.0);
    for core in 1..=4 {
        let small = last_minute(&format!("chart-core-{core}"), core, time)
            .bare()
            .height(36.0)
            .build();
        let name = muted(&format!("Core {core}"));
        cores = cores.child(
            row()
                .gap(8.0)
                .align_center()
                .child(small.width(60.0))
                .child(name),
        );
    }
    column().full_width().gap(16.0).child(total).child(cores)
}

fn dollars(v: f64) -> String {
    format!("${v:.0}K")
}

fn cloud(seed: u32, x: f64, y: f64) -> Vec<(f64, f64)> {
    let numbers: Vec<f64> = noise(seed).take(80).collect();
    numbers
        .chunks(2)
        .map(|n| {
            let along = (n[0] - 0.5) * 50.0;
            (x + along, y + along * 0.7 + (n[1] - 0.5) * 30.0)
        })
        .collect()
}

fn candles() -> (Vec<String>, Vec<Candle>) {
    let numbers: Vec<f64> = noise(11).take(40 * 3).collect();
    let mut price = 128.0;
    let days = numbers.chunks(3).map(|n| {
        let open = price;
        let close = open + (n[0] - 0.48) * 16.0;
        price = close;
        Candle {
            open,
            close,
            high: open.max(close) + n[1] * 4.0,
            low: open.min(close) - n[2] * 4.0,
        }
    });
    let days = days.collect();
    ((1..=40).map(|d| format!("Day {d}")).collect(), days)
}

pub(crate) fn charts_page(d: &mut Demo) -> Element {
    let style = segmented(
        "chart-style",
        &["Line", "Area", "Stacked area", "Bars", "Stacked bars"],
        d.chart_style,
    );
    if let Some(i) = style.selected() {
        d.chart_style = i;
    }
    let mut revenue = chart(&format!("chart-revenue-{}", d.chart_style))
        .labels(&MONTHS)
        .format(dollars)
        .y_title("Monthly revenue");
    for (name, values) in [("Pro", &PRO), ("Team", &TEAM), ("Free", &FREE)] {
        revenue = match d.chart_style {
            0 => revenue.line(name, values),
            1 | 2 => revenue.area(name, values),
            _ => revenue.bar(name, values),
        };
    }
    if matches!(d.chart_style, 2 | 4) {
        revenue = revenue.stacked();
    }
    let revenue = revenue.smooth().height(300.0).build();
    if let Some(i) = revenue.selected() {
        d.chart_pick = Some(i);
    }
    let picked = match d.chart_pick {
        Some(i) => badge(&format!("Clicked {}", MONTHS[i % 12]), Tone::Accent),
        None => muted("Hover for values, click a month, or click a name to hide its series."),
    };
    let hero = column()
        .full_width()
        .gap(14.0)
        .child(style)
        .child(revenue)
        .child(picked);

    let mixed = chart("chart-mixed")
        .labels(&MONTHS)
        .bar("Orders", &PRO.map(|v| (v * 21.0).round()))
        .line("Forecast", &PRO.map(|v| (v * 19.0 + 90.0).round()))
        .reference(1000.0, "Target")
        .smooth()
        .markers()
        .build();

    let languages = ["Rust", "TypeScript", "Python", "Go", "Shell"];
    let sideways = chart("chart-sideways")
        .labels(&languages)
        .bar("Lines", &[48_210.0, 31_870.0, 22_400.0, 12_950.0, 4_120.0])
        .horizontal()
        .value_labels()
        .height(200.0)
        .build();
    let change = chart("chart-change")
        .labels(&["Q1", "Q2", "Q3", "Q4", "Q1", "Q2"])
        .bar("Net change", &[12.0, -7.5, 4.2, 18.4, -11.0, 9.1])
        .value_labels()
        .height(200.0)
        .build();

    let shares = [
        ("Search", 4210.0),
        ("Direct", 2380.0),
        ("Social", 1460.0),
        ("Email", 890.0),
        ("Referral", 520.0),
    ];
    let pie = pie_chart("chart-pie", &shares).height(220.0).build();
    let donut = donut_chart("chart-donut", &shares)
        .center_label("Visits")
        .height(220.0)
        .build();

    let scatter = chart("chart-scatter")
        .points("Control", &cloud(3, 42.0, 38.0))
        .points("Variant A", &cloud(8, 58.0, 66.0))
        .points("Variant B", &cloud(21, 88.0, 46.0))
        .x_title("Latency (ms)")
        .y_title("Throughput")
        .build();
    let bubbles = chart("chart-bubbles")
        .bubbles(
            "Regions",
            &[
                (12.0, 31.0, 8.0),
                (22.0, 52.0, 30.0),
                (35.0, 40.0, 14.0),
                (41.0, 68.0, 52.0),
                (55.0, 57.0, 21.0),
                (63.0, 82.0, 38.0),
                (74.0, 61.0, 6.0),
            ],
        )
        .x_title("Market share (%)")
        .y_title("Satisfaction")
        .build();

    let samples: Vec<f64> = noise(5).take(1200).map(|v| v * 100.0).collect();
    let histogram = chart("chart-histogram")
        .histogram("Requests", &samples, 24)
        .x_title("Response time (ms)")
        .height(220.0)
        .build();

    let radar = radar_chart(
        "chart-radar",
        &[
            "Speed",
            "Safety",
            "Docs",
            "Tooling",
            "Ecosystem",
            "Learning",
        ],
    )
    .area("g1", &[92.0, 88.0, 70.0, 64.0, 45.0, 78.0])
    .area("Others", &[61.0, 57.0, 82.0, 85.0, 93.0, 60.0])
    .height(280.0)
    .build();

    let hours: Vec<String> = (0..24).map(|h| format!("{h:02}")).collect();
    let hours: Vec<&str> = hours.iter().map(String::as_str).collect();
    let days = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let jitter: Vec<f64> = noise(17).take(24 * 7).collect();
    let load: Vec<Vec<f64>> = (0..7)
        .map(|day| {
            let busy = if day < 5 { 1.0 } else { 0.35 };
            (0..24)
                .map(|h| {
                    let noon = (f64::from(h) - 13.5) / 5.0;
                    let peak = (-noon * noon).exp() * 90.0 * busy;
                    (peak + jitter[day * 24 + h as usize] * 14.0).round()
                })
                .collect()
        })
        .collect();
    let heat = heatmap_chart("chart-heat", &hours, &days, &load)
        .height(210.0)
        .build();

    let (dates, prices) = candles();
    let dates: Vec<&str> = dates.iter().map(String::as_str).collect();
    let stock = candlestick_chart("chart-candles", &dates, &prices)
        .format(|v| format!("{v:.2}"))
        .build();

    let signal: Vec<f64> = noise(29)
        .take(20_000)
        .enumerate()
        .map(|(i, v)| (i as f64 / 1500.0).sin() * 30.0 + v * 24.0)
        .collect();
    let dense = chart("chart-dense")
        .line("Signal", &signal)
        .height(180.0)
        .build();

    let pair = |a: Element, b: Element| {
        let half = |e: Element| column().grow(1.0).min_width(0.0).child(e);
        row().full_width().gap(28.0).child(half(a)).child(half(b))
    };
    column()
        .gap(16.0)
        .child(page(
            "Components",
            "Charts",
            "Themed charts drawn by the GPU from distance fields: sharp at any scale.",
        ))
        .child(demo("chart-basic", &mut d.tabs[64], hero))
        .child(sub(
            "Mixed marks",
            "Lines, areas and bars share one chart, with reference lines across it.",
        ))
        .child(demo("chart-mix", &mut d.tabs[65], mixed))
        .child(sub(
            "Bars",
            "On their side for long names, below zero, and with their values written out.",
        ))
        .child(demo("chart-bars", &mut d.tabs[66], pair(sideways, change)))
        .child(sub("Pie & donut", "Shares of a whole, up to eight slices."))
        .child(demo("chart-share", &mut d.tabs[67], pair(pie, donut)))
        .child(sub(
            "Scatter & bubble",
            "Points on two numeric axes; the nearest one answers the pointer.",
        ))
        .child(demo("chart-xy", &mut d.tabs[68], pair(scatter, bubbles)))
        .child(sub("Histogram", "Counts values into equal ranges."))
        .child(demo("chart-hist", &mut d.tabs[69], histogram))
        .child(sub("Radar", "Several measures on one scale."))
        .child(demo("chart-spider", &mut d.tabs[70], radar))
        .child(sub("Heatmap", "A value for every row and column."))
        .child(demo("chart-grid", &mut d.tabs[71], heat))
        .child(sub(
            "Candlestick",
            "Open, high, low and close. Rising is hollow, falling is filled.",
        ))
        .child(demo("chart-ohlc", &mut d.tabs[72], stock))
        .child(sub(
            "Large series",
            "20,000 values, reduced to the peaks each pixel column can show.",
        ))
        .child(demo("chart-large", &mut d.tabs[73], dense))
        .child(sub(
            "Live",
            "A window on the last minute that scrolls under fixed ticks, and bare charts of 60 by 36.",
        ))
        .child(demo("chart-live", &mut d.tabs[76], live_charts()))
        .child(props_table(&[
            p(
                "line / area / bar",
                "(&str, &[f64])",
                "",
                "Adds a series over the labels. NAN leaves a gap.",
            ),
            p(
                "points / xy_line",
                "(&str, &[(f64, f64)])",
                "",
                "Adds a series on a numeric x axis.",
            ),
            p(
                "bubbles",
                "(&str, &[(f64, f64, f64)])",
                "",
                "Points with a size.",
            ),
            p(
                "histogram",
                "(&str, &[f64], usize)",
                "",
                "Counts values into bins.",
            ),
            p("labels", "&[S]", "", "Names along the category axis."),
            p(
                "window",
                "(f64, f64)",
                "all",
                "First position and length shown, in values.",
            ),
            p(
                "ticks",
                "&[(f64, S)]",
                "labels",
                "Texts under the plot that stay put, from 0.0 to 1.0.",
            ),
            p("bare", "()", "off", "Only the marks, at any height."),
            p("stacked", "()", "off", "Piles bars and areas up."),
            p("horizontal", "()", "off", "Lays bars on their side."),
            p("smooth", "()", "off", "Rounds lines without overshooting."),
            p("markers", "()", "off", "Dots on every value of a line."),
            p(
                "value_labels",
                "()",
                "off",
                "Values on bars and cells that have room.",
            ),
            p(
                "reference",
                "(f64, &str)",
                "",
                "A dashed target or limit line.",
            ),
            p(
                "range",
                "(f64, f64)",
                "data",
                "Fixes the ends of the value axis.",
            ),
            p(
                "format",
                "Fn(f64) -> String",
                "",
                "Formats values and ticks.",
            ),
            p("x_title / y_title", "&str", "", "Names the axes."),
            p("color", "Color", "palette", "Colors the series added last."),
            p("height", "f32", "260", "Height without the legend."),
            p(
                "legend",
                "bool",
                "true",
                "Shows names that toggle their series.",
            ),
        ]))
}
