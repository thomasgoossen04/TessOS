//! What the owner sees of a model: it turns, moves and comes closer with the mouse, and a click chooses
//! a part.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use g1::ui::{
    Cursor, Cx, DrawCommand, Element, ElementId, Image, InputEvent, MouseButton, Point, Rect,
    canvas, column, label, row, spacer,
};
use g1::uic::{Size, UiIcon, Variant, btn, empty_state, muted, ui_icon_button};

use super::draw::{Camera, Drawn, Look, draw};
use super::scene::{Scene, dot, sub};
use super::{CORNER, Stamp, blender, stamp, summary};
use crate::changes::tip;
use crate::loaded::Loaded;
use crate::plugin::{Link, Page, Viewer};

/// How often the file is looked at.
const FOLLOW: Duration = Duration::from_millis(500);
/// How long the picture stays coarse after the last movement.
const REST: Duration = Duration::from_millis(140);
/// How far the mouse may move in a click.
const CLICK: f32 = 4.0;
/// The most pixels a picture has along a side.
const LARGEST: f32 = 2400.0;

/// A mouse button that is held on the model.
struct Held {
    button: MouseButton,
    from: Point,
    has_moved: bool,
}

/// What a picture was drawn for.
#[derive(Clone, PartialEq)]
struct Shot {
    camera: Camera,
    size: (usize, usize),
    samples: usize,
    version: u64,
    chosen: Option<u32>,
    hidden: Vec<bool>,
}

pub(crate) struct ModelView {
    page: Page,
    /// Counts the versions of the file, and the one that shows.
    version: u64,
    shown: Option<u64>,
    reading: Loaded<u64, (Scene, Vec<(PathBuf, Stamp)>)>,
    files: Vec<(PathBuf, Stamp)>,
    looked: Instant,
    error: String,
    scene: Option<Scene>,
    camera: Option<Camera>,
    held: Option<Held>,
    mouse: Point,
    moved: Option<Instant>,
    /// By name, so that they last over new versions.
    chosen: Option<String>,
    hidden: BTreeSet<String>,
    picture: Option<(Shot, Drawn, Image)>,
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
        ModelView {
            page: page.clone(),
            version: 0,
            shown: None,
            reading: Loaded::default(),
            files: Vec::new(),
            looked: Instant::now(),
            error: String::new(),
            scene: None,
            camera: None,
            held: None,
            mouse: Point::new(0.0, 0.0),
            moved: None,
            chosen: None,
            hidden: BTreeSet::new(),
            picture: None,
            link: None,
        }
    }

    /// Reads the file again when it changed.
    fn follow(&mut self, cx: &Cx) {
        if self.shown == Some(self.version) && self.looked.elapsed() >= FOLLOW {
            self.looked = Instant::now();
            if self.files.iter().any(|(path, was)| stamp(path) != *was) {
                self.version += 1;
            }
        }
        if self.shown == Some(self.version) {
            return;
        }
        let (version, path) = (self.version, self.page.path.clone());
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
                self.scene = Some(std::mem::take(scene));
                self.files = std::mem::take(files);
            }
            let gone = |name: &String| self.part(name).is_none();
            if self.chosen.as_ref().is_some_and(gone) {
                self.choose(None);
            }
        } else {
            self.files = files(&self.page.path);
        }
    }

    fn part(&self, name: &str) -> Option<u32> {
        let parts = &self.scene.as_ref()?.parts;
        let at = parts.iter().position(|part| part.name == name)?;
        Some(at as u32)
    }

    /// Chooses a part, which its agent can ask for.
    fn choose(&mut self, name: Option<String>) {
        self.page.note(name.as_deref().unwrap_or_default());
        self.chosen = name;
    }

    /// Shows all of the model from a side.
    fn stand(&mut self, yaw: f32, pitch: f32, area: Rect) {
        if let Some(scene) = &self.scene {
            let aspect = area.width / area.height;
            self.camera = Some(Camera::fit(yaw, pitch, scene.low, scene.high, aspect));
        }
    }

    fn input(&mut self, cx: &Cx, id: ElementId, area: Rect) {
        let is_over = cx.is_hovered(id);
        let is_moving_it = cx.modifiers().shift;
        for event in cx.events() {
            match event {
                InputEvent::MouseMoved(to) => {
                    let (x, y) = (to.x - self.mouse.x, to.y - self.mouse.y);
                    self.mouse = to;
                    let (Some(held), Some(camera)) = (&mut self.held, &mut self.camera) else {
                        continue;
                    };
                    let far = (to.x - held.from.x).abs().max((to.y - held.from.y).abs());
                    if !held.has_moved && far < CLICK {
                        continue;
                    }
                    held.has_moved = true;
                    self.moved = Some(Instant::now());
                    if held.button == MouseButton::Left && !is_moving_it {
                        camera.yaw -= x * 0.008;
                        camera.pitch = (camera.pitch + y * 0.008).clamp(-1.55, 1.55);
                    } else {
                        camera.pan(x, y, area.height);
                    }
                }
                InputEvent::MouseDown(button) if is_over && self.held.is_none() => {
                    self.held = Some(Held {
                        button,
                        from: self.mouse,
                        has_moved: false,
                    });
                }
                InputEvent::MouseUp(button) => {
                    let Some(held) = self.held.take_if(|held| held.button == button) else {
                        continue;
                    };
                    if button == MouseButton::Left && !held.has_moved {
                        self.choose(self.part_at(held.from, area));
                    }
                }
                InputEvent::Scroll { y, .. } if is_over => {
                    if let (Some(camera), Some(scene)) = (&mut self.camera, &self.scene) {
                        let size = sub(scene.high, scene.low);
                        let size = dot(size, size).sqrt().max(1e-4);
                        let to = camera.distance * 0.88f32.powf(y);
                        camera.distance = to.clamp(size * 0.01, size * 20.0);
                        self.moved = Some(Instant::now());
                    }
                }
                _ => {}
            }
        }
        // It can come up outside of the window.
        if !cx.mouse_down() && matches!(&self.held, Some(held) if held.button == MouseButton::Left)
        {
            self.held = None;
        }
    }

    fn part_at(&self, at: Point, area: Rect) -> Option<String> {
        let (_, drawn, _) = self.picture.as_ref()?;
        let place = |v: f32, size: usize| (v * size as f32).max(0.0) as usize;
        let x = place((at.x - area.x) / area.width, drawn.width);
        let y = place((at.y - area.y) / area.height, drawn.height);
        let part = *drawn.parts.get(y * drawn.width + x.min(drawn.width - 1))?;
        let part = self.scene.as_ref()?.parts.get(part as usize)?;
        (x < drawn.width).then(|| part.name.clone())
    }

    fn paint(&mut self, cx: &mut Cx, area: Rect) -> Vec<DrawCommand> {
        let resting = self.moved.is_none_or(|moved| moved.elapsed() >= REST);
        if !resting {
            cx.request_redraw_after(REST);
        }
        let chosen = self.chosen.as_ref().and_then(|name| self.part(name));
        let (Some(scene), Some(camera)) = (&self.scene, self.camera) else {
            return Vec::new();
        };
        let most = LARGEST / area.width.max(area.height);
        let scale = cx.scale().min(most);
        let shot = Shot {
            camera,
            size: (
                (area.width * scale) as usize,
                (area.height * scale) as usize,
            ),
            samples: if resting { 2 } else { 1 },
            version: self.shown.unwrap_or(0),
            chosen,
            hidden: scene
                .parts
                .iter()
                .map(|part| self.hidden.contains(&part.name))
                .collect(),
        };
        if self.picture.as_ref().is_none_or(|(was, ..)| *was != shot) {
            let mut drawn = draw(
                scene,
                &Look {
                    camera,
                    width: shot.size.0,
                    height: shot.size.1,
                    samples: shot.samples,
                    hidden: &shot.hidden,
                    chosen,
                },
            );
            let pixels = std::mem::take(&mut drawn.pixels);
            let image = Image::from_rgba(drawn.width as u32, drawn.height as u32, pixels);
            self.picture = Some((shot, drawn, image));
        }
        let whole = Rect::new(0.0, 0.0, area.width, area.height);
        let image = self.picture.as_ref().map(|(_, _, image)| image.clone());
        image
            .map(|image| DrawCommand::Image {
                image,
                rect: whole,
                clip: whole,
                corner_radius: 0.0,
                opacity: 1.0,
            })
            .into_iter()
            .collect()
    }

    /// What is chosen and what can be done with it, and the sides to look from.
    fn tools(&mut self, cx: &mut Cx, id: &str, area: Option<Rect>) -> Element {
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
        let chosen = self.chosen.clone();
        let of = chosen.as_ref().and_then(|name| {
            let scene = self.scene.as_ref()?;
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
            let mention = btn("Mention", Variant::Outline, Size::Sm)
                .id(ElementId::new(&format!("model mention {id}")));
            if mention.clicked() {
                self.link = Some(Link::Mention(name.clone()));
            }
            bar = bar.child(tip(
                &format!("model mention tip {id}"),
                "Put the name of this part in the agent's prompt",
                mention,
            ));
            let (hide, hides) = button("hide", UiIcon::EyeOff, "Hide this part");
            if hides {
                self.hidden.insert(name);
                self.choose(None);
                cx.request_redraw();
            }
            bar = bar.child(hide);
        } else {
            let about = self.scene.as_ref().map(summary).unwrap_or_default();
            bar = bar.child(text.child(muted(&about).nowrap()));
        }
        if !self.hidden.is_empty() {
            let (show, shows) = button("show", UiIcon::Eye, "Show every part again");
            if shows {
                self.hidden.clear();
                cx.request_redraw();
            }
            bar = bar.child(show);
        }
        bar = bar.child(spacer().width(4.0).grow(0.0));
        for (what, name, yaw, pitch) in [
            ("front", "Front", 0.0, 0.0),
            ("side", "Side", std::f32::consts::FRAC_PI_2, 0.0),
            ("top", "Top", 0.0, 1.55),
        ] {
            let side = btn(name, Variant::Ghost, Size::Sm)
                .id(ElementId::new(&format!("model {what} {id}")))
                .shrink(0.0);
            if let (true, Some(area)) = (side.clicked(), area) {
                self.stand(yaw, pitch, area);
                cx.request_redraw();
            }
            bar = bar.child(side);
        }
        let (fit, fits) = button("fit", UiIcon::Maximize, "Show all of it");
        if let (true, Some(area)) = (fits, area) {
            let (yaw, pitch) = self
                .camera
                .map_or(CORNER, |camera| (camera.yaw, camera.pitch));
            self.stand(yaw, pitch, area);
            cx.request_redraw();
        }
        bar.child(fit)
    }
}

impl Viewer for ModelView {
    fn view(&mut self, cx: &mut Cx, id: &str) -> Element {
        self.follow(cx);
        cx.request_redraw_after(FOLLOW);
        let middle = || {
            column()
                .grow(1.0)
                .full_width()
                .padding(20.0)
                .justify_center()
        };
        if !self.error.is_empty() {
            return middle().child(empty_state("Nothing to show", &self.error, None));
        }
        if self.scene.is_none() {
            return middle().child(muted("Reading…"));
        }
        let of = ElementId::new(&format!("model {id}"));
        let area = cx
            .rect_of(of)
            .filter(|area| area.width >= 1.0 && area.height >= 1.0);
        let mut commands = Vec::new();
        if let Some(area) = area {
            if self.camera.is_none() {
                self.stand(CORNER.0, CORNER.1, area);
            }
            self.input(cx, of, area);
        } else {
            cx.request_redraw();
        }
        let tools = self.tools(cx, id, area);
        if let Some(area) = area {
            commands = self.paint(cx, area);
        }
        let cursor = if self.held.is_some() {
            Cursor::Grabbing
        } else {
            Cursor::Default
        };
        let model = canvas(commands).id(of).capture_input().cursor(cursor);
        column()
            .grow(1.0)
            .full_width()
            .child(model.grow(1.0).full_width())
            .child(tools)
    }

    fn take_link(&mut self) -> Option<Link> {
        self.link.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::Scratch;
    use crate::model::draw::NOBODY;
    use crate::model::scene::tests::{BOXES, boxes};
    use g1::ui::{Theme, Ui, View};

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
        window.until(|view| view.picture.is_some());
        window
    }

    #[test]
    fn the_mouse_turns_moves_and_chooses() {
        let scratch = Scratch::new("model-mouse");
        let mut window = open(&scratch);
        let camera = |window: &Window| window.app.0.camera.expect("a camera");
        let (middle, right) = (Point::new(300.0, 200.0), Point::new(360.0, 200.0));
        let first = camera(&window);

        window.drag(middle, right, MouseButton::Left);
        let turned = camera(&window);
        assert!(turned.yaw < first.yaw && turned.target == first.target);
        assert_eq!(window.app.0.chosen, None, "a drag is no click");
        window.drag(middle, right, MouseButton::Middle);
        let moved = camera(&window);
        assert!(moved.yaw == turned.yaw && moved.target != turned.target);
        window.frame(&[InputEvent::Scroll { x: 0.0, y: 2.0 }]);
        assert!(camera(&window).distance < moved.distance);

        window.app.0.camera = Some(first);
        window.frame(&[]);
        window.drag(middle, middle, MouseButton::Left);
        let chosen = window.app.0.chosen.clone().expect("a part");
        assert_eq!(window.app.0.page.noted(), chosen);
        window.drag(
            Point::new(5.0, 5.0),
            Point::new(5.0, 5.0),
            MouseButton::Left,
        );
        assert_eq!(window.app.0.chosen, None, "nothing is there");
        assert_eq!(window.app.0.page.noted(), "");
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
        let camera = window.app.0.camera;
        window.app.0.choose(Some("Lid".into()));
        window.app.0.hidden.insert("Foot".into());
        let write = |text: &str| std::fs::write(scratch.0.join("boxes.obj"), text).expect("write");
        write(&BOXES.replace("v -1 3 -1", "v -1 5 -1"));
        window.until(|view| view.scene.as_ref().is_some_and(|s| s.high[1] == 5.0));
        assert_eq!(window.app.0.camera, camera);
        assert_eq!(window.app.0.chosen.as_deref(), Some("Lid"));
        let parts = &window.app.0.picture.as_ref().expect("a picture").1.parts;
        assert!(
            parts.iter().all(|part| [1, NOBODY].contains(part)),
            "still hidden"
        );
        write(&BOXES.replace("o Lid", "o Cover"));
        window.until(|view| view.chosen.is_none());
        write("nothing");
        window.until(|view| !view.error.is_empty());
        write(BOXES);
        window.until(|view| view.error.is_empty() && view.shown == Some(view.version));
    }
}
