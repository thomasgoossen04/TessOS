//! `DocumentView` as a program uses it: frames and input through `g1_ui::Ui`, without a window.
//! Pages use boxes of known sizes, so the tests don't depend on the installed fonts.

use g1_doc::{Document, DocumentView, Look};
use g1_ui::{
    Color, Cursor, Cx, DrawCommand, Element, InputEvent, Key, MouseButton, Point, Size,
    SoftwareRenderer, Theme, Ui, View, column,
};

const PAGE: Size = Size::new(400.0, 300.0);

struct App(DocumentView);

impl View for App {
    fn render(&mut self, cx: &mut Cx) -> Element {
        column().full_size().child(self.0.view(cx, "page"))
    }
}

struct Window {
    ui: Ui,
    app: App,
    size: Size,
}

impl Window {
    fn new(html: &str) -> Window {
        let page = format!("<!DOCTYPE html><style>body {{ margin: 0 }}</style>{html}");
        let mut window = Window {
            ui: Ui::new(Theme::light()),
            app: App(DocumentView::new(Document::html(&page))),
            size: PAGE,
        };
        window.frame();
        window.frame();
        window
    }

    fn view(&mut self) -> &mut DocumentView {
        &mut self.app.0
    }

    fn frame(&mut self) {
        self.ui.frame(&mut self.app, self.size, 1.0, 0.016);
    }

    fn send(&mut self, event: InputEvent) {
        self.ui.push_event(event);
        self.frame();
        self.frame();
    }

    fn move_to(&mut self, x: f32, y: f32) {
        self.send(InputEvent::MouseMoved(Point::new(x, y)));
    }

    fn button(&mut self, down: bool) {
        let button = MouseButton::Left;
        self.send(if down {
            InputEvent::MouseDown(button)
        } else {
            InputEvent::MouseUp(button)
        });
    }

    fn click(&mut self, x: f32, y: f32) {
        self.move_to(x, y);
        self.button(true);
        self.button(false);
    }

    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.move_to(from.0, from.1);
        self.button(true);
        self.move_to(to.0, to.1);
        self.button(false);
    }

    fn key(&mut self, key: Key) {
        self.send(InputEvent::KeyDown { key, repeat: false });
        self.send(InputEvent::KeyUp(key));
    }

    fn with_ctrl(&mut self, key: Key) {
        let ctrl = Key::Ctrl;
        self.send(InputEvent::KeyDown {
            key: ctrl,
            repeat: false,
        });
        self.key(key);
        self.send(InputEvent::KeyUp(ctrl));
    }

    fn scroll(&mut self, lines: f32) {
        self.send(InputEvent::Scroll { x: 0.0, y: -lines });
    }

    /// The color of the pixel at a point.
    fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        self.row(y)[x as usize]
    }

    fn row(&self, y: u32) -> Vec<[u8; 3]> {
        let (width, height) = (self.size.width as u32, self.size.height as u32);
        let image = SoftwareRenderer::new().image(self.ui.draw_list(), width, height);
        let start = (y * width * 4) as usize;
        let row = &image.pixels()[start..start + width as usize * 4];
        row.as_chunks::<4>()
            .0
            .iter()
            .map(|p| [p[0], p[1], p[2]])
            .collect()
    }
}

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WHITE: [u8; 3] = [255, 255, 255];

#[test]
fn a_page_keeps_its_colors_and_the_reader_uses_the_theme() {
    let page = "<div style='background:red;height:50px'></div>";
    let mut window = Window::new(page);
    assert_eq!(window.pixel(10, 10), RED);
    assert_eq!(window.pixel(10, 100), WHITE);
    window.view().look = Look::Reader;
    window.ui = Ui::new(Theme::dark());
    window.frame();
    window.frame();
    assert_ne!(window.pixel(100, 30), RED);
    assert_ne!(window.pixel(100, 100), WHITE);
}

#[test]
fn a_link_is_reported_when_it_is_clicked() {
    let mut window = Window::new(
        "<a href='https://example.org/a'><div style='height:40px;background:red'></div></a>\
         <div style='height:40px'></div>",
    );
    window.move_to(10.0, 60.0);
    assert_eq!(window.view().hovered_link(), None);
    assert_eq!(window.ui.cursor(), Cursor::Default);
    window.move_to(10.0, 20.0);
    assert_eq!(window.view().hovered_link(), Some("https://example.org/a"));
    assert_eq!(window.ui.cursor(), Cursor::Pointer);
    window.drag((10.0, 20.0), (10.0, 60.0));
    assert_eq!(window.view().take_link(), None);
    window.click(10.0, 20.0);
    let link = window.view().take_link();
    assert_eq!(link.as_deref(), Some("https://example.org/a"));
    assert_eq!(window.view().take_link(), None);
}

#[test]
fn a_second_click_right_after_the_first_is_followed_too() {
    let page = "<a href='x' style='font-size:30px;line-height:40px'>Word</a>";
    let mut window = Window::new(page);
    for _ in 0..2 {
        window.click(10.0, 20.0);
        assert_eq!(window.view().take_link().as_deref(), Some("x"));
    }
}

#[test]
fn scripts_in_links_are_not_reported() {
    let page = "<a href=' JavaScript:alert(1)'><div style='height:40px'></div></a>";
    let mut window = Window::new(page);
    window.click(10.0, 20.0);
    assert_eq!(window.ui.cursor(), Cursor::Pointer);
    assert_eq!(window.view().take_link(), None);
}

const LONG: &str = "<a href='#there'><div style='height:100px;background:white'></div></a>\
                    <div style='height:900px'></div>\
                    <div id=there style='height:50px;background:red'></div>\
                    <div style='height:950px;background:blue'></div>";

#[test]
fn a_link_within_the_page_scrolls_there() {
    let mut window = Window::new(LONG);
    window.click(10.0, 20.0);
    assert_eq!(window.view().take_link(), None);
    assert_eq!(window.pixel(10, 10), RED);
    assert_eq!(window.pixel(10, 60), BLUE);
    window.view().scroll_to("top");
    window.frame();
    assert_eq!(window.pixel(10, 10), WHITE);
}

#[test]
fn the_wheel_and_the_keys_scroll() {
    let mut window = Window::new(LONG);
    window.move_to(10.0, 150.0);
    window.scroll(25.0);
    assert_eq!(window.pixel(10, 10), RED);
    window.scroll(-100.0);
    assert_eq!(window.pixel(10, 10), WHITE);
    window.click(10.0, 150.0);
    window.key(Key::End);
    assert_eq!(window.pixel(10, 290), BLUE);
    window.key(Key::Home);
    assert_eq!(window.pixel(10, 290), WHITE);
}

#[test]
fn the_wheel_with_ctrl_is_left_to_the_program() {
    let mut window = Window::new(LONG);
    window.move_to(10.0, 150.0);
    window.send(InputEvent::KeyDown {
        key: Key::Ctrl,
        repeat: false,
    });
    window.scroll(25.0);
    assert_eq!(window.pixel(10, 10), WHITE);
}

#[test]
fn a_part_of_the_page_scrolls_on_its_own_first() {
    let mut window = Window::new(
        "<div style='height:100px;overflow:auto'><div style='height:100px'></div>\
         <div style='height:80px;background:red'></div></div>\
         <div style='height:1000px;background:blue'></div>",
    );
    window.move_to(10.0, 50.0);
    window.scroll(2.0);
    assert_eq!(window.pixel(10, 60), RED);
    assert_eq!(window.pixel(10, 110), BLUE);
    assert_eq!(window.pixel(10, 10), WHITE);
    window.scroll(1.0);
    assert_eq!(window.pixel(10, 40), RED);
    assert_eq!(window.pixel(10, 70), BLUE);
}

#[test]
fn dragging_the_scroll_bar_moves_the_page() {
    let mut window = Window::new(LONG);
    window.drag((395.0, 10.0), (395.0, 299.0));
    assert_eq!(window.pixel(10, 290), BLUE);
    assert_eq!(window.view().selected_text(), "");
}

#[test]
fn the_scroll_bar_stays_at_the_edge() {
    let page = "<div style='height:5000px'></div>";
    let bar_at = |window: &Window| {
        let row = window.row(5).into_iter().enumerate();
        row.filter(|(_, color)| *color != WHITE)
            .map(|(x, _)| x)
            .collect::<Vec<_>>()
    };
    let mut window = Window::new(page);
    assert_eq!(bar_at(&window), (392..398).collect::<Vec<_>>());
    for zoom in [0.5, 2.0, 1.0] {
        window.view().zoom = zoom;
        window.frame();
        assert_eq!(bar_at(&window), (392..398).collect::<Vec<_>>(), "{zoom}");
    }
    window.size = Size::new(600.0, 200.0);
    window.frame();
    window.frame();
    assert_eq!(bar_at(&window), (592..598).collect::<Vec<_>>());
}

#[test]
fn another_height_moves_what_is_fixed_to_the_bottom() {
    let mut window = Window::new(
        "<div style='position:fixed;left:0;bottom:0;width:50px;height:20px;background:red'></div>",
    );
    assert_eq!(window.pixel(10, 290), RED);
    window.size.height = 200.0;
    window.frame();
    window.frame();
    assert_eq!(window.pixel(10, 190), RED);
}

#[test]
fn text_is_selected_and_copied() {
    let line = "position:absolute;left:0;font-size:20px;line-height:30px";
    let page =
        format!("<p style='{line};top:0'>First line</p><p style='{line};top:60px'>Second one</p>");
    let mut window = Window::new(&page);
    window.drag((0.0, 15.0), (390.0, 75.0));
    assert_eq!(window.view().selected_text(), "First line\nSecond one");
    window.with_ctrl(Key::C);
    let copied = window.ui.take_clipboard();
    assert_eq!(copied.as_deref(), Some("First line\nSecond one"));
    window.click(390.0, 200.0);
    assert_eq!(window.view().selected_text(), "");
    window.click(5.0, 15.0);
    window.click(5.0, 15.0);
    assert_eq!(window.view().selected_text(), "First");
    window.with_ctrl(Key::A);
    assert_eq!(window.view().selected_text(), "First line\nSecond one");
}

#[test]
fn details_open_and_close() {
    let mut window = Window::new(
        "<details><summary style='height:40px'>More</summary>\
         <div style='height:40px;background:red'></div></details>",
    );
    assert_eq!(window.pixel(10, 60), WHITE);
    window.click(10.0, 20.0);
    assert_eq!(window.pixel(10, 60), RED);
    window.click(10.0, 20.0);
    assert_eq!(window.pixel(10, 60), WHITE);
}

#[test]
fn the_width_picks_the_media_rules() {
    let mut window = Window::new(
        "<style>div { height: 50px; background: red }
         @media (min-width: 500px) { div { background: blue } }</style><div></div>",
    );
    assert_eq!(window.pixel(10, 10), RED);
    window.size.width = 600.0;
    window.frame();
    window.frame();
    window.frame();
    assert_eq!(window.pixel(10, 10), BLUE);
    window.view().zoom = 2.0;
    window.frame();
    assert_eq!(window.pixel(10, 90), RED);
}

#[test]
fn another_width_keeps_the_reading_position() {
    let line = "<p style='margin:0;font-size:20px;line-height:20px'>word word word word word \
                word word word word word word word word word word word word word word</p>";
    let marked = "<p style='margin:0;font-size:20px;line-height:20px'>\
                  <span style='color:red;background:red'>marked</span></p>";
    let page = line.repeat(30) + marked + &line.repeat(30);
    let mut window = Window::new(&page);
    window.move_to(100.0, 100.0);
    let mut turns = 0;
    while window.pixel(3, 2) != RED {
        window.scroll(0.25);
        turns += 1;
        assert!(turns < 2000, "the marked line never came up");
    }
    window.size.width = 250.0;
    window.frame();
    window.frame();
    window.frame();
    assert_eq!(window.pixel(3, 3), RED);
}

#[test]
fn a_changed_document_keeps_the_reading_position() {
    let mut window = Window::new(LONG);
    window.move_to(10.0, 150.0);
    window.scroll(25.0);
    assert_eq!(window.pixel(10, 10), RED);
    let changed = LONG.replace("red", "blue");
    let page = format!("<!DOCTYPE html><style>body {{ margin: 0 }}</style>{changed}");
    window.view().update_document(Document::html(&page));
    window.frame();
    assert_eq!(window.pixel(10, 10), BLUE);
    window.view().update_document(Document::html("<p>short"));
    window.frame();
    assert_eq!(window.pixel(390, 290), WHITE);
    window.view().set_document(Document::html(&page));
    window.frame();
    assert_eq!(
        window.pixel(10, 10),
        WHITE,
        "another document starts at its top"
    );
}

#[test]
fn a_still_page_asks_for_no_frames() {
    let mut window = Window::new(LONG);
    window.frame();
    assert!(!window.ui.needs_frame());
}

#[test]
fn only_what_is_visible_is_drawn() {
    let mut window = Window::new(&"<p>Some text in a paragraph</p>".repeat(20_000));
    window.move_to(10.0, 100.0);
    window.scroll(5000.0);
    let commands = window.ui.draw_list().commands.len();
    assert!((50..2000).contains(&commands), "{commands} commands");
}

#[test]
fn rounded_corners_borders_and_gradients_are_drawn() {
    let window = Window::new(
        "<div style='height:60px;border-radius:30px;background:red'></div>\
         <div style='height:50px;border-left:10px solid blue;border-top:4px solid red'></div>\
         <div style='height:100px;background:linear-gradient(red, blue)'></div>",
    );
    assert_eq!(window.pixel(1, 1), WHITE);
    assert_eq!(window.pixel(200, 30), RED);
    assert_eq!(window.pixel(4, 90), BLUE);
    assert_eq!(window.pixel(200, 62), RED);
    let (top, bottom) = (window.pixel(200, 120), window.pixel(200, 210));
    assert!(top[0] > 230 && top[2] < 30, "{top:?}");
    assert!(bottom[2] > 230 && bottom[0] < 30, "{bottom:?}");
}

#[test]
fn an_image_is_shown() {
    let pixel =
        "data:image/gif;base64,R0lGODlhAQABAPAAAP8AAAAAACH5BAAAAAAALAAAAAABAAEAAAICRAEAOw==";
    let page = format!("<img src='{pixel}' width=50 height=50 style='display:block'>");
    let window = Window::new(&page);
    assert_eq!(window.pixel(25, 25), RED);
    assert_eq!(window.pixel(60, 25), WHITE);
}

/// The main thread of a Windows program has the smallest stack of all: one megabyte.
#[test]
fn deep_nesting_fits_a_small_stack() {
    let show = || {
        for tag in ["div", "b", "table", "ul", "blockquote"] {
            for style in [
                "",
                "display:flex",
                "display:grid",
                "float:left",
                "display:inline-block",
            ] {
                let open = format!("<{tag} style='{style}'>");
                Window::new(&open.repeat(400));
            }
        }
        Window::new(&"<table><tr><td>".repeat(200));
        let svg = |content: &str| format!("<svg width=99 height=99>{content}");
        for open in [
            "<g>",
            "<g opacity=.5 clip-path='url(#c)' mask='url(#m)'>",
            "<svg viewBox='0 0 9 9'>",
            "<text><tspan>",
        ] {
            let ends = "<clipPath id=c><rect width=9 height=9 /></clipPath>\
                        <mask id=m><rect width=9 height=9 fill=white /></mask>";
            let deep = format!("{ends}{}<rect width=9 height=9 />", open.repeat(400));
            Window::new(&svg(&deep));
        }
        let chain: String = (0..400)
            .map(|i| format!("<g id=u{i} opacity=.9><use href='#u{}'/></g>", i + 1))
            .collect();
        Window::new(&svg(&chain));
    };
    let builder = std::thread::Builder::new().stack_size(1 << 20);
    let thread = builder.spawn(show).expect("a thread can be started");
    thread.join().expect("the page fits the stack");
}

#[test]
fn broken_pages_are_shown_without_panicking() {
    let source = include_str!("page.html");
    Window::new(source);
    let mut rng = g1_core::Rng::new(7);
    let marks = [
        "<", ">", "'", "\"", "{", "}", "(", ")", ";", "/", "-1", "e9", "%", "é", "\0",
    ];
    for _ in 0..150 {
        let mut text = source.to_owned();
        for _ in 0..12 {
            let mut at = rng.range(0..text.len());
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            let mut end = (at + rng.range(0..40)).min(text.len());
            while !text.is_char_boundary(end) {
                end += 1;
            }
            let mark = marks[rng.range(0..marks.len())];
            text.replace_range(at..end, mark);
        }
        Window::new(&text);
    }
}

#[test]
fn text_takes_the_page_color() {
    let window = Window::new("<p style='color:#123456'>x</p>");
    let commands = &window.ui.draw_list().commands;
    let color = commands.iter().find_map(|c| match c {
        DrawCommand::Glyph { color, .. } => Some(*color),
        _ => None,
    });
    assert_eq!(color, Some(Color::hex(0x123456)));
}

const RED_GIF: &str =
    "data:image/gif;base64,R0lGODlhAQABAPAAAP8AAAAAACH5BAAAAAAALAAAAAABAAEAAAICRAEAOw==";

/// A picture whose left half is red and right half blue, 20 by 10.
const HALVES: &str = "data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='20' \
    height='10'><rect width='10' height='10' fill='red'/><rect x='10' width='10' height='10' \
    fill='blue'/></svg>";

#[test]
fn drawings_in_the_page_are_shown() {
    let window = Window::new(
        "<style>.b{fill:blue}</style>\
         <svg width=40 height=40 style='display:block'><rect width=20 height=40 fill=red />\
         <g class=b><rect x=20 width=20 height=40 /></g></svg>\
         <svg viewBox='0 0 4 1' style='display:block;color:red'>\
         <rect width=4 height=1 fill=currentColor /></svg>",
    );
    let colors = [(10, 20), (30, 20), (50, 20), (390, 130), (390, 145)];
    let found = colors.map(|(x, y)| window.pixel(x, y));
    assert_eq!(found, [RED, BLUE, WHITE, RED, WHITE]);
}

#[test]
fn a_drawing_stays_sharp_when_zoomed() {
    let mut window = Window::new(&format!("<img src=\"{HALVES}\" style='display:block'>"));
    assert_eq!((window.pixel(9, 5), window.pixel(10, 5)), (RED, BLUE));
    window.view().zoom = 8.0;
    window.frame();
    window.frame();
    assert_eq!((window.pixel(79, 40), window.pixel(80, 40)), (RED, BLUE));
}

#[test]
fn background_images_are_placed_sized_and_repeated() {
    let show = |css: &str| {
        let style = format!("height:100px;background-image:url(\"{HALVES}\");{css}");
        Window::new(&format!(
            "<div style='{}'></div>",
            style.replace('\'', "&#39;")
        ))
    };
    let at = |window: &Window, places: [(u32, u32); 4]| places.map(|(x, y)| window.pixel(x, y));
    let window = show("");
    let places = [(5, 5), (15, 5), (385, 95), (395, 95)];
    assert_eq!(at(&window, places), [RED, BLUE, RED, BLUE]);
    let window = show("background-repeat:no-repeat;background-position:right 10px bottom");
    let places = [(375, 95), (385, 95), (395, 95), (375, 85)];
    assert_eq!(at(&window, places), [RED, BLUE, WHITE, WHITE]);
    let window = show("background-size:cover");
    let places = [(5, 5), (195, 95), (205, 5), (395, 95)];
    assert_eq!(at(&window, places), [RED, RED, BLUE, BLUE]);
    let window = show("background-size:contain;background-repeat:repeat-y");
    let places = [(95, 50), (105, 50), (195, 50), (205, 50)];
    assert_eq!(at(&window, places), [RED, BLUE, BLUE, WHITE]);
    let window =
        show("background-size:50% 20px;background-repeat:repeat-x;background-position:0 40px");
    let places = [(5, 50), (105, 50), (205, 50), (5, 65)];
    assert_eq!(at(&window, places), [RED, BLUE, RED, WHITE]);
}

#[test]
fn background_layers_are_cut_to_their_edges() {
    let window = Window::new(&format!(
        "<style>div{{height:60px;padding:20px;border:10px solid transparent;\
         background:url({RED_GIF}) content-box, linear-gradient(blue,blue) padding-box}}</style>\
         <div></div><p style='height:50px;margin:0;background:url(missing.png) red'>"
    ));
    let found = [(50, 60), (20, 60), (5, 60), (50, 130)].map(|(x, y)| window.pixel(x, y));
    assert_eq!(found, [RED, BLUE, WHITE, RED]);
}

#[test]
fn the_body_gives_its_background_to_the_page() {
    let page = format!("<style>body{{height:20px;background:url({RED_GIF})}}</style>");
    let mut window = Window::new(&page);
    assert_eq!(window.pixel(390, 290), RED);
    window.view().look = Look::Reader;
    window.frame();
    window.frame();
    assert_ne!(window.pixel(390, 290), RED);
}

#[test]
fn many_small_tiles_are_few_commands() {
    let window = Window::new(&format!(
        "<div style='height:300px;background:url({RED_GIF})'></div>"
    ));
    let commands = &window.ui.draw_list().commands;
    let images = commands
        .iter()
        .filter(|c| matches!(c, DrawCommand::Image { .. }));
    assert!(images.count() < 8);
    assert_eq!(window.pixel(399, 299), RED);
    let style = format!("height:300px;background:url(\"{HALVES}\")");
    let mut window = Window::new(&format!(
        "<div style='{}'></div>",
        style.replace('\'', "&#39;")
    ));
    window.view().zoom = 1.1;
    window.frame();
    window.frame();
    assert!(window.ui.draw_list().commands.len() < 20);
    assert_eq!((window.pixel(335, 5), window.pixel(346, 5)), (RED, BLUE));
}
