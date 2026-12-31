//! The emulator and the widget against the real libghostty-vt. Without the library the tests say
//! so and pass; set `G1_GHOSTTY_VT` to its path to run them where it isn't installed.

#![allow(clippy::print_stderr)]

use g1_terminal::{
    Cell, Colors, Emulator, EmulatorOptions, Error, MouseAction, MouseEvent, Rgb, Selection, Width,
};
use g1_ui::{Key, Modifiers};

fn emulator(columns: u16, rows: u16) -> Option<Emulator> {
    match Emulator::new(columns, rows, EmulatorOptions::default()) {
        Ok(emulator) => Some(emulator),
        Err(Error::Library { message }) => {
            eprintln!("skipped: {message}");
            None
        }
        Err(error) => panic!("{error}"),
    }
}

fn cell(e: &mut Emulator, column: usize, row: u16) -> Cell {
    e.screen().expect("screen").row(row)[column].clone()
}

#[test]
fn text_attributes_colors_and_wide_characters_reach_the_screen() {
    let Some(mut e) = emulator(20, 4) else { return };
    e.write(b"\x1b[1;3;4;9;31mA\x1b[0m\x1b[48;2;1;2;3mB\x1b[0m\r\n");
    e.write("世e\u{301}".as_bytes());
    let screen = e.screen().expect("screen");
    assert_eq!((screen.columns, screen.rows), (20, 4));
    assert_eq!(screen.line(0), "AB");
    assert_eq!(screen.line(1), "世e\u{301}");
    let a = cell(&mut e, 0, 0);
    assert!(a.bold && a.italic && a.underline && a.strikethrough && !a.inverse);
    assert_eq!(
        a.foreground,
        Some(EmulatorOptions::default().colors.ansi[1])
    );
    assert_eq!(a.background, None);
    assert_eq!(cell(&mut e, 1, 0).background, Some(Rgb::hex(0x010203)));
    assert_eq!(cell(&mut e, 0, 1).width, Width::Two);
    assert_eq!(cell(&mut e, 1, 1).width, Width::Covered);
    let cursor = screen.cursor.expect("cursor");
    assert_eq!((cursor.column, cursor.row), (3, 1));
}

#[test]
fn new_colors_reach_what_is_on_the_screen_and_programs_that_asked() {
    let Some(mut e) = emulator(20, 4) else { return };
    e.write(b"\x1b[31mA\x1b[0m\x1b[38;2;1;2;3mB");
    let mut light = Colors {
        foreground: Rgb::hex(0x202020),
        background: Rgb::hex(0xf0f0f0),
        ..Colors::default()
    };
    light.ansi[1] = Rgb::hex(0xaa0011);
    e.set_colors(&light).expect("colors");
    let screen = e.screen().expect("screen");
    assert_eq!(
        (screen.foreground, screen.background),
        (light.foreground, light.background)
    );
    assert_eq!(cell(&mut e, 0, 0).foreground, Some(light.ansi[1]));
    assert_eq!(cell(&mut e, 1, 0).foreground, Some(Rgb::hex(0x010203)));
    assert!(e.color_scheme(&light).is_empty());
    e.write(b"\x1b[?2031h");
    assert_eq!(e.color_scheme(&light), b"\x1b[?997;2n");
    assert_eq!(e.color_scheme(&Colors::default()), b"\x1b[?997;1n");
}

#[test]
fn queries_get_replies_and_titles_bells_and_clipboard_writes_are_kept() {
    let Some(mut e) = emulator(20, 4) else { return };
    e.write(b"ab\x1b[6n");
    assert_eq!(e.take_replies(), b"\x1b[1;3R");
    e.write(b"\x1b]11;?\x07");
    let reply = String::from_utf8(e.take_replies()).expect("utf-8");
    assert!(reply.contains("rgb:1616/1616/1616"), "{reply:?}");
    e.write(b"\x1b]2;hello\x07\x07\x1b]52;c;aGk=\x07");
    assert_eq!(e.title(), "hello");
    assert!(e.take_bell() && !e.take_bell());
    assert_eq!(e.take_clipboard().as_deref(), Some("hi"));
}

#[test]
fn keys_follow_the_modes_the_program_sets() {
    let Some(mut e) = emulator(20, 4) else { return };
    let none = Modifiers::default();
    let ctrl = Modifiers { ctrl: true, ..none };
    let alt = Modifiers { alt: true, ..none };
    let shift = Modifiers {
        shift: true,
        ..none
    };
    let key = |e: &mut Emulator, key, mods, text| e.key(Some(key), mods, text, false);
    assert_eq!(key(&mut e, Key::A, none, Some("a")), b"a");
    assert_eq!(key(&mut e, Key::A, shift, Some("A")), b"A");
    assert_eq!(key(&mut e, Key::Num1, shift, Some("!")), b"!");
    assert_eq!(key(&mut e, Key::Space, none, Some(" ")), b" ");
    assert_eq!(key(&mut e, Key::C, ctrl, None), b"\x03");
    assert_eq!(key(&mut e, Key::D, ctrl, None), b"\x04");
    // Ghostty keeps Ctrl+[ apart from Escape.
    assert_eq!(key(&mut e, Key::LeftBracket, ctrl, None), b"\x1b[91;5u");
    assert_eq!(key(&mut e, Key::B, alt, Some("b")), b"\x1bb");
    assert_eq!(key(&mut e, Key::Enter, none, None), b"\r");
    assert_eq!(key(&mut e, Key::Backspace, none, None), b"\x7f");
    assert_eq!(key(&mut e, Key::Tab, shift, None), b"\x1b[Z");
    assert_eq!(key(&mut e, Key::Escape, none, None), b"\x1b");
    assert_eq!(key(&mut e, Key::Up, none, None), b"\x1b[A");
    assert_eq!(key(&mut e, Key::Delete, none, None), b"\x1b[3~");
    assert_eq!(key(&mut e, Key::F5, none, None), b"\x1b[15~");
    assert_eq!(key(&mut e, Key::PageDown, none, None), b"\x1b[6~");
    e.write(b"\x1b[?1h");
    assert_eq!(key(&mut e, Key::Up, none, None), b"\x1bOA");
    // The Kitty protocol, which agent programs turn on, tells Shift+Enter from Enter.
    e.write(b"\x1b[>1u");
    assert_eq!(key(&mut e, Key::Enter, shift, None), b"\x1b[13;2u");
    assert_eq!(key(&mut e, Key::A, none, Some("a")), b"a");
}

#[test]
fn pastes_are_bracketed_on_request_and_cannot_smuggle_controls() {
    let Some(mut e) = emulator(20, 4) else { return };
    assert_eq!(e.paste("a\r\nb\x1b[201~"), b"a\rb [201~");
    e.write(b"\x1b[?2004h");
    assert_eq!(e.paste("a\nb"), b"\x1b[200~a\nb\x1b[201~");
    assert_eq!(e.focus(true), b"");
    e.write(b"\x1b[?1004h");
    assert_eq!(e.focus(true), b"\x1b[I");
}

#[test]
fn the_mouse_is_reported_once_asked_for() {
    let Some(mut e) = emulator(20, 4) else { return };
    let press = MouseEvent {
        action: MouseAction::Press,
        button: 1,
        x: 17.0,
        y: 20.0,
        modifiers: Modifiers::default(),
        pressed: true,
    };
    assert!(!e.wants_mouse());
    assert_eq!(e.mouse(press), b"");
    e.write(b"\x1b[?1000h\x1b[?1006h");
    assert!(e.wants_mouse());
    assert_eq!(e.mouse(press), b"\x1b[<0;3;2M");
    let wheel = MouseEvent { button: 4, ..press };
    assert_eq!(e.mouse(wheel), b"\x1b[<64;3;2M");
}

#[test]
fn selections_cover_cells_words_and_wrapped_lines() {
    let Some(mut e) = emulator(10, 3) else { return };
    e.write(b"one two three");
    e.select(Selection::Word, 5, 0);
    assert_eq!(e.selection_text().as_deref(), Some("two"));
    assert!(cell(&mut e, 4, 0).selected && !cell(&mut e, 3, 0).selected);
    let anchor = e.screen_cell(4, 0);
    e.select(Selection::Range { anchor }, 2, 1);
    assert_eq!(e.selection_text().as_deref(), Some("two three"));
    e.select(Selection::Line, 0, 1);
    assert_eq!(e.selection_text().as_deref(), Some("one two three"));
    e.clear_selection();
    assert_eq!(e.selection_text(), None);
    e.select_all();
    assert!(e.selection_text().expect("all").starts_with("one two"));
}

/// Brings `kept` up to date and checks it against a screen read in full.
fn updated(e: &mut Emulator, kept: &mut g1_terminal::Screen, what: &str) -> bool {
    let changed = e.update(kept).expect("update");
    assert_eq!(*kept, e.screen().expect("screen"), "after {what}");
    assert!(
        !e.update(kept).expect("update"),
        "{what} changes nothing twice"
    );
    changed
}

#[test]
fn an_updated_screen_is_the_whole_screen_after_anything_that_changes_it() {
    let Some(mut e) = emulator(20, 6) else { return };
    let mut kept = g1_terminal::Screen::default();
    assert!(updated(&mut e, &mut kept, "nothing"));
    e.write(b"one\r\ntwo wide \xe4\xb8\x96\r\n\x1b[31mthree\x1b[0m");
    assert!(updated(&mut e, &mut kept, "text"));
    assert_eq!(kept.line(1), "two wide 世");
    e.write(b"\x1b[1;1Hx");
    assert!(updated(&mut e, &mut kept, "one changed row"));
    assert_eq!(kept.line(0), "xne");
    e.write(b"\x1b[4;4H");
    assert!(updated(&mut e, &mut kept, "a cursor that moved"));
    e.write(b"\x1b[?25l");
    assert!(updated(&mut e, &mut kept, "a hidden cursor"));
    // Read in between by someone else, which must not hide the change from the kept screen.
    e.write(b"\x1b[2;1Hseen");
    e.screen().expect("screen");
    assert!(updated(&mut e, &mut kept, "a read in between"));
    assert_eq!(kept.line(1), "seenwide 世");
    e.select(Selection::Word, 1, 0);
    assert!(updated(&mut e, &mut kept, "a selection"));
    assert!(kept.row(0)[0].selected);
    e.write(b"\x1b[3;1Hmore");
    assert!(updated(&mut e, &mut kept, "text beside a selection"));
    e.clear_selection();
    assert!(updated(&mut e, &mut kept, "no selection"));
    e.select_all();
    assert!(updated(&mut e, &mut kept, "everything selected"));
    e.write(b"\x1b[2J");
    assert!(updated(&mut e, &mut kept, "an erased screen"));
    e.clear_selection();
    updated(&mut e, &mut kept, "no selection again");
    for line in 0..30 {
        e.write(format!("line {line}\r\n").as_bytes());
    }
    assert!(updated(&mut e, &mut kept, "output that scrolls"));
    e.scroll(-5);
    assert!(updated(&mut e, &mut kept, "scrolling back"));
    e.write(b"while scrolled back\r\n");
    updated(&mut e, &mut kept, "output while scrolled back");
    e.scroll_to_bottom();
    assert!(updated(&mut e, &mut kept, "scrolling to the end"));
    e.resize(12, 4, (8, 16)).expect("resize");
    assert!(updated(&mut e, &mut kept, "a resize"));
    assert_eq!((kept.columns, kept.rows), (12, 4));
    let light = Colors {
        background: Rgb::hex(0xf0f0f0),
        ..Colors::default()
    };
    e.set_colors(&light).expect("colors");
    assert!(updated(&mut e, &mut kept, "new colors"));
    e.write(b"\x1b[?1049h\x1b[2J\x1b[Halternate");
    assert!(updated(&mut e, &mut kept, "the alternate screen"));
    e.write(b"\x1b[?1049l");
    assert!(updated(&mut e, &mut kept, "the main screen again"));
    e.write(b"\x1b[7mreverse\x1b[0m \x1b[?5h");
    assert!(updated(&mut e, &mut kept, "reversed colors"));
    // A screen of another emulator's size is read in full.
    let mut other = g1_terminal::Screen::default();
    assert!(updated(&mut e, &mut other, "a new screen"));
}

#[test]
fn scrollback_scrolls_and_the_view_resizes() {
    let Some(mut e) = emulator(10, 3) else { return };
    for i in 0..20 {
        e.write(format!("line {i}\r\n").as_bytes());
    }
    assert_eq!(e.screen().expect("screen").line(0), "line 18");
    e.scroll(-5);
    let screen = e.screen().expect("screen");
    assert_eq!(screen.line(0), "line 13");
    assert!(screen.cursor.is_none());
    assert_eq!(
        screen.scrollbar.offset + screen.scrollbar.visible,
        screen.scrollbar.total - 5
    );
    e.scroll_to_bottom();
    assert_eq!(e.screen().expect("screen").line(1), "line 19");
    e.resize(30, 6, (8, 16)).expect("resize");
    assert_eq!(e.screen().expect("screen").cells.len(), 180);
}

#[cfg(unix)]
mod widget {
    use std::process::Command;
    use std::time::{Duration, Instant};

    use g1_terminal::{Terminal, TerminalOptions};
    use g1_ui::{Cx, DrawCommand, Element, InputEvent, Key, Size, Theme, Ui, View};

    struct Shell(Terminal);

    impl View for Shell {
        fn render(&mut self, cx: &mut Cx) -> Element {
            g1_ui::column().child(self.0.view(cx, "shell"))
        }
    }

    fn frame_until(ui: &mut Ui, view: &mut Shell, done: impl Fn(&mut Terminal) -> bool) {
        let start = Instant::now();
        while !done(&mut view.0) {
            let seen = view.0.screen().expect("screen");
            let lines: Vec<String> = (0..seen.rows).map(|r| seen.line(r)).collect();
            assert!(start.elapsed() < Duration::from_secs(10), "{lines:?}");
            std::thread::sleep(Duration::from_millis(5));
            ui.frame(view, Size::new(640.0, 320.0), 1.0, 0.01);
        }
    }

    fn shows(terminal: &mut Terminal, text: &str) -> bool {
        let screen = terminal.screen().expect("screen");
        (0..screen.rows).any(|r| screen.line(r).contains(text))
    }

    #[test]
    fn the_wheel_scrolls_back_unless_ctrl_is_held() {
        let mut command = Command::new("sh");
        command.args(["-c", "seq 100; sleep 30"]);
        let Ok(terminal) = Terminal::spawn(command, TerminalOptions::default()) else {
            eprintln!("skipped: no libghostty-vt");
            return;
        };
        let mut view = Shell(terminal);
        let mut ui = Ui::new(Theme::dark());
        let size = Size::new(640.0, 320.0);
        ui.frame(&mut view, size, 1.0, 0.0);
        frame_until(&mut ui, &mut view, |t| shows(t, "100"));
        // Sizes the terminal to the view, if the output came before a frame did.
        ui.frame(&mut view, size, 1.0, 0.0);
        let offset = |view: &Shell| view.0.screen().expect("screen").scrollbar.offset;
        let bottom = offset(&view);
        ui.push_event(InputEvent::MouseMoved(g1_ui::Point::new(100.0, 100.0)));
        ui.push_event(InputEvent::KeyDown {
            key: Key::Ctrl,
            repeat: false,
        });
        ui.push_event(InputEvent::Scroll { x: 0.0, y: 1.0 });
        ui.frame(&mut view, size, 1.0, 0.0);
        assert_eq!(offset(&view), bottom);
        ui.push_event(InputEvent::KeyUp(Key::Ctrl));
        ui.push_event(InputEvent::Scroll { x: 0.0, y: 1.0 });
        ui.frame(&mut view, size, 1.0, 0.0);
        assert_eq!(offset(&view), bottom - 3);
        view.0.paste("shown");
        assert_eq!(offset(&view), bottom);
    }

    #[test]
    fn a_program_is_sized_to_the_view_typed_into_and_drawn() {
        let mut command = Command::new("sh");
        command.args([
            "-c",
            "read line; echo \"got $line $TERM\"; stty size; exit 4",
        ]);
        let Ok(terminal) = Terminal::spawn(command, TerminalOptions::default()) else {
            eprintln!("skipped: no libghostty-vt");
            return;
        };
        let mut view = Shell(terminal);
        let mut ui = Ui::new(Theme::dark());
        let size = Size::new(640.0, 320.0);
        ui.frame(&mut view, size, 1.0, 0.0);
        ui.frame(&mut view, size, 1.0, 0.0);
        let screen = view.0.screen().expect("screen");
        assert!(screen.columns > 40 && screen.rows > 10);
        let rows = screen.rows;
        let columns = screen.columns;
        // `q` as a key with its text, then a composed character without a key.
        ui.push_event(InputEvent::KeyDown {
            key: Key::Q,
            repeat: false,
        });
        ui.push_event(InputEvent::Text("q".into()));
        ui.push_event(InputEvent::KeyUp(Key::Q));
        ui.push_event(InputEvent::Text("é".into()));
        ui.push_event(InputEvent::KeyDown {
            key: Key::Enter,
            repeat: false,
        });
        let expected = format!("{rows} {columns}");
        frame_until(&mut ui, &mut view, |t| {
            shows(t, "got qé xterm-256color") && shows(t, &expected)
        });
        frame_until(&mut ui, &mut view, |t| t.exit_status().is_some());
        assert_eq!(view.0.exit_status().and_then(|s| s.code()), Some(4));
        ui.frame(&mut view, size, 1.0, 0.0);
        let glyphs = ui
            .draw_list()
            .commands
            .iter()
            .filter(|c| matches!(c, DrawCommand::Glyph { .. }))
            .count();
        assert!(glyphs > 20, "{glyphs}");
    }
}
