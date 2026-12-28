//! The window: choosing a release and a folder, how far the ISO is, and where it ended up.
//! Everything that takes time runs on a thread.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use g1::ui::{
    AppOptions, Cx, Element, FileDialog, FileDialogHandle, FileDialogKind, TextField, View,
    WindowOptions, column, row, scroll_y, spacer,
};
use g1::uic::{
    Tone, btn_ghost, btn_outline, btn_primary, callout, field, heading, muted, ornate,
    progress_bar, radio_group, text_field, tr,
};
use tess_ui::Appearance;

use crate::make::{self, Status};
use crate::net;
use crate::releases::{self, Release};

enum Page {
    /// The releases, once GitHub told them.
    Choose(Option<Vec<Release>>),
    Making(Release, Arc<Status>),
    Done(PathBuf),
}

/// What a thread brings.
enum Done {
    Listed(Vec<Release>),
    Made(PathBuf),
}

struct Creator {
    look: Appearance,
    page: Page,
    chosen: usize,
    folder: TextField,
    dialog: Option<FileDialogHandle>,
    job: Option<Receiver<Result<Done, String>>>,
    error: String,
    close: bool,
}

pub(crate) fn run(output: Option<PathBuf>) -> Result<(), String> {
    tess_ui::i18n::init();
    let mut window = Creator::new(output.unwrap_or_else(downloads));
    window.list();
    let options = AppOptions {
        window: WindowOptions {
            title: tr!("TessOS ISO Creator"),
            size: (600, 520),
            min_size: Some((460, 400)),
            transparent: true,
            ..Default::default()
        },
        ..Default::default()
    };
    g1::ui::run(&mut window, options).map_err(|e| e.to_string())
}

fn release_title(release: &Release) -> String {
    if release.nightly() {
        tr!("Nightly ({date})", date = release.date)
    } else {
        release.tag.clone()
    }
}

/// The owner's folder for downloads, or their home.
fn downloads() -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let folder = home.join("Downloads");
    if folder.is_dir() { folder } else { home }
}

impl Creator {
    fn new(folder: PathBuf) -> Creator {
        Creator {
            look: Appearance::load(),
            page: Page::Choose(None),
            chosen: 0,
            folder: TextField::new(folder.to_string_lossy()),
            dialog: None,
            job: None,
            error: String::new(),
            close: false,
        }
    }

    fn start(&mut self, task: impl FnOnce() -> Result<Done, String> + Send + 'static) {
        let (send, done) = mpsc::channel();
        self.error.clear();
        self.job = Some(done);
        std::thread::spawn(move || drop(send.send(task())));
    }

    fn list(&mut self) {
        self.page = Page::Choose(None);
        self.start(|| releases::list(&net::client()?).map(Done::Listed));
    }

    fn make(&mut self, release: Release) {
        let target = PathBuf::from(self.folder.text.trim());
        if target.as_os_str().is_empty() {
            self.error = tr!("Choose a folder first.");
            return;
        }
        let status = Arc::new(Status::default());
        self.page = Page::Making(release.clone(), status.clone());
        self.start(move || {
            let client = net::client()?;
            let plan = release.plan(&client)?;
            make::make(&client, &plan, &target, &status).map(Done::Made)
        });
    }

    fn poll(&mut self, cx: &mut Cx) {
        if let Some(answer) = self.dialog.as_mut().and_then(FileDialogHandle::poll) {
            self.dialog = None;
            match answer {
                Ok(Some(paths)) => self.folder.set_text(paths[0].to_string_lossy()),
                Ok(None) => {}
                Err(_) => self.error = tr!("Type the folder instead: no dialog opened."),
            }
        }
        let Some(job) = &self.job else { return };
        let done = match job.try_recv() {
            Err(TryRecvError::Empty) => {
                cx.request_redraw_after(Duration::from_millis(100));
                return;
            }
            Err(TryRecvError::Disconnected) => Err(tr!("Something went wrong.")),
            Ok(done) => done,
        };
        self.job = None;
        match done {
            Ok(Done::Listed(releases)) => self.page = Page::Choose(Some(releases)),
            Ok(Done::Made(iso)) => self.page = Page::Done(iso),
            Err(error) => {
                if matches!(self.page, Page::Making(..)) {
                    self.list();
                } else {
                    self.page = Page::Choose(Some(Vec::new()));
                }
                self.error = error;
            }
        }
        cx.request_redraw();
    }

    fn choose(&mut self, releases: Option<&[Release]>, cx: &mut Cx) -> Element {
        let body = column()
            .gap(16.0)
            .child(heading(&tr!("Make a TessOS ISO"), 1));
        let body = body.children(self.note());
        let Some(releases) = releases else {
            return body.child(muted(&tr!("Looking for releases…")));
        };
        if releases.is_empty() {
            let again = btn_outline(&tr!("Look again"));
            if again.clicked() {
                self.list();
            }
            return body
                .child(muted(&tr!("There are no releases to choose from.")))
                .child(row().child(again));
        }
        let titles: Vec<String> = releases
            .iter()
            .enumerate()
            .map(|(at, release)| match (at, release.nightly()) {
                (_, true) => tr!(
                    "{title}, the latest changes, less tested",
                    title = release_title(release)
                ),
                (0, false) => tr!("{title} (latest)", title = release_title(release)),
                _ => release_title(release),
            })
            .collect();
        let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
        let list = radio_group("release", &titles, &mut self.chosen);
        self.chosen = self.chosen.min(releases.len() - 1);
        let browse = btn_outline(&tr!("Browse")).disabled(self.dialog.is_some());
        if browse.clicked() {
            self.dialog = Some(cx.open_dialog(FileDialog {
                kind: FileDialogKind::OpenFolder,
                title: tr!("Where to put the ISO"),
                start_folder: Some(PathBuf::from(self.folder.text.trim())),
                ..Default::default()
            }));
        }
        let start = btn_primary(&tr!("Make the ISO"));
        if start.clicked() {
            self.make(releases[self.chosen].clone());
        }
        let folder = row()
            .gap(8.0)
            .align_center()
            .child(text_field(&mut self.folder).grow(1.0))
            .child(browse);
        body.child(field(&tr!("Version"), "", list))
            .child(field(&tr!("Folder"), &tr!("It takes about 4 GB."), folder))
            .child(row().child(spacer()).child(start))
    }

    fn making(&mut self, release: &Release, status: &Status) -> Element {
        let percent = (status.fraction() * 100.0) as u32;
        let what = if status.cancel.load(Ordering::Relaxed) {
            tr!("Stopping…")
        } else if status.checking.load(Ordering::Relaxed) {
            tr!("Checking the ISO, {percent}%", percent = percent)
        } else {
            tr!("Downloading, {percent}%", percent = percent)
        };
        let cancel = btn_outline(&tr!("Cancel"));
        if cancel.clicked() {
            status.cancel.store(true, Ordering::Relaxed);
        }
        column()
            .gap(16.0)
            .child(heading(
                &tr!("Making {title}", title = release_title(release)),
                1,
            ))
            .child(progress_bar(status.fraction(), Tone::Accent))
            .child(muted(&what))
            .child(muted(&tr!(
                "If you stop, it goes on from here when you make the same ISO again."
            )))
            .child(row().child(spacer()).child(cancel))
    }

    fn done(&mut self, iso: &Path) -> Element {
        let another = btn_ghost(&tr!("Make another"));
        let close = btn_primary(&tr!("Close"));
        self.close |= close.clicked();
        if another.clicked() {
            self.list();
        }
        column()
            .gap(16.0)
            .child(heading(&tr!("The ISO is ready"), 1))
            .child(muted(&iso.display().to_string()))
            .child(muted(&tr!(
                "Write it to a USB stick with a program such as Impression, balenaEtcher or dd, \
                 and start the computer from it."
            )))
            .child(row().gap(8.0).child(spacer()).child(another).child(close))
    }

    fn note(&self) -> Option<Element> {
        (!self.error.is_empty())
            .then(|| callout(&tr!("That didn't work"), &self.error, Tone::Danger))
    }
}

impl View for Creator {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.poll(cx);
        tess_ui::use_theme(cx, self.look.theme());
        let page = std::mem::replace(&mut self.page, Page::Choose(None));
        let started = self.job.is_some();
        let body = ornate(|| match &page {
            Page::Choose(releases) => self.choose(releases.as_deref(), cx),
            Page::Making(release, status) => self.making(release, status),
            Page::Done(iso) => self.done(iso),
        });
        // A click that starts a job has set the page for it.
        if started || self.job.is_none() {
            self.page = page;
        } else {
            cx.request_redraw();
        }
        if self.close {
            cx.close();
        }
        column()
            .full_size()
            .background(self.look.window_fill())
            .child(scroll_y("page").grow(1.0).child(body.padding(24.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{ElementId, InputEvent, MouseButton, Point, Size, Theme, Ui};

    const WINDOW: Size = Size::new(600.0, 520.0);

    struct Zoomed<'a>(&'a mut Creator, f32);

    impl View for Zoomed<'_> {
        fn render(&mut self, cx: &mut Cx) -> Element {
            let root = self.0.render(cx);
            self.1 = cx.zoom();
            root
        }
    }

    fn click(creator: &mut Creator, id: &str) {
        let mut ui = Ui::new(Theme::dark());
        let mut zoomed = Zoomed(creator, 1.0);
        for _ in 0..3 {
            ui.frame(&mut zoomed, WINDOW, 1.0, 1.0 / 60.0);
        }
        let zoom = zoomed.1;
        let r = ui
            .rect_of(ElementId::new(id))
            .or_else(|| ui.rect_of(ElementId::new(id).child(1)))
            .or_else(|| ui.rect_of(ElementId::new(id).child(0)))
            .unwrap_or_else(|| panic!("missing {id}"));
        let at = Point::new((r.x + r.width / 2.0) * zoom, (r.y + r.height / 2.0) * zoom);
        assert!(
            at.x < WINDOW.width && at.y < WINDOW.height,
            "{id} is hidden"
        );
        ui.push_event(InputEvent::MouseMoved(at));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        for _ in 0..2 {
            ui.frame(creator, WINDOW, 1.0, 1.0 / 60.0);
        }
    }

    #[test]
    fn asks_for_a_folder_before_it_starts() {
        let mut creator = Creator::new(PathBuf::new());
        creator.page = Page::Choose(Some(releases::samples()));
        click(&mut creator, "Make the ISO");
        assert!(matches!(&creator.page, Page::Choose(Some(list)) if list.len() == 2));
        assert_eq!(creator.error, "Choose a folder first.");
    }

    #[test]
    fn cancel_stops_the_job_and_the_page_stays_until_it_has() {
        let mut creator = Creator::new("/tmp".into());
        let status = Arc::new(Status::default());
        let (_send, job) = mpsc::channel();
        creator.job = Some(job);
        creator.page = Page::Making(releases::samples().remove(0), status.clone());
        click(&mut creator, "Cancel");
        assert!(status.cancel.load(Ordering::Relaxed));
        assert!(matches!(creator.page, Page::Making(..)));
    }

    #[test]
    fn a_finished_iso_can_be_closed() {
        let mut creator = Creator::new("/tmp".into());
        let (send, job) = mpsc::channel();
        creator.job = Some(job);
        send.send(Ok(Done::Made("/tmp/tessos.iso".into())))
            .expect("sent");
        click(&mut creator, "Close");
        assert!(matches!(creator.page, Page::Done(_)) && creator.close);
    }
}
