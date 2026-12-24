//! A viewer for HTML and Markdown: the file given as an argument, or a built-in page, in its own look or the app's.

#![allow(clippy::print_stderr)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use g1::doc::{Document, DocumentView, Look};
use g1::ui::{
    Action, AppOptions, Cx, Element, InputEvent, Theme, View, WindowOptions, column, divider,
    label, row, run, spacer, switch,
};

const BIGGER: Action = Action::new(1);
const SMALLER: Action = Action::new(2);
const RESET: Action = Action::new(3);

/// The zoom goes from one of these to the next, so it always comes back to exactly 1.
const ZOOMS: [f32; 15] = [
    0.3, 0.5, 0.67, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0,
];

struct App {
    page: DocumentView,
    /// The folder of the page, which its links are relative to.
    folder: PathBuf,
    reader: bool,
    dark: bool,
    status: String,
    /// Wheel travel with Ctrl held that has not made a whole step.
    wheel: f32,
}

impl App {
    fn new(document: Document, folder: PathBuf) -> App {
        App {
            status: describe(&document),
            page: DocumentView::new(document),
            folder,
            reader: false,
            dark: false,
            wheel: 0.0,
        }
    }

    fn zoom_by(&mut self, steps: isize) {
        let zoom = self.page.zoom;
        let at = ZOOMS.iter().position(|&z| z >= zoom).unwrap_or(0);
        let to = at.saturating_add_signed(steps).min(ZOOMS.len() - 1);
        self.page.zoom = ZOOMS[to];
    }

    /// One step for each notch of the wheel turned with Ctrl held.
    fn zoom_with_wheel(&mut self, cx: &Cx) {
        if !cx.modifiers().ctrl {
            self.wheel = 0.0;
            return;
        }
        for event in cx.events() {
            if let InputEvent::Scroll { y, .. } = event {
                self.wheel += y;
            }
        }
        let steps = self.wheel.trunc();
        self.wheel -= steps;
        self.zoom_by(steps as isize);
    }

    /// Opens a link to a page next to this one; other addresses are only shown.
    fn follow(&mut self, link: &str) {
        let name = link.split(['#', '?']).next().unwrap_or(link);
        let path = self.folder.join(name);
        let is_page = path.extension().is_some_and(|e| {
            ["html", "htm", "md"]
                .iter()
                .any(|page| e.eq_ignore_ascii_case(page))
        });
        if link.contains(':') || !is_page {
            self.status = format!("Clicked {link}");
            return;
        }
        match Document::open(&path) {
            Ok(document) => {
                self.status = describe(&document);
                self.page.set_document(document);
                self.folder = folder_of(&path);
                if let Some((_, place)) = link.split_once('#') {
                    self.page.scroll_to(place);
                }
            }
            Err(error) => self.status = error.to_string(),
        }
    }
}

impl View for App {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.zoom_with_wheel(cx);
        let reader = switch("Reader look", &mut self.reader);
        let dark = switch("Dark", &mut self.dark);
        self.page.look = if self.reader {
            Look::Reader
        } else {
            Look::Page
        };
        cx.set_theme(if self.dark {
            Theme::dark()
        } else {
            Theme::light()
        });
        let t = cx.theme();
        let page = self.page.view(cx, "page");
        if let Some(link) = self.page.take_link() {
            self.follow(&link);
            cx.request_redraw();
        }
        let title = self.page.document().title();
        cx.set_window_title(if title.is_empty() { "Document" } else { title });
        let status = self.page.hovered_link().unwrap_or(&self.status);
        column()
            .full_size()
            .background(t.background)
            .shortcut("Ctrl+=", BIGGER)
            .shortcut("Ctrl+-", SMALLER)
            .shortcut("Ctrl+0", RESET)
            .children([
                row()
                    .padding_xy(12.0, 8.0)
                    .gap(20.0)
                    .align_center()
                    .children([
                        reader,
                        dark,
                        spacer(),
                        label(format!("{:.0}%", self.page.zoom * 100.0)),
                    ]),
                divider(),
                page,
                divider(),
                row().padding_xy(12.0, 5.0).child(
                    label(status)
                        .text_size(12.0)
                        .text_color(t.text_muted)
                        .truncate(),
                ),
            ])
    }

    fn on_action(&mut self, action: Action, _cx: &mut Cx) {
        match action {
            BIGGER => self.zoom_by(1),
            SMALLER => self.zoom_by(-1),
            _ => self.page.zoom = 1.0,
        }
    }
}

fn describe(document: &Document) -> String {
    match document.missing() {
        [] => "Ready".into(),
        [one] => format!("Not shown: {}", one.url),
        [first, rest @ ..] => format!("Not shown: {} and {} more", first.url, rest.len()),
    }
}

fn folder_of(path: &Path) -> PathBuf {
    path.parent().unwrap_or(Path::new("")).to_owned()
}

fn main() -> ExitCode {
    let mut view = match std::env::args_os().nth(1).map(PathBuf::from) {
        None => App::new(Document::html(include_str!("page.html")), PathBuf::new()),
        Some(path) => match Document::open(&path) {
            Ok(document) => App::new(document, folder_of(&path)),
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                return ExitCode::FAILURE;
            }
        },
    };
    let options = AppOptions {
        window: WindowOptions {
            title: "Document".into(),
            size: (1000, 760),
            ..WindowOptions::default()
        },
        theme: Theme::light(),
        ..AppOptions::default()
    };
    match run(&mut view, options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
