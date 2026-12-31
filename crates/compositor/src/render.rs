//! Frames: what each screen shows, from the front to the back, and when it is drawn.

use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::time::Duration;

use g1::ui::SoftwareRenderer;
use smithay::backend::allocator::Fourcc;
use smithay::backend::drm::DrmNode;
use smithay::backend::renderer::element::surface::{
    WaylandSurfaceRenderElement, render_elements_from_surface_tree,
};
use smithay::backend::renderer::element::{
    Element, Id, Kind, RenderElement, RenderElementStates, default_primary_scanout_output_compare,
};
use smithay::backend::renderer::gles::{GlesError, GlesRenderer, GlesTexture};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::{Bind, Frame, ImportMem, ImportMemWl, Offscreen, Renderer};
use smithay::desktop::layer_map_for_output;
use smithay::desktop::utils::{
    OutputPresentationFeedback, send_frames_surface_tree,
    surface_presentation_feedback_flags_from_states, surface_primary_scanout_output,
    take_presentation_feedback_surface_tree, update_surface_primary_scanout_output,
    with_surfaces_surface_tree,
};
use smithay::input::pointer::{CursorIcon, CursorImageStatus, CursorImageSurfaceData};
use smithay::output::Output;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::GlobalId;
use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{
    Buffer, Logical, Monotonic, Physical, Point, Rectangle, Size, Time, Transform,
};
use smithay::wayland::commit_timing::CommitTimerBarrierStateUserData;
use smithay::wayland::compositor::{CompositorHandler, with_states};
use smithay::wayland::dmabuf::{DmabufFeedback, SurfaceDmabufFeedbackState};
use smithay::wayland::fifo::FifoBarrierCachedState;
use smithay::wayland::presentation::Refresh;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::wlr_layer::Layer as Level;

use crate::anim::Moving;
use crate::blur::{Level as Picture, Settings, SharedFrost};
use crate::config::Gradient;
use crate::desk::{Full, Monitor, Rect, Sides, Win, WinId, Ws};
use crate::filter::{Filter, Filtered};
use crate::shell::popups;
use crate::state::State;

pub(crate) use crate::paint::Part;
use crate::paint::{Clip, Frosted, Shaders, What, settle_frost};

type Area = Rectangle<i32, Physical>;

/// The names of the parts of a window or panel that aren't its own picture.
pub(crate) mod mark {
    pub(crate) const RING: u8 = 0;
    pub(crate) const SHADOW: u8 = 1;
    pub(crate) const GLASS: u8 = 2;
    pub(crate) const DIM: u8 = 3;
    pub(crate) const BAR: u8 = 4;
    pub(crate) const STRIP: u8 = 5;
    pub(crate) const TITLE: u8 = 6;
    /// And the two after it.
    pub(crate) const BUTTON: u8 = 7;
    pub(crate) const CURSOR: u8 = 10;
    pub(crate) const AROUND: u8 = 11;
    pub(crate) const PRIVATE: u8 = 12;
    pub(crate) const FILTER: u8 = 13;
    pub(crate) const GLOW: u8 = 14;
    /// And those after it: two for each tab.
    pub(crate) const TABS: u8 = 32;
    /// And those after it: the glass of popups.
    pub(crate) const POPUPS: u8 = 128;
}

/// What draws, on the graphics card that all screens share.
pub(crate) struct Gfx {
    pub(crate) renderer: GlesRenderer,
    pub(crate) shaders: Rc<Shaders>,
    pub(crate) brush: SoftwareRenderer,
    pub(crate) node: Option<DrmNode>,
    /// What programs hear about buffers, unless their window fills a monitor.
    pub(crate) feedback: Option<DmabufFeedback>,
    /// The path of the screen shader and, if it works, the shader.
    pub(crate) filter: Option<(String, Option<Rc<Filter>>)>,
}

impl Gfx {
    pub(crate) fn new(mut renderer: GlesRenderer, node: Option<DrmNode>) -> Result<Gfx, GlesError> {
        Ok(Gfx {
            shaders: Rc::new(Shaders::new(&mut renderer)?),
            renderer,
            brush: SoftwareRenderer::new(),
            node,
            feedback: None,
            filter: None,
        })
    }

    /// Those that programs may use besides the two that all have to know.
    pub(crate) fn shm_formats(&self) -> Vec<wl_shm::Format> {
        let known = [wl_shm::Format::Argb8888, wl_shm::Format::Xrgb8888];
        let all = self.renderer.shm_formats();
        all.filter(|format| !known.contains(format)).collect()
    }

    /// A picture of premultiplied BGRA rows.
    pub(crate) fn image(&mut self, pixels: &[u8], size: (i32, i32)) -> Option<GlesTexture> {
        let made = self
            .renderer
            .import_memory(pixels, Fourcc::Argb8888, size.into(), false);
        made.map_err(|problem| tracing::warn!("no picture: {problem}"))
            .ok()
    }

    /// A part whose looks change when `of` does.
    pub(crate) fn part(
        &self,
        look: &Look,
        which: u8,
        of: impl Hash,
        rect: Area,
        alpha: f32,
        what: What,
    ) -> Part {
        let (id, commit) = look.stamp(which, of);
        Part {
            id,
            commit,
            rect,
            alpha,
            clip: None,
            crop: None,
            what,
            kind: Kind::Unspecified,
            show_through: false,
            shaders: self.shaders.clone(),
        }
    }
}

struct Mark {
    which: u8,
    id: Id,
    commit: CommitCounter,
    of: u64,
    frost: SharedFrost,
}

/// Lasting names for the parts drawn around something, which tell a frame from the one before.
#[derive(Default)]
pub(crate) struct Look(RefCell<Vec<Mark>>);

impl Look {
    fn with<T>(&self, which: u8, change: impl FnOnce(&mut Mark) -> T) -> T {
        let mut marks = self.0.borrow_mut();
        let at = marks.iter().position(|mark| mark.which == which);
        let at = at.unwrap_or_else(|| {
            marks.push(Mark {
                which,
                id: Id::new(),
                commit: CommitCounter::default(),
                of: 0,
                frost: SharedFrost::default(),
            });
            marks.len() - 1
        });
        change(&mut marks[at])
    }

    fn stamp(&self, which: u8, of: impl Hash) -> (Id, CommitCounter) {
        let mut hasher = DefaultHasher::new();
        of.hash(&mut hasher);
        let of = hasher.finish();
        self.with(which, |mark| {
            if mark.of != of {
                mark.of = of;
                mark.commit.increment();
            }
            (mark.id.clone(), mark.commit)
        })
    }

    fn frost(&self, which: u8) -> SharedFrost {
        self.with(which, |mark| mark.frost.clone())
    }
}

/// One workspace taking the place of another, or fingers moving between them.
#[derive(Debug, Clone)]
pub(crate) struct Slide {
    pub(crate) from: Ws,
    pub(crate) to: Ws,
    /// 1 when the new one comes from the right or from below.
    pub(crate) side: f64,
    pub(crate) at: Moving<f64>,
    /// Whether fingers hold it.
    pub(crate) held: bool,
}

/// A monitor as something to draw on.
pub(crate) struct Screen {
    pub(crate) output: Output,
    /// Whether it shows that the screen is locked, and nothing else.
    pub(crate) shows_lock: bool,
    /// Whether something on it changed.
    pub(crate) dirty: bool,
    /// Whether a frame is on its way, or there was nothing new and it is not time for the next.
    pub(crate) waiting: bool,
    /// Whether it is switched off to save power.
    pub(crate) asleep: bool,
    /// The monitor whose picture it shows instead of its own.
    pub(crate) mirror: String,
    pub(crate) vrr: i32,
    pub(crate) shown: Option<Ws>,
    pub(crate) slide: Option<Slide>,
    pub(crate) special: Option<String>,
    /// How far the special workspace has come.
    pub(crate) special_at: Moving<f64>,
    /// The blurred wallpaper that glass shares.
    wall: SharedFrost,
    look: Look,
    /// The picture before the shader of the owner.
    unfiltered: Rc<RefCell<Option<Picture>>>,
    /// The window that knows which buffers this screen could show without drawing.
    tuned: Option<WlSurface>,
    /// When something that moves by itself wants the next frame.
    wake: Option<Duration>,
    pub(crate) frames: u64,
    pub(crate) global: Option<GlobalId>,
    /// Space that the config keeps free of windows.
    pub(crate) reserved: Sides,
}

impl Screen {
    pub(crate) fn new(output: Output) -> Screen {
        Screen {
            output,
            shows_lock: false,
            dirty: true,
            waiting: false,
            asleep: false,
            mirror: String::new(),
            vrr: 0,
            shown: None,
            slide: None,
            special: None,
            special_at: Moving::new(0.),
            wall: SharedFrost::default(),
            look: Look::default(),
            unfiltered: Rc::default(),
            tuned: None,
            wake: None,
            frames: 0,
            global: None,
            reserved: Sides::default(),
        }
    }

    /// How long one of its pictures stays.
    pub(crate) fn refresh(&self) -> Duration {
        let rate = self
            .output
            .current_mode()
            .map_or(60_000, |mode| mode.refresh);
        Duration::from_secs_f64(1000. / f64::from(rate.max(1000)))
    }
}

/// Where a piece of the desktop is on a screen.
#[derive(Debug, Clone)]
pub(crate) struct Canvas {
    pub(crate) name: String,
    pub(crate) rect: Rect,
    pub(crate) scale: f64,
    pub(crate) now: Duration,
}

impl Canvas {
    fn along(&self, at: f64, start: i32) -> i32 {
        ((at - f64::from(start)) * self.scale).round() as i32
    }

    pub(crate) fn px(&self, rect: Rect) -> Area {
        let point = |x: i32, y: i32| {
            Point::<i32, Physical>::from((
                self.along(x.into(), self.rect.x),
                self.along(y.into(), self.rect.y),
            ))
        };
        let (a, b) = (point(rect.x, rect.y), point(rect.right(), rect.bottom()));
        Area::new(a, (b.x - a.x, b.y - a.y).into())
    }

    pub(crate) fn point(&self, x: f64, y: f64) -> Point<i32, Physical> {
        (self.along(x, self.rect.x), self.along(y, self.rect.y)).into()
    }

    pub(crate) fn whole(&self) -> Area {
        self.px(self.rect)
    }

    pub(crate) fn len(&self, size: f64) -> f64 {
        size * self.scale
    }
}

/// What goes along with a frame until it is on the monitor.
pub(crate) struct Shown {
    pub(crate) feedback: OutputPresentationFeedback,
    pub(crate) lock: bool,
}

fn grown(area: Area, by: i32) -> Area {
    Area::new(
        (area.loc.x - by, area.loc.y - by).into(),
        (area.size.w + 2 * by, area.size.h + 2 * by).into(),
    )
}

/// The pictures of a surface and of those in it.
fn surfaces(
    gfx: &mut Gfx,
    surface: &WlSurface,
    at: Point<i32, Physical>,
    scale: f64,
    alpha: f32,
    kind: Kind,
) -> Vec<Part> {
    let found: Vec<WaylandSurfaceRenderElement<GlesRenderer>> =
        render_elements_from_surface_tree(&mut gfx.renderer, surface, at, scale, 1., kind);
    let shaders = &gfx.shaders;
    let part = |element: WaylandSurfaceRenderElement<GlesRenderer>| Part {
        id: element.id().clone(),
        commit: CommitCounter::default(),
        rect: element.geometry(scale.into()),
        alpha: element.alpha() * alpha,
        clip: None,
        crop: None,
        kind,
        what: What::Surface(Rc::new(element)),
        show_through: false,
        shaders: shaders.clone(),
    };
    found.into_iter().map(part).collect()
}

/// Whether nothing shines through any of these within `area`.
fn is_solid(parts: &[Part], area: Area) -> bool {
    let mut left = vec![area];
    for part in parts {
        let regions = part.opaque_regions(1.0.into());
        let regions = regions.iter().map(|region| {
            let mut region = *region;
            region.loc += part.rect.loc;
            region
        });
        left = Rectangle::subtract_rects_many(left, regions);
    }
    left.is_empty()
}

struct Glass {
    settings: Settings,
    /// The shared picture of the wallpaper, if that is enough.
    shared: Option<SharedFrost>,
}

/// Frosted glass over `shape`, or where `mask` is less transparent than it says.
fn glass(
    gfx: &mut Gfx,
    canvas: &Canvas,
    look: &Look,
    (which, shape): (u8, Area),
    alpha: f32,
    glass: &Glass,
    mask: Option<(&Part, f32)>,
) -> Option<Part> {
    let whole = canvas.whole();
    let rect = match &glass.shared {
        Some(_) => shape,
        None => grown(shape, glass.settings.reach()).intersection(whole)?,
    };
    let mask = match mask {
        Some((part, least)) => match &part.what {
            What::Surface(surface) => Some((surface.clone(), least)),
            _ => None,
        },
        None => None,
    };
    let frost = Frosted {
        settings: glass.settings,
        cache: glass.shared.clone().unwrap_or_else(|| look.frost(which)),
        shape,
        shared: glass.shared.is_some().then_some(whole),
        mask,
        of: 0,
    };
    Some(gfx.part(look, which, 0, rect, alpha, What::Frost(frost)))
}

fn ring(gradient: Gradient, rect: Area, width: f32) -> What {
    let (sin, cos) = gradient.angle.to_radians().sin_cos();
    let (w, h) = (rect.size.w as f32 / 2., rect.size.h as f32 / 2.);
    let reach = (w * cos).abs() + (h * sin).abs();
    What::Ring {
        width,
        from: gradient.from,
        to: gradient.to,
        toward: (cos * reach, sin * reach),
    }
}

impl State {
    pub(crate) fn screen(&self, name: &str) -> Option<usize> {
        self.screens.iter().position(|s| s.output.name() == name)
    }

    fn canvas(&self, at: usize) -> Option<Canvas> {
        let output = &self.screens.get(at)?.output;
        Some(Canvas {
            name: output.name(),
            rect: self.desk.monitor(&output.name())?.rect,
            scale: output.current_scale().fractional_scale(),
            now: self.now(),
        })
    }

    pub(crate) fn redraw(&mut self) {
        for screen in &mut self.screens {
            screen.dirty = true;
        }
    }

    pub(crate) fn redraw_output(&mut self, output: &Output) {
        let name = output.name();
        for screen in &mut self.screens {
            if screen.output == *output || screen.mirror == name {
                screen.dirty = true;
            }
        }
    }

    fn redraw_named(&mut self, name: &str) {
        if let Some(at) = self.screen(name) {
            let output = self.screens[at].output.clone();
            self.redraw_output(&output);
        }
    }

    /// Draws the monitors again that show a surface or what it belongs to.
    pub(crate) fn redraw_surface(&mut self, surface: &WlSurface) {
        let root = crate::shell::root_of(surface);
        let mut names: Vec<String> = Vec::new();
        if self.cursor_surface() == Some(&root) || self.drag_icon.as_ref() == Some(&root) {
            self.redraw_pointer();
            return;
        }
        if let Some((output, _)) = self
            .lock
            .surfaces
            .iter()
            .find(|(_, s)| *s.wl_surface() == root)
        {
            names.push(output.name());
        } else if let Some(id) = self.window_of(&root) {
            if let Some(shell) = self.windows.get_mut(&id) {
                shell.commits += 1;
            }
            if let Some(win) = self.desk.win(id).filter(|w| self.desk.is_visible(w)) {
                let frame = self.desk.frame(win, &self.style());
                let home = self.desk.monitor_of(&win.ws).map(|m| m.name.clone());
                let all = self.desk.monitors.iter();
                let touched =
                    all.filter(|m| Some(&m.name) == home.as_ref() || m.rect.overlaps(frame));
                names.extend(touched.map(|m| m.name.clone()));
            }
        } else {
            let base = self.popups.find_popup(&root);
            let base = base.and_then(|p| smithay::desktop::find_popup_root_surface(&p).ok());
            let base = base.unwrap_or(root);
            let layer = self.layers.iter().find(|l| *l.surface.wl_surface() == base);
            match layer {
                Some(layer) => names.push(layer.output.name()),
                // An X11 menu or something of the sort.
                None => return self.redraw(),
            }
        }
        if names.is_empty() {
            // Nobody sees it, so nothing has to wait for a picture of it.
            self.release(std::slice::from_ref(surface), self.now());
        }
        for name in names {
            self.redraw_named(&name);
        }
    }

    fn cursor_surface(&self) -> Option<&WlSurface> {
        match &self.cursor {
            CursorImageStatus::Surface(surface) => Some(surface),
            _ => None,
        }
    }

    /// Draws the pointer again, once what goes on is done: Smithay may be holding the pointer now.
    pub(crate) fn redraw_pointer(&mut self) {
        self.pointer_stale = true;
    }

    pub(crate) fn mark_pointer(&mut self) {
        if !std::mem::take(&mut self.pointer_stale) {
            return;
        }
        let at = self.pointer.current_location();
        let names: Vec<String> = self
            .desk
            .monitors
            .iter()
            .filter(|m| {
                let around = m.rect.grow(Sides::all(64));
                around.contains(at.x, at.y) || self.pointer_was == Some(m.id)
            })
            .map(|m| m.name.clone())
            .collect();
        self.pointer_was = self.desk.monitor_at(at.x, at.y).map(|m| m.id);
        for name in names {
            self.redraw_named(&name);
        }
    }

    /// Notices that a monitor shows another workspace, and moves from one to the other.
    pub(crate) fn slide_workspaces(&mut self) {
        let now = self.now();
        let glide = self.glide("workspacesIn");
        let (special_in, special_out) = (
            self.glide("specialWorkspaceIn"),
            self.glide("specialWorkspaceOut"),
        );
        for screen in &mut self.screens {
            let Some(monitor) = self.desk.monitor(&screen.output.name()) else {
                continue;
            };
            let old = screen.shown.replace(monitor.active.clone());
            if let Some(old) = old.filter(|old| *old != monitor.active) {
                let already = screen.slide.as_ref().filter(|s| s.to == monitor.active);
                match already {
                    Some(_) => {
                        if let Some(slide) = &mut screen.slide {
                            slide.held = false;
                            slide.at.go(1., now, glide);
                        }
                    }
                    None => {
                        let mut at = Moving::new(0.);
                        at.go(1., now, glide);
                        screen.slide = Some(Slide {
                            side: if old < monitor.active { 1. } else { -1. },
                            from: old,
                            to: monitor.active.clone(),
                            at,
                            held: false,
                        });
                    }
                }
            }
            let there = monitor.special.is_some();
            if there {
                screen.special.clone_from(&monitor.special);
            }
            let (goal, glide) = if there {
                (1., special_in)
            } else {
                (0., special_out)
            };
            screen.special_at.go(goal, now, glide);
        }
    }

    /// The windows on a monitor from the back to the front, moved by pixels of the desktop, with
    /// how solid they are.
    fn windows_on(&self, screen: &Screen, monitor: &Monitor, now: Duration) -> Vec<Seen> {
        let style = self.style();
        let motion = self.config.motions.get("workspacesIn");
        let vertical = motion.style.contains("vert");
        let fades = motion.style.contains("fade");
        let part = motion.style.split_whitespace().nth(1);
        let part = part.and_then(|p| p.trim_end_matches('%').parse::<f64>().ok());
        let far = match (fades, part) {
            (true, None) => 0.,
            (true, Some(part)) => part / 100.,
            _ => 1.,
        };
        let mut seen = Vec::new();
        let level = |w: &Win| i32::from(w.floating || w.full != Full::None);
        let mut add = |ws: &Ws, part: f64, alpha: f64| {
            let size = if vertical {
                monitor.rect.h
            } else {
                monitor.rect.w
            };
            let by = (part * far * f64::from(size)).round() as i32;
            let shift = if vertical { (0, by) } else { (by, 0) };
            let mut wins: Vec<&Win> = self
                .desk
                .windows_of(ws)
                .filter(|w| !w.pinned && self.desk.is_tab_shown(w))
                .collect();
            wins.sort_by_key(|w| level(w));
            seen.extend(wins.into_iter().map(|w| Seen {
                id: w.id,
                shift,
                alpha,
                special: ws.is_special(),
            }));
        };
        match &screen.slide {
            Some(slide) => {
                let at = slide.at.at(now);
                let fade = |part: f64| if fades { part.clamp(0., 1.) } else { 1. };
                add(&slide.from, -at * slide.side, fade(1. - at));
                add(&slide.to, (1. - at) * slide.side, fade(at));
            }
            None => add(&monitor.active, 0., 1.),
        }
        // Floating windows of other monitors that reach over the edge, and pinned ones.
        for win in &self.desk.wins {
            let home = self
                .desk
                .monitor_of(&win.ws)
                .is_some_and(|m| m.id == monitor.id);
            let reaches = || self.desk.frame(win, &style).overlaps(monitor.rect);
            let from_beside = !home && win.floating && self.desk.is_visible(win) && reaches();
            if (win.pinned && home) || from_beside {
                seen.push(Seen {
                    id: win.id,
                    shift: (0, 0),
                    alpha: 1.,
                    special: false,
                });
            }
        }
        let at = screen.special_at.at(now);
        if let Some(name) = screen.special.as_ref().filter(|_| at > 0.) {
            let ws = Ws::Special(name.clone());
            let mut wins: Vec<&Win> = self.desk.windows_of(&ws).collect();
            wins.retain(|w| self.desk.is_tab_shown(w));
            wins.sort_by_key(|w| level(w));
            let slides = self.config.motions.get("specialWorkspace").style;
            let by = if slides.contains("slide") {
                (-(1. - at) * f64::from(monitor.rect.h)).round() as i32
            } else {
                0
            };
            seen.extend(wins.into_iter().map(|w| Seen {
                id: w.id,
                shift: (0, by),
                alpha: at.clamp(0., 1.),
                special: true,
            }));
        }
        seen
    }

    fn glass_settings(&self) -> Settings {
        let of = |name: &str| self.config.num(&format!("decoration.blur.{name}"));
        Settings {
            size: of("size").clamp(1., 64.) as f32,
            passes: (of("passes") as usize).clamp(1, 8) + 1,
            noise: of("noise") as f32,
            contrast: of("contrast") as f32,
            brightness: of("brightness") as f32,
            vibrancy: of("vibrancy") as f32,
        }
    }

    /// The frame, the bar and the pictures of a window, the front first.
    pub(crate) fn window_parts(&mut self, id: WinId, screen: &str) -> Vec<Part> {
        let found = self
            .screen(screen)
            .and_then(|at| Some((at, self.canvas(at)?)));
        let Some((at, canvas)) = found else {
            return Vec::new();
        };
        let style = self.style();
        let settings = self.glass_settings();
        let config = &self.config;
        let num = |name: &str| config.num(name);
        let (shadow, reach) = (
            config.bool("decoration.shadow.enabled"),
            num("decoration.shadow.range").clamp(0., 200.),
        );
        let shadow_color = config.gradient("decoration.shadow.color").from;
        let shadow_color = match config.gradient("decoration.shadow.color_inactive") {
            other
                if self.desk.focused != Some(id)
                    && config.is_set("decoration.shadow.color_inactive") =>
            {
                other.from
            }
            _ => shadow_color,
        };
        let shadow_power = if config.bool("decoration.shadow.sharp") {
            0.
        } else {
            num("decoration.shadow.render_power").clamp(1., 4.) as f32
        };
        let shadow_scale = num("decoration.shadow.scale").clamp(0., 1.);
        let shadow_offset = {
            let text = config.text("decoration.shadow.offset");
            let mut parts = text.split_whitespace().map(|part| part.parse::<f64>());
            match (parts.next(), parts.next()) {
                (Some(Ok(x)), Some(Ok(y))) => (x, y),
                _ => (0., 0.),
            }
        };
        let glow = {
            let own = config.gradient("decoration.glow.color");
            let other = "decoration.glow.color_inactive";
            let gradient = if self.desk.focused != Some(id) && config.is_set(other) {
                config.gradient(other)
            } else {
                own
            };
            let reach = num("decoration.glow.range").clamp(0., 100.);
            let power = num("decoration.glow.render_power").clamp(1., 4.) as f32;
            let on = config.bool("decoration.glow.enabled") && reach > 0.;
            on.then_some((gradient, reach, power))
        };
        let dim = if config.bool("decoration.dim_inactive") && self.desk.focused != Some(id) {
            num("decoration.dim_strength").clamp(0., 1.) as f32
        } else {
            0.
        };
        let blur_popups =
            config.bool("decoration.blur.enabled") && config.bool("decoration.blur.popups");
        let popup_least = num("decoration.blur.popups_ignorealpha") as f32;
        let xray = config.bool("decoration.blur.xray");
        let optimized = config.bool("decoration.blur.new_optimizations");
        let tabs = Tabs::read(config);
        let titles: Vec<(WinId, String)> = {
            let tabs = self.desk.tabs(id);
            let wins = tabs.iter().filter_map(|tab| self.desk.win(*tab));
            wins.map(|w| (w.id, w.title.clone())).collect()
        };

        let State {
            gfx,
            windows,
            desk,
            titlebars,
            screens,
            ..
        } = self;
        let (Some(win), Some(shell)) = (desk.win(id), windows.get_mut(&id)) else {
            return Vec::new();
        };
        let focused = desk.focused == Some(id);
        let now = canvas.now;
        let place = shell.place.at(now);
        let sides = desk.frame_sides(win, &style, win.floating);
        let border = if sides == Sides::default() {
            0
        } else {
            sides.bottom
        };
        let inner = place.grow(Sides {
            top: sides.top - border,
            ..Sides::default()
        });
        let radius = canvas.len(shell.rounding) as f32;
        let clip = Clip {
            rect: canvas.px(inner),
            radius,
        };
        let content = canvas.px(place);
        let alpha = shell.alpha.at(now) as f32;
        let mut parts: Vec<Part> = Vec::new();
        if self.captures.making.is_some() && shell.private {
            let what = What::Fill([0., 0., 0., 1.]);
            let mut part = gfx.part(&shell.look, mark::PRIVATE, 0, clip.rect, alpha, what);
            part.clip = Some(clip);
            return vec![part];
        }
        let picture = Glass {
            settings,
            shared: (shell.xray.unwrap_or(xray) || optimized && !win.floating)
                .then(|| screens[at].wall.clone()),
        };

        let Some(surface) = shell.window.wl_surface().map(|s| s.into_owned()) else {
            return parts;
        };
        for (at, (popup, offset)) in popups(&surface).into_iter().enumerate() {
            let place = Point::<i32, Logical>::from((place.x, place.y));
            let at_ = (place + offset - popup.geometry().loc).to_f64();
            let mut own = surfaces(
                gfx,
                popup.wl_surface(),
                canvas.point(at_.x, at_.y),
                canvas.scale,
                alpha,
                Kind::Unspecified,
            );
            let shines = own
                .first()
                .filter(|p| blur_popups && !is_solid(&own, p.rect));
            if let Some(first) = shines {
                let which = mark::POPUPS + at.min(100) as u8;
                let mask = Some((first, popup_least));
                let made = glass(
                    gfx,
                    &canvas,
                    &shell.look,
                    (which, first.rect),
                    alpha,
                    &picture,
                    mask,
                );
                own.extend(made);
            }
            parts.append(&mut own);
        }
        let from_popups = parts.len();

        if let Some((gradient, reach, power)) = glow
            && win.full != Full::Fullscreen
        {
            let reach = canvas.len(reach) as f32;
            let What::Ring {
                from, to, toward, ..
            } = ring(gradient, clip.rect, 0.)
            else {
                unreachable!()
            };
            let what = What::Glow {
                reach,
                power,
                from,
                to,
                toward,
            };
            let bits = [from, to].map(|c| c.map(f32::to_bits));
            let of = (
                bits,
                gradient.angle.to_bits(),
                reach.to_bits(),
                power.to_bits(),
            );
            let of = (of, clip.radius.to_bits());
            let mut part = gfx.part(&shell.look, mark::GLOW, of, clip.rect, alpha, what);
            part.clip = Some(clip);
            parts.push(part);
        }
        if dim > 0. {
            let what = What::Fill([0., 0., 0., dim]);
            let mut part = gfx.part(&shell.look, mark::DIM, dim.to_bits(), clip.rect, 1., what);
            part.clip = Some(clip);
            parts.push(part);
        }
        let geometry = shell.window.geometry();
        let corner = canvas.point(
            f64::from(place.x) - f64::from(geometry.loc.x),
            f64::from(place.y) - f64::from(geometry.loc.y),
        );
        let mut own = surfaces(
            gfx,
            &surface,
            corner,
            canvas.scale,
            shell.opacity,
            Kind::Unspecified,
        );
        if shell.place.is_moving(now) && geometry.size.w > 0 && geometry.size.h > 0 {
            // The program draws in its new size at once, so on the way there its picture is
            // made larger or smaller.
            let by = (
                f64::from(place.w) / f64::from(geometry.size.w),
                f64::from(place.h) / f64::from(geometry.size.h),
            );
            if by != (1., 1.) {
                for part in &mut own {
                    let stretch = |at: i32, from: i32, by: f64| {
                        from + (f64::from(at - from) * by).round() as i32
                    };
                    let (a, b) = (part.rect.loc, part.rect.loc + part.rect.size.to_point());
                    let a = (
                        stretch(a.x, content.loc.x, by.0),
                        stretch(a.y, content.loc.y, by.1),
                    );
                    let b = (
                        stretch(b.x, content.loc.x, by.0),
                        stretch(b.y, content.loc.y, by.1),
                    );
                    part.rect = Area::new(a.into(), (b.0 - a.0, b.1 - a.1).into());
                }
            }
        }
        for part in &mut own {
            part.clip = Some(clip);
            part.crop = Some(content);
        }
        let solid = is_solid(
            &own.iter()
                .cloned()
                .map(|part| Part { clip: None, ..part })
                .collect::<Vec<_>>(),
            content,
        );
        parts.append(&mut own);

        let has_bar = win.floating && !win.bare && win.full != Full::Fullscreen;
        let bar_height = style.bar.filter(|_| has_bar && sides.top > 0).unwrap_or(0);
        if win.group.is_some() && sides.top > 0 && style.tabs > 0 {
            let rect = Rect::new(inner.x, inner.y + bar_height, inner.w, style.tabs);
            let all = tabs.parts(
                gfx,
                &canvas,
                &mut shell.tabs,
                &shell.look,
                rect,
                clip,
                &titles,
                id,
            );
            parts.extend(all);
        }
        if bar_height > 0 {
            let rect = Rect::new(inner.x, inner.y, inner.w, bar_height);
            let (look, bar) = (&shell.look, &mut shell.bar);
            parts.extend(titlebars.parts(gfx, &canvas, look, bar, rect, clip, &win.title, focused));
        }
        for part in &mut parts[from_popups..] {
            part.alpha *= alpha;
        }
        // The border goes around the content, so it is behind only what reaches over it.
        if border > 0 {
            let width = canvas.len(border.into()).round().max(1.);
            let rect = grown(clip.rect, width as i32);
            let gradient = shell.border;
            let bits = [gradient.from, gradient.to].map(|c| c.map(f32::to_bits));
            let what = ring(gradient, rect, width as f32);
            let of = (bits, gradient.angle.to_bits(), radius.to_bits());
            let mut part = gfx.part(&shell.look, mark::RING, of, rect, alpha, what);
            part.clip = Some(clip);
            parts.push(part);
        }
        let clear = !solid || shell.opacity < 1.;
        let bar_clear = bar_height > 0 && titlebars.blurs();
        if shell.blur && (clear || bar_clear) && alpha > 0. {
            let bar = Rect::new(inner.x, inner.y, inner.w, bar_height);
            let shape = match (clear, bar_clear) {
                (true, true) => clip.rect,
                (true, false) => content,
                _ => canvas.px(bar),
            };
            let look = &shell.look;
            if let Some(mut part) = glass(
                gfx,
                &canvas,
                look,
                (mark::GLASS, shape),
                alpha,
                &picture,
                None,
            ) {
                part.clip = Some(clip);
                parts.push(part);
            }
        }
        if shadow && shell.shadow && reach > 0. && win.full != Full::Fullscreen {
            let width = canvas.len(border.into()).round() as i32;
            let around = grown(clip.rect, width);
            let reach = canvas.len(reach);
            let shrink = |side: i32| (f64::from(side) * (1. - shadow_scale) / 2.).round() as i32;
            let by = (shrink(around.size.w), shrink(around.size.h));
            let mut cast = Area::new(
                (around.loc.x + by.0, around.loc.y + by.1).into(),
                (around.size.w - 2 * by.0, around.size.h - 2 * by.1).into(),
            );
            cast.loc.x += canvas.len(shadow_offset.0).round() as i32;
            cast.loc.y += canvas.len(shadow_offset.1).round() as i32;
            let rect = grown(cast, reach.ceil() as i32);
            let what = What::Shadow {
                reach: reach as f32,
                power: shadow_power,
                color: shadow_color,
                cast,
            };
            let outer = if radius > 0. {
                radius + width as f32
            } else {
                0.
            };
            let of = (
                shadow_color.map(f32::to_bits),
                outer.to_bits(),
                shadow_power.to_bits(),
                (cast.loc.x - around.loc.x, cast.loc.y - around.loc.y),
                cast.size.w,
            );
            let mut part = gfx.part(&shell.look, mark::SHADOW, of, rect, alpha, what);
            part.clip = Some(Clip {
                rect: around,
                radius: outer,
            });
            parts.push(part);
        }
        let pop = shell.pop.at(now);
        let middle = clip.rect.loc.to_f64() + (clip.rect.size.to_f64().to_point().downscale(2.));
        for part in &mut parts[from_popups..] {
            part.zoom(middle, pop);
        }
        parts
    }

    /// A panel with its popups, the front first.
    pub(crate) fn layer_parts(&mut self, at: usize) -> Vec<Part> {
        let name = self.layers[at].output.name();
        let found = self
            .screen(&name)
            .and_then(|at| Some((at, self.canvas(at)?)));
        let Some((screen, canvas)) = found else {
            return Vec::new();
        };
        let settings = self.glass_settings();
        let xray = self.config.bool("decoration.blur.xray");
        let State {
            gfx,
            layers,
            screens,
            ..
        } = self;
        let layer = &layers[at];
        let place = layer_map_for_output(&layer.output).layer_geometry(&layer.surface);
        let Some(place) = place.filter(|_| layer.mapped) else {
            return Vec::new();
        };
        let wished = self.extras.wished_opacity(layer.surface.wl_surface());
        let alpha = layer.alpha.at(canvas.now) as f32 * wished;
        let corner = Point::<i32, Logical>::from((canvas.rect.x, canvas.rect.y)) + place.loc;
        let surface = layer.surface.wl_surface();
        let picture = Glass {
            settings,
            shared: layer
                .xray
                .unwrap_or(xray)
                .then(|| screens[screen].wall.clone()),
        };
        let mut parts = Vec::new();
        for (at, (popup, offset)) in popups(surface).into_iter().enumerate() {
            let at_ = (corner + offset - popup.geometry().loc).to_f64();
            let mut own = surfaces(
                gfx,
                popup.wl_surface(),
                canvas.point(at_.x, at_.y),
                canvas.scale,
                alpha,
                Kind::Unspecified,
            );
            if let Some(first) = own.first().filter(|_| layer.blur && layer.blur_popups) {
                let which = mark::POPUPS + at.min(100) as u8;
                let mask = Some((first, layer.ignore_alpha));
                let made = glass(
                    gfx,
                    &canvas,
                    &layer.look,
                    (which, first.rect),
                    alpha,
                    &picture,
                    mask,
                );
                own.extend(made);
            }
            parts.append(&mut own);
        }
        let from_popups = parts.len();
        let at_ = corner.to_f64();
        let mut own = surfaces(
            gfx,
            surface,
            canvas.point(at_.x, at_.y),
            canvas.scale,
            alpha,
            Kind::Unspecified,
        );
        let solid = own.first().is_none_or(|part| is_solid(&own, part.rect));
        if (layer.blur || self.extras.wants_glass(surface)) && !solid && alpha > 0. {
            // The last one is the panel itself; those before it are parts on top.
            if let Some(base) = own.last() {
                let mask = Some((base, layer.ignore_alpha));
                let look = &layer.look;
                let made = glass(
                    gfx,
                    &canvas,
                    look,
                    (mark::GLASS, base.rect),
                    alpha,
                    &picture,
                    mask,
                );
                own.extend(made);
            }
        }
        if layer.dim_around {
            let strength = self.config.num("decoration.dim_around").clamp(0., 1.) as f32;
            let what = What::Fill([0., 0., 0., strength]);
            let whole = canvas.whole();
            own.push(gfx.part(
                &layer.look,
                mark::AROUND,
                strength.to_bits(),
                whole,
                alpha,
                what,
            ));
        }
        parts.append(&mut own);
        let pop = layer.pop.at(canvas.now);
        if pop != 1. {
            let area = canvas.px(crate::shell::rect_of(Rectangle::new(corner, place.size)));
            let middle = area.loc.to_f64() + area.size.to_f64().to_point().downscale(2.);
            for part in &mut parts[from_popups..] {
                part.zoom(middle, pop);
            }
        }
        parts
    }

    fn pointer_parts(&mut self, canvas: &Canvas, wake: &mut Option<Duration>) -> Vec<Part> {
        let mut parts = Vec::new();
        if self.captures.making == Some(false) {
            return parts;
        }
        let at = self.pointer.current_location();
        let near = canvas.rect.grow(Sides::all(128));
        if !near.contains(at.x, at.y) {
            return parts;
        }
        let hardware = self.config.int("cursor.no_hardware_cursors") != 1;
        let kind = if hardware {
            Kind::Cursor
        } else {
            Kind::Unspecified
        };
        let image = if self.pointer_hidden || self.config.bool("cursor.invisible") {
            CursorImageStatus::Hidden
        } else if self.drag.is_some() {
            CursorImageStatus::Named(self.drag.as_ref().map_or(CursorIcon::Default, |d| d.icon()))
        } else if let Some(icon) = self.edge_icon {
            CursorImageStatus::Named(icon)
        } else {
            self.cursor.clone()
        };
        let tip = canvas.point(at.x, at.y);
        match image {
            CursorImageStatus::Hidden => {}
            CursorImageStatus::Named(icon) => {
                let shown = self
                    .cursors
                    .get(&mut self.gfx, icon, canvas.scale, canvas.now);
                if let Some(shown) = shown {
                    let corner = tip - Point::from(shown.hot);
                    let rect = Area::new(corner, shown.size.into());
                    let of = (icon.name(), shown.at, shown.size);
                    let what = What::Arrow(shown.arrow);
                    let look = &self.cursor_look;
                    let mut part = self.gfx.part(look, mark::CURSOR, of, rect, 1., what);
                    part.kind = kind;
                    parts.push(part);
                    *wake = shown.next;
                }
            }
            CursorImageStatus::Surface(surface) => {
                let hot = with_states(&surface, |states| {
                    let data = states.data_map.get::<CursorImageSurfaceData>();
                    data.and_then(|data| data.lock().ok().map(|data| data.hotspot))
                });
                let hot = hot.unwrap_or_default().to_f64();
                let corner = canvas.point(at.x - hot.x, at.y - hot.y);
                parts = surfaces(&mut self.gfx, &surface, corner, canvas.scale, 1., kind);
            }
        }
        if let Some(icon) = self.drag_icon.clone() {
            let by = self.drag_offset.to_f64();
            let corner = canvas.point(at.x + by.x, at.y + by.y);
            let kind = Kind::Unspecified;
            parts.extend(surfaces(
                &mut self.gfx,
                &icon,
                corner,
                canvas.scale,
                1.,
                kind,
            ));
        }
        parts
    }

    /// Everything a screen shows, the front first, and where the wallpaper starts in it.
    pub(crate) fn frame(&mut self, at: usize, wake: &mut Option<Duration>) -> (Vec<Part>, usize) {
        let Some(canvas) = self.canvas(at) else {
            return (Vec::new(), 0);
        };
        let now = canvas.now;
        let mut parts = self.pointer_parts(&canvas, wake);
        parts.extend(self.notice_parts(&canvas));
        if self.lock.on {
            for level in [Level::Overlay, Level::Top] {
                self.add_layers(&canvas, level, true, &mut parts);
            }
            let own = |(output, _): &&(Output, _)| output.name() == canvas.name;
            if let Some((_, lock)) = self.lock.surfaces.iter().find(own) {
                let (surface, scale) = (lock.wl_surface().clone(), canvas.scale);
                let kind = Kind::Unspecified;
                parts.extend(surfaces(
                    &mut self.gfx,
                    &surface,
                    Point::default(),
                    scale,
                    1.,
                    kind,
                ));
            }
            let end = parts.len();
            return (parts, end);
        }
        let Some(monitor) = self.desk.monitor(&canvas.name).cloned() else {
            return (parts, 0);
        };
        let seen = self.windows_on(&self.screens[at], &monitor, now);
        let filled = self.desk.is_filled(&monitor);
        self.add_layers(&canvas, Level::Overlay, false, &mut parts);
        if !filled {
            self.add_layers(&canvas, Level::Top, false, &mut parts);
        }
        for menu in self.menus.iter().rev() {
            let place = menu
                .x11_surface()
                .map(|x11| x11.geometry().loc)
                .unwrap_or_default();
            if let Some(surface) = menu.wl_surface() {
                let corner = canvas.point(place.x.into(), place.y.into());
                let (gfx, scale) = (&mut self.gfx, canvas.scale);
                parts.extend(surfaces(
                    gfx,
                    &surface,
                    corner,
                    scale,
                    1.,
                    Kind::Unspecified,
                ));
            }
        }
        self.add_ghosts(&canvas, None, &mut parts);
        let special = self.screens[at].special_at.at(now).clamp(0., 1.) as f32;
        let mut dimmed = special <= 0.;
        for own in seen.iter().rev() {
            if !own.special && !dimmed {
                dimmed = true;
                parts.push(self.special_dim(at, &canvas, special));
            }
            let mut window = self.window_parts(own.id, &canvas.name);
            let by = canvas.point(
                f64::from(canvas.rect.x + own.shift.0),
                f64::from(canvas.rect.y + own.shift.1),
            );
            for part in &mut window {
                if own.shift != (0, 0) {
                    part.shift(by.x, by.y);
                }
                part.alpha *= own.alpha as f32;
            }
            parts.append(&mut window);
        }
        if !dimmed {
            parts.push(self.special_dim(at, &canvas, special));
        }
        if filled {
            // Behind the window that fills the screen, and there only while that is moving.
            self.add_layers(&canvas, Level::Top, false, &mut parts);
        }
        let wall = parts.len();
        self.add_layers(&canvas, Level::Bottom, false, &mut parts);
        self.add_layers(&canvas, Level::Background, false, &mut parts);
        (parts, wall)
    }

    /// A workspace as its monitor shows it when it is the one there, also while it isn't: the
    /// screen, the parts from the front, and where the wallpaper starts in them. With `all`, the
    /// panels, the wallpaper and the pinned windows of the monitor are in it.
    pub(crate) fn workspace_frame(
        &mut self,
        ws: &Ws,
        all: bool,
    ) -> Option<(usize, Vec<Part>, usize)> {
        let monitor = self.desk.monitor_of(ws)?.clone();
        let at = self.screen(&monitor.name)?;
        let canvas = self.canvas(at)?;
        let mut parts = Vec::new();
        if all {
            self.add_layers(&canvas, Level::Overlay, false, &mut parts);
            self.add_layers(&canvas, Level::Top, false, &mut parts);
        }
        let desk = &self.desk;
        let own = |w: &&Win| w.ws == *ws && !w.pinned && desk.is_tab_shown(w);
        let pinned = |w: &&Win| {
            all && w.pinned && desk.monitor_of(&w.ws).is_some_and(|m| m.id == monitor.id)
        };
        let mut wins: Vec<&Win> = desk.wins.iter().filter(|w| own(w) || pinned(w)).collect();
        wins.sort_by_key(|w| (w.pinned, w.floating || w.full != Full::None));
        let wins: Vec<WinId> = wins.into_iter().map(|w| w.id).collect();
        for id in wins.into_iter().rev() {
            parts.append(&mut self.window_parts(id, &canvas.name));
        }
        let wall = parts.len();
        if all {
            self.add_layers(&canvas, Level::Bottom, false, &mut parts);
            self.add_layers(&canvas, Level::Background, false, &mut parts);
        }
        Some((at, parts, wall))
    }

    fn special_dim(&self, at: usize, canvas: &Canvas, part: f32) -> Part {
        let strength = self.config.num("decoration.dim_special").clamp(0., 1.) as f32;
        let what = What::Fill([0., 0., 0., strength]);
        let look = &self.screens[at].look;
        let of = strength.to_bits();
        self.gfx
            .part(look, mark::DIM, of, canvas.whole(), part, what)
    }

    fn add_layers(
        &mut self,
        canvas: &Canvas,
        level: Level,
        over_lock: bool,
        parts: &mut Vec<Part>,
    ) {
        if !over_lock {
            self.add_ghosts(canvas, Some(level), parts);
        }
        // Later ones are in front of those before them, unless a rule orders them.
        let mut found: Vec<(i32, usize)> = (0..self.layers.len())
            .filter(|at| {
                let layer = &self.layers[*at];
                layer.surface.layer() == level
                    && layer.output.name() == canvas.name
                    && (!over_lock || layer.above_lock)
                    && (self.captures.making.is_none() || !layer.private)
            })
            .map(|at| (self.layers[at].order, at))
            .collect();
        found.sort_unstable();
        for (_, at) in found.into_iter().rev() {
            parts.extend(self.layer_parts(at));
        }
    }

    fn add_ghosts(&mut self, canvas: &Canvas, level: Option<Level>, parts: &mut Vec<Part>) {
        let own = |g: &&crate::shell::Ghost| g.level == level && g.screen == canvas.name;
        for ghost in self.ghosts.iter().rev().filter(own) {
            let (alpha, pop) = (ghost.alpha.at(canvas.now) as f32, ghost.pop.at(canvas.now));
            let area = canvas.px(ghost.rect);
            let middle = area.loc.to_f64() + area.size.to_f64().to_point().downscale(2.);
            parts.extend(ghost.parts.iter().cloned().map(|mut part| {
                part.alpha *= alpha;
                part.zoom(middle, pop);
                part
            }));
        }
    }

    /// Whether something on this screen moves by itself.
    fn is_moving(&self, at: usize, now: Duration) -> bool {
        let screen = &self.screens[at];
        let name = screen.output.name();
        let slides = screen.slide.as_ref().is_some_and(|s| s.at.is_moving(now));
        let here = |win: &Win| {
            self.desk
                .monitor_of(&win.ws)
                .is_some_and(|m| m.name == name)
        };
        slides
            || screen.special_at.is_moving(now)
            || self.ghosts.iter().any(|g| g.screen == name)
            || self.layers.iter().any(|l| {
                l.output.name() == name && (l.alpha.is_moving(now) || l.pop.is_moving(now))
            })
            || self.windows.iter().any(|(id, shell)| {
                (shell.place.is_moving(now)
                    || shell.alpha.is_moving(now)
                    || shell.pop.is_moving(now))
                    && self
                        .desk
                        .win(*id)
                        .is_some_and(|w| self.desk.is_visible(w) && (here(w) || w.floating))
            })
    }

    /// The surfaces a screen shows, each the root of others.
    pub(crate) fn roots_on(&self, at: usize) -> Vec<WlSurface> {
        let mut roots = Vec::new();
        let screen = &self.screens[at];
        let name = screen.output.name();
        let mut add = |root: &WlSurface| {
            roots.push(root.clone());
            roots.extend(
                popups(root)
                    .iter()
                    .map(|(popup, _)| popup.wl_surface().clone()),
            );
        };
        let locks = self
            .lock
            .surfaces
            .iter()
            .filter(|(output, _)| output.name() == name);
        locks.for_each(|(_, lock)| add(lock.wl_surface()));
        for layer in self.layers.iter().filter(|l| l.output.name() == name) {
            if !self.lock.on || layer.above_lock {
                add(layer.surface.wl_surface());
            }
        }
        if !self.lock.on {
            if let Some(monitor) = self.desk.monitor(&name) {
                for seen in self.windows_on(screen, monitor, self.now()) {
                    let shell = self.windows.get(&seen.id);
                    if let Some(surface) = shell.and_then(|s| s.window.wl_surface()) {
                        add(&surface);
                    }
                }
            }
            let menus = self.menus.iter().filter_map(WaylandFocus::wl_surface);
            menus.for_each(|menu| add(&menu));
        }
        self.drag_icon.iter().for_each(&mut add);
        self.cursor_surface().into_iter().for_each(add);
        roots
    }

    /// What is behind everything.
    pub(crate) fn background(&self) -> [f32; 4] {
        if self.lock.on {
            [0., 0., 0., 1.]
        } else {
            self.config.color("misc.background_color")
        }
    }

    /// Whether a window must not be in pictures.
    pub(crate) fn is_private(&self, id: WinId) -> bool {
        self.windows.get(&id).is_some_and(|shell| shell.private)
    }

    /// A window as its program draws it, with its menus and without anything around it.
    pub(crate) fn content_parts(&mut self, id: WinId, scale: f64) -> Vec<Part> {
        let Some(shell) = self.windows.get(&id) else {
            return Vec::new();
        };
        let Some(surface) = shell.window.wl_surface().map(|s| s.into_owned()) else {
            return Vec::new();
        };
        let corner = shell.window.geometry().loc;
        let mut all: Vec<(WlSurface, Point<i32, Logical>)> = popups(&surface)
            .into_iter()
            .map(|(popup, offset)| (popup.wl_surface().clone(), offset - popup.geometry().loc))
            .collect();
        all.push((surface, Point::default() - corner));
        let mut parts = Vec::new();
        for (surface, at) in all {
            let at = at.to_f64().to_physical(scale).to_i32_round();
            parts.extend(surfaces(
                &mut self.gfx,
                &surface,
                at,
                scale,
                1.,
                Kind::Unspecified,
            ));
        }
        parts
    }

    /// Lets a window go on that only a program that records it sees.
    pub(crate) fn keep_drawing(&mut self, id: WinId) {
        let hidden = self
            .desk
            .win(id)
            .is_some_and(|win| !self.desk.is_visible(win));
        let surface = self
            .windows
            .get(&id)
            .and_then(|s| Some(s.window.wl_surface()?.into_owned()));
        if let (true, Some(surface), Some(screen)) = (hidden, surface, self.screens.first()) {
            let now = self.now();
            send_frames_surface_tree(&surface, &screen.output, now, None, |_, _| {
                Some(screen.output.clone())
            });
            self.release(&[surface], now);
        }
    }

    /// Draws every screen that has something new to show and can take a frame.
    pub(crate) fn draw_due(&mut self) {
        if !self.backend.is_active() {
            return;
        }
        for at in 0..self.screens.len() {
            let screen = &self.screens[at];
            if screen.dirty && !screen.waiting && !screen.asleep {
                self.draw(at);
            }
        }
    }

    fn draw(&mut self, at: usize) {
        let now = self.now();
        self.ghosts
            .retain(|g| g.alpha.is_moving(now) || g.pop.is_moving(now));
        let output = self.screens[at].output.clone();
        let name = output.name();
        self.screens[at].dirty = false;
        crate::blur::clean(&mut self.gfx.renderer);

        let mut wake = None;
        let mirror = self.screens[at].mirror.clone();
        let from = self.screen(&mirror).filter(|from| *from != at);
        let source = from.unwrap_or(at);
        self.choose_rate(source, at);
        let (mut parts, wall) = self.frame(source, &mut wake);
        self.prepare_glass(source, &mut parts, wall);
        if let (Some(from), Some(to)) = (from.and_then(|f| self.canvas(f)), self.canvas(at)) {
            fit(&mut parts, from.whole(), to.whole());
        } else {
            self.magnify(at, &mut parts);
        }
        settle_frost(&mut parts);
        let filter_moves = self.add_filter(at, &mut parts, now);

        let clear = self.background();
        let scanout = !(self.config.is_set("render.direct_scanout")
            && self.config.int("render.direct_scanout") == 0);
        let rendered = self
            .backend
            .render(&name, &mut self.gfx, &parts, clear, scanout);
        drop(parts);
        let rendered = match rendered {
            Ok(rendered) => rendered,
            Err(problem) => {
                tracing::warn!("{name} could not be drawn: {problem}");
                self.stale_monitors |= self.backend.refuse_made(&name);
                self.rest(at, Duration::from_millis(500));
                self.screens[at].dirty = true;
                return;
            }
        };
        let roots = self.roots_on(source);
        let feedback = self.note_shown(&roots, &output, &rendered.states);
        self.tune(source, at, scanout);
        let refresh = self.screens[at].refresh();
        self.release(&roots, now + refresh * 2);
        self.screens[at].waiting = true;
        let lock = self.lock.on;
        if rendered.empty {
            if lock && !self.screens[at].shows_lock {
                self.locked(at);
            }
            self.rest(at, refresh);
        } else {
            let shown = Shown { feedback, lock };
            if let Err(problem) = self.backend.queue(&name, shown, &self.handle) {
                tracing::warn!("{name} did not take a frame: {problem}");
                self.stale_monitors |= self.backend.refuse_made(&name);
                self.rest(at, refresh);
                self.screens[at].dirty = true;
            }
            self.screens[at].frames += 1;
            self.send_frames(&roots, &output, now);
        }
        let done = |slide: &Slide| !slide.held && !slide.at.is_moving(now);
        if self.screens[at].slide.as_ref().is_some_and(done) {
            self.screens[at].slide = None;
            self.screens[at].dirty = true;
        }
        if filter_moves || self.is_moving(source, now) {
            self.screens[at].dirty = true;
        } else if let Some(after) = wake {
            self.wake_after(at, after.max(refresh));
        }
    }

    /// Puts the shader of the owner over everything. Whether it changes the picture by itself.
    fn add_filter(&mut self, at: usize, parts: &mut Vec<Part>, now: Duration) -> bool {
        let path = self.config.text("decoration.screen_shader");
        let path = if path == "[[EMPTY]]" {
            String::new()
        } else {
            path
        };
        if self.gfx.filter.as_ref().map_or("", |(known, _)| known) != path {
            if let Some((_, Some(old))) = self.gfx.filter.take() {
                old.drop_from(&mut self.gfx.renderer);
            }
            if !path.is_empty() {
                let made = Filter::read(&mut self.gfx.renderer, &path);
                let made = made.map_err(|problem| self.complain(problem)).ok();
                self.gfx.filter = Some((path, made.map(Rc::new)));
            }
        }
        let Some((_, Some(filter))) = self.gfx.filter.clone() else {
            return false;
        };
        let (Some(canvas), Some(mode)) = (self.canvas(at), self.screens[at].output.current_mode())
        else {
            return false;
        };
        let (size, picture) = (
            (mode.size.w, mode.size.h),
            self.screens[at].unfiltered.clone(),
        );
        if picture.borrow().as_ref().map(|p| p.size) != Some(size) {
            match Picture::new(&mut self.gfx.renderer, size) {
                Ok(made) => *picture.borrow_mut() = Some(made),
                Err(problem) => {
                    tracing::warn!("no room for the screen shader: {problem}");
                    return false;
                }
            }
        }
        let moves = filter.moves();
        let mut hasher = DefaultHasher::new();
        parts.iter().for_each(|part| part.sign(&mut hasher));
        moves.then_some(now).hash(&mut hasher);
        let of = hasher.finish();
        let what = What::Filter(Filtered {
            filter,
            picture,
            output: at as i32,
            time: now.as_secs_f32(),
        });
        let look = &self.screens[at].look;
        let part = self
            .gfx
            .part(look, mark::FILTER, of, canvas.whole(), 1., what);
        parts.insert(0, part);
        moves
    }

    /// Tells the window that fills a monitor which buffers that could show without drawing, and
    /// the one that filled it before that this is over.
    fn tune(&mut self, source: usize, at: usize, scanout: bool) {
        let name = self.screens[at].output.name();
        let window = if scanout && source == at && !self.lock.on {
            let monitor = self.desk.monitor(&name);
            let win = monitor.and_then(|monitor| self.desk.filling(monitor));
            win.and_then(|win| self.windows.get(&win.id)?.window.wl_surface())
        } else {
            None
        };
        if self.screens[at].tuned.as_ref() == window.as_deref() {
            return;
        }
        let tell = |surface: &WlSurface, feedback: &DmabufFeedback| {
            with_surfaces_surface_tree(surface, |_, states| {
                if let Some(state) = SurfaceDmabufFeedbackState::from_states(states) {
                    state.set_feedback(feedback);
                }
            });
        };
        let before = std::mem::replace(&mut self.screens[at].tuned, window.as_deref().cloned());
        let Some(usual) = &self.gfx.feedback else {
            return;
        };
        if let Some(before) = before.filter(Resource::is_alive) {
            tell(&before, usual);
        }
        if let Some(surface) = &window
            && let Some(feedback) = self.backend.feedback(&name, &self.gfx)
        {
            tell(surface, &feedback);
        }
    }

    /// Lets a monitor wait for the pictures of a fullscreen window, if the config wants that.
    fn choose_rate(&mut self, source: usize, at: usize) {
        let vrr = self.screens[at].vrr;
        if vrr < 2 {
            return;
        }
        let monitor = self.desk.monitor(&self.screens[source].output.name());
        let window = monitor.and_then(|m| self.desk.filling(m));
        let on =
            window.is_some_and(|w| vrr == 2 || matches!(self.content_of(w.id), "game" | "video"));
        let name = self.screens[at].output.name();
        self.backend.set_vrr(&name, on);
    }

    /// Makes what is around the mouse larger.
    fn magnify(&mut self, at: usize, parts: &mut [Part]) {
        let by = self.config.num("cursor.zoom_factor").clamp(1., 50.);
        let Some(canvas) = self.canvas(at).filter(|_| by > 1.) else {
            return;
        };
        let mouse = self.pointer.current_location();
        if canvas.rect.contains(mouse.x, mouse.y) {
            let middle = canvas.point(mouse.x, mouse.y).to_f64();
            parts.iter_mut().for_each(|part| part.zoom(middle, by));
        }
    }

    /// Makes the textures that glass needs, and blurs the wallpaper if it changed.
    pub(crate) fn prepare_glass(&mut self, at: usize, parts: &mut [Part], wall: usize) {
        let mut wants = None;
        for part in parts.iter() {
            let What::Frost(frost) = &part.what else {
                continue;
            };
            if frost.shared.is_some() {
                wants = Some(frost.settings);
            } else {
                let size = (part.rect.size.w, part.rect.size.h);
                let fitted = frost.cache.borrow_mut().fit(
                    &mut self.gfx.renderer,
                    size,
                    frost.settings.passes,
                );
                if let Err(problem) = fitted {
                    tracing::warn!("no room for blurred pictures: {problem}");
                }
            }
        }
        let Some(settings) = wants else {
            return;
        };
        let mut hasher = DefaultHasher::new();
        parts[wall..].iter().for_each(|part| part.sign(&mut hasher));
        [settings.size, settings.contrast, settings.vibrancy]
            .map(f32::to_bits)
            .hash(&mut hasher);
        let color = self.config.color("misc.background_color");
        color.map(f32::to_bits).hash(&mut hasher);
        let of = hasher.finish() | 1;
        let cache = self.screens[at].wall.clone();
        let mode = self.screens[at].output.current_mode();
        let Some(size) = mode.map(|mode| mode.size) else {
            return;
        };
        let transform = self.screens[at].output.current_transform();
        let mut cache = cache.borrow_mut();
        if cache.of == Some(of) {
            return;
        }
        let behind: Vec<Part> = parts[wall..]
            .iter()
            .filter(|part| !matches!(part.what, What::Frost(_)))
            .cloned()
            .collect();
        match blur_wall(
            &mut self.gfx,
            &mut cache,
            behind,
            size,
            transform,
            settings,
            color,
        ) {
            Ok(()) => cache.of = Some(of),
            Err(problem) => tracing::warn!("the wallpaper could not be blurred: {problem}"),
        }
    }

    /// Notes for each surface which monitor shows most of it, and takes what it asked to be told.
    fn note_shown(
        &self,
        roots: &[WlSurface],
        output: &Output,
        states: &RenderElementStates,
    ) -> OutputPresentationFeedback {
        let mut feedback = OutputPresentationFeedback::new(output);
        for root in roots {
            with_surfaces_surface_tree(root, |surface, data| {
                update_surface_primary_scanout_output(
                    surface,
                    output,
                    data,
                    states,
                    default_primary_scanout_output_compare,
                );
            });
            take_presentation_feedback_surface_tree(
                root,
                &mut feedback,
                surface_primary_scanout_output,
                |surface, _| surface_presentation_feedback_flags_from_states(surface, states),
            );
        }
        feedback
    }

    fn send_frames(&self, roots: &[WlSurface], output: &Output, now: Duration) {
        // What is hidden by others may go on slowly.
        let slow = Some(Duration::from_secs(1));
        for root in roots {
            send_frames_surface_tree(root, output, now, slow, surface_primary_scanout_output);
        }
    }

    /// Lets commits go on that wait for a frame, or for a time until `until`.
    pub(crate) fn release(&mut self, roots: &[WlSurface], until: Duration) {
        let mut cleared = Vec::new();
        for root in roots.iter().filter(|root| root.is_alive()) {
            with_surfaces_surface_tree(root, |surface, states| {
                let mut on = false;
                let mut fifo = states.cached_state.get::<FifoBarrierCachedState>();
                if let Some(barrier) = fifo.current().barrier.take() {
                    barrier.signal();
                    on = true;
                }
                let timers = states.data_map.get::<CommitTimerBarrierStateUserData>();
                if let Some(mut timers) = timers.and_then(|timers| timers.lock().ok()) {
                    on |= timers.signal_until(Time::<Monotonic>::from(until));
                }
                if on {
                    cleared.extend(surface.client());
                }
            });
        }
        let dh = self.dh.clone();
        for client in cleared {
            self.client_compositor_state(&client)
                .blocker_cleared(self, &dh);
        }
    }

    /// Waits before the next frame of a screen that had nothing new.
    fn rest(&mut self, at: usize, long: Duration) {
        self.screens[at].waiting = true;
        let name = self.screens[at].output.name();
        let timer = Timer::from_duration(long);
        let started = self.handle.insert_source(timer, move |_, (), state| {
            if let Some(at) = state.screen(&name) {
                state.screens[at].waiting = false;
                let (roots, output) = (state.roots_on(at), state.screens[at].output.clone());
                state.send_frames(&roots, &output, state.now());
            }
            TimeoutAction::Drop
        });
        if started.is_err() {
            self.screens[at].waiting = false;
        }
    }

    /// Draws a screen again later, for a pointer that moves.
    fn wake_after(&mut self, at: usize, long: Duration) {
        let when = self.now() + long;
        let soon = self.screens[at].wake.is_some_and(|wake| wake <= when);
        if soon {
            return;
        }
        self.screens[at].wake = Some(when);
        let name = self.screens[at].output.name();
        let _ = self
            .handle
            .insert_source(Timer::from_duration(long), move |_, (), state| {
                if let Some(at) = state.screen(&name) {
                    state.screens[at].wake = None;
                    state.screens[at].dirty = true;
                }
                TimeoutAction::Drop
            });
    }

    /// A frame is on the monitor.
    pub(crate) fn presented(
        &mut self,
        name: &str,
        shown: Option<Shown>,
        time: Duration,
        sequence: u64,
        flags: wp_presentation_feedback::Kind,
    ) {
        let Some(at) = self.screen(name) else {
            return;
        };
        self.screens[at].waiting = false;
        let Some(mut shown) = shown else {
            return;
        };
        let refresh = Refresh::fixed(self.screens[at].refresh());
        shown
            .feedback
            .presented::<_, smithay::utils::Monotonic>(time, refresh, sequence, flags);
        if shown.lock {
            self.locked(at);
        }
    }

    fn locked(&mut self, at: usize) {
        self.screens[at].shows_lock = true;
        self.confirm_lock();
    }

    /// Tells the program that locks the screen once no monitor shows anything else.
    pub(crate) fn confirm_lock(&mut self) {
        let hidden = |s: &Screen| s.shows_lock || s.asleep;
        if self.lock.on
            && self.screens.iter().all(hidden)
            && let Some(locker) = self.lock.waiting.take()
        {
            locker.lock();
        }
    }
}

struct Seen {
    id: WinId,
    shift: (i32, i32),
    alpha: f64,
    special: bool,
}

/// Moves and scales parts so that `from` fills as much of `to` as its shape allows.
pub(crate) fn fit(parts: &mut [Part], from: Area, to: Area) {
    let along = |to: i32, from: i32| f64::from(to) / f64::from(from.max(1));
    let by = along(to.size.w, from.size.w).min(along(to.size.h, from.size.h));
    let left = |to: i32, from: i32| ((f64::from(to) - f64::from(from) * by) / 2.).round() as i32;
    let (x, y) = (left(to.size.w, from.size.w), left(to.size.h, from.size.h));
    for part in parts {
        part.zoom(Point::default(), by);
        part.shift(x, y);
    }
}

/// Draws the wallpaper at half its size and blurs that.
fn blur_wall(
    gfx: &mut Gfx,
    cache: &mut crate::blur::Frost,
    mut parts: Vec<Part>,
    size: Size<i32, Physical>,
    transform: Transform,
    settings: Settings,
    clear: [f32; 4],
) -> Result<(), GlesError> {
    let shaders = gfx.shaders.clone();
    let Some(programs) = &shaders.blur else {
        return Ok(());
    };
    let renderer = &mut gfx.renderer;
    cache.fit(renderer, (size.w, size.h), settings.passes)?;
    let half = Size::<i32, Physical>::from(((size.w / 2).max(1), (size.h / 2).max(1)));
    let buffer = Size::<i32, Buffer>::from((half.w, half.h));
    let mut texture: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, buffer)?;
    let mut target = renderer.bind(&mut texture)?;
    let onto = transform.invert();
    let whole = Area::from_size(onto.transform_size(half));
    let mut frame = renderer.render(&mut target, half, onto)?;
    let [r, g, b, _] = clear;
    frame.clear([r, g, b, 1.].into(), &[whole])?;
    for part in parts.iter_mut().rev() {
        part.zoom(Point::default(), 0.5);
        let all = Area::from_size(part.rect.size);
        part.draw(&mut frame, part.src(), part.rect, &[all], &[])?;
    }
    let from = (0, 0, half.w, half.h);
    frame.with_context(|gl| cache.make(gl, programs, settings, from, (half.w, half.h)))?;
    let _ = frame.finish()?;
    Ok(())
}

/// How the tabs of groups look.
pub(crate) struct Tabs {
    colors: [Gradient; 2],
    text: [[f32; 4]; 2],
    font: String,
    size: f64,
    line: i32,
    rounding: f64,
    gap: i32,
    fills: bool,
    titles: bool,
}

/// The titles of tabs as pictures, with what they were made from.
pub(crate) type TabTitles = Vec<(u64, Option<(GlesTexture, (i32, i32))>)>;

impl Tabs {
    fn read(config: &crate::config::Config) -> Tabs {
        let of = |name: &str| format!("group.groupbar.{name}");
        let own = config.text(&of("font_family"));
        let text = config.color(&of("text_color"));
        let inactive = of("text_color_inactive");
        Tabs {
            colors: [
                config.gradient(&of("col.inactive")),
                config.gradient(&of("col.active")),
            ],
            text: [
                if config.is_set(&inactive) {
                    config.color(&inactive)
                } else {
                    text
                },
                text,
            ],
            font: if own.is_empty() {
                config.text("misc.font_family")
            } else {
                own
            },
            size: config.num(&of("font_size")).clamp(4., 64.),
            line: config.int(&of("indicator_height")).clamp(0, 64),
            rounding: config.num(&of("rounding")).max(0.),
            gap: config.int(&of("gaps_in")).clamp(0, 64),
            fills: config.bool(&of("gradients")),
            titles: config.bool(&of("render_titles")),
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "all of it differs from window to window"
    )]
    fn parts(
        &self,
        gfx: &mut Gfx,
        canvas: &Canvas,
        made: &mut TabTitles,
        look: &Look,
        rect: Rect,
        clip: Clip,
        titles: &[(WinId, String)],
        shown: WinId,
    ) -> Vec<Part> {
        let mut parts = Vec::new();
        let count = titles.len().max(1) as i32;
        made.resize(titles.len(), (0, None));
        for (at, (id, title)) in titles.iter().enumerate() {
            let on = usize::from(*id == shown);
            let i = at as i32;
            let left = rect.x + rect.w * i / count + if i > 0 { self.gap } else { 0 };
            let right = rect.x + rect.w * (i + 1) / count;
            let tab = Rect::new(left, rect.y, (right - left).max(1), rect.h);
            let which = mark::TABS + (at.min(40) * 2) as u8;
            if self.titles {
                let most = canvas.len(f64::from(tab.w - 8)).max(0.);
                let mut hasher = DefaultHasher::new();
                (title, on, most.to_bits(), canvas.scale.to_bits()).hash(&mut hasher);
                self.text[on].map(f32::to_bits).hash(&mut hasher);
                let of = hasher.finish() | 1;
                if made[at].0 != of {
                    let text = crate::text::Text {
                        font: crate::text::font(&self.font, false, false),
                        size: (self.size * 4. / 3. * canvas.scale) as f32,
                        color: self.text[on],
                        most: most as f32,
                    };
                    let picture = crate::text::line(&mut gfx.brush, title, &text);
                    let picture =
                        picture.and_then(|p| Some((gfx.image(&p.pixels, (p.w, p.h))?, (p.w, p.h))));
                    made[at] = (of, picture);
                }
                if let Some((texture, (w, h))) = &made[at].1 {
                    let area = canvas.px(Rect::new(tab.x, tab.y, tab.w, tab.h - self.line));
                    let x = area.loc.x + (area.size.w - w) / 2;
                    let y = area.loc.y + (area.size.h - h) / 2;
                    let place = Area::new((x, y).into(), (*w, *h).into());
                    let what = What::Image(texture.clone());
                    let mut part = gfx.part(look, which + 1, of, place, 1., what);
                    part.clip = Some(clip);
                    parts.push(part);
                }
            }
            let color = self.colors[on].from;
            let fill = if self.fills {
                tab
            } else {
                Rect::new(tab.x, tab.bottom() - self.line, tab.w, self.line)
            };
            if fill.h > 0 {
                let area = canvas.px(fill);
                let radius = (canvas.len(self.rounding) as f32).min(area.size.h as f32 / 2.);
                let what = What::Fill(color);
                let mut part = gfx.part(look, which, color.map(f32::to_bits), area, 1., what);
                part.clip = Some(Clip { rect: area, radius });
                parts.push(part);
            }
        }
        parts
    }
}
