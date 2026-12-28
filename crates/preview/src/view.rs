//! The window: the file that shows, the files beside it, and zooming, moving and turning pages.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime};

use g1::doc::DocumentView;
use g1::ui::{
    Cursor, Cx, DrawCommand, Element, ElementId, FileDialog, FileDialogHandle, FileDialogKind,
    InputEvent, Key, MouseButton, Point, Rect, View, canvas, column, label, row,
};
use g1::uic::{
    Size, UiIcon, Variant, btn, code_view, current_theme, empty_state, muted, ornate, tooltip, tr,
    ui_icon_button,
};
use tess_preview::content::{Content, Preview, load, size_text};
use tess_preview::kind::Kind;
use tess_preview::model::Stage;
use tess_preview::picture::Frame;
use tess_preview::{decoded, in_order, linked};
use tess_ui::Appearance;

/// How often the file and the theme are looked at.
const FOLLOW: Duration = Duration::from_millis(500);
const STEP: f32 = 1.2;
const AREA: &str = "preview-area";

/// What tells that a file changed; none when it isn't there.
type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let info = std::fs::metadata(path).ok()?;
    Some((info.modified().ok()?, info.len()))
}

/// A picture that can be moved and magnified.
struct Picture {
    frames: Vec<Frame>,
    /// The frame that shows, and since when.
    at: usize,
    since: Instant,
    /// Pixels of the monitor for each of the picture; none fits it to the window.
    zoom: Option<f32>,
    /// How far its middle is from the middle of the window.
    off: Point,
    held: bool,
    mouse: Point,
    /// The lines it was scrolled past its end.
    past: f32,
}

enum Shown {
    Nothing,
    Picture(Picture),
    Document(Box<DocumentView>),
    Text(Vec<String>, &'static str),
    Model(Box<Stage>),
}

type Answer = (u64, Option<Kind>, Result<Preview, String>);

/// A button that opens the file in another app: its text and the program.
type Other = (&'static str, &'static str);

/// The other app for a file. Where this one is the default there is only Papers, which can search,
/// print and unlock a PDF.
fn other(path: &Path, kind: Option<Kind>) -> Option<Other> {
    let ask = |what: &str, about: &std::ffi::OsStr| {
        let mut command = Command::new("xdg-mime");
        let out = command.args(["query", what]).arg(about).output().ok()?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    let mime = ask("filetype", path.as_os_str()).unwrap_or_default();
    let default = ask("default", mime.as_ref()).unwrap_or_default();
    choose(&default, kind, Path::new("/usr/bin/papers").exists())
}

fn choose(default: &str, kind: Option<Kind>, has_papers: bool) -> Option<Other> {
    match (default, kind) {
        ("" | "tess-preview.desktop", Some(Kind::Pdf)) if has_papers => {
            Some(("Open in Papers", "papers"))
        }
        ("" | "tess-preview.desktop", _) => None,
        (_, Some(Kind::Video | Kind::Audio)) => Some(("Play", "xdg-open")),
        _ => Some(("Open", "xdg-open")),
    }
}

pub(crate) struct Viewer {
    files: Vec<PathBuf>,
    at: usize,
    page: usize,
    pages: usize,
    about: String,
    error: String,
    shown: Shown,
    kind: Option<Kind>,
    stamp: Stamp,
    looked: Instant,
    /// Counts what was asked for, so that an answer that comes too late is dropped.
    asked: u64,
    reading: Option<Receiver<Answer>>,
    /// What else opens the file, which is found out after it shows.
    other: Option<Other>,
    finding: Option<Receiver<Option<Other>>>,
    /// Whether what is read is the same page again, which stays where it is.
    again: bool,
    started: bool,
    look: Appearance,
    dialog: Option<FileDialogHandle>,
    title: String,
}

/// The files to go through, and which is first: those that were given, or all in the folder of a
/// single one that can be shown.
fn beside(given: &[PathBuf]) -> (Vec<PathBuf>, usize) {
    let given: Vec<PathBuf> = given
        .iter()
        .map(|path| std::path::absolute(path).unwrap_or_else(|_| path.clone()))
        .collect();
    let [one] = given.as_slice() else {
        return (given, 0);
    };
    let folder = one.parent().and_then(|folder| folder.read_dir().ok());
    let name = |path: &Path| {
        let name = path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    };
    let mut files: Vec<PathBuf> = folder
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let name = name(path);
            path == one || !name.starts_with('.') && Kind::of(&name).is_some() && path.is_file()
        })
        .collect();
    files.sort_by_cached_key(|path| in_order(&name(path)));
    match files.iter().position(|path| path == one) {
        Some(at) => (files, at),
        None => (given, 0),
    }
}

fn appearance() -> Appearance {
    if cfg!(test) {
        Appearance::default()
    } else {
        Appearance::load()
    }
}

/// Starts a program that goes on when this window closes.
fn start(program: &str, with: &[&std::ffi::OsStr]) {
    if let Ok(mut child) = Command::new(program).args(with).spawn() {
        std::thread::spawn(move || child.wait());
    }
}

impl Viewer {
    pub(crate) fn new(given: &[PathBuf]) -> Viewer {
        let (files, at) = beside(given);
        Viewer {
            files,
            at,
            page: 0,
            pages: 1,
            about: String::new(),
            error: String::new(),
            shown: Shown::Nothing,
            kind: None,
            stamp: None,
            looked: Instant::now(),
            asked: 0,
            reading: None,
            other: None,
            finding: None,
            again: false,
            started: false,
            look: appearance(),
            dialog: None,
            title: String::new(),
        }
    }

    fn path(&self) -> Option<&PathBuf> {
        self.files.get(self.at)
    }

    /// Reads the file on a thread; what shows stays until it is there.
    fn read(&mut self, cx: &Cx, again: bool) {
        let Some(path) = self.path().cloned() else {
            return;
        };
        self.asked += 1;
        self.again = again;
        self.stamp = stamp(&path);
        let (asked, page, waker) = (self.asked, self.page, cx.waker());
        let (send, receive) = channel();
        self.reading = Some(receive);
        let (found, finding) = channel();
        self.finding = Some(finding);
        std::thread::spawn(move || {
            let kind = Kind::read(&path);
            drop(send.send((asked, kind, load(&path, page))));
            waker.wake();
            found.send(other(&path, kind)).ok();
            waker.wake();
        });
    }

    fn take_answer(&mut self) {
        if let Some(other) = self.finding.as_ref().and_then(|f| f.try_recv().ok()) {
            self.other = other;
            self.finding = None;
        }
        let answer = self.reading.as_ref().and_then(|r| r.try_recv().ok());
        let Some((asked, kind, answer)) = answer else {
            return;
        };
        self.reading = None;
        if asked != self.asked {
            return;
        }
        self.kind = kind;
        let preview = match answer {
            Ok(preview) => preview,
            Err(error) => {
                self.error = error;
                self.about.clear();
                self.shown = Shown::Nothing;
                return;
            }
        };
        self.error.clear();
        self.about = preview.about;
        self.pages = preview.pages.max(1);
        let old = std::mem::replace(&mut self.shown, Shown::Nothing);
        let again = self.again;
        self.shown = match (preview.content, old) {
            (Content::Document(document, _), Shown::Document(mut view)) if again => {
                view.update_document(*document);
                Shown::Document(view)
            }
            (Content::Document(document, look), old) => {
                let mut view = DocumentView::new(*document);
                view.look = look;
                if let Shown::Document(old) = old {
                    view.zoom = old.zoom;
                }
                Shown::Document(Box::new(view))
            }
            (Content::Model(scene), Shown::Model(mut stage)) if again => {
                stage.set_scene(scene);
                Shown::Model(stage)
            }
            (Content::Model(scene), _) => {
                let mut stage = Stage::default();
                stage.set_scene(scene);
                Shown::Model(Box::new(stage))
            }
            (Content::Text { lines, language }, _) => Shown::Text(lines, language),
            (Content::Picture(frames), old) => {
                let (zoom, off) = match old {
                    Shown::Picture(old) if again => (old.zoom, old.off),
                    _ => (None, Point::default()),
                };
                Shown::Picture(Picture {
                    frames,
                    at: 0,
                    since: Instant::now(),
                    zoom,
                    off,
                    held: false,
                    mouse: Point::default(),
                    past: 0.0,
                })
            }
        };
    }

    fn go(&mut self, cx: &Cx, by: isize) {
        let count = self.files.len();
        if count > 1 {
            self.other = None;
            self.at = (self.at + count).wrapping_add_signed(by) % count;
            self.page = 0;
            self.pages = 1;
            self.read(cx, false);
        }
    }

    fn turn(&mut self, cx: &Cx, by: isize) {
        let to = self.page.checked_add_signed(by);
        if let Some(to) = to.filter(|to| *to < self.pages) {
            self.page = to;
            self.read(cx, false);
        }
    }

    fn open(&mut self, cx: &Cx, files: &[PathBuf]) {
        (self.files, self.at) = beside(files);
        self.other = None;
        (self.page, self.pages) = (0, 1);
        self.read(cx, false);
    }

    /// Magnifies by a factor, or fits it to the window again.
    fn zoom(&mut self, cx: &Cx, by: Option<f32>) {
        match (&mut self.shown, by) {
            (Shown::Picture(picture), None) => {
                (picture.zoom, picture.off) = (None, Point::default());
            }
            (Shown::Picture(picture), Some(by)) => {
                if let Some(area) = cx.rect_of(AREA) {
                    picture.magnify(by, Point::default(), area, cx.scale());
                }
            }
            (Shown::Document(view), Some(by)) => view.zoom = (view.zoom * by).clamp(0.2, 8.0),
            (Shown::Document(view), None) => view.zoom = 1.0,
            (Shown::Model(stage), Some(by)) => stage.approach(1.0 / by),
            (Shown::Model(stage), None) => stage.fit(),
            (Shown::Text(..) | Shown::Nothing, _) => {}
        }
    }

    fn keys(&mut self, cx: &mut Cx) {
        for press in cx.key_presses() {
            let ctrl = press.modifiers.ctrl;
            match press.key {
                Key::Escape => cx.close(),
                Key::W | Key::Q if ctrl => cx.close(),
                Key::O if ctrl => self.ask(cx),
                Key::Left if !ctrl && self.pages > 1 => self.turn(cx, -1),
                Key::Right if !ctrl && self.pages > 1 => self.turn(cx, 1),
                Key::Left => self.go(cx, -1),
                Key::Right => self.go(cx, 1),
                Key::Equal if ctrl => self.zoom(cx, Some(STEP)),
                Key::Minus if ctrl => self.zoom(cx, Some(1.0 / STEP)),
                Key::Num0 if ctrl => self.zoom(cx, None),
                _ => {}
            }
        }
        if cx.modifiers().ctrl && matches!(self.shown, Shown::Document(_)) {
            for event in cx.events() {
                if let InputEvent::Scroll { y, .. } = event {
                    self.zoom(cx, Some(STEP.powf(y)));
                }
            }
        }
    }

    fn ask(&mut self, cx: &mut Cx) {
        if self.dialog.is_none() {
            self.dialog = Some(cx.open_dialog(FileDialog {
                kind: FileDialogKind::OpenFiles,
                title: tr!("Open files"),
                ..FileDialog::default()
            }));
        }
    }

    /// Follows a link: into the book, to a file that can be shown, or in the browser.
    fn follow(&mut self, cx: &Cx, link: &str) {
        let lower = link.to_ascii_lowercase();
        if ["http://", "https://", "mailto:"]
            .iter()
            .any(|scheme| lower.starts_with(scheme))
        {
            start("xdg-open", &[link.as_ref()]);
            return;
        }
        let Some(path) = self.path().cloned() else {
            return;
        };
        if self.kind == Some(Kind::Book) {
            if let Some(page) = linked(&path, self.page, link) {
                self.page = page;
                self.read(cx, false);
            }
            return;
        }
        let name = decoded(link.split(['#', '?']).next().unwrap_or(link));
        if !name.is_empty() && !name.contains(':') {
            let to = path.with_file_name(name);
            if to.is_file() {
                self.open(cx, &[to]);
            }
        }
    }

    fn bar(&mut self, cx: &mut Cx) -> Element {
        let button = |id: &str, icon: UiIcon, about: &str| {
            let button = ui_icon_button(id, icon, Variant::Ghost, Size::Sm).id(ElementId::new(id));
            let clicked = button.clicked();
            let tip = tooltip(&format!("{id}-tip"), about, "", button).shrink(0.0);
            (tip, clicked)
        };
        let mut bar = row()
            .gap(6.0)
            .padding_xy(10.0, 6.0)
            .align_center()
            .shrink(0.0);
        if self.files.len() > 1 {
            let (back, goes_back) = button(
                "preview-back",
                UiIcon::ChevronLeft,
                &tr!("The file before this one"),
            );
            let (next, goes_on) =
                button("preview-next", UiIcon::ChevronRight, &tr!("The next file"));
            if goes_back || goes_on {
                self.go(cx, if goes_on { 1 } else { -1 });
            }
            bar = bar.child(back).child(next);
        }
        let Some(path) = self.path().cloned() else {
            return bar;
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut about = vec![
            self.kind
                .map_or_else(|| tr!("File"), Kind::translated_label),
        ];
        about.extend(self.stamp.map(|(_, size)| size_text(size)));
        about.extend(Some(self.about.clone()).filter(|about| !about.is_empty()));
        bar = bar.child(
            row()
                .gap(10.0)
                .grow(1.0)
                .min_width(0.0)
                .clip()
                .align_center()
                .child(label(name).nowrap())
                .child(muted(&about.join(" · ")).nowrap()),
        );
        if self.pages > 1 {
            let (back, goes_back) = button(
                "preview-page-back",
                UiIcon::ArrowLeft,
                &tr!("The page before this one"),
            );
            let (next, goes_on) = button(
                "preview-page-next",
                UiIcon::ArrowRight,
                &tr!("The next page"),
            );
            if goes_back || goes_on {
                self.turn(cx, if goes_on { 1 } else { -1 });
            }
            let place = tr!(
                "{page} of {pages}",
                page = self.page + 1,
                pages = self.pages
            );
            bar = bar.child(back).child(muted(&place).nowrap()).child(next);
        }
        if !matches!(self.shown, Shown::Text(..) | Shown::Nothing) {
            for (id, icon, about, by) in [
                (
                    "preview-out",
                    UiIcon::Minus,
                    tr!("Smaller"),
                    Some(1.0 / STEP),
                ),
                ("preview-in", UiIcon::Plus, tr!("Larger"), Some(STEP)),
                ("preview-fit", UiIcon::Maximize, tr!("Show all of it"), None),
            ] {
                let (element, clicked) = button(id, icon, &about);
                if clicked {
                    self.zoom(cx, by);
                    cx.request_redraw();
                }
                bar = bar.child(element);
            }
        }
        let (folder, shows) = button("preview-folder", UiIcon::Folder, &tr!("Show in Files"));
        if shows {
            start("tess-files", &["--select".as_ref(), path.as_os_str()]);
        }
        bar = bar.child(folder);
        let Some((text, program)) = self.other else {
            return bar;
        };
        let text = match text {
            "Open in Papers" => tr!("Open in Papers"),
            "Play" => tr!("Play"),
            "Open" => tr!("Open"),
            other => other.to_owned(),
        };
        let open = btn(&text, Variant::Outline, Size::Sm)
            .id("preview-open")
            .shrink(0.0);
        if open.clicked() {
            start(program, &[path.as_os_str()]);
        }
        bar.child(open)
    }

    fn middle(&mut self, cx: &mut Cx) -> Element {
        let around = || {
            column()
                .grow(1.0)
                .full_width()
                .padding(24.0)
                .justify_center()
        };
        if self.files.is_empty() {
            let open = btn(&tr!("Open files"), Variant::Primary, Size::Md).id("preview-ask");
            if open.clicked() {
                self.ask(cx);
            }
            return around().child(empty_state(
                &tr!("Nothing is open"),
                &tr!("Pictures, documents, 3D models, web pages, fonts, archives and more."),
                Some(open),
            ));
        }
        if !self.error.is_empty() {
            return around().child(empty_state(&tr!("Nothing to show"), &self.error, None));
        }
        match &mut self.shown {
            Shown::Nothing => around().child(row().justify_center().child(muted(&tr!("Reading…")))),
            Shown::Document(view) => view.view(cx, AREA),
            Shown::Model(stage) => stage.view(cx, AREA),
            Shown::Text(lines, language) => {
                let height = cx.rect_of(AREA).map_or(0.0, |area| area.height);
                if height == 0.0 {
                    cx.request_redraw();
                }
                let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
                // The bar above the lines takes some of it.
                let code = code_view("preview-text", language, &lines, (height - 34.0).max(20.0));
                column()
                    .id(AREA)
                    .grow(1.0)
                    .min_height(0.0)
                    .full_width()
                    .clip()
                    .child(code)
            }
            Shown::Picture(picture) => {
                let (element, turn) = picture.view(cx, self.pages > 1);
                if turn != 0 && self.reading.is_none() {
                    self.turn(cx, turn);
                }
                element
            }
        }
    }
}

impl Picture {
    /// The size of a pixel of the picture in the window.
    fn size_in(&self, area: Rect, scale: f32) -> f32 {
        let image = &self.frames[self.at].image;
        let (width, height) = (image.width() as f32, image.height() as f32);
        let whole = (area.width / width).min(area.height / height);
        self.zoom.map_or(whole.min(1.0 / scale), |z| z / scale)
    }

    /// Magnifies it around a place, given from the middle of the window.
    fn magnify(&mut self, by: f32, around: Point, area: Rect, scale: f32) {
        let old = self.size_in(area, scale);
        let new = (old * by * scale).clamp(0.02, 40.0);
        self.zoom = Some(new);
        let by = new / scale / old;
        self.off.x = around.x - (around.x - self.off.x) * by;
        self.off.y = around.y - (around.y - self.off.y) * by;
    }

    /// The picture, and the pages to turn when it was scrolled past an end.
    fn view(&mut self, cx: &mut Cx, has_pages: bool) -> (Element, isize) {
        let id = ElementId::new(AREA);
        let mut turn = 0;
        if self.frames.len() > 1 {
            while self.since.elapsed() >= self.frames[self.at].lasts {
                self.since += self.frames[self.at].lasts;
                self.at = (self.at + 1) % self.frames.len();
            }
            let left = self.frames[self.at]
                .lasts
                .saturating_sub(self.since.elapsed());
            cx.request_redraw_after(left);
        }
        let Some(area) = cx.rect_of(id).filter(|a| a.width > 0.0 && a.height > 0.0) else {
            cx.request_redraw();
            return (canvas(Vec::new()).id(id).grow(1.0).full_width(), 0);
        };
        let scale = cx.scale();
        let image = self.frames[self.at].image.clone();
        let sides = |size: f32| (image.width() as f32 * size, image.height() as f32 * size);
        for event in cx.events() {
            match event {
                InputEvent::MouseMoved(to) => {
                    if self.held {
                        self.off.x += to.x - self.mouse.x;
                        self.off.y += to.y - self.mouse.y;
                    }
                    self.mouse = to;
                }
                InputEvent::MouseDown(MouseButton::Left | MouseButton::Middle)
                    if cx.is_hovered(id) =>
                {
                    self.held = true;
                }
                InputEvent::MouseUp(_) => self.held = false,
                InputEvent::Scroll { y, .. } if cx.is_hovered(id) => {
                    if has_pages && !cx.modifiers().ctrl {
                        let room = (sides(self.size_in(area, scale)).1 - area.height).max(0.0);
                        let is_at_end = if y > 0.0 {
                            self.off.y >= room / 2.0 - 0.5
                        } else {
                            self.off.y <= 0.5 - room / 2.0
                        };
                        // A touchpad scrolls by small parts of a line.
                        self.past = if is_at_end { self.past + y } else { 0.0 };
                        if self.past.abs() >= 1.0 {
                            turn = if self.past > 0.0 { -1 } else { 1 };
                            self.past = 0.0;
                        }
                        self.off.y += y * 60.0;
                    } else {
                        let around = Point::new(
                            self.mouse.x - area.x - area.width / 2.0,
                            self.mouse.y - area.y - area.height / 2.0,
                        );
                        self.magnify(STEP.powf(y), around, area, scale);
                    }
                }
                _ => {}
            }
        }
        let (width, height) = sides(self.size_in(area, scale));
        // No side comes further in than the window's.
        let limit = |off: f32, size: f32, room: f32| {
            let most = ((size - room) / 2.0).max(0.0);
            off.clamp(-most, most)
        };
        self.off.x = limit(self.off.x, width, area.width);
        self.off.y = limit(self.off.y, height, area.height);
        let command = DrawCommand::Image {
            image,
            rect: Rect::new(
                (area.width - width) / 2.0 + self.off.x,
                (area.height - height) / 2.0 + self.off.y,
                width,
                height,
            ),
            clip: Rect::new(0.0, 0.0, area.width, area.height),
            corner_radius: 0.0,
            opacity: 1.0,
        };
        let can_move = width > area.width || height > area.height;
        let cursor = match (can_move, self.held) {
            (true, true) => Cursor::Grabbing,
            (true, false) => Cursor::Grab,
            _ => Cursor::Default,
        };
        let element = canvas(vec![command]).id(id).interactive().cursor(cursor);
        (element.grow(1.0).full_width(), turn)
    }
}

impl View for Viewer {
    fn render(&mut self, cx: &mut Cx) -> Element {
        if !self.started {
            self.started = true;
            self.read(cx, false);
        }
        self.take_answer();
        if self.looked.elapsed() >= FOLLOW {
            self.looked = Instant::now();
            self.look = appearance();
            let now = self.path().map(|path| stamp(path));
            if now.is_some_and(|now| now != self.stamp) && self.reading.is_none() {
                self.read(cx, true);
            }
        }
        cx.request_redraw_after(FOLLOW);
        tess_ui::use_theme(cx, self.look.theme());
        cx.set_blur_behind(self.look.see_through());
        if let Some(answer) = self.dialog.as_mut().and_then(FileDialogHandle::poll) {
            self.dialog = None;
            if let Ok(Some(files)) = answer {
                self.open(cx, &files);
            }
        }
        self.keys(cx);
        let link = match &mut self.shown {
            Shown::Document(view) => view.take_link(),
            _ => None,
        };
        if let Some(link) = link {
            self.follow(cx, &link);
        }
        if let Shown::Model(stage) = &mut self.shown
            && let Some(part) = stage.take_click()
        {
            stage.chosen = part;
        }

        let theme = current_theme();
        let mut all = column().full_size().background(self.look.window_fill());
        ornate(|| {
            let bar = self.bar(cx);
            let line = theme.style.border_width.max(1.0);
            all = std::mem::take(&mut all)
                .child(bar)
                .child(
                    row()
                        .full_width()
                        .height(line)
                        .shrink(0.0)
                        .background(theme.palette.line),
                )
                .child(self.middle(cx));
        });
        let name = self.path().and_then(|path| path.file_name());
        let title = name.map_or_else(
            || tr!("Preview"),
            |name| tr!("{name} · Preview", name = name.to_string_lossy()),
        );
        if title != self.title {
            cx.set_window_title(&title);
            self.title = title;
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{Theme, Ui};

    struct Window {
        ui: Ui,
        app: Viewer,
        folder: PathBuf,
    }

    impl Drop for Window {
        fn drop(&mut self) {
            drop(std::fs::remove_dir_all(&self.folder));
        }
    }

    const FILES: [(&str, &str); 5] = [
        ("p10.md", "[there](p9.rs)"),
        ("p2.html", "<title>two</title>"),
        ("p9.rs", "fn main() {}"),
        ("p20.stl", "vertex 0 0 5\nvertex 1 0 5\nvertex 0 1 5"),
        ("other.bin", "\0"),
    ];

    impl Window {
        fn open(name: &str, file: &str) -> Window {
            let folder = std::env::temp_dir()
                .join(format!("tess-preview-view-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).expect("folder");
            for (name, text) in FILES {
                std::fs::write(folder.join(name), text).expect("write");
            }
            let mut window = Window {
                ui: Ui::new(Theme::dark()),
                app: Viewer::new(&[folder.join(file)]),
                folder,
            };
            window.settle();
            window
        }

        fn frame(&mut self, events: &[InputEvent]) {
            for event in events {
                self.ui.push_event(event.clone());
            }
            let size = g1::ui::Size::new(600.0, 440.0);
            self.ui.frame(&mut self.app, size, 1.0, 0.016);
        }

        fn settle(&mut self) {
            for _ in 0..500 {
                self.frame(&[]);
                if self.app.reading.is_none() {
                    self.frame(&[]);
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("it is still reading");
        }

        fn press(&mut self, key: Key) {
            self.frame(&[
                InputEvent::KeyDown { key, repeat: false },
                InputEvent::KeyUp(key),
            ]);
            self.settle();
        }

        /// How large the picture is and where.
        fn picture(&self) -> (f32, Point) {
            match &self.app.shown {
                Shown::Picture(picture) => (picture.zoom.unwrap_or(0.0), picture.off),
                _ => panic!("no picture"),
            }
        }

        fn name(&self) -> String {
            let path = self.app.path().expect("a file");
            path.file_name().expect("a name").to_string_lossy().into()
        }
    }

    #[test]
    fn the_arrows_go_through_the_folder() {
        let mut window = Window::open("arrows", "p2.html");
        assert_eq!(window.app.files.len(), 4, "{:?}", window.app.files);
        assert!(matches!(window.app.shown, Shown::Document(_)));
        window.press(Key::Right);
        assert_eq!(window.name(), "p9.rs");
        assert!(matches!(window.app.shown, Shown::Text(..)));
        window.press(Key::Right);
        assert_eq!(window.name(), "p10.md");
        window.press(Key::Right);
        assert!(matches!(&window.app.shown, Shown::Model(stage) if stage.scene().is_some()));
        window.press(Key::Right);
        assert_eq!(window.name(), "p2.html");
        window.press(Key::Left);
        assert_eq!(window.name(), "p20.stl");
    }

    #[test]
    fn another_app_is_offered_only_when_there_is_one() {
        let own = "tess-preview.desktop";
        assert_eq!(choose(own, Some(Kind::Drawing), true), None);
        assert_eq!(choose(own, Some(Kind::Pdf), false), None);
        let papers = choose(own, Some(Kind::Pdf), true).expect("Papers");
        assert_eq!(papers.1, "papers");
        let play = choose("mpv.desktop", Some(Kind::Video), true);
        assert_eq!(play, Some(("Play", "xdg-open")));
    }

    #[test]
    fn a_link_opens_the_file_beside_it() {
        let mut window = Window::open("links", "p10.md");
        let follow = |window: &mut Window, link: &str| {
            struct With<'a>(&'a mut Viewer, &'a str);
            impl View for With<'_> {
                fn render(&mut self, cx: &mut Cx) -> Element {
                    self.0.follow(cx, self.1);
                    column()
                }
            }
            let mut with = With(&mut window.app, link);
            let size = g1::ui::Size::new(9.0, 9.0);
            window.ui.frame(&mut with, size, 1.0, 0.016);
            window.settle();
        };
        follow(&mut window, "none.md");
        follow(&mut window, "file:///etc/passwd");
        assert_eq!(window.name(), "p10.md");
        follow(&mut window, "p9.rs#main");
        assert_eq!(window.name(), "p9.rs");
    }

    #[test]
    fn a_file_that_changes_or_cannot_be_read_is_followed() {
        let mut window = Window::open("changes", "other.bin");
        assert!(!window.app.error.is_empty());
        let path = window.folder.join("other.bin");
        std::fs::write(&path, "now it is text").expect("write");
        window.app.looked = Instant::now() - FOLLOW;
        window.frame(&[]);
        window.settle();
        assert!(window.app.error.is_empty());
        assert!(matches!(window.app.shown, Shown::Text(..)));
    }

    #[test]
    fn scrolling_past_the_end_turns_one_page() {
        let mut picture = Picture {
            frames: vec![Frame {
                image: g1::ui::Image::from_rgba(1, 1, vec![255; 4]),
                lasts: Duration::MAX,
            }],
            at: 0,
            since: Instant::now(),
            zoom: None,
            off: Point::default(),
            held: false,
            mouse: Point::default(),
            past: 0.0,
        };
        struct Page<'a>(&'a mut Picture, isize);
        impl View for Page<'_> {
            fn render(&mut self, cx: &mut Cx) -> Element {
                let (element, turn) = self.0.view(cx, true);
                self.1 += turn;
                column().full_size().child(element)
            }
        }
        let mut ui = Ui::new(Theme::dark());
        let mut page = Page(&mut picture, 0);
        let mut scroll = |page: &mut Page, y: f32| {
            ui.push_event(InputEvent::MouseMoved(Point::new(50.0, 50.0)));
            ui.push_event(InputEvent::Scroll { x: 0.0, y });
            let size = g1::ui::Size::new(100.0, 100.0);
            ui.frame(page, size, 1.0, 0.016);
        };
        scroll(&mut page, 0.0);
        scroll(&mut page, 0.0);
        for _ in 0..3 {
            scroll(&mut page, -0.3);
        }
        assert_eq!(page.1, 0, "less than a line");
        scroll(&mut page, -0.3);
        assert_eq!(page.1, 1);
        scroll(&mut page, 1.0);
        assert_eq!(page.1, 0);
    }

    #[test]
    fn a_picture_fits_and_is_magnified_where_the_mouse_is() {
        let mut window = Window::open("zoom", "p2.html");
        let pixels = vec![255; 1200 * 300 * 4];
        let image = g1::ui::Image::from_rgba(1200, 300, pixels);
        window.app.shown = Shown::Picture(Picture {
            frames: vec![Frame {
                image,
                lasts: Duration::MAX,
            }],
            at: 0,
            since: Instant::now(),
            zoom: None,
            off: Point::default(),
            held: false,
            mouse: Point::default(),
            past: 0.0,
        });
        window.frame(&[]);
        window.frame(&[]);
        let area = window.ui.rect_of(AREA).expect("an area");
        let fits = area.width / 1200.0;
        let Shown::Picture(picture) = &window.app.shown else {
            panic!("no picture");
        };
        assert_eq!(
            (picture.size_in(area, 1.0), picture.off),
            (fits, Point::default())
        );
        // The window is magnified by the theme, which its events are not.
        let scale = 600.0 / area.width;
        let left = Point::new(area.x * scale, (area.y + area.height / 2.0) * scale);
        window.frame(&[InputEvent::MouseMoved(left)]);
        window.frame(&[InputEvent::Scroll { x: 0.0, y: 2.0 }]);
        let (zoom, off) = window.picture();
        assert!((zoom / scale / fits - STEP * STEP).abs() < 0.001, "{zoom}");
        let grown = area.width * (STEP * STEP - 1.0) / 2.0;
        assert!((off.x - grown).abs() < 0.5, "the left side stays: {off:?}");
        window.frame(&[InputEvent::MouseDown(MouseButton::Left)]);
        let to = Point::new(left.x - 50.0 * scale, left.y);
        window.frame(&[InputEvent::MouseMoved(to)]);
        assert!((window.picture().1.x - (grown - 50.0)).abs() < 0.5);
    }
}
