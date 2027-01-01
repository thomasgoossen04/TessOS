//! What the owner sees of a model: it turns, moves and comes closer with the mouse, and a click chooses
//! a part.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use g1::ui::{Cx, Element, ElementId, column, label, row, spacer};
use g1::uic::{Size, UiIcon, Variant, btn, empty_state, muted, tr, ui_icon_button};

use tess_preview::model::{Scene, Stage, summary};

use super::{Stamp, blender, making, stamp};
use crate::changes::tip;
use crate::loaded::Loaded;
use crate::plugin::{Link, Page, Viewer};

/// How often the file is looked at.
const FOLLOW: Duration = Duration::from_millis(500);
pub(crate) struct ModelView {
    page: Option<Page>,
    /// Counts the versions of the file, and the one that shows.
    version: u64,
    shown: Option<u64>,
    reading: Loaded<u64, (Scene, Vec<(PathBuf, Stamp)>)>,
    files: Vec<(PathBuf, Stamp)>,
    looked: Instant,
    error: String,
    stage: Stage,
    link: Option<Link>,
}

/// The files that change how a model looks.
fn files(path: &std::path::Path) -> Vec<(PathBuf, Stamp)> {
    let with = ["mtl", "bin"].map(|kind| path.with_extension(kind));
    let all = std::iter::once(path.to_owned()).chain(with);
    all.map(|path| (path.clone(), stamp(&path))).collect()
}

impl ModelView {
    pub(crate) fn new(page: &Page) -> ModelView {
        Self::empty(Some(page.clone()))
    }

    pub(crate) fn snapshot(scene: Scene) -> ModelView {
        let mut view = Self::empty(None);
        view.stage.set_scene(scene);
        view
    }

    fn empty(page: Option<Page>) -> ModelView {
        ModelView {
            page,
            version: 0,
            shown: None,
            reading: Loaded::default(),
            files: Vec::new(),
            looked: Instant::now(),
            error: String::new(),
            stage: Stage::default(),
            link: None,
        }
    }

    /// Reads the file again when it changed.
    fn follow(&mut self, cx: &mut Cx) {
        let Some(page) = &self.page else { return };
        cx.request_redraw_after(FOLLOW);
        if self.shown == Some(self.version) && self.looked.elapsed() >= FOLLOW {
            self.looked = Instant::now();
            if self.files.iter().any(|(path, was)| stamp(path) != *was) {
                self.version += 1;
            }
        }
        if self.shown == Some(self.version) {
            return;
        }
        let (version, path) = (self.version, page.path.clone());
        self.reading.want(Some(&cx.waker()), version, move || {
            let files = files(&path);
            blender::load(&path).map(|scene| (scene, files))
        });
        match self.reading.get() {
            Some((of, answer)) if *of == version => {
                self.error = answer.err().unwrap_or_default().to_owned();
            }
            _ => return,
        }
        self.shown = Some(version);
        if self.error.is_empty() {
            if let Some((scene, files)) = self.reading.value_mut() {
                self.stage.set_scene(std::mem::take(scene));
                self.files = std::mem::take(files);
            }
            let gone = |name: &String| self.stage.part(name).is_none();
            if self.stage.chosen.as_ref().is_some_and(gone) {
                self.choose(None);
            }
        } else {
            self.files = files(&page.path);
        }
    }

    /// Chooses a part, which its agent can ask for.
    fn choose(&mut self, name: Option<String>) {
        if let Some(page) = &self.page {
            page.note(name.as_deref().unwrap_or_default());
        }
        self.stage.chosen = name;
    }

    /// What is chosen and what can be done with it, and the sides to look from.
    fn tools(&mut self, cx: &mut Cx, id: &str) -> Element {
        let button = |what: &str, icon: UiIcon, about: &str| {
            let name = format!("model {what} {id}");
            let button =
                ui_icon_button(&name, icon, Variant::Ghost, Size::Sm).id(ElementId::new(&name));
            let clicked = button.clicked();
            (tip(&format!("{name} tip"), about, button), clicked)
        };
        let mut bar = row()
            .gap(6.0)
            .padding_xy(10.0, 5.0)
            .align_center()
            .shrink(0.0);
        let path = self.page.as_ref().map(|page| &page.path);
        let busy = making().into_iter().find(|made| Some(&made.model) == path);
        if let Some(made) = busy {
            let stop = btn(&tr!("Stop"), Variant::Outline, Size::Sm)
                .id(ElementId::new(&format!("model stop {id}")));
            if stop.clicked() {
                made.stop();
            }
            let says = made.says();
            let says = row().grow(1.0).clip().child(label(says).nowrap());
            return bar.child(says).child(stop);
        }
        let chosen = self.stage.chosen.clone();
        let of = chosen.as_ref().and_then(|name| {
            let scene = self.stage.scene()?;
            let part = scene.parts.iter().find(|part| part.name == *name)?;
            let material = scene.materials.get(part.material as usize)?;
            Some(material.name.clone())
        });
        let text = row().gap(8.0).grow(1.0).clip().align_center();
        if let (Some(name), Some(material)) = (chosen, of) {
            bar = bar.child(
                text.child(label(name.clone()).nowrap())
                    .child(muted(&material).nowrap()),
            );
            if self.page.is_some() {
                let mention = btn(&tr!("Mention"), Variant::Outline, Size::Sm)
                    .id(ElementId::new(&format!("model mention {id}")));
                if mention.clicked() {
                    self.link = Some(Link::Mention(name.clone()));
                }
                bar = bar.child(tip(
                    &format!("model mention tip {id}"),
                    &tr!("Put the name of this part in the agent's prompt"),
                    mention,
                ));
            }
            let (hide, hides) = button("hide", UiIcon::EyeOff, &tr!("Hide this part"));
            if hides {
                self.stage.hidden.insert(name);
                self.choose(None);
                cx.request_redraw();
            }
            bar = bar.child(hide);
        } else {
            let about = self.stage.scene().map(summary).unwrap_or_default();
            bar = bar.child(text.child(muted(&about).nowrap()));
        }
        if !self.stage.hidden.is_empty() {
            let (show, shows) = button("show", UiIcon::Eye, &tr!("Show every part again"));
            if shows {
                self.stage.hidden.clear();
                cx.request_redraw();
            }
            bar = bar.child(show);
        }
        bar = bar.child(spacer().width(4.0).grow(0.0));
        for (what, name, yaw, pitch) in [
            ("front", tr!("Front"), 0.0, 0.0),
            ("side", tr!("Side"), std::f32::consts::FRAC_PI_2, 0.0),
            ("top", tr!("Top"), 0.0, 1.55),
        ] {
            let side = btn(&name, Variant::Ghost, Size::Sm)
                .id(ElementId::new(&format!("model {what} {id}")))
                .shrink(0.0);
            if side.clicked() {
                self.stage.stand(yaw, pitch);
                cx.request_redraw();
            }
            bar = bar.child(side);
        }
        let (fit, fits) = button("fit", UiIcon::Maximize, &tr!("Show all of it"));
        if fits {
            self.stage.fit();
            cx.request_redraw();
        }
        bar.child(fit)
    }
}

impl Viewer for ModelView {
    fn view(&mut self, cx: &mut Cx, id: &str) -> Element {
        self.follow(cx);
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
        if self.stage.scene().is_none() {
            return middle().child(muted(&tr!("Reading…")));
        }
        let model = self.stage.view(cx, &format!("model {id}"));
        if let Some(part) = self.stage.take_click() {
            self.choose(part);
            cx.request_redraw();
        }
        column()
            .grow(1.0)
            .full_width()
            .child(model)
            .child(self.tools(cx, id))
    }

    fn take_link(&mut self) -> Option<Link> {
        self.link.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::Scratch;
    use crate::model::tests::{BOXES, boxes};
    use g1::ui::{InputEvent, MouseButton, Point, Theme, Ui, View};
    use tess_preview::model::draw::NOBODY;

    struct Shown(ModelView);

    impl View for Shown {
        fn render(&mut self, cx: &mut Cx) -> Element {
            let page = self.0.view(cx, "page");
            column().full_size().child(page)
        }
    }

    struct Window {
        ui: Ui,
        app: Shown,
    }

    impl Window {
        fn frame(&mut self, events: &[InputEvent]) {
            for event in events {
                self.ui.push_event(event.clone());
            }
            let size = g1::ui::Size::new(600.0, 440.0);
            self.ui.frame(&mut self.app, size, 1.0, 0.016);
        }

        fn until(&mut self, done: impl Fn(&ModelView) -> bool) {
            for _ in 0..500 {
                self.frame(&[]);
                if done(&self.app.0) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("version {:?} {}", self.app.0.shown, self.app.0.error);
        }

        /// Presses at a point, and lets go at another.
        fn drag(&mut self, from: Point, to: Point, button: MouseButton) {
            self.frame(&[InputEvent::MouseMoved(from)]);
            self.frame(&[InputEvent::MouseDown(button)]);
            self.frame(&[InputEvent::MouseMoved(to)]);
            self.frame(&[InputEvent::MouseUp(button)]);
            self.frame(&[]);
        }
    }

    fn open(scratch: &Scratch) -> Window {
        let path = boxes(scratch);
        let ids = ["models".to_owned()];
        let page = Page::find(
            &path.to_string_lossy(),
            std::slice::from_ref(&scratch.0),
            &ids,
        )
        .expect("a page");
        let mut window = Window {
            ui: Ui::new(Theme::dark()),
            app: Shown(ModelView::new(&page)),
        };
        window.until(|view| view.stage.drawn().is_some());
        window
    }

    #[test]
    fn the_mouse_turns_moves_and_chooses() {
        let scratch = Scratch::new("model-mouse");
        let mut window = open(&scratch);
        let camera = |window: &Window| window.app.0.stage.camera.expect("a camera");
        let (middle, right) = (Point::new(300.0, 200.0), Point::new(360.0, 200.0));
        let first = camera(&window);

        window.drag(middle, right, MouseButton::Left);
        let turned = camera(&window);
        assert!(turned.yaw < first.yaw && turned.target == first.target);
        assert_eq!(window.app.0.stage.chosen, None, "a drag is no click");
        window.drag(middle, right, MouseButton::Middle);
        let moved = camera(&window);
        assert!(moved.yaw == turned.yaw && moved.target != turned.target);
        window.frame(&[InputEvent::Scroll { x: 0.0, y: 2.0 }]);
        assert!(camera(&window).distance < moved.distance);

        window.app.0.stage.camera = Some(first);
        window.frame(&[]);
        window.drag(middle, middle, MouseButton::Left);
        let chosen = window.app.0.stage.chosen.clone().expect("a part");
        assert_eq!(window.app.0.page.as_ref().expect("page").noted(), chosen);
        window.drag(
            Point::new(5.0, 5.0),
            Point::new(5.0, 5.0),
            MouseButton::Left,
        );
        assert_eq!(window.app.0.stage.chosen, None, "nothing is there");
        assert_eq!(window.app.0.page.as_ref().expect("page").noted(), "");
    }

    #[test]
    fn a_new_version_keeps_the_camera_and_what_is_still_there() {
        let scratch = Scratch::new("model-follow");
        let mut window = open(&scratch);
        window.drag(
            Point::new(300.0, 200.0),
            Point::new(340.0, 220.0),
            MouseButton::Left,
        );
        let camera = window.app.0.stage.camera;
        window.app.0.choose(Some("Lid".into()));
        window.app.0.stage.hidden.insert("Foot".into());
        let write = |text: &str| std::fs::write(scratch.0.join("boxes.obj"), text).expect("write");
        write(&BOXES.replace("v -1 3 -1", "v -1 5 -1"));
        window.until(|view| view.stage.scene().is_some_and(|s| s.high[1] == 5.0));
        assert_eq!(window.app.0.stage.camera, camera);
        assert_eq!(window.app.0.stage.chosen.as_deref(), Some("Lid"));
        let parts = &window.app.0.stage.drawn().expect("a picture").parts;
        assert!(
            parts.iter().all(|part| [1, NOBODY].contains(part)),
            "still hidden"
        );
        write(&BOXES.replace("o Lid", "o Cover"));
        window.until(|view| view.stage.chosen.is_none());
        write("nothing");
        window.until(|view| !view.error.is_empty());
        write(BOXES);
        window.until(|view| view.error.is_empty() && view.shown == Some(view.version));
    }
}
