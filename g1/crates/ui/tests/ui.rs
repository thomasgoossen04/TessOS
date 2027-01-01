//! Views driven through `Ui` with synthetic input, as a platform driver would.

use g1_ui::{
    Action, Cx, DrawCommand, Element, ElementId, InputEvent, Key, MouseButton, Point, Rect, Size,
    TextField, Theme, Ui, View, button, checkbox, column, div, label, row, scroll_rows, scroll_y,
    slider, tabs, text_input,
};

const RESET: Action = Action::new(1);

#[derive(Default)]
struct Demo {
    clicks: u32,
    resets: u32,
    agree: bool,
    volume: f32,
    tab: usize,
    name: TextField,
    submitted: Option<String>,
}

impl View for Demo {
    fn render(&mut self, _cx: &mut Cx) -> Element {
        let more = button("More").id("more");
        if more.clicked() {
            self.clicks += 1;
        }
        let bar = tabs("tabs", &["One", "Two"], self.tab);
        if let Some(tab) = bar.selected() {
            self.tab = tab;
        }
        let input = text_input(&mut self.name);
        if input.submitted() {
            self.submitted = Some(self.name.text.clone());
        }
        column()
            .padding(10.0)
            .gap(8.0)
            .shortcut("Ctrl+R", RESET)
            .child(
                row()
                    .child(more)
                    .child(button("Reset").id("reset").on_click(RESET)),
            )
            .child(checkbox("Agree", &mut self.agree))
            .child(slider("volume", &mut self.volume, 0.0..100.0).width(200.0))
            .child(bar)
            .child(input.width(200.0))
            .child(label(format!("clicks: {}", self.clicks)))
    }

    fn on_action(&mut self, action: Action, _cx: &mut Cx) {
        if action == RESET {
            self.resets += 1;
            self.clicks = 0;
        }
    }
}

struct Harness {
    ui: Ui,
    view: Demo,
}

impl Harness {
    fn new() -> Harness {
        let mut h = Harness {
            ui: Ui::new(Theme::dark()),
            view: Demo::default(),
        };
        h.frame();
        h
    }

    fn frame(&mut self) {
        self.ui
            .frame(&mut self.view, Size::new(600.0, 400.0), 1.0, 1.0 / 60.0);
    }

    fn center(&self, id: impl Into<ElementId>) -> Point {
        let r = self.ui.rect_of(id).expect("laid out");
        Point::new(r.x + r.width / 2.0, r.y + r.height / 2.0)
    }

    fn click_at(&mut self, p: Point) {
        self.ui.push_event(InputEvent::MouseMoved(p));
        self.ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        self.ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        self.frame();
    }

    fn click(&mut self, id: impl Into<ElementId>) {
        let p = self.center(id);
        self.click_at(p);
    }

    fn checkbox_id(&self) -> ElementId {
        ElementId::new("Agree").child(1)
    }

    fn key(&mut self, key: Key) {
        self.ui
            .push_event(InputEvent::KeyDown { key, repeat: false });
        self.ui.push_event(InputEvent::KeyUp(key));
    }
}

#[test]
fn clicking_a_button_is_seen_by_render() {
    let mut h = Harness::new();
    h.click("more");
    h.click("more");
    assert_eq!(h.view.clicks, 2);
}

#[test]
fn on_click_actions_reach_on_action() {
    let mut h = Harness::new();
    h.click("more");
    h.click("reset");
    assert_eq!((h.view.resets, h.view.clicks), (1, 0));
}

#[test]
fn shortcuts_dispatch_actions() {
    let mut h = Harness::new();
    h.ui.push_event(InputEvent::KeyDown {
        key: Key::Ctrl,
        repeat: false,
    });
    h.key(Key::R);
    h.frame();
    assert_eq!(h.view.resets, 1);
}

#[test]
fn a_checkbox_toggles_its_value() {
    let mut h = Harness::new();
    let agree = h.center(h.checkbox_id());
    h.click_at(agree);
    assert!(h.view.agree);
    h.click_at(agree);
    assert!(!h.view.agree);
}

#[test]
fn dragging_a_slider_sets_its_value() {
    let mut h = Harness::new();
    let r = h.ui.rect_of("volume").expect("laid out");
    h.ui.push_event(InputEvent::MouseMoved(Point::new(r.x + 8.0, r.y + 5.0)));
    h.ui.push_event(InputEvent::MouseDown(MouseButton::Left));
    h.frame();
    assert_eq!(h.view.volume, 0.0);
    h.ui.push_event(InputEvent::MouseMoved(Point::new(r.right() + 50.0, r.y)));
    h.frame();
    assert_eq!(h.view.volume, 100.0);
    h.ui.push_event(InputEvent::MouseUp(MouseButton::Left));
    h.frame();
}

#[test]
fn tabs_report_the_selected_tab() {
    let mut h = Harness::new();
    h.click(ElementId::new("tabs").child(1));
    assert_eq!(h.view.tab, 1);
}

#[test]
fn a_focused_text_input_takes_typing_and_enter() {
    let mut h = Harness::new();
    let field = h.view.name.id();
    h.click(field);
    h.ui.push_event(InputEvent::Text("hi".into()));
    h.frame();
    h.key(Key::Backspace);
    h.ui.push_event(InputEvent::Text("ey".into()));
    h.key(Key::Enter);
    h.frame();
    assert_eq!(h.view.name.text, "hey");
    assert_eq!(h.view.submitted.as_deref(), Some("hey"));
}

#[test]
fn a_text_input_copies_cuts_and_pastes() {
    let mut h = Harness::new();
    h.click(h.view.name.id());
    h.view.name.set_text("hello");
    let ctrl = |h: &mut Harness, key| {
        h.ui.push_event(InputEvent::KeyDown {
            key: Key::Ctrl,
            repeat: false,
        });
        h.key(key);
        h.ui.push_event(InputEvent::KeyUp(Key::Ctrl));
        h.frame();
    };
    ctrl(&mut h, Key::C);
    assert_eq!(h.ui.take_clipboard(), None);
    ctrl(&mut h, Key::A);
    ctrl(&mut h, Key::C);
    assert_eq!(h.ui.take_clipboard().as_deref(), Some("hello"));
    assert_eq!(h.view.name.text, "hello");
    ctrl(&mut h, Key::X);
    assert_eq!(h.ui.take_clipboard().as_deref(), Some("hello"));
    assert_eq!(h.view.name.text, "");
    ctrl(&mut h, Key::V);
    assert!(h.ui.take_paste_request());
    h.ui.push_event(InputEvent::Paste("from elsewhere\n".into()));
    h.frame();
    assert_eq!(h.view.name.text, "from elsewhere");

    h.view.name.secret = true;
    ctrl(&mut h, Key::A);
    ctrl(&mut h, Key::X);
    assert_eq!(h.ui.take_clipboard(), None);
    assert_eq!(h.view.name.text, "from elsewhere");
}

#[test]
fn text_without_focus_goes_nowhere() {
    let mut h = Harness::new();
    h.ui.push_event(InputEvent::Text("ignored".into()));
    h.frame();
    assert_eq!(h.view.name.text, "");
}

#[test]
fn tab_moves_focus_into_the_text_input() {
    let mut h = Harness::new();
    for _ in 0..12 {
        h.key(Key::Tab);
        h.frame();
        h.ui.push_event(InputEvent::Text("x".into()));
        h.frame();
        if !h.view.name.text.is_empty() {
            return;
        }
    }
    panic!("Tab never reached the text input");
}

struct List;

impl View for List {
    fn render(&mut self, _cx: &mut Cx) -> Element {
        scroll_y("list")
            .height(100.0)
            .children((0..20).map(|i| label(format!("row {i}")).id(format!("row {i}").as_str())))
    }
}

#[test]
fn the_wheel_scrolls_a_scroll_container() {
    let mut ui = Ui::new(Theme::light());
    let mut view = List;
    let size = Size::new(300.0, 300.0);
    ui.frame(&mut view, size, 1.0, 0.016);
    let before = ui.rect_of("row 5").expect("laid out").y;
    ui.push_event(InputEvent::MouseMoved(Point::new(10.0, 10.0)));
    ui.push_event(InputEvent::Scroll { x: 0.0, y: -1.0 });
    ui.frame(&mut view, size, 1.0, 0.016);
    let after = ui.rect_of("row 5").expect("laid out").y;
    assert_eq!(before - after, 40.0);
}

/// Rows with a button each, counting how many are built.
struct Rows {
    count: usize,
    built: usize,
    clicked: Option<usize>,
}

impl View for Rows {
    fn render(&mut self, _cx: &mut Cx) -> Element {
        self.built = 0;
        scroll_rows("rows", self.count, 20.0, |i| {
            self.built += 1;
            let press = button("Open");
            if press.clicked() {
                self.clicked = Some(i);
            }
            row().id(format!("line {i}").as_str()).child(press)
        })
        .height(100.0)
    }
}

#[test]
fn scroll_rows_builds_only_what_shows_and_scrolls_through_all() {
    let mut ui = Ui::new(Theme::light());
    let mut view = Rows {
        count: 100_000,
        built: 0,
        clicked: None,
    };
    let size = Size::new(300.0, 300.0);
    ui.frame(&mut view, size, 1.0, 0.016);
    assert!(view.built < 30, "{}", view.built);
    assert_eq!(ui.rect_of("line 2").expect("built").y, 40.0);

    // To the end with the scrollbar, where the last row ends at the list's edge.
    let bar = |y: f32| Point::new(296.0, y);
    drag(&mut ui, &mut view, size, &[bar(5.0), bar(500.0)]);
    ui.push_event(InputEvent::MouseUp(MouseButton::Left));
    ui.frame(&mut view, size, 1.0, 0.016);
    assert_eq!(ui.rect_of("line 99999").expect("built").bottom(), 100.0);
    assert!(view.built < 30, "{}", view.built);

    // Fewer rows than the offset: the last ones show.
    view.count = 50;
    ui.frame(&mut view, size, 1.0, 0.016);
    assert_eq!(ui.rect_of("line 49").expect("built").bottom(), 100.0);
}

#[test]
fn a_press_on_a_row_holds_while_the_rows_scroll() {
    let mut ui = Ui::new(Theme::light());
    let mut view = Rows {
        count: 1000,
        built: 0,
        clicked: None,
    };
    let size = Size::new(300.0, 300.0);
    ui.frame(&mut view, size, 1.0, 0.016);
    let on = |ui: &Ui, line: &str| {
        let r = ui.rect_of(line).expect("built");
        Point::new(r.x + 10.0, r.y + 10.0)
    };
    // Far enough down that the first rows built change with every step.
    for _ in 0..10 {
        ui.push_event(InputEvent::MouseMoved(Point::new(10.0, 50.0)));
        ui.push_event(InputEvent::Scroll { x: 0.0, y: -1.0 });
        ui.frame(&mut view, size, 1.0, 0.016);
    }
    ui.push_event(InputEvent::MouseMoved(on(&ui, "line 23")));
    ui.push_event(InputEvent::MouseDown(MouseButton::Left));
    ui.push_event(InputEvent::Scroll { x: 0.0, y: -1.0 });
    ui.frame(&mut view, size, 1.0, 0.016);
    ui.push_event(InputEvent::MouseMoved(on(&ui, "line 23")));
    ui.push_event(InputEvent::MouseUp(MouseButton::Left));
    ui.frame(&mut view, size, 1.0, 0.016);
    assert_eq!(view.clicked, Some(23));
}

/// Moves the mouse to each point in turn with the left button held from the first one on.
fn drag(ui: &mut Ui, view: &mut dyn View, size: Size, points: &[Point]) {
    for (i, &p) in points.iter().enumerate() {
        ui.push_event(InputEvent::MouseMoved(p));
        if i == 0 {
            ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        }
        ui.frame(view, size, 1.0, 0.016);
    }
}

#[test]
fn dragging_the_scrollbar_scrolls_until_the_button_is_released() {
    let mut ui = Ui::new(Theme::light());
    let mut view = List;
    let size = Size::new(300.0, 300.0);
    ui.frame(&mut view, size, 1.0, 0.016);
    let top = |ui: &Ui| ui.rect_of("row 0").expect("laid out").y;
    let bottom = |ui: &Ui| ui.rect_of("row 19").expect("laid out").bottom();
    let bar = ui.rect_of("list").expect("laid out").right() - 4.0;
    let at = |y: f32| Point::new(bar, y);

    drag(&mut ui, &mut view, size, &[at(5.0), at(15.0)]);
    let partway = top(&ui);
    assert!(partway < 0.0 && bottom(&ui) > 100.5, "{partway}");

    // Past the end and outside the bar it stays at the end, and comes back with the mouse.
    for (p, scrolled) in [
        (Point::new(20.0, 280.0), None),
        (Point::new(20.0, 15.0), Some(partway)),
        (at(-50.0), Some(0.0)),
        (at(5.0), Some(0.0)),
        (at(15.0), Some(partway)),
    ] {
        ui.push_event(InputEvent::MouseMoved(p));
        ui.frame(&mut view, size, 1.0, 0.016);
        match scrolled {
            Some(y) => assert!((top(&ui) - y).abs() < 0.01, "{} at {p:?}", top(&ui)),
            None => assert!((bottom(&ui) - 100.0).abs() < 0.01),
        }
    }

    ui.push_event(InputEvent::MouseUp(MouseButton::Left));
    ui.push_event(InputEvent::MouseMoved(at(60.0)));
    ui.frame(&mut view, size, 1.0, 0.016);
    assert!((top(&ui) - partway).abs() < 0.01);
}

#[test]
fn a_row_scrolls_sideways_by_its_scrollbar() {
    struct Tabs;
    impl View for Tabs {
        fn render(&mut self, _: &mut Cx) -> Element {
            let tab = |i| div().id(&*format!("tab {i}")).width(50.0);
            g1_ui::scroll_x("tabs")
                .width(100.0)
                .height(40.0)
                .children((0..10).map(tab))
        }
    }
    let mut ui = Ui::new(Theme::light());
    let size = Size::new(100.0, 40.0);
    ui.frame(&mut Tabs, size, 1.0, 0.016);
    let points = [Point::new(5.0, 36.0), Point::new(90.0, 36.0)];
    drag(&mut ui, &mut Tabs, size, &points);
    let last = ui.rect_of("tab 9").expect("laid out");
    assert!((last.right() - 100.0).abs() < 0.01, "{last:?}");
}

#[test]
fn dragging_beside_the_thumb_does_not_scroll() {
    let mut ui = Ui::new(Theme::light());
    let mut view = List;
    let size = Size::new(300.0, 300.0);
    ui.frame(&mut view, size, 1.0, 0.016);
    let points = [Point::new(10.0, 5.0), Point::new(10.0, 50.0)];
    drag(&mut ui, &mut view, size, &points);
    assert_eq!(ui.rect_of("row 0").expect("laid out").y, 0.0);
}

#[test]
fn labels_paint_glyphs_inside_their_box() {
    let mut ui = Ui::new(Theme::dark());
    let mut view = List;
    let list = ui.frame(&mut view, Size::new(300.0, 300.0), 2.0, 0.016);
    assert_eq!(list.scale, 2.0);
    let glyphs: Vec<_> = list
        .commands
        .iter()
        .filter_map(|c| match c {
            DrawCommand::Glyph { origin, clip, .. } => Some((*origin, *clip)),
            _ => None,
        })
        .collect();
    assert!(glyphs.len() > 20);
    assert!(glyphs.iter().all(|(_, clip)| clip.height <= 100.0));
}

struct Rounded;

impl View for Rounded {
    fn render(&mut self, _cx: &mut Cx) -> Element {
        column()
            .size(100.0, 40.0)
            .rounded(999.0)
            .border(2.0, g1_ui::Color::WHITE)
            .clip()
            .child(div().height(10.0).background(g1_ui::Color::BLACK))
    }
}

#[test]
fn radii_fit_their_box_and_round_the_clip_of_what_is_inside() {
    let mut ui = Ui::new(Theme::dark());
    let list = ui.frame(&mut Rounded, Size::new(100.0, 40.0), 1.0, 0.016);
    assert!(matches!(
        list.commands[..],
        [
            DrawCommand::Rect {
                corner_radius: 20.0,
                ..
            },
            DrawCommand::PushClip {
                corner_radius: 18.0,
                ..
            },
            DrawCommand::Rect {
                corner_radius: 0.0,
                ..
            },
            DrawCommand::PopClip,
        ]
    ));
}

struct Stepped;

impl View for Stepped {
    fn render(&mut self, _cx: &mut Cx) -> Element {
        column()
            .size(40.0, 40.0)
            .stepped(3.0)
            .background(g1_ui::Color::WHITE)
    }
}

#[test]
fn stepped_corners_leave_two_steps_out() {
    let mut ui = Ui::new(Theme::dark());
    let list = ui.frame(&mut Stepped, Size::new(40.0, 40.0), 1.0, 0.016);
    let covered = |x: f32, y: f32| {
        list.commands
            .iter()
            .any(|c| matches!(c, DrawCommand::Rect { rect, .. } if rect.contains(Point::new(x, y))))
    };
    for (x, y) in [(1.0, 1.0), (4.0, 1.0), (1.0, 4.0), (38.0, 38.0)] {
        assert!(!covered(x, y), "({x}, {y}) is in a notch");
    }
    for (x, y) in [(7.0, 1.0), (4.0, 4.0), (1.0, 7.0), (20.0, 20.0)] {
        assert!(covered(x, y), "({x}, {y}) is inside");
    }
}

struct Drafted;

impl View for Drafted {
    fn render(&mut self, _cx: &mut Cx) -> Element {
        let white = g1_ui::Color::WHITE;
        column()
            .size(40.0, 14.0)
            .border(1.0, white)
            .dashed()
            .outline(1.0, white, 5.0)
    }
}

#[test]
fn dashed_borders_have_gaps_and_outlines_sit_outside() {
    let mut ui = Ui::new(Theme::dark());
    let list = ui.frame(&mut Drafted, Size::new(40.0, 14.0), 1.0, 0.016);
    let rects: Vec<_> = list
        .commands
        .iter()
        .filter_map(|c| match c {
            DrawCommand::Rect { rect, .. } => Some(*rect),
            _ => None,
        })
        .collect();
    let covered = |x: f32| {
        rects
            .iter()
            .any(|r| r.height == 1.0 && r.contains(Point::new(x, 0.5)))
    };
    assert!(covered(2.0) && !covered(5.0) && covered(8.0));
    assert!(rects.iter().any(|r| (r.x, r.width) == (-6.0, 52.0)));
}

struct Covered;

impl View for Covered {
    fn render(&mut self, _cx: &mut Cx) -> Element {
        let page = scroll_y("page").full_size().children((0..20).map(|i| {
            div()
                .id(format!("line {i}").as_str())
                .height(30.0)
                .shrink(0.0)
        }));
        div()
            .child(page.absolute(0.0, 0.0))
            .child(div().absolute(0.0, 0.0).size(100.0, 100.0).interactive())
    }
}

#[test]
fn the_wheel_does_not_scroll_what_an_overlay_covers() {
    let mut ui = Ui::new(Theme::dark());
    let size = Size::new(300.0, 100.0);
    ui.frame(&mut Covered, size, 1.0, 0.016);
    let first = |ui: &Ui| ui.rect_of("line 0").expect("laid out").y;
    for (x, moved) in [(50.0, 0.0), (200.0, -40.0)] {
        ui.push_event(InputEvent::MouseMoved(Point::new(x, 50.0)));
        ui.push_event(InputEvent::Scroll { x: 0.0, y: -1.0 });
        ui.frame(&mut Covered, size, 1.0, 0.016);
        assert_eq!(first(&ui), moved);
    }
}

struct Zoomed {
    clicked: bool,
    viewport: Size,
}

impl View for Zoomed {
    fn render(&mut self, cx: &mut Cx) -> Element {
        cx.set_zoom(2.0);
        self.viewport = cx.viewport();
        let target = div().id("target").size(20.0, 20.0).interactive();
        self.clicked |= target.clicked();
        column().align(g1_ui::Align::Start).child(target)
    }
}

#[test]
fn zoom_enlarges_the_view_and_the_pointer_follows() {
    let mut ui = Ui::new(Theme::dark());
    let mut view = Zoomed {
        clicked: false,
        viewport: Size::default(),
    };
    let window = Size::new(200.0, 100.0);
    ui.frame(&mut view, window, 1.5, 0.016);
    let list = ui.frame(&mut view, window, 1.5, 0.016);
    assert_eq!(list.scale, 3.0);
    assert_eq!(view.viewport, Size::new(100.0, 50.0));
    ui.push_event(InputEvent::MouseMoved(Point::new(30.0, 30.0)));
    ui.push_event(InputEvent::MouseDown(MouseButton::Left));
    ui.push_event(InputEvent::MouseUp(MouseButton::Left));
    ui.frame(&mut view, window, 1.5, 0.016);
    assert!(
        view.clicked,
        "(30, 30) in the window is (15, 15) in the view"
    );
}

struct Entering {
    shown: bool,
    motion: g1_ui::Motion,
    value: f32,
}

impl View for Entering {
    fn render(&mut self, cx: &mut Cx) -> Element {
        cx.set_theme(Theme {
            motion: self.motion,
            ..Theme::dark()
        });
        if self.shown {
            self.value = cx.appear("card");
        }
        column()
    }
}

#[test]
fn appearing_starts_over_after_a_gap_and_motion_can_be_off() {
    let mut ui = Ui::new(Theme::dark());
    let mut view = Entering {
        shown: true,
        motion: g1_ui::Motion::Subtle,
        value: 0.0,
    };
    let frame = |ui: &mut Ui, view: &mut Entering| {
        ui.frame(view, Size::new(100.0, 100.0), 1.0, 0.016);
        view.value
    };
    assert_eq!(frame(&mut ui, &mut view), 0.0);
    assert!(frame(&mut ui, &mut view) > 0.0);
    view.shown = false;
    frame(&mut ui, &mut view);
    view.shown = true;
    assert_eq!(frame(&mut ui, &mut view), 0.0);
    view.motion = g1_ui::Motion::Off;
    assert_eq!(frame(&mut ui, &mut view), 1.0);
}

struct Animated {
    on: bool,
    value: f32,
}

impl View for Animated {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.value = cx.animate("knob", if self.on { 1.0 } else { 0.0 });
        column()
    }
}

#[test]
fn animations_keep_frames_coming_until_they_settle() {
    let mut ui = Ui::new(Theme::dark());
    let mut view = Animated {
        on: false,
        value: 0.0,
    };
    let size = Size::new(100.0, 100.0);
    ui.frame(&mut view, size, 1.0, 0.016);
    assert!(!ui.needs_frame());
    view.on = true;
    ui.frame(&mut view, size, 1.0, 0.016);
    assert!(ui.needs_frame());
    let mut frames = 0;
    while ui.needs_frame() && frames < 1000 {
        ui.frame(&mut view, size, 1.0, 0.016);
        frames += 1;
    }
    assert_eq!(view.value, 1.0);
    assert!(frames < 200);
}

#[test]
fn focusing_what_has_focus_asks_for_no_frame() {
    struct Focused;
    impl View for Focused {
        fn render(&mut self, cx: &mut Cx) -> Element {
            cx.focus("field");
            div().id("field").focusable()
        }
    }
    let mut ui = Ui::new(Theme::dark());
    ui.frame(&mut Focused, Size::new(100.0, 100.0), 1.0, 0.016);
    ui.frame(&mut Focused, Size::new(100.0, 100.0), 1.0, 0.016);
    assert!(!ui.needs_frame());
}

#[test]
fn a_secret_field_draws_marks_and_no_glyphs() {
    struct Password(TextField);
    impl View for Password {
        fn render(&mut self, cx: &mut Cx) -> Element {
            cx.focus(self.0.id());
            text_input(&mut self.0)
        }
    }
    let mut view = Password(TextField::default().with_secret());
    let mut ui = Ui::new(Theme::dark());
    let size = Size::new(200.0, 40.0);
    ui.frame(&mut view, size, 1.0, 0.016);
    let empty = ui.draw_list().commands.len();
    ui.push_event(InputEvent::Text("hunter2".into()));
    ui.frame(&mut view, size, 1.0, 0.016);
    let list = ui.draw_list();
    assert!(
        !list
            .commands
            .iter()
            .any(|c| matches!(c, DrawCommand::Glyph { .. }))
    );
    assert_eq!(list.commands.len(), empty + "hunter2".len());
    assert_eq!(view.0.text, "hunter2");
}

struct Surface {
    seen: Vec<InputEvent>,
    copy: bool,
}

impl View for Surface {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.seen.extend(cx.events());
        if std::mem::take(&mut self.copy) {
            cx.set_clipboard("copied");
            cx.request_paste();
        }
        let mark = DrawCommand::Rect {
            rect: g1_ui::Rect::new(1.0, 2.0, 3.0, 4.0),
            clip: g1_ui::Rect::new(0.0, 0.0, 1000.0, 1000.0),
            color: g1_ui::Color::WHITE,
            corner_radius: 0.0,
            border_width: 0.0,
            border_color: g1_ui::Color::TRANSPARENT,
        };
        column()
            .padding(10.0)
            .shortcut("Ctrl+R", RESET)
            .child(
                g1_ui::canvas(vec![mark])
                    .id("surface")
                    .capture_input()
                    .size(100.0, 50.0),
            )
            .child(button("Other"))
    }
}

#[test]
fn a_capturing_element_gets_the_keys_that_move_focus_but_not_shortcuts() {
    let mut view = Surface {
        seen: Vec::new(),
        copy: false,
    };
    let mut ui = Ui::new(Theme::dark());
    let size = Size::new(300.0, 200.0);
    ui.frame(&mut view, size, 1.0, 0.0);
    ui.push_event(InputEvent::MouseMoved(Point::new(20.0, 20.0)));
    ui.push_event(InputEvent::MouseDown(MouseButton::Left));
    ui.push_event(InputEvent::MouseUp(MouseButton::Left));
    ui.frame(&mut view, size, 1.0, 0.0);
    view.seen.clear();
    for key in [Key::Tab, Key::Ctrl, Key::R] {
        ui.push_event(InputEvent::KeyDown { key, repeat: false });
    }
    ui.push_event(InputEvent::Text("x".into()));
    ui.frame(&mut view, size, 1.0, 0.0);
    let keys: Vec<Key> = view
        .seen
        .iter()
        .filter_map(|e| match e {
            InputEvent::KeyDown { key, .. } => Some(*key),
            _ => None,
        })
        .collect();
    assert_eq!(keys, [Key::Tab, Key::Ctrl]);
    assert!(view.seen.contains(&InputEvent::Text("x".into())));
}

#[test]
fn a_canvas_draws_relative_to_itself_and_clipboard_requests_reach_the_driver() {
    let mut view = Surface {
        seen: Vec::new(),
        copy: true,
    };
    let mut ui = Ui::new(Theme::dark());
    let list = ui.frame(&mut view, Size::new(300.0, 200.0), 1.0, 0.0);
    assert!(list.commands.iter().any(|c| matches!(
        c,
        DrawCommand::Rect { rect, clip, .. }
            if (rect.x, rect.y) == (11.0, 12.0) && clip.width == 100.0
    )));
    assert_eq!(ui.take_clipboard().as_deref(), Some("copied"));
    assert!(ui.take_paste_request());
    assert!(!ui.take_paste_request());
}

#[test]
fn the_blur_behind_the_window_is_left_alone_until_the_view_chooses() {
    struct Blurred(Option<bool>);
    impl View for Blurred {
        fn render(&mut self, cx: &mut Cx) -> Element {
            if let Some(blur) = self.0 {
                cx.set_blur_behind(blur);
            }
            label("blurred")
        }
    }
    let mut ui = Ui::new(Theme::dark());
    for blur in [None, Some(true), Some(false)] {
        ui.frame(&mut Blurred(blur), Size::new(300.0, 200.0), 1.0, 0.0);
        assert_eq!(ui.blur_behind(), blur);
    }
}

#[test]
fn an_input_region_is_in_the_windows_pixels() {
    struct Panel(Option<Rect>);
    impl View for Panel {
        fn render(&mut self, cx: &mut Cx) -> Element {
            cx.set_zoom(2.0);
            cx.set_input_region(self.0);
            label("panel")
        }
    }
    let mut ui = Ui::new(Theme::dark());
    for (region, set) in [
        (
            Some(Rect::new(1.0, 2.0, 30.0, 40.0)),
            Some(Rect::new(2.0, 4.0, 60.0, 80.0)),
        ),
        (None, None),
    ] {
        ui.frame(&mut Panel(region), Size::new(300.0, 200.0), 1.0, 0.0);
        ui.frame(&mut Panel(region), Size::new(300.0, 200.0), 1.0, 0.0);
        assert_eq!(ui.input_region(), set);
    }
}

#[test]
fn setting_the_theme_asks_for_a_frame_only_when_it_changes() {
    struct Themed(Theme);
    impl View for Themed {
        fn render(&mut self, cx: &mut Cx) -> Element {
            cx.set_theme(self.0);
            label("themed")
        }
    }
    let mut ui = Ui::new(Theme::dark());
    let mut view = Themed(Theme::light());
    let size = Size::new(100.0, 40.0);
    ui.frame(&mut view, size, 1.0, 0.0);
    assert!(ui.needs_frame());
    ui.frame(&mut view, size, 1.0, 0.016);
    assert!(!ui.needs_frame());
}

#[test]
fn overlay_takes_no_space_flips_inside_viewport_and_escapes_parent_clip() {
    struct Anchored {
        open: bool,
        side: g1_ui::Side,
        y: f32,
        x: f32,
    }
    impl View for Anchored {
        fn render(&mut self, _cx: &mut Cx) -> Element {
            let mut host = column().id("host").clip().width(100.0).child(
                div()
                    .id("anchor")
                    .size(80.0, 30.0)
                    .background(g1_ui::Color::rgb(0.2, 0.2, 0.2)),
            );
            if self.open {
                let opts = g1_ui::OverlayOptions {
                    side: self.side,
                    gap: 4.0,
                    match_width: false,
                    viewport_margin: 4.0,
                };
                host = host.child(
                    div()
                        .id("popup")
                        .size(160.0, 80.0)
                        .background(g1_ui::Color::rgb(0.8, 0.2, 0.2))
                        .overlay("anchor", opts),
                );
            }
            column()
                .child(div().height(self.y).shrink(0.0))
                .child(
                    row()
                        .shrink(0.0)
                        .child(div().width(self.x).shrink(0.0))
                        .child(host),
                )
                .child(div().id("after").size(80.0, 20.0).shrink(0.0))
        }
    }

    let vp = Size::new(300.0, 200.0);
    let mut ui = Ui::new(Theme::dark());
    let mut view = Anchored {
        open: false,
        side: g1_ui::Side::Below,
        y: 20.0,
        x: 10.0,
    };
    ui.frame(&mut view, vp, 1.0, 0.0);
    let after_closed = ui.rect_of("after").expect("after closed");
    let host_closed = ui.rect_of("host").expect("host closed");

    view.open = true;
    ui.frame(&mut view, vp, 1.0, 0.0);
    assert_eq!(ui.rect_of("after"), Some(after_closed));
    assert_eq!(ui.rect_of("host"), Some(host_closed));
    let popup = ui.rect_of("popup").expect("popup open");
    assert_eq!(popup.y, 20.0 + 30.0 + 4.0);
    assert_eq!(popup.width, 160.0);
    // Drawn last, unclipped by the 100px host.
    assert!(matches!(
        ui.draw_list().commands.last(),
        Some(DrawCommand::Rect { rect, clip, .. }) if *rect == popup && *clip == g1_ui::Rect::new(0.0, 0.0, 300.0, 200.0)
    ));

    // Near bottom: flips above anchor.
    view.y = 160.0;
    ui.frame(&mut view, vp, 1.0, 0.0);
    let popup_flipped = ui.rect_of("popup").expect("popup flipped");
    assert_eq!(popup_flipped.bottom(), 160.0 - 4.0);

    // Near right edge: clamped inside viewport margin.
    view.x = 220.0;
    ui.frame(&mut view, vp, 1.0, 0.0);
    let popup_clamped = ui.rect_of("popup").expect("popup clamped");
    assert_eq!(popup_clamped.right(), vp.width - 4.0);
}

#[test]
fn overlay_takes_clicks_and_scroll_wheel_over_what_it_covers() {
    struct Layered {
        overlay_clicked: bool,
        under_clicked: bool,
        scrollable_overlay: bool,
    }
    impl View for Layered {
        fn render(&mut self, _cx: &mut Cx) -> Element {
            let under = div()
                .id("under")
                .size(200.0, 40.0)
                .background(g1_ui::Color::rgb(0.2, 0.2, 0.2))
                .interactive();
            self.under_clicked |= under.clicked();

            let page = scroll_y("page")
                .size(300.0, 120.0)
                .child(under)
                .children((0..10).map(|i| {
                    div()
                        .id(ElementId::new(&format!("page-{i}")))
                        .size(200.0, 30.0)
                }));

            let item = div()
                .id("item")
                .size(160.0, 30.0)
                .background(g1_ui::Color::rgb(0.8, 0.2, 0.2))
                .interactive();
            self.overlay_clicked |= item.clicked();

            let popup = if self.scrollable_overlay {
                scroll_y("popup-scroll")
                    .size(160.0, 60.0)
                    .child(item)
                    .children((0..8).map(|i| {
                        div()
                            .id(ElementId::new(&format!("ov-{i}")))
                            .size(160.0, 30.0)
                    }))
            } else {
                column().size(160.0, 60.0).interactive().child(item)
            };

            column()
                .child(div().id("anchor").size(160.0, 10.0).child(popup.overlay(
                    "anchor",
                    g1_ui::OverlayOptions {
                        side: g1_ui::Side::Below,
                        gap: 0.0,
                        match_width: false,
                        viewport_margin: 0.0,
                    },
                )))
                .child(page)
        }
    }

    let vp = Size::new(300.0, 200.0);
    let mut ui = Ui::new(Theme::dark());
    let mut view = Layered {
        overlay_clicked: false,
        under_clicked: false,
        scrollable_overlay: false,
    };
    ui.frame(&mut view, vp, 1.0, 0.0);

    // Click over both `item` and `under`: hits only `item`.
    let item_rect = ui.rect_of("item").expect("item rect");
    let under_rect = ui.rect_of("under").expect("under rect");
    let pt = Point::new(item_rect.x + 10.0, item_rect.y + 10.0);
    assert!(under_rect.contains(pt));
    ui.push_event(InputEvent::MouseMoved(pt));
    ui.push_event(InputEvent::MouseDown(MouseButton::Left));
    ui.push_event(InputEvent::MouseUp(MouseButton::Left));
    ui.frame(&mut view, vp, 1.0, 0.0);
    assert!(view.overlay_clicked);
    assert!(!view.under_clicked);

    // Wheel over a non-scrolling overlay does not scroll the page behind it.
    let page_y = ui.rect_of("page-0").expect("page-0").y;
    ui.push_event(InputEvent::MouseMoved(pt));
    ui.push_event(InputEvent::Scroll { x: 0.0, y: -1.0 });
    ui.frame(&mut view, vp, 1.0, 0.0);
    assert_eq!(ui.rect_of("page-0").expect("page-0").y, page_y);

    // Wheel over a scrolling overlay scrolls the overlay, not the page behind it.
    view.scrollable_overlay = true;
    ui.frame(&mut view, vp, 1.0, 0.0);
    let ov_y = ui.rect_of("ov-0").expect("ov-0").y;
    ui.push_event(InputEvent::MouseMoved(pt));
    ui.push_event(InputEvent::Scroll { x: 0.0, y: -1.0 });
    ui.frame(&mut view, vp, 1.0, 0.0);
    assert_eq!(ui.rect_of("ov-0").expect("ov-0").y, ov_y - 40.0);
    assert_eq!(ui.rect_of("page-0").expect("page-0").y, page_y);
}

struct Shapes;

impl View for Shapes {
    fn render(&mut self, _: &mut Cx) -> Element {
        use g1_ui::{Color, DrawCommand, Shape};
        g1_ui::canvas_with(|size, _| {
            let clip = g1_ui::Rect::new(0.0, 0.0, size.width, size.height);
            let points: Vec<Point> = (0..40)
                .map(|i| {
                    let t = i as f32 / 39.0;
                    let y = 30.0 + 20.0 * (t * 12.0).sin();
                    Point::new(4.0 + t * (size.width - 8.0), y)
                })
                .collect();
            let mut shapes: Vec<Shape> = points
                .windows(2)
                .map(|p| Shape::Slice {
                    x: (p[0].x, p[1].x),
                    top: (p[0].y, p[1].y),
                    bottom: (30.0, 30.0),
                    fade: (10.0, 50.0, 0.2),
                })
                .collect();
            shapes.extend(Shape::polyline(&points, 2.0));
            for i in 0..3 {
                let start = i as f32 * 1.7;
                shapes.push(Shape::Sector {
                    center: Point::new(40.0, 90.0),
                    inner: if i == 0 { 0.0 } else { 14.0 },
                    outer: 28.0,
                    start,
                    end: start + 1.7,
                    gap: 2.0,
                    corner_radius: 3.0,
                });
            }
            shapes.push(Shape::disc(Point::new(100.3, 90.7), 5.0));
            shapes.push(Shape::Fan {
                apex: Point::new(130.0, 80.0),
                from: Point::new(160.0, 90.0),
                to: Point::new(135.0, 110.0),
            });
            let color = Color::rgba(0.3, 0.7, 1.0, 0.6);
            shapes
                .into_iter()
                .map(|shape| DrawCommand::Shape { shape, color, clip })
                .collect()
        })
        .full_size()
    }
}

#[test]
#[allow(clippy::print_stderr)]
fn shapes_look_the_same_on_the_gpu_and_the_cpu() {
    let mut gpu = match g1_ui::ImageRenderer::new() {
        Ok(renderer) => renderer,
        Err(error) => {
            eprintln!("skipped: {error}");
            return;
        }
    };
    gpu.background = g1_ui::Color::BLACK;
    for scale in [1.0, 1.37, 2.0] {
        let mut ui = Ui::new(Theme::dark());
        let size = Size::new(180.0, 124.0);
        let expected = gpu
            .render(&mut ui, &mut Shapes, size, scale)
            .expect("renders");
        let mut list = ui.draw_list().clone();
        list.background = g1_ui::Color::BLACK;
        let actual =
            g1_ui::SoftwareRenderer::new().image(&list, expected.width(), expected.height());
        let worst = actual
            .pixels()
            .iter()
            .zip(expected.pixels())
            .map(|(a, b)| a.abs_diff(*b))
            .max();
        assert!(worst <= Some(3), "scale {scale}: {worst:?}");
        assert!(actual.pixels().iter().any(|&p| p > 100 && p < 255));
    }
}
