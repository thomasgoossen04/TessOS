//! A model in a window: it turns, moves and comes closer with the mouse, and a click names a part.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use g1::ui::{
    Cursor, Cx, DrawCommand, Element, ElementId, Image, InputEvent, MouseButton, Point, Rect,
    canvas,
};

use super::CORNER;
use super::draw::{Camera, Drawn, Look, draw};
use super::scene::{Scene, dot, sub};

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

/// Keep one for as long as the model shows.
#[derive(Default)]
pub struct Stage {
    scene: Option<Scene>,
    /// Counts the scenes it was given.
    version: u64,
    /// Where it is seen from; none until it was shown once.
    pub camera: Option<Camera>,
    /// The part that is marked, by name, so that it lasts over new versions.
    pub chosen: Option<String>,
    /// The parts that are left out, by name.
    pub hidden: BTreeSet<String>,
    area: Option<Rect>,
    held: Option<Held>,
    mouse: Point,
    moved: Option<Instant>,
    clicked: Option<Option<String>>,
    picture: Option<(Shot, Drawn, Image)>,
}

impl Stage {
    pub fn scene(&self) -> Option<&Scene> {
        self.scene.as_ref()
    }

    /// Shows another model or a new version of it, from where the last one was seen.
    pub fn set_scene(&mut self, scene: Scene) {
        self.scene = Some(scene);
        self.version += 1;
    }

    /// The number of the part with this name.
    pub fn part(&self, name: &str) -> Option<u32> {
        let parts = &self.scene.as_ref()?.parts;
        let at = parts.iter().position(|part| part.name == name)?;
        Some(at as u32)
    }

    /// What was drawn last, without its pixels.
    pub fn drawn(&self) -> Option<&Drawn> {
        self.picture.as_ref().map(|(_, drawn, _)| drawn)
    }

    /// What was clicked since the last call: a part, or none beside the model.
    pub fn take_click(&mut self) -> Option<Option<String>> {
        self.clicked.take()
    }

    /// Shows all of the model from a side.
    pub fn stand(&mut self, yaw: f32, pitch: f32) {
        if let (Some(scene), Some(area)) = (&self.scene, self.area) {
            let aspect = area.width / area.height;
            self.camera = Some(Camera::fit(yaw, pitch, scene.low, scene.high, aspect));
        }
    }

    /// Shows all of the model from the side it is seen from.
    pub fn fit(&mut self) {
        let (yaw, pitch) = self
            .camera
            .map_or(CORNER, |camera| (camera.yaw, camera.pitch));
        self.stand(yaw, pitch);
    }

    /// Comes closer, or goes away with a factor above 1.
    pub fn approach(&mut self, factor: f32) {
        if let (Some(camera), Some(scene)) = (&mut self.camera, &self.scene) {
            let size = sub(scene.high, scene.low);
            let size = dot(size, size).sqrt().max(1e-4);
            camera.distance = (camera.distance * factor).clamp(size * 0.01, size * 20.0);
            self.moved = Some(Instant::now());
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
                        self.clicked = Some(self.part_at(held.from, area));
                    }
                }
                InputEvent::Scroll { y, .. } if is_over => self.approach(0.88f32.powf(y)),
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
            version: self.version,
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

    /// The model as an element that fills the space its parent gives it.
    pub fn view(&mut self, cx: &mut Cx, id: &str) -> Element {
        let id = ElementId::new(id);
        self.area = cx
            .rect_of(id)
            .filter(|area| area.width >= 1.0 && area.height >= 1.0);
        let mut commands = Vec::new();
        if let Some(area) = self.area {
            if self.camera.is_none() {
                self.stand(CORNER.0, CORNER.1);
            }
            self.input(cx, id, area);
            commands = self.paint(cx, area);
        } else {
            cx.request_redraw();
        }
        let cursor = if self.held.is_some() {
            Cursor::Grabbing
        } else {
            Cursor::Default
        };
        let model = canvas(commands).id(id).capture_input().cursor(cursor);
        model.grow(1.0).full_width()
    }
}
