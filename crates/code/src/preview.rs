//! The preview plugin: HTML, Markdown and pictures, shown again whenever the file or something it
//! refers to changes.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use g1::doc::{Document, DocumentView, Look};
use g1::ui::{Cx, Element, column};
use g1::uic::{empty_state, muted, tr};

use crate::loaded::Loaded;
use crate::plugin::{Link, Page, Plugin, Viewer};
use crate::sample;
use crate::work;

pub(crate) const PLUGIN: Plugin = Plugin {
    id: "preview",
    name: "Preview",
    about: "Agents show you HTML, Markdown and pictures, such as a design, a diagram or a plan.",
    hint: "HTML with its CSS, Markdown, SVG and pictures (png, jpg, gif, bmp). Scripts, animations and \
           web fonts don't work, and nothing loads from the network: put styles and drawings into the \
           file, or next to it with relative addresses.",
    takes: |path| kind(path).is_some(),
    check,
    open: |page, sample| Box::new(Preview::new(page, sample)),
};

/// How often the files are looked at.
const LOOK: Duration = Duration::from_millis(500);

/// What tells that a file changed; none when it isn't there.
type Stamp = Option<(SystemTime, u64)>;

struct Read {
    document: Result<Document, String>,
    /// The files it was made of, and those it lacks, as they were before they were read.
    files: Vec<(PathBuf, Stamp)>,
}

struct Preview {
    page: Page,
    /// Counts the versions of the file, and the one that shows.
    version: u64,
    shown: Option<u64>,
    reading: Loaded<u64, Read>,
    files: Vec<(PathBuf, Stamp)>,
    looked: Instant,
    view: Option<DocumentView>,
    error: String,
}

fn kind(path: &Path) -> Option<work::Page> {
    work::Page::of(path.to_str()?)
}

fn stamp(path: &Path) -> Stamp {
    let info = std::fs::metadata(path).ok()?;
    Some((info.modified().ok()?, info.len()))
}

/// The contents of a file, unless it is too large or a pipe, which could keep the app waiting.
fn contents(path: &Path, largest: usize) -> Option<Vec<u8>> {
    let info = std::fs::metadata(path).ok()?;
    let fits = info.is_file() && info.len() <= largest as u64;
    std::fs::read(path).ok().filter(|_| fits)
}

fn read(page: &Page) -> Read {
    let mut files = Vec::new();
    let name = page.path.strip_prefix(&page.root).ok();
    let document = name.and_then(Path::to_str).and_then(|name| {
        work::page(name, &mut |file, largest| {
            let path = page.root.join(file);
            files.push((path.clone(), stamp(&path)));
            contents(&path, largest)
        })
    });
    if files.is_empty() {
        files.push((page.path.clone(), stamp(&page.path)));
    }
    Read {
        document: document.ok_or_else(|| tr!("It is gone, too large or can't be read.")),
        files,
    }
}

fn check(page: &Page) -> Result<String, String> {
    let document = read(page).document?;
    let missing: Vec<&str> = document.missing().iter().map(|m| m.url.as_str()).collect();
    Ok(if missing.is_empty() {
        String::new()
    } else {
        format!(
            "These couldn't be loaded: {}. Only files in {} can be.",
            missing.join(", "),
            page.root.display()
        )
    })
}

impl Preview {
    fn new(page: &Page, sample: bool) -> Preview {
        let mut preview = Preview {
            page: page.clone(),
            version: 0,
            shown: None,
            reading: Loaded::default(),
            files: Vec::new(),
            looked: Instant::now(),
            view: None,
            error: String::new(),
        };
        if sample {
            preview.show(Ok(sample::page()));
            preview.shown = Some(0);
        }
        preview
    }

    fn show(&mut self, document: Result<Document, String>) {
        self.error.clear();
        match (document, &mut self.view) {
            (Ok(document), Some(view)) => view.update_document(document),
            (Ok(document), None) => {
                let mut view = DocumentView::new(document);
                view.look = match kind(&self.page.path) {
                    Some(work::Page::Html) => Look::Page,
                    _ => Look::Reader,
                };
                self.view = Some(view);
            }
            (Err(error), _) => self.error = error,
        }
    }

    /// Reads the file again when it changed.
    fn follow(&mut self, cx: &Cx) {
        if self.shown == Some(self.version) && self.looked.elapsed() >= LOOK {
            self.looked = Instant::now();
            if self.files.iter().any(|(path, was)| stamp(path) != *was) {
                self.version += 1;
            }
        }
        if self.shown == Some(self.version) {
            return;
        }
        let (version, page) = (self.version, self.page.clone());
        self.reading
            .want(Some(&cx.waker()), version, move || Ok(read(&page)));
        let is_there = self.reading.get().is_some_and(|(of, _)| *of == version);
        if let Some(read) = self.reading.value_mut().filter(|_| is_there) {
            self.files = std::mem::take(&mut read.files);
            let document = std::mem::replace(&mut read.document, Err(String::new()));
            self.shown = Some(version);
            self.show(document);
        }
    }
}

impl Viewer for Preview {
    fn view(&mut self, cx: &mut Cx, id: &str) -> Element {
        self.follow(cx);
        cx.request_redraw_after(LOOK);
        let middle = || {
            column()
                .grow(1.0)
                .full_width()
                .padding(20.0)
                .justify_center()
        };
        if !self.error.is_empty() {
            return middle().child(empty_state(&tr!("Nothing to show"), &self.error, None));
        }
        match &mut self.view {
            Some(view) => view.view(cx, id),
            None => middle().child(muted(&tr!("Reading…"))),
        }
    }

    fn take_link(&mut self) -> Option<Link> {
        let link = self.view.as_mut()?.take_link()?;
        let start = link.to_ascii_lowercase();
        if ["http://", "https://", "mailto:"]
            .iter()
            .any(|scheme| start.starts_with(scheme))
        {
            return Some(Link::Web(link));
        }
        let folder = self
            .page
            .path
            .strip_prefix(&self.page.root)
            .ok()?
            .parent()?;
        let file = work::inside(folder, &link)?;
        Some(Link::File(self.page.root.join(file)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::Scratch;
    use g1::ui::{Size, Theme, Ui, View};

    struct Shown(Preview);

    impl View for Shown {
        fn render(&mut self, cx: &mut Cx) -> Element {
            let page = self.0.view(cx, "page");
            column().full_size().child(page)
        }
    }

    fn page(root: &Path, file: &str) -> Page {
        Page::find(file, &[root.into()], &["preview".into()]).expect("a page")
    }

    #[test]
    fn an_agent_hears_what_its_page_lacks() {
        let scratch = Scratch::new("lacks");
        let write = |name: &str, text: &str| std::fs::write(scratch.0.join(name), text);
        write("a.css", "b { color: red }").expect("write");
        let html = "<link rel=stylesheet href=a.css><img src=https://example.org/b.png><b>x</b>";
        write("a.html", html).expect("write");
        let told = check(&page(&scratch.0, "a.html")).expect("a page");
        assert!(told.contains("b.png") && !told.contains("a.css"), "{told}");
        write("plan.md", "# Plan").expect("write");
        assert_eq!(check(&page(&scratch.0, "plan.md")), Ok(String::new()));
    }

    #[test]
    fn a_page_follows_its_file_and_what_it_refers_to() {
        let scratch = Scratch::new("follows");
        let write = |name: &str, text: &str| {
            std::fs::write(scratch.0.join(name), text).expect("write");
        };
        write(
            "a.html",
            "<title>one</title><link rel=stylesheet href=a.css>",
        );
        let mut app = Shown(Preview::new(&page(&scratch.0, "a.html"), false));
        let mut ui = Ui::new(Theme::dark());
        let mut until = |app: &mut Shown, done: &dyn Fn(&Preview) -> bool| {
            for _ in 0..500 {
                ui.frame(app, Size::new(400.0, 300.0), 1.0, 0.016);
                if done(&app.0) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("version {:?} {}", app.0.shown, app.0.error);
        };
        let title = |preview: &Preview| {
            let view = preview.view.as_ref();
            view.map_or_else(String::new, |view| view.document().title().to_owned())
        };
        until(&mut app, &|preview| title(preview) == "one");
        let first = app.0.shown;
        write("a.css", "b { color: red }");
        until(&mut app, &|preview| preview.shown > first);
        write("a.html", "<title>two, longer</title>");
        until(&mut app, &|preview| title(preview) == "two, longer");
        std::fs::remove_file(scratch.0.join("a.html")).expect("remove");
        until(&mut app, &|preview| !preview.error.is_empty());
        write("a.html", "<title>back</title>");
        until(&mut app, &|preview| {
            preview.error.is_empty() && title(preview) == "back"
        });
    }
}
