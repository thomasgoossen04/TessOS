//! The window: the question about a file, and the list of added apps. Everything that takes time
//! runs on a thread. Without a library the apps are samples.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use g1::ui::{Cx, Element, ElementId, Image, View, column, image, row, scroll_y, spacer};
use g1::uic::{
    Tone, UiIcon, btn_ghost, btn_outline, btn_primary, callout, card, empty_state, heading, muted,
    ornate, settings_row, settings_section, tr, ui_icon,
};
use tess_ui::Appearance;

use crate::bundle::{self, Bundle};
use crate::library::{App, Library};
use crate::run;

/// What the window shows of the owner's apps.
#[derive(Default)]
struct Seen {
    apps: Vec<App>,
    trusted: Vec<PathBuf>,
    icons: HashMap<String, Image>,
}

/// What a thread brings.
enum Done {
    Read(Box<(Bundle, Option<Image>)>),
    Seen(Seen),
    Added(App),
    Removed,
    Started,
}

enum Page {
    List,
    /// A file that was opened, and what it says once it was read.
    Ask(PathBuf, Option<Box<Bundle>>),
    Added(App),
}

struct Job {
    text: String,
    done: Receiver<Result<Done, String>>,
}

pub(crate) struct AppImages {
    library: Option<Library>,
    look: Appearance,
    page: Page,
    seen: Seen,
    /// The icon of the opened file.
    icon: Option<Image>,
    /// The app that the owner is asked about before it is removed.
    removing: Option<String>,
    job: Option<Job>,
    pub error: String,
    close: bool,
}

fn button_id(action: &str, of: &str) -> ElementId {
    ElementId::new(&format!("{action} {of}"))
}

fn size(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb < 1000.0 {
        tr!("{n} MB", n = format!("{mb:.0}"))
    } else {
        let gb = mb / 1000.0;
        tr!("{n} GB", n = format!("{gb:.1}"))
    }
}

fn file_name(file: &Path) -> String {
    file.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into()
}

fn picture(icon: Option<&Image>, size: f32) -> Element {
    match icon {
        Some(icon) => image(icon).size(size, size),
        None => ui_icon(UiIcon::AppWindow, size),
    }
}

fn look_at(library: &Library) -> Seen {
    let apps = library.apps();
    let icon = |app: &App| Some((app.id.clone(), bundle::load(&library.icon(&app.id))?));
    Seen {
        icons: apps.iter().filter_map(icon).collect(),
        trusted: library.trusted(),
        apps,
    }
}

fn read(library: &Library, file: &Path) -> Result<Done, String> {
    let scratch = library.scratch();
    let bundle = bundle::read(file, &scratch)?;
    let shown = scratch.with_extension("png");
    let icon = std::fs::write(&shown, &bundle.icon)
        .ok()
        .and_then(|()| bundle::load(&shown));
    let _ = std::fs::remove_file(shown);
    Ok(Done::Read(Box::new((bundle, icon))))
}

impl AppImages {
    pub(crate) fn new(
        library: Option<Library>,
        look: Appearance,
        file: Option<PathBuf>,
    ) -> AppImages {
        let mut window = AppImages {
            look,
            page: Page::List,
            seen: Seen::default(),
            icon: None,
            removing: None,
            job: None,
            error: String::new(),
            close: false,
            library,
        };
        if window.library.is_none() {
            let app = |id: &str, name: &str, version: &str| App {
                id: id.into(),
                name: name.into(),
                version: version.into(),
                file: format!("/home/alex/Applications/{name}.AppImage").into(),
            };
            window.seen.apps = vec![
                app("freecad", "FreeCAD", "1.1.1"),
                app("krita", "Krita", ""),
            ];
            window.seen.trusted = vec!["/home/alex/Downloads/balena.AppImage".into()];
            if let Some(file) = file {
                let sample = Bundle {
                    id: "krita".into(),
                    name: "Krita".into(),
                    version: "5.3".into(),
                    size: 412_000_000,
                    ..Bundle::default()
                };
                window.page = Page::Ask(file, Some(Box::new(sample)));
            }
            return window;
        }
        if let Some(file) = file {
            let of = file.clone();
            window.page = Page::Ask(file, None);
            window.start(tr!("Reading the file…"), move |library| {
                read(library, &of)
            });
        } else {
            window.look_again();
        }
        window
    }

    fn start(
        &mut self,
        text: String,
        task: impl FnOnce(&Library) -> Result<Done, String> + Send + 'static,
    ) {
        let Some(library) = self.library.clone() else {
            return;
        };
        let (send, done) = mpsc::channel();
        self.job = Some(Job { text, done });
        std::thread::spawn(move || drop(send.send(task(&library))));
    }

    fn look_again(&mut self) {
        self.start(tr!("Looking for apps…"), |library| {
            Ok(Done::Seen(look_at(library)))
        });
    }

    /// Starts a file, after having it start without a question from now on when `always`.
    fn play(&mut self, file: &Path, always: bool) {
        self.error.clear();
        if self.library.is_none() {
            self.close = true;
            return;
        }
        let file = file.to_owned();
        self.start(tr!("Starting…"), move |library| {
            run::start(&file, library)?;
            if always {
                library.trust(&file, true)?;
            }
            Ok(Done::Started)
        });
    }

    fn add(&mut self, file: &Path, bundle: &Bundle) {
        self.error.clear();
        if self.library.is_none() {
            self.page = Page::Added(App {
                id: bundle.id.clone(),
                name: bundle.name.clone(),
                version: bundle.version.clone(),
                file: file.into(),
            });
            return;
        }
        let (file, bundle) = (file.to_owned(), bundle.clone());
        self.start(tr!("Adding it to your apps…"), move |library| {
            let app = library.add(&bundle, &file)?;
            // The app is in place, so a list that can't be written is no failure.
            let _ = library.trust(&file, false);
            Ok(Done::Added(app))
        });
    }

    fn poll(&mut self, cx: &mut Cx) {
        let Some(job) = &self.job else { return };
        let done = match job.done.try_recv() {
            Err(TryRecvError::Empty) => {
                cx.request_redraw_after(Duration::from_millis(60));
                return;
            }
            Err(TryRecvError::Disconnected) => Err(tr!("Something went wrong.")),
            Ok(done) => done,
        };
        self.job = None;
        match done {
            Ok(Done::Read(read)) => {
                self.icon = read.1;
                if let Page::Ask(_, bundle) = &mut self.page {
                    *bundle = Some(Box::new(read.0));
                }
                // To know whether it is another version of an added app.
                self.look_again();
            }
            Ok(Done::Seen(seen)) => self.seen = seen,
            Ok(Done::Added(app)) => self.page = Page::Added(app),
            Ok(Done::Removed) => self.look_again(),
            Ok(Done::Started) => self.close = true,
            Err(error) => self.error = error,
        }
        cx.request_redraw();
    }

    fn notes(&self) -> Vec<Element> {
        let mut notes = Vec::new();
        if !self.error.is_empty() {
            notes.push(callout(&tr!("That didn't work"), &self.error, Tone::Danger));
        }
        if let Some(job) = &self.job {
            notes.push(muted(&job.text));
        }
        notes
    }

    fn ask(&mut self, file: &Path, bundle: Option<&Bundle>) -> Element {
        let body = column().padding(20.0).gap(14.0);
        let close = btn_ghost(&tr!("Cancel"));
        self.close |= close.clicked();
        let Some(bundle) = bundle else {
            return body
                .child(heading(&file_name(file), 2))
                .children(self.notes())
                .child(row().child(spacer()).child(close));
        };
        let before = self.seen.apps.iter().find(|app| app.id == bundle.id);
        let mut facts = vec![size(bundle.size), file_name(file)];
        if !bundle.version.is_empty() {
            facts.insert(0, tr!("Version {version}", version = bundle.version));
        }
        let (title, hint, word) = match before {
            None => (
                tr!("Add to my apps"),
                tr!(
                    "Moves it to the Applications folder and shows it in the start menu and \
                     Spotlight."
                ),
                tr!("Add"),
            ),
            Some(app) => (
                tr!("Update the app"),
                match &*app.version {
                    "" => tr!("Takes the place of the {name} you have.", name = app.name),
                    version => tr!(
                        "Takes the place of {name} {version}.",
                        name = app.name,
                        version = version
                    ),
                },
                tr!("Update"),
            ),
        };
        let busy = self.job.is_some();
        let add = btn_primary(&word).disabled(busy);
        let once = btn_outline(&tr!("Run once")).disabled(busy);
        let always = btn_outline(&tr!("Always run")).disabled(busy);
        if add.clicked() {
            self.add(file, bundle);
        } else if once.clicked() {
            self.play(file, false);
        } else if always.clicked() {
            self.play(file, true);
        }
        let rows = vec![
            settings_row(&title, &hint, add),
            settings_row(&tr!("Run once"), &tr!("Asks again next time."), once),
            settings_row(
                &tr!("Don't ask again"),
                &tr!("Opening this file starts it right away from now on. It stays where it is."),
                always,
            ),
        ];
        body.child(
            row()
                .gap(14.0)
                .align_center()
                .child(picture(self.icon.as_ref(), 56.0))
                .child(
                    column()
                        .gap(4.0)
                        .child(heading(&bundle.name, 1))
                        .child(muted(&facts.join(" · "))),
                ),
        )
        .children(self.notes())
        .child(settings_section(
            &tr!("What do you want to do?"),
            &tr!(
                "It can read and change your files, like any other program. Only open what you \
                 trust."
            ),
            rows,
        ))
        .child(row().child(spacer()).child(close))
    }

    fn added(&mut self, app: &App) -> Element {
        let busy = self.job.is_some();
        let start = btn_primary(&tr!("Start")).disabled(busy);
        let close = btn_ghost(&tr!("Close"));
        self.close |= close.clicked();
        if start.clicked() {
            self.play(&app.file, false);
        }
        column()
            .padding(20.0)
            .gap(14.0)
            .child(
                row()
                    .gap(14.0)
                    .align_center()
                    .child(picture(self.icon.as_ref(), 56.0))
                    .child(heading(&tr!("{name} is in your apps", name = app.name), 1)),
            )
            .child(muted(&tr!(
                "Find it in the start menu and Spotlight. To remove it, open AppImages there."
            )))
            .children(self.notes())
            .child(row().gap(8.0).child(spacer()).child(close).child(start))
    }

    fn list(&mut self) -> Element {
        let mut body = column()
            .padding(20.0)
            .gap(12.0)
            .child(heading(&tr!("AppImages"), 1))
            .children(self.notes());
        let busy = self.job.is_some();
        for app in self.seen.apps.clone() {
            let asked = self.removing.as_ref() == Some(&app.id);
            let facts = match &*app.version {
                _ if asked => tr!("This deletes the app. What it saved stays."),
                "" => String::new(),
                version => version.to_owned(),
            };
            let mut line = row()
                .gap(12.0)
                .align_center()
                .child(picture(self.seen.icons.get(&app.id), 32.0))
                .child(heading(&app.name, 3))
                .child(muted(&facts))
                .child(spacer());
            if asked {
                let keep = btn_ghost(&tr!("Keep")).id(button_id("Keep", &app.id));
                let delete = btn_primary(&tr!("Delete"))
                    .id(button_id("Delete", &app.id))
                    .disabled(busy);
                if keep.clicked() {
                    self.removing = None;
                } else if delete.clicked() {
                    self.removing = None;
                    self.error.clear();
                    if self.library.is_none() {
                        self.seen.apps.retain(|a| a.id != app.id);
                    }
                    self.start(tr!("Removing it…"), move |library| {
                        library.remove(&app).map(|()| Done::Removed)
                    });
                }
                line = line.child(keep).child(delete);
            } else {
                let remove = btn_ghost(&tr!("Remove")).id(button_id("Remove", &app.id));
                let start = btn_outline(&tr!("Start"))
                    .id(button_id("Start", &app.id))
                    .disabled(busy);
                if remove.clicked() {
                    self.removing = Some(app.id.clone());
                } else if start.clicked() {
                    self.play(&app.file, false);
                }
                line = line.child(remove).child(start);
            }
            body = body.child(card().full_width().shrink(0.0).child(line));
        }
        if self.seen.apps.is_empty() && !busy {
            body = body.child(empty_state(
                &tr!("No AppImages"),
                &tr!("Open an .AppImage file in Files to run it or add it here."),
                None,
            ));
        }
        let mut rows = Vec::new();
        for file in self.seen.trusted.clone() {
            let place = file.parent().unwrap_or(&file).display().to_string();
            let again = btn_outline(&tr!("Ask again"))
                .id(button_id("Ask again", &file.to_string_lossy()))
                .disabled(busy);
            rows.push((file_name(&file), place, again.clicked(), again, file));
        }
        if !rows.is_empty() {
            let mut shown = Vec::new();
            for (name, place, clicked, again, file) in rows {
                if clicked {
                    self.error.clear();
                    self.seen.trusted.retain(|f| *f != file);
                    self.start(tr!("Saving…"), move |library| {
                        library.trust(&file, false).map(|()| Done::Removed)
                    });
                }
                shown.push(settings_row(&name, &place, again));
            }
            body = body.child(settings_section(&tr!("Start without asking"), "", shown));
        }
        body
    }

    /// What a click can change, to draw another frame after it.
    fn state(&self) -> impl PartialEq + use<> {
        let page = match &self.page {
            Page::List => 0,
            Page::Ask(..) => 1,
            Page::Added(_) => 2,
        };
        let shown = (self.seen.apps.len(), self.seen.trusted.len());
        let waits = (self.job.is_some(), self.close);
        (
            page,
            shown,
            waits,
            self.removing.clone(),
            self.error.clone(),
        )
    }

    fn draw(&mut self) -> Element {
        let body = match std::mem::replace(&mut self.page, Page::List) {
            Page::List => self.list(),
            Page::Ask(file, bundle) => {
                let body = self.ask(&file, bundle.as_deref());
                // Adding a sample goes to the next page at once.
                if matches!(self.page, Page::List) {
                    self.page = Page::Ask(file, bundle);
                }
                body
            }
            Page::Added(app) => {
                let body = self.added(&app);
                self.page = Page::Added(app);
                body
            }
        };
        scroll_y("appimages").full_size().child(body)
    }
}

impl View for AppImages {
    fn render(&mut self, cx: &mut Cx) -> Element {
        self.poll(cx);
        tess_ui::use_theme(cx, self.look.theme());
        let before = self.state();
        let root = ornate(|| self.draw());
        if before != self.state() {
            cx.request_redraw();
        }
        if self.close {
            cx.close();
        }
        column()
            .full_size()
            .background(self.look.window_fill())
            .child(root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use g1::ui::{InputEvent, MouseButton, Point, Size, Theme, Ui};
    use g1::uic::ThemePreset;

    const WINDOW: Size = Size::new(600.0, 1200.0);

    struct Zoomed<'a>(&'a mut AppImages, f32);

    impl View for Zoomed<'_> {
        fn render(&mut self, cx: &mut Cx) -> Element {
            let root = self.0.render(cx);
            self.1 = cx.zoom();
            root
        }
    }

    fn click(ui: &mut Ui, app: &mut AppImages, id: &str) {
        let mut zoomed = Zoomed(app, 1.0);
        for _ in 0..3 {
            ui.frame(&mut zoomed, WINDOW, 1.0, 1.0 / 60.0);
        }
        let zoom = zoomed.1;
        let r = ui
            .rect_of(ElementId::new(id))
            .or_else(|| ui.rect_of(ElementId::new(id).child(1)))
            .or_else(|| ui.rect_of(ElementId::new(id).child(0)))
            .unwrap_or_else(|| panic!("missing {id}"));
        ui.push_event(InputEvent::MouseMoved(Point::new(
            (r.x + r.width / 2.0) * zoom,
            (r.y + r.height / 2.0) * zoom,
        )));
        ui.push_event(InputEvent::MouseDown(MouseButton::Left));
        ui.push_event(InputEvent::MouseUp(MouseButton::Left));
        for _ in 0..2 {
            ui.frame(app, WINDOW, 1.0, 1.0 / 60.0);
        }
    }

    fn sample(look: Appearance, file: bool) -> AppImages {
        AppImages::new(None, look, file.then(|| "/tmp/krita.AppImage".into()))
    }

    #[test]
    fn a_file_is_added_or_run() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = sample(Appearance::default(), true);
        // Krita is an app already, so this is another version.
        click(&mut ui, &mut app, "Update");
        assert!(matches!(&app.page, Page::Added(app) if app.version == "5.3"));
        assert!(!app.close);
        click(&mut ui, &mut app, "Start");
        assert!(app.close);
        for run in ["Run once", "Always run", "Cancel"] {
            let mut ui = Ui::new(Theme::dark());
            let mut app = sample(Appearance::default(), true);
            click(&mut ui, &mut app, run);
            assert!(app.close, "{run}");
        }
    }

    #[test]
    fn removing_asks_first() {
        let mut ui = Ui::new(Theme::dark());
        let mut app = sample(Appearance::default(), false);
        click(&mut ui, &mut app, "Remove krita");
        assert_eq!(app.seen.apps.len(), 2);
        click(&mut ui, &mut app, "Delete krita");
        assert_eq!(app.seen.apps.len(), 1);
        let file = "Ask again /home/alex/Downloads/balena.AppImage";
        click(&mut ui, &mut app, file);
        assert!(app.seen.trusted.is_empty());
    }

    #[test]
    fn draws_in_every_theme() {
        for preset in ThemePreset::ALL {
            for file in [true, false] {
                let look = Appearance {
                    preset,
                    ..Default::default()
                };
                let mut ui = Ui::new(Theme::dark());
                ui.frame(&mut sample(look, file), WINDOW, 1.0, 1.0 / 60.0);
            }
        }
    }
}
