//! The book page: the layout, a preview of the printed pages and the exports, for the owner and for
//! the agent of the story chat.

use crate::{
    Writer,
    book::{self, Book},
    button, epub,
    layout::{Layout, PAPERS, Setting, Slot, is_color, is_language},
    master::Ask,
    pdf, primary,
};
use g1::ui::{Cx, Element, Image, TextField, column, image, label, row, scroll_y, slider, spacer};
use g1::uic::{
    Size, Tone, UiIcon, Variant, callout, current_theme, field, heading, muted, segmented, select,
    select_scrolling, switch_toggle, text_field, ui_icon_button,
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc::{self, Receiver, TryRecvError},
};

/// How many pages the agent can look at in one go.
const LOOK: usize = 4;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Format {
    LightPdf,
    DarkPdf,
    Epub,
}

/// What the preview shows: the state of the book, which book, whether dark, and which pages.
type View = (u64, usize, bool, usize, usize);

struct Shown {
    of: View,
    pages: Vec<(usize, Image)>,
    total: usize,
    warnings: Vec<String>,
    error: String,
}

/// The pictures of pages for the agent, and what to tell it.
struct Exported {
    files: Vec<PathBuf>,
    pictures: Vec<Vec<u8>>,
    notes: Vec<String>,
}

#[derive(Default)]
pub(crate) struct BookPage {
    pub layout: Layout,
    /// The layout before the agent changed it or it was reset.
    previous: Option<Layout>,
    /// What this app last wrote to `Layout.txt`.
    written: String,
    unsaved: bool,
    /// Goes up when the pages of the book can look different.
    version: u64,
    texts: BTreeMap<&'static str, TextField>,
    /// The menu that is open.
    menu: &'static str,
    chosen: usize,
    /// The first and last chapter number of the book, or all of it.
    pub(crate) only: Option<(u32, u32)>,
    dark: bool,
    first: Option<usize>,
    shown: Option<Shown>,
    drawing: Option<(View, Receiver<Shown>)>,
    exporting: Option<(bool, Receiver<io::Result<Exported>>)>,
    asked: VecDeque<Ask>,
    folder: Option<PathBuf>,
    fonts: Vec<String>,
    finding: Option<Receiver<io::Result<Vec<String>>>>,
}

fn work<T: Send + 'static>(cx: &Cx, run: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = mpsc::channel();
    let wake = cx.waker();
    std::thread::spawn(move || {
        let _ = tx.send(run());
        wake.wake();
    });
    rx
}

/// The answer of a thread once, or nothing while it works.
fn done<T>(job: &mut Option<Receiver<T>>) -> Option<Option<T>> {
    let result = match job.as_ref()?.try_recv() {
        Err(TryRecvError::Empty) => return None,
        result => result.ok(),
    };
    *job = None;
    Some(result)
}

fn export(
    series: &str,
    book: &Book,
    layout: &Layout,
    formats: &[Format],
    folder: &Path,
) -> io::Result<Exported> {
    let mut made = Exported {
        files: Vec::new(),
        pictures: Vec::new(),
        notes: Vec::new(),
    };
    for format in formats {
        let (end, bytes) = match format {
            Format::Epub => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(io::Error::other)?;
                (".epub", epub::epub(series, book, layout, now.as_secs()))
            }
            Format::LightPdf | Format::DarkPdf => {
                let dark = *format == Format::DarkPdf;
                let (bytes, warnings) = pdf::pdf(book, layout, dark)?;
                made.notes.extend(warnings);
                (if dark { " (dark).pdf" } else { ".pdf" }, bytes)
            }
        };
        fs::create_dir_all(folder)?;
        let file = folder.join(format!("{}{end}", book.title));
        g1::fs::write_atomic(&file, &bytes).map_err(io::Error::other)?;
        made.files.push(file);
    }
    Ok(made)
}

/// What the agent wrote to `Export.txt`.
#[derive(Debug, PartialEq)]
struct Request {
    book: usize,
    chapters: Option<(u32, u32)>,
    formats: Vec<Format>,
    /// Whether to draw pages in the light or dark colors, and which.
    preview: Option<bool>,
    pages: (usize, usize),
}

fn request(text: &str, titles: &[String]) -> Result<Request, String> {
    let mut request = Request {
        book: 0,
        chapters: None,
        formats: Vec::new(),
        preview: None,
        pages: (1, LOOK),
    };
    let mut named = false;
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .map(|(key, value)| (key.trim(), value.trim()))
            .ok_or("Write `name = value` on each line of Export.txt.")?;
        match key {
            "book" => {
                named = true;
                request.book = titles
                    .iter()
                    .position(|title| title == value)
                    .ok_or_else(|| format!("There is no book `{value}`."))?;
            }
            "formats" => {
                for format in value.split(',').map(str::trim) {
                    match format {
                        "pdf-light" => request.formats.push(Format::LightPdf),
                        "pdf-dark" => request.formats.push(Format::DarkPdf),
                        "epub" => request.formats.push(Format::Epub),
                        "preview-light" => request.preview = Some(false),
                        "preview-dark" => request.preview = Some(true),
                        _ => {
                            return Err(format!(
                                "`{format}` is not one of pdf-light, pdf-dark, epub, preview-light and preview-dark."
                            ));
                        }
                    }
                }
            }
            "chapters" => {
                let (first, last) = value.split_once('-').unwrap_or((value, value));
                match (first.trim().parse(), last.trim().parse()) {
                    (Ok(first), Ok(last)) if last >= first => {
                        request.chapters = Some((first, last));
                    }
                    _ => return Err("Write chapters as 33 or 33-41.".into()),
                }
            }
            "pages" => {
                let (first, last) = value.split_once('-').unwrap_or((value, value));
                match (first.trim().parse(), last.trim().parse::<usize>()) {
                    (Ok(first), Ok(last)) if first > 0 && last >= first => {
                        request.pages = (first, (last - first + 1).min(LOOK));
                    }
                    _ => return Err("Write pages as 5 or 5-8.".into()),
                }
            }
            _ => return Err(format!("There is no setting `{key}` in Export.txt.")),
        }
    }
    if !named && titles.len() > 1 {
        return Err("Name the book.".into());
    }
    if titles.is_empty() {
        return Err("No page is saved to the series yet, so there is no book.".into());
    }
    if request.formats.is_empty() && request.preview.is_none() {
        return Err("Name the formats.".into());
    }
    Ok(request)
}

/// Fonts for the menu, without the hundreds that Noto has for single scripts.
fn common(fonts: &[String]) -> Vec<&str> {
    fonts
        .iter()
        .map(String::as_str)
        .filter(|name| {
            matches!(*name, "Noto Sans" | "Noto Serif" | "Noto Sans Mono")
                || !(name.starts_with("Noto ") || name.contains("Math") || name.contains("Emoji"))
        })
        .collect()
}

impl BookPage {
    /// Starts with the layout in `Layout.txt`.
    pub(crate) fn open(text: Option<&str>) -> (Self, Result<(), String>) {
        let mut page = Self::default();
        let result = match text.map(Layout::read) {
            Some(Ok(layout)) => {
                page.layout = layout;
                Ok(())
            }
            Some(Err(e)) => Err(e),
            None => {
                page.unsaved = true;
                Ok(())
            }
        };
        if result.is_ok() {
            page.written = text.unwrap_or_default().to_owned();
        }
        (page, result)
    }

    /// The pages of the book changed.
    pub(crate) fn changed(&mut self) {
        self.version += 1;
    }

    /// Another number whenever a page or picture of the series changed.
    pub(crate) fn version(&self) -> u64 {
        self.version
    }

    pub(crate) fn busy(&self) -> bool {
        self.exporting.is_some()
    }

    fn edit(&mut self, change: impl FnOnce(&mut Layout)) {
        let before = self.layout.clone();
        change(&mut self.layout);
        if self.layout != before {
            self.unsaved = true;
            self.changed();
        }
    }
}

impl Writer {
    fn titles(&self) -> Vec<String> {
        self.series
            .as_ref()
            .map_or_else(Vec::new, |s| book::titles(&self.name.text, &s.pages))
    }

    /// Follows the agent's files and the threads of the book page.
    pub(crate) fn poll_book(&mut self, cx: &Cx) {
        if self.series.is_none() {
            return;
        }
        if self.book.unsaved && !cx.mouse_down() {
            self.keep_layout();
        }
        if self.book.fonts.is_empty() && self.book.finding.is_none() && pdf::typst().is_some() {
            self.book.finding = Some(work(cx, pdf::fonts));
        }
        if let Some(found) = done(&mut self.book.finding) {
            let fonts = found.and_then(Result::ok).unwrap_or_default();
            if let Some(master) = &self.master {
                let _ = master.write("Fonts.txt", (fonts.join("\n") + "\n").as_bytes());
            }
            self.book.fonts = if fonts.is_empty() {
                vec![crate::layout::FONT.into()]
            } else {
                fonts
            };
        }
        if let Some((of, job)) = self.book.drawing.take() {
            let mut job = Some(job);
            match done(&mut job) {
                Some(shown) => {
                    self.book.shown = Some(shown.unwrap_or_else(|| Shown {
                        of,
                        pages: Vec::new(),
                        total: 0,
                        warnings: Vec::new(),
                        error: "Drawing the pages stopped.".into(),
                    }));
                }
                None => self.book.drawing = job.map(|job| (of, job)),
            }
        }
        if let Some(master) = &mut self.master {
            self.book.asked.extend(master.asked.drain(..));
        }
        self.finish_export();
        while !self.book.busy()
            && let Some(ask) = self.book.asked.pop_front()
        {
            if matches!(ask, Ask::Groups) {
                self.take_groups(cx);
                continue;
            }
            // The layout is read before an export too, since the agent can write both at once.
            let layout = self.take_layout();
            let answer = match (ask, layout) {
                (_, Err(e)) => Some(format!("Layout.txt is not in use. Correct it:\n{e}")),
                (Ask::Layout | Ask::Groups, Ok(true)) => Some("The layout is in use.".into()),
                (Ask::Layout | Ask::Groups, Ok(false)) => None,
                (Ask::Export(text), Ok(_)) => self.agent_export(cx, &text).err(),
            };
            if let Some(answer) = answer {
                self.answer(&answer);
            }
        }
    }

    fn answer(&mut self, text: &str) {
        if let Some(master) = &self.master
            && let Err(e) = master.write("Result.txt", format!("{text}\n").as_bytes())
        {
            self.fail(format!("Cannot answer the story chat: {e}"));
        }
    }

    /// Takes over the agent's groups of the sidebar.
    fn take_groups(&mut self, cx: &Cx) {
        let (Some(master), Some(series)) = (&self.master, &mut self.series) else {
            return;
        };
        let Ok(text) = master.read("Groups.txt") else {
            return;
        };
        if text.trim().is_empty() {
            return;
        }
        match series.set_groups(&text) {
            Ok(None) => {}
            Ok(Some(said)) => {
                self.revealed.clear();
                self.answer(&said);
                self.say("The story chat changed the groups in the sidebar.");
                self.back_up(cx);
            }
            Err(e) => self.answer(&format!("Groups.txt is not in use. Correct it:\n{e}")),
        }
    }

    fn keep_layout(&mut self) {
        self.book.unsaved = false;
        let Some(master) = &self.master else { return };
        let text = self.book.layout.write();
        match master.write("Layout.txt", text.as_bytes()) {
            Ok(()) => self.book.written = text,
            Err(e) => self.fail(format!("Cannot keep the layout: {e}")),
        }
    }

    /// Takes over the agent's layout. Tells whether it is a new one.
    fn take_layout(&mut self) -> Result<bool, String> {
        let Some(master) = &self.master else {
            return Ok(false);
        };
        // An owner who is moving a slider wins.
        let Ok(text) = master.read("Layout.txt") else {
            return Ok(false);
        };
        if self.book.unsaved || text == self.book.written || text.trim().is_empty() {
            return Ok(false);
        }
        let layout = Layout::read(&text)?;
        self.book.written = text;
        if layout != self.book.layout {
            self.book.previous = Some(std::mem::replace(&mut self.book.layout, layout));
            self.book.changed();
            self.say("The story chat changed how the book looks. See it, or undo it, on Book and export.");
        }
        Ok(true)
    }

    fn exports(&self) -> PathBuf {
        self.home.join("Exports").join(&self.name.text)
    }

    /// Makes the files of a book in a thread. With `look` it draws pages for the agent as well.
    fn start_export(
        &mut self,
        cx: &Cx,
        title: &str,
        only: Option<(u32, u32)>,
        formats: Vec<Format>,
        look: Option<(bool, usize, usize)>,
        agent: bool,
    ) {
        let Some(series) = &self.series else { return };
        let (pages, name) = (series.pages.clone(), self.name.text.clone());
        let root = series.root.clone();
        let (layout, folder, title) = (self.book.layout.clone(), self.exports(), title.to_owned());
        let job = work(cx, move || {
            let mut book = Book::new(&name, &pages, &title, only, &layout);
            let notes = book.load(&root);
            let mut made = export(&name, &book, &layout, &formats, &folder)?;
            made.notes.extend(notes);
            if let Some((dark, first, count)) = look {
                let drawn = pdf::pages(&book, &layout, dark, first, count)?;
                let numbers = drawn
                    .pages
                    .iter()
                    .map(|(page, _)| page.to_string())
                    .collect::<Vec<_>>();
                made.notes.push(format!(
                    "The book has {} pages. The pictures show {}.",
                    drawn.total,
                    numbers.join(", ")
                ));
                made.notes.extend(drawn.warnings);
                made.pictures = drawn.pages.into_iter().map(|(_, png)| png).collect();
            }
            let mut told = BTreeSet::new();
            made.notes.retain(|note| told.insert(note.clone()));
            Ok(made)
        });
        self.book.exporting = Some((agent, job));
    }

    fn agent_export(&mut self, cx: &Cx, text: &str) -> Result<(), String> {
        let titles = self.titles();
        let request = request(text, &titles)
            .map_err(|e| format!("{e}\nThe books are:\n{}", titles.join("\n")))?;
        let title = &titles[request.book];
        if let Some((from, to)) = request.chapters
            && let Some(series) = &self.series
            && !book::numbered(&series.pages, title)
                .iter()
                .any(|(number, _)| (from..=to).contains(number))
        {
            return Err(format!("`{title}` has no chapter from {from} to {to}."));
        }
        let (first, count) = request.pages;
        self.start_export(
            cx,
            title,
            request.chapters,
            request.formats,
            request.preview.map(|dark| (dark, first, count)),
            true,
        );
        Ok(())
    }

    fn finish_export(&mut self) {
        let Some((agent, job)) = self.book.exporting.take() else {
            return;
        };
        let mut job = Some(job);
        let Some(result) = done(&mut job) else {
            self.book.exporting = job.map(|job| (agent, job));
            return;
        };
        let result = result.unwrap_or_else(|| Err(io::Error::other("The export stopped.")));
        match result {
            Err(e) => {
                if agent {
                    self.answer(&format!("Nothing more was made: {e}"));
                } else {
                    self.fail(e);
                }
            }
            Ok(made) => {
                let mut told = made
                    .files
                    .iter()
                    .map(|file| format!("Made {}", file.display()))
                    .collect::<Vec<_>>();
                if let Some(master) = &mut self.master
                    && !made.pictures.is_empty()
                {
                    match master.pictures(&made.pictures) {
                        Ok(names) => {
                            told.extend(names.iter().map(|name| format!("Look at {name}")));
                        }
                        Err(e) => told.push(format!("The pictures could not be written: {e}")),
                    }
                }
                told.extend(made.notes.iter().cloned());
                if agent {
                    self.answer(&told.join("\n"));
                }
                let notes = if agent {
                    String::new()
                } else {
                    made.notes.join(" ")
                };
                if let Some(file) = made.files.first() {
                    let names = made
                        .files
                        .iter()
                        .filter_map(|file| file.file_name()?.to_str())
                        .collect::<Vec<_>>();
                    self.say(format!("Exported {}. {notes}", names.join(", ")).trim_end());
                    self.book.folder = file.parent().map(Path::to_owned);
                }
            }
        }
    }

    fn draw(&mut self, cx: &Cx, title: &str, of: View) {
        if self.book.drawing.is_some() || self.book.shown.as_ref().is_some_and(|s| s.of == of) {
            return;
        }
        let Some(series) = &self.series else { return };
        let (pages, name) = (series.pages.clone(), self.name.text.clone());
        let root = series.root.clone();
        let (layout, title) = (self.book.layout.clone(), title.to_owned());
        let only = self.book.only;
        let job = work(cx, move || {
            let (_, _, dark, first, count) = of;
            let mut book = Book::new(&name, &pages, &title, only, &layout);
            let notes = book.load(&root);
            let drawn = layout
                .fits()
                .map_err(|e| io::Error::other(format!("Change the page: {e}.")))
                .and_then(|()| pdf::pages(&book, &layout, dark, first, count))
                .and_then(|drawn| {
                    let mut pages = Vec::new();
                    for (page, png) in drawn.pages {
                        let picture = g1::doc::decode_image(&png)
                            .map_err(|e| io::Error::other(e.to_string()))?;
                        pages.push((page, picture));
                    }
                    Ok((pages, drawn.total, [drawn.warnings, notes].concat()))
                });
            let (drawn, error) = match drawn {
                Ok(drawn) => (drawn, String::new()),
                Err(e) => (Default::default(), e.to_string()),
            };
            let (pages, total, warnings) = drawn;
            Shown {
                of,
                pages,
                total,
                warnings,
                error,
            }
        });
        self.book.drawing = Some((of, job));
    }

    pub(crate) fn book_page(&mut self, cx: &mut Cx) -> Element {
        let titles = self.titles();
        if titles.is_empty() {
            return column().padding(24.).child(callout(
                "There is no book yet",
                "Save a chapter to your series. Then you can choose how the book looks and export it. World and character pages make a book of their own.",
                Tone::Accent,
            ));
        }
        self.book.chosen = self.book.chosen.min(titles.len() - 1);
        let mut buttons = row().gap(8.).align_center();
        let busy = self.book.busy();
        let pdfs = pdf::typst().is_some();
        let mut formats = None;
        for (id, text, of, needs) in [
            ("export-light", "Light PDF", vec![Format::LightPdf], true),
            ("export-dark", "Dark PDF", vec![Format::DarkPdf], true),
            ("export-epub", "EPUB", vec![Format::Epub], false),
        ] {
            let item = button(text).id(id).disabled(busy || (needs && !pdfs));
            if item.clicked() {
                formats = Some(of);
            }
            buttons = buttons.child(item);
        }
        let all = primary(if busy { "Exporting…" } else { "Export all" })
            .id("export-all")
            .disabled(busy || !pdfs);
        if all.clicked() {
            formats = Some(vec![Format::LightPdf, Format::DarkPdf, Format::Epub]);
        }
        buttons = buttons.child(all);
        if let Some(formats) = formats
            && !busy
        {
            match self.book.layout.fits() {
                Ok(()) => {
                    self.status.clear();
                    let title = titles[self.book.chosen].clone();
                    self.start_export(cx, &title, self.book.only, formats, None, false);
                }
                Err(e) => self.fail(format!("Change the page first: {e}.")),
            }
            cx.request_redraw();
        }
        let title = heading("Book and export", 2).truncate();
        // Beside the pinned chat the buttons take a line of their own.
        let narrow = self.chat_beside();
        let header = if narrow {
            column().gap(8.).child(title).child(buttons)
        } else {
            row()
                .gap(12.)
                .align_center()
                .child(title.grow(1.))
                .child(buttons)
        };
        let around = if narrow { 148. } else { 104. };
        let height = (cx.viewport().height - around - self.notice_height()).max(240.);
        let (area, panel) = if narrow {
            (self.page_width(cx), 240.)
        } else {
            (cx.viewport().width - 272., 320.)
        };
        // The settings, the padding and the gap take the rest.
        let width = (area - panel - 56.).max(150.);
        let settings = self.settings(cx, &titles, height).width(panel);
        let preview = self.preview(cx, &titles, width, height);
        column()
            .padding(20.)
            .gap(12.)
            .child(header)
            .child(row().gap(16.).child(settings).child(preview))
    }

    fn settings(&mut self, cx: &mut Cx, titles: &[String], height: f32) -> Element {
        let theme = current_theme();
        let mut panel = scroll_y("layout")
            .width(320.)
            .height(height)
            .shrink(0.)
            .gap(12.)
            .padding(16.)
            .rounded(theme.style.panel_radius.min(12.))
            .background(theme.surface_fill())
            .backdrop_blur(theme.surface_blur());
        let names = titles.iter().map(String::as_str).collect::<Vec<_>>();
        let mut open = self.book.menu == "book";
        let books = select("layout-book", &names, &mut self.book.chosen, &mut open);
        self.menu("book", open);
        if books.changed() {
            self.book.first = None;
            self.book.only = None;
            cx.request_redraw();
        }
        panel = panel.child(field("Book", "", books));
        for part in self.chapters(cx, &titles[self.book.chosen]) {
            panel = panel.child(part);
        }

        let undo = button("Undo change")
            .id("layout-undo")
            .disabled(self.book.previous.is_none());
        let reset = button("Reset")
            .id("layout-reset")
            .disabled(self.book.layout == Layout::default());
        let other = if undo.clicked() {
            self.book.previous.take()
        } else if reset.clicked() {
            Some(Layout {
                author: self.book.layout.author.clone(),
                language: self.book.layout.language.clone(),
                ..Layout::default()
            })
        } else {
            None
        };
        panel = panel.child(row().gap(8.).child(undo).child(reset.clone()));
        if let Some(other) = other {
            let before = self.book.layout.clone();
            self.book.edit(|layout| *layout = other);
            if reset.clicked() {
                self.book.previous = Some(before);
            }
            cx.request_redraw();
        }

        let mut papers = Some(self.paper(cx));
        let mut layout = self.book.layout.clone();
        let fonts = self.book.fonts.clone();
        let fonts = common(&fonts);
        let mut group = "";
        for setting in layout.settings() {
            if setting.group != group {
                group = setting.group;
                panel = panel.child(heading(group, 3));
                if group == "Page"
                    && let Some(papers) = papers.take()
                {
                    panel = panel.child(papers);
                }
                if group == "Colors" {
                    panel = panel.child(
                        muted("For the PDFs. An EPUB follows the light or dark mode of the reading app.")
                            .text_size(12.),
                    );
                }
            }
            panel = panel.child(self.setting(cx, setting, &fonts));
        }
        self.book.edit(|now| *now = layout);
        panel
    }

    /// The menus for the first and last chapter of a story's book.
    fn chapters(&mut self, cx: &mut Cx, story: &str) -> Vec<Element> {
        let Some(series) = &self.series else {
            return Vec::new();
        };
        let (numbers, names): (Vec<_>, Vec<_>) = book::numbered(&series.pages, story)
            .into_iter()
            .map(|(number, name)| (number, name.to_owned()))
            .unzip();
        if numbers.len() < 2 {
            self.book.only = None;
            return Vec::new();
        }
        let names = names.iter().map(String::as_str).collect::<Vec<_>>();
        let end = numbers.len() - 1;
        // Pages can be renamed and deleted while a part is chosen.
        let (mut from, mut to) = self.book.only.map_or((0, end), |(from, to)| {
            (
                numbers.partition_point(|n| *n < from).min(end),
                numbers.partition_point(|n| *n <= to).saturating_sub(1),
            )
        });
        to = to.max(from);
        let mut parts = Vec::new();
        let mut open = self.book.menu == "from";
        let first = select_scrolling("layout-from", &names, &mut from, &mut open, 8);
        self.menu("from", open);
        if first.changed() {
            to = to.max(from);
        }
        parts.push(field("From chapter", "", first));
        let mut open = self.book.menu == "to";
        let last = select_scrolling("layout-to", &names, &mut to, &mut open, 8);
        self.menu("to", open);
        if last.changed() {
            from = from.min(to);
        }
        parts.push(field("To chapter", "", last));
        let only = (from > 0 || to < end).then(|| (numbers[from], numbers[to]));
        if let Some(only) = only
            && let Some(series) = &self.series
        {
            let title = book::part_title(&series.pages, story, only);
            parts.push(muted(&format!("The book is called {title}.")).text_size(12.));
        }
        if only != self.book.only {
            self.book.only = only;
            self.book.first = None;
            self.book.changed();
            cx.request_redraw();
        }
        parts
    }

    fn menu(&mut self, name: &'static str, open: bool) {
        if open {
            self.book.menu = name;
        } else if self.book.menu == name {
            self.book.menu = "";
        }
    }

    fn paper(&mut self, cx: &mut Cx) -> Element {
        let layout = &self.book.layout;
        let is = |(_, w, h): &(&str, f32, f32)| {
            (layout.page_width - w).abs() < 0.06 && (layout.page_height - h).abs() < 0.06
        };
        let mut names = PAPERS.map(|(name, _, _)| name).to_vec();
        names.push("Another size");
        let mut at = PAPERS.iter().position(is).unwrap_or(PAPERS.len());
        let mut open = self.book.menu == "paper";
        let papers = select("layout-paper", &names, &mut at, &mut open);
        self.menu("paper", open);
        if papers.changed()
            && let Some((_, width, height)) = PAPERS.get(at)
        {
            self.book.edit(|layout| {
                layout.page_width = *width;
                layout.page_height = *height;
            });
            cx.request_redraw();
        }
        papers
    }

    fn setting(&mut self, cx: &mut Cx, setting: Setting<'_>, fonts: &[&str]) -> Element {
        let Setting {
            key,
            label: title,
            slot,
            ..
        } = setting;
        let id = format!("layout-{key}");
        match slot {
            Slot::Number(value, min, max, step, unit) => {
                let before = *value;
                let bar = slider(&*id, value, min..max);
                if bar.changed() && *value != before {
                    let snapped = (*value / step).round() * step;
                    // A key moves by less than a step in a long range.
                    *value = if (snapped - before).abs() < step / 2. {
                        before + step.copysign(*value - before)
                    } else {
                        snapped
                    }
                    .clamp(min, max);
                }
                let shown = format!("{} {unit}", (f64::from(*value) * 100.).round() / 100.);
                column()
                    .gap(4.)
                    .child(
                        row()
                            .child(label(title).text_size(13.))
                            .child(spacer())
                            .child(muted(&shown).text_size(12.5)),
                    )
                    .child(bar)
            }
            Slot::Switch(on) => row()
                .align_center()
                .child(label(title).text_size(13.).grow(1.))
                .child(switch_toggle("", on).id(&*id)),
            Slot::Choice(at, names) => {
                let choice = segmented(&id, names, *at);
                if let Some(chosen) = choice.selected() {
                    *at = chosen;
                    cx.request_redraw();
                }
                field(title, "", row().child(choice))
            }
            Slot::Font(name) => {
                let mut names = fonts.to_vec();
                let known = names.iter().position(|font| font == name);
                let mut at = known.unwrap_or(names.len());
                let own = name.clone();
                if known.is_none() {
                    names.push(&own);
                }
                let mut open = self.book.menu == key;
                let menu = select_scrolling(&id, &names, &mut at, &mut open, 8);
                self.menu(key, open);
                if menu.changed() {
                    names[at].clone_into(name);
                }
                field(title, "", menu)
            }
            Slot::Text(value) => self.words(cx, key, title, value, |_| true, ""),
            Slot::Color(value) => {
                self.words(cx, key, title, value, is_color, "Write it as #16161a.")
            }
            Slot::Language(value) => {
                self.words(cx, key, title, value, is_language, "Such as en, nl or de.")
            }
        }
    }

    /// A text setting, taken over once it is `good`.
    fn words(
        &mut self,
        cx: &mut Cx,
        key: &'static str,
        title: &str,
        value: &mut String,
        good: impl Fn(&str) -> bool,
        hint: &str,
    ) -> Element {
        let state = self.book.texts.entry(key).or_default();
        if state.text != *value && cx.focused() != state.id() {
            state.set_text(value.as_str());
        }
        let input = text_field(state);
        let typed = state.text.trim();
        let fine = good(typed);
        if input.changed() && fine {
            typed.clone_into(value);
        }
        field(title, if fine { "" } else { hint }, input)
    }

    fn preview(&mut self, cx: &mut Cx, titles: &[String], width: f32, height: f32) -> Element {
        if pdf::typst().is_none() {
            return column().grow(1.).child(callout(
                "typst isn’t installed",
                "It makes the PDFs and this preview. Install the package typst from the App Store. The EPUB works without it.",
                Tone::Warning,
            ));
        }
        let paper = self.book.layout.page_width / self.book.layout.page_height;
        let room = height - 44.;
        let count = if width >= 2. * 300. && room * paper * 1.5 < width {
            2
        } else {
            1
        };
        // The first page of text, past the title and the contents. Two pages open like a book.
        let mut first = self.book.first.unwrap_or(4);
        if count == 2 {
            first &= !1;
        }
        let of = (
            self.book.version,
            self.book.chosen,
            self.book.dark,
            first,
            count,
        );
        self.draw(cx, &titles[self.book.chosen], of);

        let mut tools = row().height(32.).gap(8.).align_center();
        let colors = segmented(
            "preview-dark",
            &["Light", "Dark"],
            usize::from(self.book.dark),
        );
        if let Some(i) = colors.selected() {
            self.book.dark = i == 1;
            cx.request_redraw();
        }
        tools = tools.child(colors).child(spacer());
        let Some(shown) = &self.book.shown else {
            return column()
                .grow(1.)
                .child(tools)
                .child(muted("Setting the pages…"));
        };
        let last = shown.pages.last().map_or(0, |(page, _)| *page);
        let start = shown.pages.first().map_or(1, |(page, _)| *page);
        let back = ui_icon_button("page-back", UiIcon::ChevronLeft, Variant::Ghost, Size::Sm)
            .id("page-back")
            .disabled(start <= 1);
        let on = ui_icon_button("page-on", UiIcon::ChevronRight, Variant::Ghost, Size::Sm)
            .id("page-on")
            .disabled(last >= shown.total);
        let mut turn = None;
        if back.clicked() {
            turn = Some(start.saturating_sub(count).max(usize::from(count == 1)));
        } else if on.clicked() {
            turn = Some(last + 1);
        }
        let place = if start == last {
            format!("Page {start} of {}", shown.total)
        } else {
            format!("Pages {start} and {last} of {}", shown.total)
        };
        tools = tools.child(back).child(muted(&place)).child(on);
        let mut spread = row().gap(8.).justify_center();
        let each = (width - 8. * (count as f32 - 1.)) / count as f32;
        for (_, page) in &shown.pages {
            let (w, h) = (page.width() as f32, page.height() as f32);
            let scale = (each / w).min(room / h);
            spread = spread.child(
                image(page)
                    .size(w * scale, h * scale)
                    .border(1., current_theme().palette.line),
            );
        }
        let mut side = column().grow(1.).gap(12.).child(tools);
        if !shown.error.is_empty() {
            side = side.child(callout("There is no preview", &shown.error, Tone::Warning));
        }
        for warning in &shown.warnings {
            side = side.child(muted(warning).text_size(12.));
        }
        if let Some(turn) = turn {
            self.book.first = Some(turn);
            cx.request_redraw();
        }
        side.child(spread)
    }

    /// The button beside the notice of an export that opens its folder.
    pub(crate) fn exported(&mut self) -> Option<Element> {
        let folder = self.book.folder.clone()?;
        if !self.status.starts_with("Exported ") {
            return None;
        }
        let show = button("Show files").id("show-exports");
        if show.clicked() {
            match Command::new("xdg-open").arg(folder).spawn() {
                Ok(mut child) => {
                    std::thread::spawn(move || child.wait());
                }
                Err(e) => self.fail(format!("Cannot open the folder: {e}")),
            }
        }
        Some(show)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_names_a_book_formats_and_pages() {
        let titles = ["Rain".to_owned(), "Night world guide".to_owned()];
        let asked = request(
            "book = Night world guide\nformats = epub, pdf-dark, preview-dark\npages = 5-90\nchapters = 33-41",
            &titles,
        );
        assert_eq!(
            asked,
            Ok(Request {
                book: 1,
                chapters: Some((33, 41)),
                formats: vec![Format::Epub, Format::DarkPdf],
                preview: Some(true),
                pages: (5, LOOK),
            })
        );
        assert!(request("formats = epub", &titles[..1]).is_ok());
        for wrong in [
            "formats = epub",
            "book = Rain",
            "book = Snow\nformats = epub",
            "book = Rain\nformats = docx",
            "book = Rain\nformats = epub\npages = 0",
            "book = Rain\nformats = epub\npages = 5-2",
            "book = Rain\nformats = epub\nchapters = 41-33",
        ] {
            assert!(request(wrong, &titles).is_err(), "{wrong}");
        }
        assert!(request("formats = epub", &[]).is_err());
    }
}
