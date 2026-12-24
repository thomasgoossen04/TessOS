//! Charts that scroll (`Chart::window`, `Chart::ticks`) and charts without axes (`Chart::bare`),
//! compared by the pixels `g1_ui::SoftwareRenderer` draws.

use g1_ui::{
    Cx, DrawCommand, Element, Image, InputEvent, Key, Motion, Point, Size, SoftwareRenderer, Theme,
    Ui, View, column,
};
use g1_uic::{
    Candle, Chart, Mode, Seed, ThemePreset, UicTheme, apply_theme, candlestick_chart, chart,
    donut_chart, heatmap_chart, radar_chart,
};

const VALUES: [f64; 12] = [4.0, 9.0, 3.0, 7.0, 6.0, 1.0, 8.0, 5.0, 2.0, 9.0, 4.0, 6.0];
const NAMES: [&str; 12] = [
    "v0", "v1", "v2", "v3", "v4", "v5", "v6", "v7", "v8", "v9", "v10", "v11",
];

struct Page<F>(F, Option<usize>);

impl<F: FnMut() -> Chart> View for Page<F> {
    fn render(&mut self, cx: &mut Cx) -> Element {
        let mut theme = UicTheme::preset(ThemePreset::Office, Mode::Dark, Seed::Blue);
        theme.motion = Motion::Off;
        apply_theme(cx, theme);
        cx.set_zoom(1.0);
        let chart = (self.0)().build();
        self.1 = chart.selected();
        column().child(chart)
    }
}

fn frame<F: FnMut() -> Chart>(ui: &mut Ui, page: &mut Page<F>, size: Size) {
    for _ in 0..3 {
        ui.frame(page, size, 1.0, 0.1);
    }
}

const PAGE: Size = Size::new(400.0, 200.0);

fn image(size: Size, make: impl FnMut() -> Chart) -> Image {
    let mut ui = Ui::new(Theme::dark());
    frame(&mut ui, &mut Page(make, None), size);
    let (width, height) = (size.width as u32, size.height as u32);
    SoftwareRenderer::new().image(ui.draw_list(), width, height)
}

/// The largest difference between two channels of the same pixel.
fn difference(a: &Image, b: &Image) -> u8 {
    let pairs = a.pixels().iter().zip(b.pixels());
    pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
}

/// Whether a pixel differs from that of a chart without marks. An area fades to very little.
fn is_drawn(image: &Image, empty: &Image, x: u32, y: u32) -> bool {
    let at = ((y * image.width() + x) * 4) as usize;
    let pair = image.pixels()[at..at + 3]
        .iter()
        .zip(&empty.pixels()[at..at + 3]);
    pair.into_iter().any(|(a, b)| a.abs_diff(*b) > 2)
}

#[test]
fn scrolling_by_one_while_dropping_a_value_draws_the_same_picture() {
    type Make = fn(&[f64], f64) -> Chart;
    let kinds: [(&str, Make); 6] = [
        ("line", |v, from| chart("c").line("a", v).window(from, 5.0)),
        ("smooth area", |v, from| {
            chart("c").area("a", v).smooth().window(from, 5.0)
        }),
        ("stacked", |v, from| {
            let chart = chart("c").area("a", v).area("b", v).stacked();
            chart.window(from, 5.0)
        }),
        ("bars", |v, from| {
            chart("c").bar("a", v).line("b", v).window(from, 5.0)
        }),
        ("bare", |v, from| {
            chart("c").area("a", v).bare().window(from, 5.0)
        }),
        ("heatmap", |v, from| {
            heatmap_chart("c", &[], &["a"], &[v]).window(from, 5.0)
        }),
    ];
    for (name, make) in kinds {
        for from in [1.0, 1.3, 2.0, 2.25, 2.4, 2.9] {
            if name == "smooth area" && from < 2.0 {
                continue;
            }
            let make = |values: &'static [f64], from| {
                let ticks = [(0.0, "old"), (1.0, "now")];
                move || make(values, from).range(0.0, 20.0).ticks(&ticks)
            };
            let before = image(PAGE, make(&VALUES, from));
            let after = image(PAGE, make(&VALUES[1..], from - 1.0));
            assert!(difference(&before, &after) <= 2, "{name} at {from}");
            let moved = image(PAGE, make(&VALUES, from + 0.5));
            assert!(difference(&before, &moved) > 20, "{name} didn't scroll");
        }
    }
}

/// Where each character under the plot is.
fn below(ui: &Ui, plot_bottom: f32) -> Vec<Point> {
    let commands = ui.draw_list().commands.iter();
    commands
        .filter_map(|c| match c {
            DrawCommand::Glyph { origin, .. } if origin.y > plot_bottom => Some(*origin),
            _ => None,
        })
        .collect()
}

#[test]
fn ticks_stay_put_inside_the_chart_and_leave_out_what_overlaps() {
    let texts = |ticks: &'static [(f64, &'static str)], from: f64| {
        let mut ui = Ui::new(Theme::dark());
        let mut page = Page(
            || {
                let chart = chart("c").labels(&NAMES).line("a", &VALUES).height(200.0);
                chart.window(from, 5.0).ticks(ticks)
            },
            None,
        );
        frame(&mut ui, &mut page, PAGE);
        below(&ui, 182.0)
    };
    let ticks = &[(0.0, "60s"), (0.5, "30s"), (1.0, "a long now")];
    let still = texts(ticks, 1.0);
    assert_eq!(still.len(), "60s30salongnow".len() + 2);
    assert_eq!(still, texts(ticks, 1.7));
    assert!(still.iter().all(|p| p.x >= 0.0 && p.x < 395.0));

    let crowded = &[(0.0, "aaaa"), (0.01, "bb"), (0.98, "ccc"), (1.0, "d")];
    assert_eq!(texts(crowded, 0.0).len(), "aaaad".len());
    assert_eq!(texts(&[], 0.0).len(), 0);
}

#[test]
fn a_window_cuts_lines_and_bars_at_the_edges_of_the_plot() {
    for bars in [false, true] {
        let make = |values: &'static [f64]| {
            move || {
                let chart = chart("c").range(0.0, 10.0);
                let chart = if bars {
                    chart.bar("a", values)
                } else {
                    chart.area("a", values)
                };
                chart.window(3.0, 4.0).ticks(&[(0.0, "")])
            }
        };
        let drawn = image(PAGE, make(&VALUES));
        let empty = image(PAGE, make(&[f64::NAN, 0.0]));
        let columns: Vec<u32> = (0..drawn.width())
            .filter(|&x| (20..170).any(|y| is_drawn(&drawn, &empty, x, y)))
            .collect();
        let (first, last) = (columns[0], columns[columns.len() - 1]);
        assert!((14..60).contains(&first), "{first}");
        assert!((380..392).contains(&last), "{last}");
        if !bars {
            assert_eq!(columns.len() as u32, last - first + 1, "it has no gaps");
        }
    }
}

#[test]
fn the_pointer_and_the_keys_stay_inside_the_window() {
    let mut ui = Ui::new(Theme::dark());
    let mut page = Page(
        || {
            chart("c")
                .labels(&NAMES)
                .line("a", &VALUES)
                .window(2.5, 4.0)
        },
        None,
    );
    let press = |ui: &mut Ui, page: &mut Page<_>, key| {
        ui.push_event(InputEvent::KeyDown { key, repeat: false });
        ui.frame(page, PAGE, 1.0, 0.1);
        page.1
    };
    frame(&mut ui, &mut page, PAGE);
    press(&mut ui, &mut page, Key::Tab);
    for (key, expected) in [
        (Key::Home, 3),
        (Key::Left, 3),
        (Key::Right, 4),
        (Key::End, 6),
    ] {
        press(&mut ui, &mut page, key);
        assert_eq!(press(&mut ui, &mut page, Key::Enter), Some(expected));
    }
    assert_eq!(press(&mut ui, &mut page, Key::Right), None);
    for (x, expected) in [(30.0, 3), (388.0, 6)] {
        ui.push_event(InputEvent::MouseMoved(Point::new(x, 60.0)));
        ui.push_event(InputEvent::MouseDown(g1_ui::MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(g1_ui::MouseButton::Left));
        ui.frame(&mut page, PAGE, 1.0, 0.1);
        assert_eq!(page.1, Some(expected), "at {x}");
    }
}

#[test]
fn an_automatic_axis_makes_room_before_a_peak_scrolls_in() {
    let make = |values: &'static [f64], range: Option<f64>| {
        move || {
            let chart = chart("c").line("a", values).window(0.0, 3.0);
            match range {
                Some(hi) => chart.range(0.0, hi),
                None => chart,
            }
        }
    };
    let near = image(
        PAGE,
        make(&[1.0, 2.0, 1.0, 2.0, 1.0, 1.0, 1.0, 100.0], None),
    );
    let fixed = image(
        PAGE,
        make(&[1.0, 2.0, 1.0, 2.0, 1.0, 1.0, 1.0, 1.0], Some(100.0)),
    );
    assert_eq!(difference(&near, &fixed), 0);
}

#[test]
fn a_bare_chart_fills_its_whole_size() {
    let small = Size::new(60.0, 36.0);
    let bare = |chart: Chart| chart.bare().height(36.0).legend(true);
    let empty = image(small, || bare(chart("c")));
    assert_eq!(difference(&empty, &image(small, || bare(chart("d")))), 0);
    let full = image(small, || {
        bare(chart("c").area("a", &[5.0; 60]).range(0.0, 5.0))
    });
    for (x, y) in [(0, 0), (59, 0), (0, 35), (59, 35), (30, 18)] {
        assert!(is_drawn(&full, &empty, x, y), "nothing at {x}, {y}");
    }
    let idle = image(small, || {
        bare(chart("c").line("a", &[0.0; 9]).range(0.0, 5.0))
    });
    assert!(is_drawn(&idle, &empty, 30, 35) && !is_drawn(&idle, &empty, 30, 20));
}

#[test]
fn a_bare_chart_of_any_kind_has_only_marks_and_takes_no_input() {
    let candle = Candle {
        open: 1.0,
        high: 4.0,
        low: 0.0,
        close: 3.0,
    };
    let make = |kind: usize| match kind {
        0 => chart("c").line("a", &VALUES).line("b", &VALUES),
        1 => chart("c").bar("a", &VALUES).value_labels().horizontal(),
        2 => chart("c").points("a", &[(1.0, 1.0), (2.0, 5.0)]),
        3 => donut_chart("c", &[("a", 1.0), ("b", 2.0)]).center_label("x"),
        4 => radar_chart("c", &NAMES).area("a", &VALUES),
        5 => heatmap_chart("c", &NAMES, &["a"], &[VALUES]).value_labels(),
        6 => candlestick_chart("c", &NAMES[..2], &[candle, candle]),
        _ => chart("c").labels(&NAMES).line("a", &[f64::NAN]),
    };
    for kind in 0..8 {
        let mut ui = Ui::new(Theme::dark());
        let mut page = Page(
            || make(kind).reference(2.0, "limit").bare().height(36.0),
            None,
        );
        ui.push_event(InputEvent::MouseMoved(Point::new(30.0, 18.0)));
        frame(&mut ui, &mut page, PAGE);
        let at_rest = ui.draw_list().commands.clone();
        let is_text = |c: &DrawCommand| matches!(c, DrawCommand::Glyph { .. });
        assert!(!at_rest.iter().any(is_text), "text in kind {kind}");
        ui.push_event(InputEvent::MouseDown(g1_ui::MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(g1_ui::MouseButton::Left));
        for key in [Key::Tab, Key::Right, Key::Enter] {
            ui.push_event(InputEvent::KeyDown { key, repeat: false });
            ui.frame(&mut page, PAGE, 1.0, 0.1);
            assert_eq!(page.1, None);
            assert_eq!(ui.draw_list().commands, at_rest, "kind {kind}");
        }
    }
}
