//! Headless interaction tests for `g1-uic` components driven through `g1_ui::Ui`.

use g1_ui::{
    Align, Cursor, Cx, DrawCommand, Element, ElementId, InputEvent, Key, MouseButton, Point, Size,
    TextField, Ui, View, column, div, label,
};
use g1_uic::{
    Column, Density, Diff, IconSet, LucideIcon, Mode, RowSelection, Seed, TableState, TextArea,
    ThemePreset, ToastPosition, Toasts, Tone, UiIcon, UicTheme, accordion, apply_theme,
    btn_primary, card, code_view, command_palette, data_table, diff_view, drawer, modal_backdrop,
    number_stepper, pagination, persistent, presence, radio_group, resizable_split, segmented,
    select, select_scrolling, sidebar_item, sidebar_item_icon, table_cell, tabs, text_area,
    toast_layer, ui_icon,
};

fn click(ui: &mut Ui, view: &mut dyn View, id: ElementId) {
    let rect = ui
        .rect_of(id)
        .expect("element rect must exist before click");
    // Rectangles are in the view's pixels, the pointer in the window's.
    let zoom = ui.draw_list().scale;
    let center = Point::new(
        (rect.x + rect.width * 0.5) * zoom,
        (rect.y + rect.height * 0.5) * zoom,
    );
    ui.push_event(InputEvent::MouseMoved(center));
    ui.push_event(InputEvent::MouseDown(MouseButton::Left));
    ui.push_event(InputEvent::MouseUp(MouseButton::Left));
    ui.frame(view, Size::new(800.0, 600.0), 1.0, 0.016);
}

#[derive(Default)]
struct Harness {
    selected: usize,
    open: bool,
    radio: usize,
    count: i64,
    acc_open: bool,
    tab: usize,
    seg: usize,
    page: usize,
    area: TextArea,
    palette_open: bool,
    palette_query: TextField,
    palette_picked: Option<usize>,
}

impl View for Harness {
    fn render(&mut self, cx: &mut Cx) -> Element {
        apply_theme(
            cx,
            UicTheme::preset(ThemePreset::Office, Mode::Dark, Seed::Blue),
        );
        let t = tabs("t", &["A", "B", "C"], self.tab);
        if let Some(i) = t.selected() {
            self.tab = i;
        }
        let s = segmented("s", &["Day", "Week"], self.seg);
        if let Some(i) = s.selected() {
            self.seg = i;
        }
        let mut root = column()
            .padding(16.0)
            .gap(8.0)
            .child(select(
                "sel",
                &["One", "Two"],
                &mut self.selected,
                &mut self.open,
            ))
            .child(radio_group("rad", &["X", "Y"], &mut self.radio))
            .child(number_stepper("num", &mut self.count, 0, 5, 1))
            .child(accordion(
                "acc",
                "Details",
                &mut self.acc_open,
                label("Body"),
            ))
            .child(t)
            .child(s)
            .child(pagination("pag", &mut self.page, 3))
            .child(text_area(&mut self.area, 80.0));
        if self.palette_open {
            let pal = command_palette(
                "pal",
                &mut self.palette_query,
                &["Open File", "Toggle Theme"],
                &["O", "T"],
                &mut self.palette_open,
            );
            if let Some(i) = pal.selected() {
                self.palette_picked = Some(i);
            }
            root = root.child(pal);
        }
        root
    }
}

#[test]
fn interactive_components_update_state() {
    let mut ui = Ui::new(g1_ui::Theme::dark());
    let mut view = Harness::default();
    let vp = Size::new(800.0, 600.0);
    ui.frame(&mut view, vp, 1.0, 0.016);

    click(&mut ui, &mut view, ElementId::new("sel").child(0));
    assert!(view.open);
    // The menu unrolls before its items can be clicked.
    for _ in 0..60 {
        ui.frame(&mut view, vp, 1.0, 0.016);
    }
    click(&mut ui, &mut view, ElementId::new("sel").child(2));
    assert!(!view.open);
    assert_eq!(view.selected, 1);

    click(&mut ui, &mut view, ElementId::new("rad").child(2));
    assert_eq!(view.radio, 1);

    click(&mut ui, &mut view, ElementId::new("num").child(2));
    click(&mut ui, &mut view, ElementId::new("num").child(2));
    assert_eq!(view.count, 2);

    click(&mut ui, &mut view, ElementId::new("acc").child(1));
    assert!(view.acc_open);

    click(&mut ui, &mut view, ElementId::new("t").child(2));
    assert_eq!(view.tab, 1);

    click(&mut ui, &mut view, ElementId::new("s").child(2));
    assert_eq!(view.seg, 1);
}

/// How many characters the latest frame drew.
fn glyphs(ui: &Ui) -> usize {
    let commands = &ui.draw_list().commands;
    let glyph = |c: &&DrawCommand| matches!(c, DrawCommand::Glyph { .. });
    commands.iter().filter(glyph).count()
}

#[test]
fn a_long_text_area_shows_the_caret_line_and_what_a_cut_leaves() {
    struct Editor(TextArea);
    impl View for Editor {
        fn render(&mut self, cx: &mut Cx) -> Element {
            apply_theme(cx, UicTheme::default());
            column().width(400.0).child(text_area(&mut self.0, 120.0))
        }
    }
    let mut view = Editor(TextArea::new("some words\n".repeat(5000)));
    let id = view.0.id();
    let mut ui = Ui::new(UicTheme::default().to_ui_theme());
    let size = Size::new(800.0, 600.0);
    for _ in 0..2 {
        ui.frame(&mut view, size, 1.0, 0.016);
    }
    let full = glyphs(&ui);
    assert!(full > 0 && full < 200, "{full}");

    // Typing at the end scrolls there, in the same frame.
    click(&mut ui, &mut view, id);
    for event in [
        InputEvent::KeyDown {
            key: Key::Ctrl,
            repeat: false,
        },
        InputEvent::KeyDown {
            key: Key::A,
            repeat: false,
        },
        InputEvent::KeyUp(Key::Ctrl),
        InputEvent::KeyDown {
            key: Key::Right,
            repeat: false,
        },
        InputEvent::Text("the end".into()),
    ] {
        ui.push_event(event);
    }
    ui.frame(&mut view, size, 1.0, 0.016);
    assert!(view.0.text.ends_with("the end"));
    assert!(glyphs(&ui) >= 5 * 9, "{}", glyphs(&ui));

    // The offset is far past the end of what is left.
    view.0.set_text("short");
    ui.frame(&mut view, size, 1.0, 0.016);
    assert_eq!(glyphs(&ui), 5);
}

#[test]
fn a_code_view_builds_only_the_lines_that_show() {
    struct Code(Vec<&'static str>);
    impl View for Code {
        fn render(&mut self, cx: &mut Cx) -> Element {
            apply_theme(cx, UicTheme::default());
            column().child(code_view("code", "rust", &self.0, 200.0))
        }
    }
    let size = Size::new(800.0, 600.0);
    let count = |lines: usize| {
        let mut view = Code(vec!["let x = 1;"; lines]);
        let mut ui = Ui::new(UicTheme::default().to_ui_theme());
        for _ in 0..2 {
            ui.frame(&mut view, size, 1.0, 0.016);
        }
        glyphs(&ui)
    };
    // The same lines show whether the file is long or very long.
    assert_eq!(count(2000), count(9000));
    assert!(count(3) > 0);
}

#[test]
fn text_area_edits_and_wraps() {
    struct Editor(TextArea);
    impl View for Editor {
        fn render(&mut self, _cx: &mut Cx) -> Element {
            column().width(240.0).child(text_area(&mut self.0, 120.0))
        }
    }
    let mut ui = Ui::new(g1_ui::Theme::dark());
    let mut view = Editor(TextArea::new("hi"));
    let vp = Size::new(400.0, 300.0);
    ui.frame(&mut view, vp, 1.0, 0.016);
    let area_id = view.0.id();
    click(&mut ui, &mut view, area_id);

    ui.push_event(InputEvent::KeyDown {
        key: Key::Enter,
        repeat: false,
    });
    ui.push_event(InputEvent::Text("world".into()));
    ui.frame(&mut view, vp, 1.0, 0.016);
    assert_eq!(view.0.text, "hi\nworld");

    ui.push_event(InputEvent::KeyDown {
        key: Key::Ctrl,
        repeat: false,
    });
    for key in [Key::A, Key::X, Key::V] {
        ui.push_event(InputEvent::KeyDown { key, repeat: false });
    }
    ui.push_event(InputEvent::KeyUp(Key::Ctrl));
    ui.frame(&mut view, vp, 1.0, 0.016);
    assert_eq!(view.0.text, "");
    assert_eq!(ui.take_clipboard().as_deref(), Some("hi\nworld"));
    assert!(ui.take_paste_request());
    ui.push_event(InputEvent::Paste("a\r\nb".into()));
    ui.frame(&mut view, vp, 1.0, 0.016);
    assert_eq!(view.0.text, "a\nb");
}

#[test]
fn command_palette_filters_and_selects_with_enter() {
    struct Pal {
        query: TextField,
        open: bool,
        picked: Option<usize>,
    }
    impl View for Pal {
        fn render(&mut self, _cx: &mut Cx) -> Element {
            if !self.open {
                return div();
            }
            let p = command_palette(
                "cp",
                &mut self.query,
                &["Go to Button", "Toggle Theme"],
                &["1", "T"],
                &mut self.open,
            );
            if let Some(i) = p.selected() {
                self.picked = Some(i);
            }
            p
        }
    }
    let mut ui = Ui::new(g1_ui::Theme::dark());
    let mut view = Pal {
        query: TextField::new("theme"),
        open: true,
        picked: None,
    };
    let vp = Size::new(800.0, 600.0);
    ui.frame(&mut view, vp, 1.0, 0.016);
    ui.push_event(InputEvent::KeyDown {
        key: Key::Enter,
        repeat: false,
    });
    ui.frame(&mut view, vp, 1.0, 0.016);
    assert!(!view.open);
    assert_eq!(view.picked, Some(1));
}

#[test]
fn a_long_command_palette_scrolls_to_the_highlight_and_closes_on_an_outside_click() {
    struct Pal {
        query: TextField,
        open: bool,
    }
    impl View for Pal {
        fn render(&mut self, _cx: &mut Cx) -> Element {
            if !self.open {
                return div();
            }
            let names: Vec<String> = (0..40).map(|i| format!("Command {i}")).collect();
            let items: Vec<&str> = names.iter().map(String::as_str).collect();
            command_palette("cp", &mut self.query, &items, &[], &mut self.open)
        }
    }
    let mut ui = Ui::new(g1_ui::Theme::dark());
    let mut view = Pal {
        query: TextField::new(""),
        open: true,
    };
    let vp = Size::new(800.0, 600.0);
    ui.frame(&mut view, vp, 1.0, 0.016);
    let item = |i: u64| ElementId::new("cp").child(i + 10);
    let height = ui.rect_of(item(0)).expect("first row").height;
    assert_eq!(height, 34.0, "rows keep their height in a long list");

    ui.push_event(InputEvent::KeyDown {
        key: Key::Up,
        repeat: false,
    });
    ui.frame(&mut view, vp, 1.0, 0.016);
    ui.frame(&mut view, vp, 1.0, 0.016);
    let list = ui.rect_of(ElementId::new("cp").child(1)).expect("list");
    let last = ui.rect_of(item(39)).expect("last row");
    assert!(last.y >= list.y && last.bottom() <= list.bottom());

    ui.push_event(InputEvent::MouseMoved(Point::new(5.0, 5.0)));
    ui.push_event(InputEvent::MouseDown(MouseButton::Left));
    ui.push_event(InputEvent::MouseUp(MouseButton::Left));
    ui.frame(&mut view, vp, 1.0, 0.016);
    assert!(!view.open);
}

#[test]
fn toasts_float_at_their_position_and_expire() {
    struct Notices(Toasts);
    impl View for Notices {
        fn render(&mut self, _cx: &mut Cx) -> Element {
            column().child(toast_layer(&mut self.0))
        }
    }
    let mut ui = Ui::new(g1_ui::Theme::dark());
    let mut view = Notices(Toasts::default());
    view.0.position = ToastPosition::BottomRight;
    view.0.push("Saved", "Done.", Tone::Success);
    let vp = Size::new(800.0, 600.0);
    for _ in 0..60 {
        ui.frame(&mut view, vp, 1.0, 0.016);
    }
    let list = ui.draw_list();
    let card = list.commands.iter().find_map(|command| match command {
        DrawCommand::Rect { rect, .. } => Some(*rect),
        _ => None,
    });
    let card = card.expect("a toast card");
    assert_eq!((card.right(), card.bottom()), (784.0, 584.0));

    ui.frame(&mut view, vp, 1.0, 1.9);
    assert_eq!(view.0.len(), 1);
    ui.frame(&mut view, vp, 1.0, 0.2);
    assert!(view.0.is_empty());
}

#[test]
fn density_changes_the_size_of_buttons_and_cards() {
    struct Dense(Density);
    impl View for Dense {
        fn render(&mut self, cx: &mut Cx) -> Element {
            let theme = UicTheme::default().with_density(self.0);
            apply_theme(cx, theme);
            column()
                .align(Align::Start)
                .child(btn_primary("Go").id("go"))
                .child(card().id("card"))
        }
    }
    let heights = |density| {
        let mut ui = Ui::new(g1_ui::Theme::dark());
        ui.frame(&mut Dense(density), Size::new(800.0, 600.0), 1.0, 0.016);
        ["go", "card"].map(|id| ui.rect_of(id).expect("laid out").height)
    };
    let [compact, default, comfortable] =
        [Density::Compact, Density::Default, Density::Comfortable].map(heights);
    for part in 0..2 {
        assert!(compact[part] < default[part] && default[part] < comfortable[part]);
    }
}

#[test]
fn presence_keeps_a_closed_overlay_until_it_has_left() {
    struct Modal {
        open: bool,
        built: bool,
    }
    impl View for Modal {
        fn render(&mut self, _cx: &mut Cx) -> Element {
            let overlay = presence("modal", self.open, || modal_backdrop(div(), &mut self.open));
            self.built = overlay.is_some();
            column().children(overlay)
        }
    }
    let mut ui = Ui::new(g1_ui::Theme::dark());
    let mut view = Modal {
        open: false,
        built: false,
    };
    let frames = |ui: &mut Ui, view: &mut Modal, count| {
        for _ in 0..count {
            ui.frame(view, Size::new(800.0, 600.0), 1.0, 0.016);
        }
    };
    frames(&mut ui, &mut view, 1);
    assert!(!view.built);
    view.open = true;
    frames(&mut ui, &mut view, 60);
    view.open = false;
    frames(&mut ui, &mut view, 1);
    assert!(view.built, "still leaving");
    frames(&mut ui, &mut view, 60);
    assert!(!view.built);
}

#[test]
fn escape_and_outside_clicks_close_overlays_but_not_persistent_ones() {
    struct Sheet {
        open: bool,
        keep: bool,
    }
    impl View for Sheet {
        fn render(&mut self, _cx: &mut Cx) -> Element {
            let mut build = || drawer("Title", "", true, div(), div().id("footer"), &mut self.open);
            let sheet = if self.keep {
                persistent(build)
            } else {
                build()
            };
            column().child(sheet)
        }
    }
    let mut ui = Ui::new(g1_ui::Theme::dark());
    let mut view = Sheet {
        open: true,
        keep: false,
    };
    let vp = Size::new(800.0, 600.0);
    let frame = |ui: &mut Ui, view: &mut Sheet| {
        for _ in 0..60 {
            ui.frame(view, vp, 1.0, 0.016);
        }
    };
    let escape = InputEvent::KeyDown {
        key: Key::Escape,
        repeat: false,
    };
    let click = |ui: &mut Ui, x: f32| {
        ui.push_event(InputEvent::MouseMoved(Point::new(x, 300.0)));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
    };
    frame(&mut ui, &mut view);
    click(&mut ui, 700.0);
    frame(&mut ui, &mut view);
    assert!(view.open, "a click on the sheet keeps it");
    click(&mut ui, 50.0);
    frame(&mut ui, &mut view);
    assert!(!view.open);

    view.open = true;
    ui.push_event(escape.clone());
    frame(&mut ui, &mut view);
    assert!(!view.open);

    view.open = true;
    view.keep = true;
    ui.push_event(escape);
    click(&mut ui, 50.0);
    frame(&mut ui, &mut view);
    assert!(view.open);
}

#[test]
fn scrolling_select_caps_height_scrolls_to_selection_and_closes() {
    struct Picker {
        selected: usize,
        open: bool,
    }
    impl View for Picker {
        fn render(&mut self, cx: &mut Cx) -> Element {
            apply_theme(
                cx,
                UicTheme::preset(ThemePreset::Office, Mode::Dark, Seed::Blue),
            );
            let names: Vec<String> = (0..20).map(|i| format!("Option {i}")).collect();
            let opts: Vec<&str> = names.iter().map(String::as_str).collect();
            column().padding(16.0).child(select_scrolling(
                "long_sel",
                &opts,
                &mut self.selected,
                &mut self.open,
                8,
            ))
        }
    }
    let mut ui = Ui::new(g1_ui::Theme::dark());
    let mut view = Picker {
        selected: 15,
        open: false,
    };
    let vp = Size::new(800.0, 600.0);
    let settle = |ui: &mut Ui, view: &mut Picker| {
        for _ in 0..60 {
            ui.frame(view, vp, 1.0, 0.016);
        }
    };
    let base = ElementId::new("long_sel");
    let list_id = base.child(902);
    let item = |i: usize| base.child(i as u64 + 1);

    ui.frame(&mut view, vp, 1.0, 0.016);
    click(&mut ui, &mut view, base.child(0));
    assert!(view.open);
    settle(&mut ui, &mut view);

    let list_rect = ui.rect_of(list_id).expect("scroll list rect");
    let row0 = ui.rect_of(item(0)).expect("row 0");
    let row15 = ui.rect_of(item(15)).expect("selected row 15");
    assert_eq!(row0.height, 30.0, "rows keep their height");
    assert!(
        list_rect.height < row0.height * 10.0,
        "menu height {} should be capped near 8 rows",
        list_rect.height
    );
    assert!(
        row15.y >= list_rect.y && row15.bottom() <= list_rect.bottom(),
        "selected row ({:?}) should be inside scroll list ({:?})",
        row15,
        list_rect
    );

    click(&mut ui, &mut view, item(14));
    assert!(!view.open);
    assert_eq!(view.selected, 14);
    // Reveal animation keeps the menu mounted right after closing.
    ui.frame(&mut view, vp, 1.0, 0.016);
    assert!(ui.rect_of(list_id).is_some(), "menu animates out");
    settle(&mut ui, &mut view);
    assert!(ui.rect_of(list_id).is_none(), "menu unmounts once closed");

    // Escape closes it.
    click(&mut ui, &mut view, base.child(0));
    assert!(view.open);
    settle(&mut ui, &mut view);
    ui.push_event(InputEvent::KeyDown {
        key: Key::Escape,
        repeat: false,
    });
    ui.frame(&mut view, vp, 1.0, 0.016);
    assert!(!view.open);
    settle(&mut ui, &mut view);

    // Click outside closes it.
    click(&mut ui, &mut view, base.child(0));
    assert!(view.open);
    settle(&mut ui, &mut view);
    ui.push_event(InputEvent::MouseMoved(Point::new(750.0, 550.0)));
    ui.push_event(InputEvent::MouseDown(MouseButton::Left));
    ui.push_event(InputEvent::MouseUp(MouseButton::Left));
    ui.frame(&mut view, vp, 1.0, 0.016);
    assert!(!view.open);
}

#[test]
fn sidebar_item_icon_draws_icon_matching_text_state() {
    struct Nav {
        active: bool,
        with_icon: bool,
    }
    impl View for Nav {
        fn render(&mut self, cx: &mut Cx) -> Element {
            apply_theme(
                cx,
                UicTheme::preset(ThemePreset::Office, Mode::Dark, Seed::Blue),
            );
            let item = if self.with_icon {
                sidebar_item_icon("nav", LucideIcon::Home, "Home", self.active, "")
            } else {
                sidebar_item("nav", "Home", self.active, "")
            };
            column().width(200.0).child(item)
        }
    }
    let avg_rgb = |ui: &Ui| {
        ui.draw_list().commands.iter().find_map(|cmd| match cmd {
            DrawCommand::Image { image, .. } => {
                let mut sum = [0f32; 3];
                let mut count = 0f32;
                for px in image.pixels().as_chunks::<4>().0 {
                    if px[3] > 200 {
                        sum[0] += f32::from(px[0]);
                        sum[1] += f32::from(px[1]);
                        sum[2] += f32::from(px[2]);
                        count += 1.0;
                    }
                }
                (count > 0.0).then(|| sum.map(|c| c / count))
            }
            _ => None,
        })
    };
    let text_color = |ui: &Ui| {
        ui.draw_list().commands.iter().find_map(|cmd| match cmd {
            DrawCommand::Glyph { color, .. } => Some(*color),
            _ => None,
        })
    };

    let vp = Size::new(400.0, 200.0);
    let mut ui = Ui::new(g1_ui::Theme::dark());
    let mut plain = Nav {
        active: false,
        with_icon: false,
    };
    ui.frame(&mut plain, vp, 1.0, 0.016);
    assert!(avg_rgb(&ui).is_none(), "plain sidebar_item has no icon");

    let mut ui_inactive = Ui::new(g1_ui::Theme::dark());
    let mut inactive = Nav {
        active: false,
        with_icon: true,
    };
    for _ in 0..60 {
        ui_inactive.frame(&mut inactive, vp, 1.0, 0.016);
    }
    let icon_inactive = avg_rgb(&ui_inactive).expect("inactive icon image");
    let text_inactive = text_color(&ui_inactive).expect("inactive text");

    let mut ui_active = Ui::new(g1_ui::Theme::dark());
    let mut active = Nav {
        active: true,
        with_icon: true,
    };
    for _ in 0..60 {
        ui_active.frame(&mut active, vp, 1.0, 0.016);
    }
    let icon_active = avg_rgb(&ui_active).expect("active icon image");
    let text_active = text_color(&ui_active).expect("active text");

    let lum = |c: [f32; 3]| c[0] + c[1] + c[2];
    assert!(
        lum(icon_active) > lum(icon_inactive),
        "active icon ({icon_active:?}) should be brighter than inactive ({icon_inactive:?})"
    );
    assert!(
        (icon_inactive[0] - text_inactive.r * 255.0).abs() < 2.0
            && (icon_active[0] - text_active.r * 255.0).abs() < 2.0,
        "icon color should match text color"
    );
}

#[test]
fn ui_icon_follows_theme_icon_set() {
    struct IconView(ThemePreset);
    impl View for IconView {
        fn render(&mut self, cx: &mut Cx) -> Element {
            apply_theme(cx, UicTheme::preset(self.0, Mode::Dark, Seed::Blue));
            column().child(ui_icon(UiIcon::Search, 24.0))
        }
    }
    let first_pixels = |preset| {
        let mut ui = Ui::new(g1_ui::Theme::dark());
        ui.frame(&mut IconView(preset), Size::new(100.0, 100.0), 1.0, 0.016);
        ui.draw_list()
            .commands
            .iter()
            .find_map(|cmd| match cmd {
                DrawCommand::Image { image, .. } => Some(image.pixels().to_vec()),
                _ => None,
            })
            .expect("drawn icon image")
    };
    let office = first_pixels(ThemePreset::Office);
    let material = first_pixels(ThemePreset::Material3);
    let pixel = first_pixels(ThemePreset::Pixel);
    assert_eq!(
        UicTheme::preset(ThemePreset::Material3, Mode::Dark, Seed::Blue)
            .style
            .icon_set,
        IconSet::Filled
    );
    assert_eq!(
        UicTheme::preset(ThemePreset::Pixel, Mode::Dark, Seed::Blue)
            .style
            .icon_set,
        IconSet::Pixel
    );
    assert_ne!(office, material);
    assert_ne!(office, pixel);
    assert_ne!(material, pixel);
}

#[test]
fn select_floats_without_shifting_layout_and_intercepts_clicks() {
    struct Form {
        selected: usize,
        open: bool,
        below_clicks: usize,
    }
    impl View for Form {
        fn render(&mut self, cx: &mut Cx) -> Element {
            apply_theme(
                cx,
                UicTheme::preset(ThemePreset::Office, Mode::Dark, Seed::Blue),
            );
            let below = btn_primary("Below button");
            if below.clicked() {
                self.below_clicks += 1;
            }
            column()
                .padding(16.0)
                .gap(8.0)
                .child(select(
                    "dd",
                    &["Alpha", "Beta", "Gamma"],
                    &mut self.selected,
                    &mut self.open,
                ))
                .child(below)
                .child(div().id("after").height(20.0))
        }
    }

    let vp = Size::new(500.0, 400.0);
    let mut ui = Ui::new(g1_ui::Theme::dark());
    let mut view = Form {
        selected: 0,
        open: false,
        below_clicks: 0,
    };
    let settle = |ui: &mut Ui, view: &mut Form| {
        for _ in 0..60 {
            ui.frame(view, vp, 1.0, 0.016);
        }
    };
    let base = ElementId::new("dd");
    let trigger_id = base.child(0);
    let item1 = base.child(2);

    // First frame applies the theme zoom (1.1); capture rects once settled.
    ui.frame(&mut view, vp, 1.0, 0.016);
    ui.frame(&mut view, vp, 1.0, 0.016);
    let trigger_closed = ui.rect_of(trigger_id).expect("trigger closed");
    let after_closed = ui.rect_of("after").expect("after closed");

    click(&mut ui, &mut view, trigger_id);
    assert!(view.open);
    settle(&mut ui, &mut view);

    // Trigger and following sibling keep their exact rects; menu matches trigger width.
    assert_eq!(ui.rect_of(trigger_id), Some(trigger_closed));
    assert_eq!(ui.rect_of("after"), Some(after_closed));
    let menu_rect = ui.rect_of(base.child(903)).expect("menu rect");
    assert_eq!(menu_rect.width, trigger_closed.width);
    assert!(menu_rect.y > trigger_closed.bottom());

    // Clicking the menu item over the button below selects the item, not the button.
    let item_rect = ui.rect_of(item1).expect("item 1 rect");
    let zoom = ui.draw_list().scale;
    let center = Point::new(
        (item_rect.x + item_rect.width * 0.5) * zoom,
        (item_rect.y + item_rect.height * 0.5) * zoom,
    );
    ui.push_event(InputEvent::MouseMoved(center));
    ui.push_event(InputEvent::MouseDown(MouseButton::Left));
    ui.push_event(InputEvent::MouseUp(MouseButton::Left));
    ui.frame(&mut view, vp, 1.0, 0.016);
    assert!(!view.open);
    assert_eq!(view.selected, 1);
    assert_eq!(view.below_clicks, 0);
}

#[test]
fn tooltip_floats_above_and_flips_below_at_top_edge() {
    struct TipView {
        top_pad: f32,
    }
    impl View for TipView {
        fn render(&mut self, cx: &mut Cx) -> Element {
            apply_theme(
                cx,
                UicTheme::preset(ThemePreset::Office, Mode::Dark, Seed::Blue),
            );
            column()
                .padding(8.0)
                .child(div().height(self.top_pad))
                .child(g1_uic::tooltip(
                    "tip",
                    "Helpful hint",
                    "",
                    btn_primary("Hover"),
                ))
                .child(div().id("after").height(20.0))
        }
    }

    let vp = Size::new(400.0, 300.0);
    let mut ui = Ui::new(g1_ui::Theme::dark());
    let mut view = TipView { top_pad: 100.0 };
    // First frame applies the theme zoom (1.1); capture rects once settled.
    ui.frame(&mut view, vp, 1.0, 0.016);
    ui.frame(&mut view, vp, 1.0, 0.016);
    let after_idle = ui.rect_of("after").expect("after idle");

    let anchor = ui.rect_of("tip").expect("tip anchor");
    let zoom = ui.draw_list().scale;
    let pos = Point::new(
        (anchor.x + anchor.width * 0.5) * zoom,
        (anchor.y + anchor.height * 0.5) * zoom,
    );
    ui.push_event(InputEvent::MouseMoved(pos));
    for _ in 0..60 {
        ui.frame(&mut view, vp, 1.0, 0.016);
    }
    assert_eq!(ui.rect_of("after"), Some(after_idle));
    let tip_draw = ui
        .draw_list()
        .commands
        .iter()
        .rev()
        .find_map(|c| match c {
            DrawCommand::Rect { rect, .. } if rect.height < 30.0 && rect.width > 40.0 => {
                Some(*rect)
            }
            _ => None,
        })
        .expect("tooltip bubble drawn");
    assert!(
        tip_draw.bottom() <= anchor.y,
        "above anchor when room exists"
    );

    // Near top edge: flips below anchor.
    view.top_pad = 0.0;
    ui.frame(&mut view, vp, 1.0, 0.016);
    let anchor_top = ui.rect_of("tip").expect("tip anchor top");
    let pos_top = Point::new(
        (anchor_top.x + anchor_top.width * 0.5) * zoom,
        (anchor_top.y + anchor_top.height * 0.5) * zoom,
    );
    ui.push_event(InputEvent::MouseMoved(pos_top));
    for _ in 0..60 {
        ui.frame(&mut view, vp, 1.0, 0.016);
    }
    let tip_flipped = ui
        .draw_list()
        .commands
        .iter()
        .rev()
        .find_map(|c| match c {
            DrawCommand::Rect { rect, .. } if rect.height < 30.0 && rect.width > 40.0 => {
                Some(*rect)
            }
            _ => None,
        })
        .expect("flipped tooltip bubble drawn");
    assert!(
        tip_flipped.y >= anchor_top.bottom(),
        "flips below anchor at top edge"
    );
}

#[derive(Default)]
struct Charts {
    clicked: Option<usize>,
}

const MONTHS: [&str; 4] = ["Jan", "Feb", "Mar", "Apr"];

impl View for Charts {
    fn render(&mut self, cx: &mut Cx) -> Element {
        apply_theme(
            cx,
            UicTheme::preset(ThemePreset::Office, Mode::Dark, Seed::Original)
                .with_motion(g1_uic::Motion::Off),
        );
        let sales = g1_uic::chart("sales")
            .labels(&MONTHS)
            .bar("North", &[3.0, 5.0, 2.0, 8.0])
            .bar("South", &[4.0, 1.0, 6.0, 2.0])
            .build();
        self.clicked = sales.selected();
        column().padding(20.0).child(sales)
    }
}

#[test]
fn a_chart_answers_the_pointer_the_keyboard_and_its_legend() {
    let mut ui = Ui::new(g1_ui::Theme::dark());
    let mut view = Charts::default();
    let size = Size::new(800.0, 600.0);
    for _ in 0..3 {
        ui.frame(&mut view, size, 1.0, 0.016);
    }
    assert!(!ui.needs_frame(), "a chart at rest keeps redrawing");
    let plain = glyphs(&ui);

    // The value axis moves the plot right, so the middle of the element is on the second label.
    let canvas = ElementId::new("sales").child(1);
    click(&mut ui, &mut view, canvas);
    assert_eq!(view.clicked, Some(1));
    assert!(glyphs(&ui) > plain, "a tooltip is shown");

    let press = |ui: &mut Ui, view: &mut Charts, key| {
        ui.push_event(InputEvent::KeyDown { key, repeat: false });
        ui.frame(view, size, 1.0, 0.016);
    };
    press(&mut ui, &mut view, Key::End);
    press(&mut ui, &mut view, Key::Left);
    press(&mut ui, &mut view, Key::Enter);
    assert_eq!(view.clicked, Some(2));

    let bars = |ui: &Ui| {
        let commands = &ui.draw_list().commands;
        let rounded = |c: &&DrawCommand| {
            matches!(c, DrawCommand::Rect { corner_radius, clip, .. }
                if *corner_radius == 4.0 && clip.width < 30.0)
        };
        commands.iter().filter(rounded).count()
    };
    assert_eq!(bars(&ui), 8);
    click(&mut ui, &mut view, ElementId::new("sales").child(100));
    assert_eq!(bars(&ui), 4, "a hidden series is not drawn");
    click(&mut ui, &mut view, ElementId::new("sales").child(101));
    assert_eq!(bars(&ui), 8, "hiding the last series brings all back");
}

struct OddCharts;

impl View for OddCharts {
    fn render(&mut self, cx: &mut Cx) -> Element {
        use g1_uic::{Candle, candlestick_chart, chart, donut_chart, heatmap_chart, radar_chart};
        apply_theme(cx, UicTheme::default());
        let nan = f64::NAN;
        let none: [&str; 0] = [];
        let slices: Vec<(String, f64)> = (0..12).map(|i| (format!("S{i}"), i.into())).collect();
        let slices: Vec<(&str, f64)> = slices.iter().map(|(n, v)| (n.as_str(), *v)).collect();
        column().children([
            chart("empty").build(),
            chart("no-values").labels(&none).line("a", &[]).build(),
            chart("nan").line("a", &[nan, nan]).build(),
            chart("gaps")
                .labels(&["a"])
                .line("a", &[1.0, nan, f64::INFINITY, 2.0])
                .area("b", &[-1.0])
                .smooth()
                .build(),
            chart("uneven")
                .bar("a", &[1.0, -2.0, 3.0])
                .area("b", &[2.0])
                .bar("c", &[nan, 1.0])
                .stacked()
                .value_labels()
                .build(),
            chart("sideways")
                .bar("a", &[-1.0, 4.0])
                .horizontal()
                .build(),
            chart("range")
                .line("a", &[5.0, 50.0])
                .range(10.0, 10.0)
                .build(),
            chart("one").points("a", &[(1.0, 1.0)]).height(1.0).build(),
            chart("sizes")
                .bubbles("a", &[(0.0, 0.0, 0.0), (nan, 1.0, -4.0)])
                .build(),
            chart("window-empty")
                .line("a", &[])
                .window(3.0, 4.0)
                .build(),
            chart("window-past")
                .line("a", &[1.0, 2.0])
                .window(1e300, 1e-300)
                .ticks(&[(nan, "x")])
                .build(),
            chart("window-before")
                .bar("a", &[1.0, 2.0])
                .horizontal()
                .window(-9.0, 3.0)
                .build(),
            chart("window-nan")
                .area("a", &[1.0, nan, 2.0])
                .smooth()
                .window(nan, 0.0)
                .build(),
            chart("bare-empty").bare().height(0.0).build(),
            chart("bare-nan")
                .line("a", &[nan])
                .bare()
                .height(nan as f32)
                .build(),
            chart("hist-none").histogram("a", &[], 5).build(),
            chart("hist-same").histogram("a", &[3.0, 3.0], 5).build(),
            donut_chart("slices", &slices).build(),
            donut_chart("zero", &[("a", 0.0), ("b", -3.0)]).build(),
            radar_chart("two", &["a", "b"])
                .area("a", &[1.0, 2.0])
                .build(),
            radar_chart("short", &["a", "b", "c"])
                .area("a", &[1.0])
                .build(),
            heatmap_chart("heat", &["a", "b"], &["x", "y"], &[vec![1.0, nan], vec![]]).build(),
            candlestick_chart("flat", &["d"], &[Candle::default()]).build(),
        ])
    }
}

#[test]
fn charts_draw_odd_data_without_panicking() {
    for width in [900.0, 60.0, 2.0] {
        let mut ui = Ui::new(g1_ui::Theme::dark());
        for step in 0..90 {
            // Over everything, once each chart has come in.
            let at = Point::new((step * 37 % 100) as f32 * width / 100.0, step as f32 * 55.0);
            ui.push_event(InputEvent::MouseMoved(at));
            ui.push_event(InputEvent::KeyDown {
                key: if step % 2 == 0 { Key::Tab } else { Key::End },
                repeat: false,
            });
            let list = ui.frame(&mut OddCharts, Size::new(width, 5000.0), 1.0, 0.05);
            for command in &list.commands {
                if let DrawCommand::Rect { rect, .. } = command {
                    assert!(
                        rect.x.is_finite() && rect.width.is_finite() && rect.height.is_finite()
                    );
                }
            }
        }
    }
}

const VIEW: Size = Size::new(800.0, 600.0);

fn press_key(ui: &mut Ui, view: &mut dyn View, key: Key) {
    ui.push_event(InputEvent::KeyDown { key, repeat: false });
    ui.frame(view, VIEW, 1.0, 0.016);
    ui.push_event(InputEvent::KeyUp(key));
}

/// Moves the mouse in the view's pixels.
fn point(ui: &mut Ui, x: f32, y: f32) {
    let zoom = ui.draw_list().scale;
    ui.push_event(InputEvent::MouseMoved(Point::new(x * zoom, y * zoom)));
}

struct Split {
    ratio: f32,
    vertical: bool,
}

impl View for Split {
    fn render(&mut self, cx: &mut Cx) -> Element {
        apply_theme(
            cx,
            UicTheme::preset(ThemePreset::Office, Mode::Dark, Seed::Blue),
        );
        let (first, second) = (div().id("first"), div().id("second"));
        resizable_split("split", &mut self.ratio, self.vertical, first, second)
    }
}

#[test]
fn a_split_follows_the_mouse_and_stops_before_a_pane_is_gone() {
    for vertical in [false, true] {
        let mut ui = Ui::new(g1_ui::Theme::dark());
        let mut view = Split {
            ratio: 0.5,
            vertical,
        };
        let along = |x: f32, y: f32| if vertical { (y, x) } else { (x, y) };
        for _ in 0..2 {
            ui.frame(&mut view, VIEW, 1.0, 0.016);
        }
        let end = |ui: &Ui| {
            let first = ui.rect_of("first").expect("laid out");
            along(first.right(), first.bottom()).0
        };
        let line = end(&ui);
        let drag_to = |ui: &mut Ui, view: &mut Split, to: f32| {
            let (x, y) = along(to, 100.0);
            point(ui, x, y);
            ui.frame(view, VIEW, 1.0, 0.016);
        };
        drag_to(&mut ui, &mut view, line);
        let resize = if vertical {
            Cursor::ResizeRow
        } else {
            Cursor::ResizeColumn
        };
        assert_eq!(ui.cursor(), resize);
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        drag_to(&mut ui, &mut view, line);
        assert_eq!(view.ratio, 0.5, "a press alone moves nothing");
        drag_to(&mut ui, &mut view, line + 60.0);
        assert!((end(&ui) - line - 60.0).abs() < 0.1, "{}", end(&ui));
        drag_to(&mut ui, &mut view, -500.0);
        assert!((end(&ui) - 48.0).abs() < 0.1);
        drag_to(&mut ui, &mut view, line - 30.0);
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        drag_to(&mut ui, &mut view, line + 200.0);
        assert!((end(&ui) - line + 30.0).abs() < 0.1, "{}", end(&ui));

        let before = view.ratio;
        let forward = if vertical { Key::Down } else { Key::Right };
        press_key(&mut ui, &mut view, forward);
        assert!(view.ratio > before);
    }
}

#[test]
fn a_split_copes_with_any_ratio() {
    for ratio in [f32::NAN, f32::INFINITY, -3.0, 0.0, 1.0] {
        let mut ui = Ui::new(g1_ui::Theme::dark());
        let mut view = Split {
            ratio,
            vertical: false,
        };
        ui.frame(&mut view, VIEW, 1.0, 0.016);
        for pane in ["first", "second"] {
            assert!(ui.rect_of(pane).expect("laid out").width > 1.0);
        }
    }
}

struct People {
    table: TableState,
    ages: Vec<u32>,
    mode: RowSelection,
    built: usize,
    changes: usize,
}

impl People {
    fn new(ages: &[u32]) -> People {
        People {
            table: TableState::default(),
            ages: ages.to_vec(),
            mode: RowSelection::Many,
            built: 0,
            changes: 0,
        }
    }

    fn selected(&self) -> Vec<usize> {
        self.table.selected().collect()
    }
}

impl View for People {
    fn render(&mut self, cx: &mut Cx) -> Element {
        apply_theme(
            cx,
            UicTheme::preset(ThemePreset::Office, Mode::Dark, Seed::Blue),
        );
        self.built = 0;
        let columns = [
            Column::new("Name"),
            Column::new("Age").width(90.0).right(),
            Column::new("").width(60.0).unsortable(),
        ];
        let (ages, built) = (&self.ages, &mut self.built);
        let table = data_table("people", &mut self.table, &columns, ages.len())
            .sortable(&|column, a, b| match column {
                0 => a.cmp(&b),
                _ => ages[a].cmp(&ages[b]),
            })
            .selection(self.mode)
            .build(|row, column| {
                *built += 1;
                let cell = match column {
                    0 => table_cell(format!("Person {row}")),
                    1 => table_cell(ages[row].to_string()),
                    _ => table_cell("..."),
                };
                cell.id(cell_id(row, column)).grow(1.0)
            });
        self.changes += usize::from(table.changed());
        column().full_size().child(table.height(300.0))
    }
}

fn cell_id(row: usize, column: usize) -> ElementId {
    ElementId::new("cell")
        .child(row as u64)
        .child(column as u64)
}

fn people(view: &mut People) -> Ui {
    let mut ui = Ui::new(g1_ui::Theme::dark());
    for _ in 0..2 {
        ui.frame(view, VIEW, 1.0, 0.016);
    }
    ui
}

/// Rows from the top of the table down.
fn shown(ui: &Ui, rows: usize) -> Vec<usize> {
    let mut rows: Vec<(f32, usize)> = (0..rows)
        .filter_map(|row| Some((ui.rect_of(cell_id(row, 0))?.y, row)))
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, row)| row).collect()
}

/// The titles have no ids of their own to ask for: they are above the cells of their column.
fn click_title(ui: &mut Ui, view: &mut dyn View, row: usize, column: usize) {
    let cell = ui.rect_of(cell_id(row, column)).expect("laid out");
    point(ui, cell.x + cell.width * 0.5, 15.0);
    ui.push_event(InputEvent::MouseDown(MouseButton::Left));
    ui.push_event(InputEvent::MouseUp(MouseButton::Left));
    for _ in 0..2 {
        ui.frame(view, VIEW, 1.0, 1.0);
    }
}

#[test]
fn titles_sort_up_then_down_then_not_at_all() {
    let mut view = People::new(&[30, 10, 20, 10]);
    let mut ui = people(&mut view);
    assert_eq!(shown(&ui, 4), [0, 1, 2, 3]);
    click_title(&mut ui, &mut view, 0, 1);
    assert_eq!(shown(&ui, 4), [1, 3, 2, 0]);
    click_title(&mut ui, &mut view, 0, 1);
    assert_eq!(shown(&ui, 4), [0, 2, 1, 3]);
    assert_eq!(view.table.sorted_by(), Some((1, true)));
    assert_eq!(view.changes, 2);
    click_title(&mut ui, &mut view, 0, 1);
    assert_eq!(shown(&ui, 4), [0, 1, 2, 3]);
    click_title(&mut ui, &mut view, 0, 2);
    assert_eq!(view.table.sorted_by(), None);
}

#[test]
fn a_sorted_table_takes_in_new_rows_and_changed_values() {
    let mut view = People::new(&[30, 10, 20]);
    view.table.sort_by(1, false);
    let mut ui = people(&mut view);
    view.ages.push(5);
    ui.frame(&mut view, VIEW, 1.0, 0.016);
    assert_eq!(shown(&ui, 4), [3, 1, 2, 0]);
    view.ages[3] = 99;
    view.table.resort();
    ui.frame(&mut view, VIEW, 1.0, 0.016);
    assert_eq!(shown(&ui, 4), [1, 2, 0, 3]);
}

#[test]
fn clicks_select_rows_by_their_place_in_the_data() {
    let mut view = People::new(&[30, 10, 20, 10, 50]);
    view.table.sort_by(1, false);
    let mut ui = people(&mut view);
    click(&mut ui, &mut view, cell_id(3, 0));
    assert_eq!(view.selected(), [3]);
    ui.push_event(InputEvent::KeyDown {
        key: Key::Shift,
        repeat: false,
    });
    click(&mut ui, &mut view, cell_id(0, 0));
    ui.push_event(InputEvent::KeyUp(Key::Shift));
    assert_eq!(view.selected(), [0, 2, 3], "all shown from 3 to 0");
    ui.push_event(InputEvent::KeyDown {
        key: Key::Ctrl,
        repeat: false,
    });
    click(&mut ui, &mut view, cell_id(2, 0));
    press_key(&mut ui, &mut view, Key::B);
    assert_eq!(view.selected(), [0, 3]);
    press_key(&mut ui, &mut view, Key::A);
    assert_eq!(view.selected(), [0, 1, 2, 3, 4]);
    ui.push_event(InputEvent::KeyUp(Key::Ctrl));
    view.ages.truncate(2);
    ui.frame(&mut view, VIEW, 1.0, 0.016);
    assert_eq!(view.selected(), [0, 1]);
}

#[test]
fn a_double_click_or_enter_opens_a_row() {
    let mut view = People::new(&[1, 2, 3]);
    let mut ui = people(&mut view);
    click(&mut ui, &mut view, cell_id(1, 0));
    assert_eq!(view.table.opened(), None);
    click(&mut ui, &mut view, cell_id(1, 0));
    assert_eq!(view.table.opened(), Some(1));
    ui.frame(&mut view, VIEW, 1.0, 1.0);
    assert_eq!(view.table.opened(), None);
    click(&mut ui, &mut view, cell_id(1, 0));
    assert_eq!(view.table.opened(), None, "too long after the others");
    press_key(&mut ui, &mut view, Key::Down);
    press_key(&mut ui, &mut view, Key::Enter);
    assert_eq!(view.table.opened(), Some(2));
}

#[test]
fn a_long_table_builds_what_shows_and_keeps_the_current_row_in_view() {
    let mut view = People::new(&vec![7; 50_000]);
    let mut ui = people(&mut view);
    assert!(view.built < 200, "{} cells", view.built);
    click(&mut ui, &mut view, cell_id(1, 0));
    press_key(&mut ui, &mut view, Key::End);
    ui.frame(&mut view, VIEW, 1.0, 0.016);
    assert_eq!(view.selected(), [49_999]);
    let last = ui.rect_of(cell_id(49_999, 0)).expect("in view");
    assert!(last.bottom() <= 300.0 && last.y > 34.0);
    press_key(&mut ui, &mut view, Key::PageUp);
    press_key(&mut ui, &mut view, Key::Home);
    ui.frame(&mut view, VIEW, 1.0, 0.016);
    assert_eq!(view.selected(), [0]);
    assert!(ui.rect_of(cell_id(0, 0)).expect("in view").y > 34.0);
}

#[test]
fn a_dragged_edge_trades_width_between_its_columns() {
    let mut view = People::new(&[1, 2]);
    let mut ui = people(&mut view);
    let cell = |ui: &Ui, column| ui.rect_of(cell_id(0, column)).expect("laid out");
    let widths = |ui: &Ui| [0, 1, 2].map(|column| cell(ui, column).width);
    let before = widths(&ui);
    let edge = (cell(&ui, 0).right() + cell(&ui, 1).x) * 0.5;
    let padding = cell(&ui, 1).x - cell(&ui, 0).right();
    point(&mut ui, edge, 15.0);
    ui.frame(&mut view, VIEW, 1.0, 0.016);
    assert_eq!(ui.cursor(), Cursor::ResizeColumn);
    ui.push_event(InputEvent::MouseDown(MouseButton::Left));
    let least = 48.0 - padding - before[1];
    for (by, moved) in [(-40.0, -40.0), (500.0, -least), (-10.0, -10.0)] {
        point(&mut ui, edge + by, 15.0);
        ui.frame(&mut view, VIEW, 1.0, 0.016);
        let now = widths(&ui);
        assert!((now[0] - before[0] - moved).abs() < 0.1, "{by}: {now:?}");
        assert!((now[1] - before[1] + moved).abs() < 0.1, "{by}: {now:?}");
        assert!((now[2] - before[2]).abs() < 0.1, "{by}: {now:?}");
    }
    ui.push_event(InputEvent::MouseUp(MouseButton::Left));
    ui.frame(&mut view, VIEW, 1.0, 0.016);
    assert_eq!(view.table.sorted_by(), None, "a drag is no click");
}

#[test]
fn a_table_without_rows_or_columns_says_so() {
    let mut view = People::new(&[]);
    let mut ui = people(&mut view);
    assert_eq!(glyphs(&ui), "NameAgeNorows".len());
    press_key(&mut ui, &mut view, Key::Down);
    assert!(view.selected().is_empty());
}

#[test]
fn a_diff_fills_its_place_and_builds_only_the_lines_that_show() {
    struct Changes(Diff, bool);
    impl View for Changes {
        fn render(&mut self, cx: &mut Cx) -> Element {
            apply_theme(cx, UicTheme::default());
            column()
                .full_size()
                .child(div().height(100.0).shrink(0.0))
                .child(diff_view("diff", "rust", &self.0, self.1))
        }
    }
    let size = Size::new(800.0, 600.0);
    let show = |count: usize, split: bool, line: &str| {
        let lines = format!("-{line}\n+{line} \n").repeat(count);
        let patch = format!("@@ -1,{count} +1,{count} @@\n{lines}");
        let mut view = Changes(Diff::parse(&patch), split);
        let mut ui = Ui::new(UicTheme::default().to_ui_theme());
        for _ in 0..3 {
            ui.frame(&mut view, size, 1.0, 0.016);
        }
        ui
    };
    for split in [false, true] {
        let ui = show(2000, split, "let x = 1;");
        let rect = ui.rect_of(ElementId::new("diff")).expect("diff");
        let zoom = ui.draw_list().scale;
        assert!((rect.width * zoom - size.width).abs() < 0.1);
        assert!(((rect.y + rect.height) * zoom - size.height).abs() < 0.1);
        assert_eq!(glyphs(&ui), glyphs(&show(9000, split, "let x = 1;")));
        let bar = ElementId::new("diff").child(2);
        assert!(ui.rect_of(bar).is_none(), "short lines have no bar");
        let long = show(3, split, &"word ".repeat(200));
        assert!(long.rect_of(bar).is_some());
    }
}
