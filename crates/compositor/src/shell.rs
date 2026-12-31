//! Windows and panels: what programs open, and how that and the desktop's model stay the same.

use smithay::backend::renderer::utils::{on_commit_buffer_handler, with_renderer_surface_state};
use smithay::desktop::{
    LayerSurface, PopupKind, PopupManager, Window, WindowSurfaceType, find_popup_root_surface,
    get_popup_toplevel_coords, layer_map_for_output,
};
use smithay::output::Output;
use smithay::reexports::calloop::Interest;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::{
    ResizeEdge, State as Flag, XdgToplevel,
};
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::utils::{Logical, Point, Rectangle, SERIAL_COUNTER, Serial, Size};
use smithay::wayland::compositor::{
    BufferAssignment, CompositorClientState, CompositorHandler, CompositorState, SurfaceAttributes,
    add_blocker, add_pre_commit_hook, get_parent, is_sync_subsurface, with_states,
};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::drm_syncobj::DrmSyncobjCachedState;
use smithay::wayland::foreign_toplevel_list::ForeignToplevelHandle;
use smithay::wayland::fractional_scale::with_fractional_scale;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::wlr_layer::{
    KeyboardInteractivity, Layer as Level, LayerSurface as WlrLayerSurface, LayerSurfaceData,
    WlrLayerShellHandler, WlrLayerShellState,
};
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, SurfaceCachedState, ToplevelSurface, XdgShellHandler,
    XdgShellState, XdgToplevelSurfaceData,
};
use smithay::xwayland::xwm::WmWindowType;
use smithay::xwayland::{X11Surface, XWaylandClientData};

use crate::anim::{Glide, Moving};
use crate::config::{Gradient, Subject, parse_gradient};
use crate::desk::{Full, Rect, Sides, Win, WinId, Ws, reason};
use crate::focus::KeyFocus;
use crate::ipc::address;
use crate::render::{Look, Part, TabTitles};
use crate::state::{ClientState, State};
use crate::titlebar::Bar;
use crate::value::Value;

/// A window as programs and the screen know it. Where it belongs is in `desk::Win`.
pub(crate) struct Shell {
    pub(crate) window: Window,
    /// Where its content is drawn.
    pub(crate) place: Moving<Rect>,
    pub(crate) alpha: Moving<f64>,
    /// Its size as a part of the full one, while it appears.
    pub(crate) pop: Moving<f64>,
    pub(crate) border: Gradient,
    pub(crate) rounding: f64,
    pub(crate) opacity: f32,
    pub(crate) blur: bool,
    pub(crate) look: Look,
    pub(crate) bar: Bar,
    pub(crate) listed: ForeignToplevelHandle,
    /// How often it drew something.
    pub(crate) commits: u64,
    /// Left out of pictures of the screen.
    pub(crate) private: bool,
    /// What `set_prop` said, over the rules.
    pub(crate) props: Vec<(String, Value)>,
    /// Tags that rules give.
    pub(crate) rule_tags: Vec<String>,
    /// The tag and the description a program gave its window.
    pub(crate) tag: (String, String),
    /// The window it took the place of.
    pub(crate) swallows: Option<WinId>,
    pub(crate) no_focus: bool,
    pub(crate) xray: Option<bool>,
    pub(crate) shadow: bool,
    /// When it keeps the computer awake: `always`, `focus`, `fullscreen` or never.
    pub(crate) idle_inhibit: String,
    pub(crate) tabs: TabTitles,
}

/// A panel such as the bar, the wallpaper or the search.
pub(crate) struct Layer {
    pub(crate) surface: LayerSurface,
    pub(crate) output: Output,
    pub(crate) mapped: bool,
    pub(crate) alpha: Moving<f64>,
    pub(crate) blur: bool,
    pub(crate) ignore_alpha: f32,
    pub(crate) blur_popups: bool,
    pub(crate) xray: Option<bool>,
    pub(crate) dim_around: bool,
    /// Those with a higher one are in front of others on the same level.
    pub(crate) order: i32,
    pub(crate) above_lock: bool,
    /// Left out of pictures of the screen.
    pub(crate) private: bool,
    pub(crate) pop: Moving<f64>,
    pub(crate) number: u32,
    pub(crate) look: Look,
}

impl Layer {
    /// Takes over what the rules that fit it say.
    fn dress(&mut self, effects: &Value, blur: bool) {
        self.blur = blur && effects.get("blur").bool() == Some(true);
        self.ignore_alpha = effects.get("ignore_alpha").num().unwrap_or(0.) as f32;
        self.blur_popups = effects.get("blur_popups").bool() == Some(true);
        self.xray = effects.get("xray").bool();
        self.dim_around = effects.get("dim_around").bool() == Some(true);
        self.order = effects.get("order").int().unwrap_or(0);
        self.above_lock = effects.get("above_lock").num().is_some_and(|on| on > 0.)
            || effects.get("above_lock").bool() == Some(true);
        self.private = effects.get("no_screen_share").bool() == Some(true);
    }
}

/// The last picture of something that closed.
pub(crate) struct Ghost {
    pub(crate) parts: Vec<Part>,
    pub(crate) screen: String,
    /// The panel it was in, or `None` for a window.
    pub(crate) level: Option<Level>,
    pub(crate) alpha: Moving<f64>,
    pub(crate) pop: Moving<f64>,
    pub(crate) rect: Rect,
}

/// A Wayland window that hasn't shown anything.
pub(crate) struct Opening {
    pub(crate) window: Window,
    pub(crate) full: Full,
}

pub(crate) fn root_of(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    root
}

fn has_buffer(surface: &WlSurface) -> bool {
    with_renderer_surface_state(surface, |state| state.buffer().is_some()).unwrap_or(false)
}

pub(crate) fn rect_of(rect: Rectangle<i32, Logical>) -> Rect {
    Rect::new(rect.loc.x, rect.loc.y, rect.size.w, rect.size.h)
}

pub(crate) fn rectangle(rect: Rect) -> Rectangle<i32, Logical> {
    Rectangle::new((rect.x, rect.y).into(), (rect.w, rect.h).into())
}

/// The class and the title of a Wayland window.
fn names(toplevel: &ToplevelSurface) -> (String, String) {
    with_states(toplevel.wl_surface(), |states| {
        let data = states.data_map.get::<XdgToplevelSurfaceData>();
        let data = data.and_then(|data| data.lock().ok());
        data.map(|data| {
            (
                data.app_id.clone().unwrap_or_default(),
                data.title.clone().unwrap_or_default(),
            )
        })
        .unwrap_or_default()
    })
}

/// The workspace that terminals wait on.
const SWALLOWED: &str = "tess-swallowed";

/// The name the effects of a window have its tags under.
const TAGS: &str = " tags";

/// What a program says is in its window.
fn content(window: &Window) -> &'static str {
    use smithay::reexports::wayland_protocols::wp::content_type::v1::server::wp_content_type_v1::Type;
    use smithay::wayland::content_type::ContentTypeSurfaceCachedState;
    let Some(surface) = window.wl_surface() else {
        return "none";
    };
    let kind = with_states(&surface, |states| {
        let mut cached = states.cached_state.get::<ContentTypeSurfaceCachedState>();
        *cached.current().content_type()
    });
    match kind {
        Type::Photo => "photo",
        Type::Video => "video",
        Type::Game => "game",
        _ => "none",
    }
}

type Limit = (i32, i32);

fn limits(window: &Window) -> (Limit, Limit) {
    let pair = |size: Size<i32, Logical>| (size.w, size.h);
    if let Some(toplevel) = window.toplevel() {
        return with_states(toplevel.wl_surface(), |states| {
            let mut cached = states.cached_state.get::<SurfaceCachedState>();
            let cached = cached.current();
            (pair(cached.min_size), pair(cached.max_size))
        });
    }
    window.x11_surface().map_or(((0, 0), (0, 0)), |x11| {
        (
            x11.min_size().map(pair).unwrap_or_default(),
            x11.max_size().map(pair).unwrap_or_default(),
        )
    })
}

/// Whether a window is a dialog or can't be resized, which no layout suits.
fn wants_to_float(window: &Window) -> bool {
    let (min, max) = limits(window);
    let fixed = min.0 > 0 && min.1 > 0 && min == max;
    let dialog = match (window.toplevel(), window.x11_surface()) {
        (Some(toplevel), _) => toplevel.parent().is_some(),
        (_, Some(x11)) => {
            x11.is_popup()
                || x11.is_transient_for().is_some()
                || !matches!(x11.window_type(), None | Some(WmWindowType::Normal))
        }
        _ => false,
    };
    fixed || dialog
}

/// A pair from a rule: `{ w, h }`, `{ x = w, y = h }` or `"w h"`. A `%` is of `of`.
pub(crate) fn pair(value: &Value, of: (i32, i32)) -> Option<(i32, i32)> {
    let one = |value: &Value, of: i32| -> Option<i32> {
        match value.str().and_then(|text| text.strip_suffix('%')) {
            Some(part) => Some((part.parse::<f64>().ok()? / 100. * f64::from(of)) as i32),
            None => value.int(),
        }
    };
    match value {
        Value::List(items) => Some((one(items.first()?, of.0)?, one(items.get(1)?, of.1)?)),
        Value::Map(_) => Some((one(value.get("x"), of.0)?, one(value.get("y"), of.1)?)),
        Value::Str(text) => {
            let (a, b) = text.trim().split_once([' ', 'x'])?;
            Some((one(&a.into(), of.0)?, one(&b.trim().into(), of.1)?))
        }
        _ => None,
    }
}

impl Shell {
    pub(crate) fn focus(&self) -> Option<KeyFocus> {
        match (self.window.toplevel(), self.window.x11_surface()) {
            (Some(toplevel), _) => Some(KeyFocus::Surface(toplevel.wl_surface().clone())),
            (_, Some(x11)) => Some(KeyFocus::X11(x11.clone())),
            _ => None,
        }
    }

    pub(crate) fn close(&self) {
        if let Some(toplevel) = self.window.toplevel() {
            toplevel.send_close();
        } else if let Some(x11) = self.window.x11_surface()
            && let Err(problem) = x11.close()
        {
            tracing::warn!("an X11 window could not be closed: {problem}");
        }
    }

    /// Tells the program its size and state, if they are new to it.
    fn configure(&self, win: &Win, focused: bool, resizing: bool) {
        if let Some(toplevel) = self.window.toplevel() {
            toplevel.with_pending_state(|state| {
                state.size = Some((win.geo.w, win.geo.h).into());
                let tiled = !win.floating && win.full == Full::None;
                for (flag, on) in [
                    (Flag::Activated, focused),
                    (Flag::Fullscreen, win.full == Full::Fullscreen),
                    (Flag::Maximized, win.full == Full::Maximized),
                    (Flag::Resizing, resizing),
                    (Flag::TiledLeft, tiled),
                    (Flag::TiledRight, tiled),
                    (Flag::TiledTop, tiled),
                    (Flag::TiledBottom, tiled),
                ] {
                    if on {
                        state.states.set(flag);
                    } else {
                        state.states.unset(flag);
                    }
                }
            });
            if toplevel.is_initial_configure_sent() {
                toplevel.send_pending_configure();
            }
        } else if let Some(x11) = self.window.x11_surface() {
            let rect = rectangle(win.geo);
            let mut done = Ok(());
            if x11.is_fullscreen() != (win.full == Full::Fullscreen) {
                done = done.and(x11.set_fullscreen(win.full == Full::Fullscreen));
            }
            if x11.is_maximized() != (win.full == Full::Maximized) {
                done = done.and(x11.set_maximized(win.full == Full::Maximized));
            }
            if x11.is_activated() != focused {
                done = done.and(x11.set_activated(focused));
            }
            if done.is_err() || x11.geometry() != rect && x11.configure(rect).is_err() {
                tracing::warn!("an X11 window could not be told its state");
            }
        }
    }
}

impl State {
    /// Gives the panels that are open what changed rules say.
    pub(crate) fn dress_layers(&mut self) {
        let blur = self.config.bool("decoration.blur.enabled");
        for layer in &mut self.layers {
            let subject = Subject {
                namespace: layer.surface.namespace(),
                ..Subject::default()
            };
            let effects = self.config.layer_effects(&subject);
            layer.dress(&effects, blur);
        }
    }

    /// The window that a surface, a part of it or one of its popups belongs to.
    pub(crate) fn window_of(&self, surface: &WlSurface) -> Option<WinId> {
        let mut root = root_of(surface);
        if let Some(popup) = self.popups.find_popup(&root) {
            root = find_popup_root_surface(&popup).ok()?;
        }
        self.windows
            .iter()
            .find(|(_, shell)| shell.window.wl_surface().as_deref() == Some(&root))
            .map(|(id, _)| *id)
    }

    /// Where on the desktop the top left pixel of a window's main surface is.
    pub(crate) fn origin_of(&self, surface: &WlSurface) -> Option<Point<f64, Logical>> {
        let id = self.window_of(surface)?;
        let (win, shell) = (self.desk.win(id)?, self.windows.get(&id)?);
        (shell.window.wl_surface().as_deref() == Some(surface)).then(|| {
            let offset = shell.window.geometry().loc;
            Point::<i32, Logical>::from((win.geo.x - offset.x, win.geo.y - offset.y)).to_f64()
        })
    }

    fn subject<'a>(&'a self, win: &'a Win, tags: &'a [String]) -> Subject<'a> {
        let shell = self.windows.get(&win.id);
        Subject {
            class: &win.class,
            title: &win.title,
            initial_class: &win.initial_class,
            initial_title: &win.initial_title,
            namespace: "",
            workspace: Some((&self.desk, &win.ws)),
            tags,
            xdg_tag: shell.map_or("", |shell| &shell.tag.0),
            content: shell.map_or("none", |shell| content(&shell.window)),
            group: win.group.is_some(),
            modal: shell.is_some_and(|shell| self.is_modal(&shell.window)),
            focus: self.desk.focused == Some(win.id),
            floating: win.floating,
            fullscreen: win.full == Full::Fullscreen,
            pinned: win.pinned,
            xwayland: win.x11,
        }
    }

    pub(crate) fn effects_of(&self, win: &Win) -> Value {
        let shell = self.windows.get(&win.id);
        let mut tags = win.tags.clone();
        // A rule that gives a tag can be what another one waits for.
        let mut effects = Value::Nil;
        for _ in 0..3 {
            let (all, given) = self
                .config
                .window_effects_and_tags(&self.subject(win, &tags));
            effects = all;
            let before = tags.len();
            let mut next = win.tags.clone();
            for change in &given {
                crate::dispatch::apply_tag_of_rule(&mut next, change);
            }
            let same = next == tags;
            tags = next;
            if same || before == tags.len() && given.is_empty() {
                break;
            }
        }
        if let (Value::Map(all), Some(shell)) = (&mut effects, shell) {
            for (name, value) in &shell.props {
                all.retain(|(other, _)| other != name);
                all.push((name.clone(), value.clone()));
            }
        }
        if let Value::Map(all) = &mut effects {
            all.push((
                TAGS.into(),
                tags.into_iter()
                    .map(Value::from)
                    .collect::<Vec<Value>>()
                    .into(),
            ));
        }
        effects
    }

    /// The tags of a window: its own and those that rules give.
    pub(crate) fn tags_of(&self, win: &Win) -> Vec<String> {
        match self.windows.get(&win.id) {
            Some(shell) => shell.rule_tags.clone(),
            None => win.tags.clone(),
        }
    }

    pub(crate) fn content_of(&self, id: WinId) -> &'static str {
        self.windows
            .get(&id)
            .map_or("none", |shell| content(&shell.window))
    }

    /// Whether a window is a dialog that its parent waits for.
    fn is_modal(&self, window: &Window) -> bool {
        let own = window
            .toplevel()
            .is_some_and(|toplevel| self.modals.contains(toplevel));
        own || window.x11_surface().is_some_and(X11Surface::is_popup)
    }

    /// The dialog that a window waits for.
    pub(crate) fn dialog_of(&self, id: WinId) -> Option<WinId> {
        let own = self.windows.get(&id)?.window.wl_surface()?.into_owned();
        let found = self.windows.iter().find(|(_, shell)| {
            let parent = shell
                .window
                .toplevel()
                .and_then(|toplevel| toplevel.parent());
            parent.as_ref() == Some(&own) && self.is_modal(&shell.window)
        });
        found.map(|(id, _)| *id)
    }

    pub(crate) fn glide(&self, leaf: &str) -> Option<Glide> {
        self.config
            .bool("animations.enabled")
            .then(|| self.config.motions.glide(leaf))
            .flatten()
    }

    /// The window a program is about to show, with everything the rules decide.
    fn plan(&mut self, window: &Window, full: Full, take: bool) -> Option<(Win, Value)> {
        let mut win = Win::new(self.next_window, self.desk.active_ws()?);
        if let Some(toplevel) = window.toplevel() {
            (win.class, win.title) = names(toplevel);
            let client = toplevel.wl_surface().client();
            let credentials = client.and_then(|c| c.get_credentials(&self.dh).ok());
            win.pid = credentials.map_or(0, |c| c.pid);
        } else if let Some(x11) = window.x11_surface() {
            (win.class, win.title) = (x11.class(), x11.title());
            win.pid = x11.pid().map_or(0, |pid| pid as i32);
            win.x11 = true;
        }
        win.initial_class.clone_from(&win.class);
        win.initial_title.clone_from(&win.title);
        (win.min, win.max) = limits(window);
        win.floating = wants_to_float(window);

        let mut effects = self.effects_of(&win);
        if let Value::Map(own) = self.exec_rules_of(win.pid, take)
            && let Value::Map(all) = &mut effects
        {
            all.retain(|(name, _)| !own.iter().any(|(other, _)| other == name));
            all.extend(own);
        }
        let on = |name: &str| effects.get(name).bool();
        if on("tile") == Some(true) {
            win.floating = false;
        }
        win.floating = on("float").unwrap_or(win.floating);
        win.pinned = on("pin").unwrap_or(false) && win.floating;
        win.bare = on("decorate") == Some(false);
        win.pseudo = on("pseudo") == Some(true);
        win.alone = effects
            .get("group")
            .text()
            .is_some_and(|how| how.contains("deny") || how.contains("barred"));
        win.full = full;
        if on("maximize") == Some(true) {
            win.full = Full::Maximized;
        }
        if on("fullscreen") == Some(true) {
            win.full = Full::Fullscreen;
        }
        if let Some(monitor) = effects.get("monitor").text()
            && let Some(monitor) = self.desk.monitor(&monitor)
        {
            win.ws = monitor.active.clone();
        }
        if let Some(selector) = effects.get("workspace").text() {
            let selector = selector.trim_end_matches(" silent");
            win.ws = self.desk.find_ws(selector).unwrap_or(win.ws);
        }
        let area = self.desk.monitor_of(&win.ws)?.work();
        if let Some((w, h)) = pair(effects.get("size"), (area.w, area.h)) {
            (win.float.w, win.float.h) = win.limit(w, h);
        }
        Some((win, effects))
    }

    /// Answers the first commit of a window with the size it will get.
    fn greet(&mut self, at: usize) {
        let (window, full) = (self.opening[at].window.clone(), self.opening[at].full);
        let Some((win, _)) = self.plan(&window, full, false) else {
            return;
        };
        let Some(toplevel) = window.toplevel() else {
            return;
        };
        let area = self.desk.monitor_of(&win.ws).map(|m| m.work());
        let size = if win.floating && win.full == Full::None {
            (win.float.w > 0).then_some((win.float.w, win.float.h))
        } else {
            let (mut trial, style, id) = (self.desk.clone(), self.style(), win.id);
            let full = win.full;
            trial.open(win.clone(), &style, true);
            trial.set_full(id, Full::None);
            trial.set_full(id, full);
            trial.arrange(&style);
            trial.win(id).map(|w| (w.geo.w, w.geo.h))
        };
        toplevel.with_pending_state(|state| {
            state.size = size.map(Into::into);
            state.bounds = area.map(|area| (area.w, area.h).into());
            for (flag, on) in [
                (Flag::Fullscreen, win.full == Full::Fullscreen),
                (Flag::Maximized, win.full == Full::Maximized),
                (Flag::Activated, true),
            ] {
                if on {
                    state.states.set(flag);
                }
            }
        });
        self.tell_scale(toplevel.wl_surface());
        toplevel.send_configure();
    }

    /// Puts a window that shows something for the first time on the desktop.
    pub(crate) fn open_window(&mut self, window: Window, full: Full) {
        window.on_commit();
        let Some((mut win, effects)) = self.plan(&window, full, true) else {
            return;
        };
        self.next_window += 0x10;
        let id = win.id;
        let style = self.style();
        if win.float.w == 0 {
            let size = window.geometry().size;
            (win.float.w, win.float.h) = win.limit(size.w, size.h);
        }
        let place = effects.get("move");
        let full = std::mem::take(&mut win.full);
        let area = self.desk.monitor_of(&win.ws).map(|m| m.rect);
        let after = self.opens_after(&win.ws);
        let (class, title) = (win.class.clone(), win.title.clone());
        let ws = win.ws.clone();
        let floating = win.floating;
        self.desk.open(win, &style, after);
        self.desk.center(id, None, &style);
        if let Some(area) = area
            && let Some((x, y)) = pair(place, (area.w, area.h))
            && let Some(win) = self.desk.win_mut(id)
        {
            (win.float.x, win.float.y) = (area.x + x, area.y + y);
        }
        if !floating && let Some(win) = self.desk.win_mut(id) {
            // It never floated, so it has no place for that.
            win.float = Rect::default();
        }
        self.desk.set_full(id, full);
        self.desk.arrange(&style);

        let geo = self.desk.win(id).map(|w| w.geo).unwrap_or_default();
        let now = self.now();
        let (mut alpha, mut pop) = (Moving::new(0.), Moving::new(self.pop_size("windowsIn")));
        alpha.go(1., now, self.glide("fadeIn"));
        pop.go(1., now, self.glide("windowsIn"));
        let listed = self.proto.list.new_toplevel::<State>(&title, &class);
        let shell = Shell {
            window,
            place: Moving::new(geo),
            alpha,
            pop,
            border: Gradient::default(),
            rounding: 0.,
            opacity: 1.,
            blur: false,
            look: Look::default(),
            bar: Bar::default(),
            listed,
            commits: 0,
            private: false,
            props: Vec::new(),
            rule_tags: Vec::new(),
            tag: (String::new(), String::new()),
            swallows: None,
            no_focus: false,
            xray: None,
            shadow: true,
            idle_inhibit: String::new(),
            tabs: TabTitles::default(),
        };
        self.windows.insert(id, shell);
        self.swallow(id);
        if effects
            .get("group")
            .text()
            .is_some_and(|how| how.starts_with("set"))
        {
            self.desk.toggle_group(id, &style);
        }

        let quiet = effects.get("no_initial_focus").bool() == Some(true)
            || effects
                .get("workspace")
                .text()
                .is_some_and(|ws| ws.ends_with(" silent"));
        // A window that opens beside a fullscreen one doesn't take the screen from it.
        let hidden = self
            .desk
            .windows_of(&ws)
            .any(|w| w.id != id && w.full == Full::Fullscreen);
        if !quiet && !(hidden && !floating) {
            self.layer_focus = None;
            self.desk.focus(Some(id), reason::OTHER);
        }
        self.changed = true;
    }

    /// Which half of the focused window a new one takes: the one the mouse is in.
    fn opens_after(&self, ws: &Ws) -> bool {
        let at = self.pointer.current_location();
        self.desk
            .last_window(ws)
            .and_then(|id| self.desk.win(id))
            .filter(|w| !w.floating && w.geo.contains(at.x, at.y))
            .is_none_or(|w| {
                let (x, y) = w.geo.center();
                if w.geo.w >= w.geo.h {
                    at.x >= x.into()
                } else {
                    at.y >= y.into()
                }
            })
    }

    /// The part of the full size a window starts from, as in `popin 90%`.
    fn pop_size(&self, leaf: &str) -> f64 {
        let motion = self.config.motions.get(leaf);
        let part = motion.style.strip_prefix("popin");
        part.map_or(1., |part| {
            let part = part.trim().trim_end_matches('%').parse().unwrap_or(80.);
            f64::clamp(part / 100., 0.1, 1.)
        })
    }

    /// Takes a window off the desktop. Its last picture fades.
    pub(crate) fn close_window(&mut self, id: WinId) {
        self.leave_ghost(id);
        self.closed.push((id, self.window_info(id)));
        self.unswallow(id);
        let Some(shell) = self.windows.remove(&id) else {
            return;
        };
        self.proto.list.remove_toplevel(&shell.listed);
        self.stop_drag(id);
        self.desk.close(id);
        if self.config.bool("misc.close_special_on_empty") {
            self.desk.hide_empty_special();
        }
        self.changed = true;
    }

    fn leave_ghost(&mut self, id: WinId) {
        let now = self.now();
        let Some(win) = self.desk.win(id).filter(|w| self.desk.is_visible(w)) else {
            return;
        };
        let Some(screen) = self.desk.monitor_of(&win.ws).map(|m| m.name.clone()) else {
            return;
        };
        let (Some(fade), rect) = (self.glide("fadeOut"), win.geo) else {
            return;
        };
        let parts = self.window_parts(id, &screen);
        let (mut alpha, mut pop) = (Moving::new(1.), Moving::new(1.));
        alpha.go(0., now, Some(fade));
        pop.go(self.pop_size("windowsOut"), now, self.glide("windowsOut"));
        self.ghosts.push(Ghost {
            parts,
            screen,
            level: None,
            alpha,
            pop,
            rect,
        });
    }

    /// Moves what is on the screen to where the model has it, and tells programs their sizes.
    pub(crate) fn place_windows(&mut self) {
        let now = self.now();
        let glide = self.glide("windowsMove");
        let held = self.drag.as_ref().map(|drag| (drag.id, drag.resizes()));
        let config = &self.config;
        let colors = |names: [&str; 2]| names.map(|name| config.gradient(name));
        let colors = [
            colors(["general.col.inactive_border", "general.col.active_border"]),
            colors([
                "general.col.nogroup_border",
                "general.col.nogroup_border_active",
            ]),
            colors(["group.col.border_inactive", "group.col.border_active"]),
            colors([
                "group.col.border_locked_inactive",
                "group.col.border_locked_active",
            ]),
        ];
        let rounding = config.num("decoration.rounding").max(0.);
        let opacity = [
            config.num("decoration.inactive_opacity"),
            config.num("decoration.active_opacity"),
            config.num("decoration.fullscreen_opacity"),
        ];
        let blur = config.bool("decoration.blur.enabled");
        for at in 0..self.desk.wins.len() {
            let win = &self.desk.wins[at];
            let effects = self.effects_of(win);
            let focused = self.desk.focused == Some(win.id);
            let shown = self.desk.is_visible(win);
            let Some(shell) = self.windows.get_mut(&win.id) else {
                continue;
            };
            let dragged = held.is_some_and(|(id, _)| id == win.id);
            if dragged || !shown {
                shell.place.jump(win.geo);
            } else {
                shell.place.go(win.geo, now, glide);
            }
            let locked = |group: &u32| self.desk.groups.get(group).is_some_and(|g| g.locked);
            let kind = match win.group {
                Some(group) if locked(&group) => 3,
                Some(_) => 2,
                None if win.alone => 1,
                None => 0,
            };
            shell.border = parse_gradient(effects.get("border_color"))
                .unwrap_or(colors[kind][usize::from(focused)]);
            let full = win.full == Full::Fullscreen;
            shell.rounding = if full {
                0.
            } else {
                effects.get("rounding").num().unwrap_or(rounding)
            };
            let which = if full { 2 } else { usize::from(focused) };
            let own = effects.get("opacity").num().unwrap_or(1.);
            let surface = shell.window.wl_surface().map(std::borrow::Cow::into_owned);
            let extras = &self.extras;
            let wished = surface
                .as_ref()
                .map_or(1., |surface| extras.wished_opacity(surface));
            let glass = surface.is_some_and(|surface| extras.wants_glass(&surface));
            shell.opacity = (opacity[which] * own).clamp(0., 1.) as f32 * wished;
            shell.blur = glass || blur && effects.get("no_blur").bool() != Some(true);
            shell.private = effects.get("no_screen_share").bool() == Some(true);
            shell.xray = effects.get("xray").bool();
            shell.shadow = effects.get("no_shadow").bool() != Some(true);
            shell.no_focus = effects.get("no_focus").bool() == Some(true);
            shell.idle_inhibit = effects.get("idle_inhibit").text().unwrap_or_default();
            let tags = effects.get(TAGS).items().iter().filter_map(Value::text);
            shell.rule_tags = tags.collect();
            let bare = effects.get("decorate").bool() == Some(false);
            self.desk.wins[at].bare = bare;
            self.desk.wins[at].own_bar = shell.rule_tags.iter().any(|tag| tag == "tess-own-bar");
            let win = &self.desk.wins[at];
            let resizing = held == Some((win.id, true));
            shell.configure(win, focused, resizing);
        }
        self.stack_x11();
    }

    /// Keeps the space that panels ask for free of windows.
    pub(crate) fn reserve(&mut self) {
        for screen in &self.screens {
            let mut map = layer_map_for_output(&screen.output);
            map.arrange();
            let zone = rect_of(map.non_exclusive_zone());
            drop(map);
            let name = screen.output.name();
            if let Some(monitor) = self.desk.monitors.iter_mut().find(|m| m.name == name) {
                let own = screen.reserved;
                monitor.reserved = Sides {
                    top: zone.y + own.top,
                    left: zone.x + own.left,
                    right: monitor.rect.w - zone.right() + own.right,
                    bottom: monitor.rect.h - zone.bottom() + own.bottom,
                };
            }
        }
    }

    /// What should have the keyboard.
    pub(crate) fn wanted_focus(&self) -> Option<KeyFocus> {
        if self.lock.on {
            let here = self.desk.here().map(|m| m.name.clone());
            let surfaces = &self.lock.surfaces;
            let own = surfaces.iter().find(|(o, _)| Some(o.name()) == here);
            return own
                .or(surfaces.first())
                .map(|(_, lock)| KeyFocus::Surface(lock.wl_surface().clone()));
        }
        let exclusive = self.layers.iter().rev().find(|layer| {
            let state = layer.surface.cached_state();
            layer.mapped
                && matches!(state.layer, Level::Top | Level::Overlay)
                && state.keyboard_interactivity == KeyboardInteractivity::Exclusive
        });
        if let Some(layer) = exclusive {
            return Some(KeyFocus::Surface(layer.surface.wl_surface().clone()));
        }
        if let Some(surface) = &self.layer_focus {
            return Some(KeyFocus::Surface(surface.clone()));
        }
        let shell = self.windows.get(&self.desk.focused?)?;
        shell.focus()
    }

    /// A program asks for attention: it gets the focus, or its taskbar button shows it.
    pub(crate) fn ask_for_focus(&mut self, id: WinId) {
        if self.config.bool("misc.focus_on_activate") {
            self.layer_focus = None;
            self.desk.focus(Some(id), reason::OTHER);
        } else if self.desk.focused != Some(id)
            && let Some(win) = self.desk.win_mut(id)
        {
            win.urgent = true;
            self.ipc
                .event("urgent", address(id).trim_start_matches("0x"));
        }
        self.changed = true;
    }

    /// Tells a surface the scale of the monitor it is on.
    pub(crate) fn tell_scale(&self, surface: &WlSurface) {
        let root = root_of(surface);
        let layer = self
            .layers
            .iter()
            .find(|l| *l.surface.wl_surface() == root)
            .map(|l| l.output.name());
        let name = layer.or_else(|| {
            let win = self.window_of(surface).and_then(|id| self.desk.win(id));
            let monitor = match win {
                Some(win) => self.desk.monitor_of(&win.ws),
                None => self.desk.here(),
            };
            monitor.map(|m| m.name.clone())
        });
        let Some(screen) = self.screens.iter().find(|s| Some(s.output.name()) == name) else {
            return;
        };
        let scale = screen.output.current_scale();
        let transform = screen.output.current_transform();
        with_states(surface, |states| {
            smithay::wayland::compositor::send_surface_state(
                surface,
                states,
                scale.integer_scale(),
                transform,
            );
            with_fractional_scale(states, |fractional| {
                fractional.set_preferred_scale(scale.fractional_scale());
            });
        });
    }

    /// Follows a size the program chose itself, as terminals and dialogs do.
    fn follow_size(&mut self, id: WinId) {
        let (Some(win), Some(shell)) = (self.desk.win(id), self.windows.get(&id)) else {
            return;
        };
        let limits = limits(&shell.window);
        let size = shell.window.geometry().size;
        let answered = shell.window.toplevel().is_some_and(|toplevel| {
            let told = Some((win.float.w, win.float.h).into());
            toplevel.current_state().size == told && !toplevel.has_pending_changes()
        });
        let held = self.drag.as_ref().is_some_and(|drag| drag.id == id);
        let follows = answered && win.floating && win.full == Full::None && !held;
        let Some(win) = self.desk.win_mut(id) else {
            return;
        };
        (win.min, win.max) = limits;
        if follows && size.w > 0 && size.h > 0 && (win.float.w, win.float.h) != (size.w, size.h) {
            (win.float.w, win.float.h) = (size.w, size.h);
            self.changed = true;
        }
    }

    fn rename(&mut self, toplevel: &ToplevelSurface) {
        let Some(id) = self.window_of(toplevel.wl_surface()) else {
            return;
        };
        let (class, title) = names(toplevel);
        self.renamed(id, &class, &title);
    }

    pub(crate) fn renamed(&mut self, id: WinId, class: &str, title: &str) {
        if !self.desk.set_title(id, class, title) {
            return;
        }
        if let Some(shell) = self.windows.get(&id) {
            shell.listed.send_title(title);
            shell.listed.send_app_id(class);
            shell.listed.send_done();
        }
        self.changed = true;
    }

    pub(crate) fn request_full(&mut self, window: &Window, full: Full) {
        if let Some(opening) = self.opening.iter_mut().find(|o| o.window == *window) {
            opening.full = full;
            return;
        }
        let found = self.windows.iter().find(|(_, s)| s.window == *window);
        if let Some(id) = found.map(|(id, _)| *id) {
            self.desk.set_full(id, full);
            // Programs wait for an answer even when nothing changes.
            if let Some(toplevel) = window.toplevel() {
                self.refresh_now();
                toplevel.send_configure();
            }
            self.changed = true;
        }
    }

    pub(crate) fn refresh_now(&mut self) {
        self.changed = true;
        self.refresh();
    }

    pub(crate) fn shell_of(&mut self, toplevel: &XdgToplevel) -> Option<&mut Shell> {
        self.windows.values_mut().find(|s| {
            s.window
                .toplevel()
                .is_some_and(|own| own.xdg_toplevel() == toplevel)
        })
    }

    fn window_for(&self, toplevel: &ToplevelSurface) -> Option<Window> {
        let same = |window: &&Window| window.toplevel() == Some(toplevel);
        let open = self.windows.values().map(|s| &s.window);
        open.chain(self.opening.iter().map(|o| &o.window))
            .find(same)
            .cloned()
    }

    fn commit_layer(&mut self, root: &WlSurface) -> bool {
        let found = |l: &Layer| l.surface.wl_surface() == root;
        let Some(at) = self.layers.iter().position(found) else {
            return false;
        };
        let (surface, output) = (
            self.layers[at].surface.clone(),
            self.layers[at].output.clone(),
        );
        let told = with_states(root, |states| {
            let data = states.data_map.get::<LayerSurfaceData>();
            data.and_then(|data| data.lock().ok())
                .is_some_and(|data| data.initial_configure_sent)
        });
        let moved = layer_map_for_output(&output).arrange();
        if !told {
            self.tell_scale(root);
            surface.layer_surface().send_configure();
            return true;
        }
        let mapped = has_buffer(root);
        if mapped != self.layers[at].mapped {
            let now = self.now();
            let namespace = surface.namespace().to_owned();
            let subject = Subject {
                namespace: &namespace,
                ..Subject::default()
            };
            let effects = self.config.layer_effects(&subject);
            let still = effects.get("no_anim").bool() == Some(true);
            let fade = self.glide("fadeLayersIn").filter(|_| !still);
            let size = if still { 1. } else { self.pop_size("layersIn") };
            let slide = self.glide("layersIn").filter(|_| !still);
            let blur = self.config.bool("decoration.blur.enabled");
            let layer = &mut self.layers[at];
            layer.mapped = mapped;
            layer.alpha.jump(0.);
            layer.dress(&effects, blur);
            if mapped {
                layer.alpha.go(1., now, fade);
                layer.pop.jump(size);
                layer.pop.go(1., now, slide);
                self.ipc.event("openlayer", &namespace);
                let keys = surface.cached_state().keyboard_interactivity;
                if keys != KeyboardInteractivity::None {
                    self.layer_focus = Some(root.clone());
                }
            } else {
                self.ipc.event("closelayer", &namespace);
                self.drop_layer_focus(root);
            }
            self.changed = true;
        }
        if moved {
            self.changed = true;
        }
        self.redraw_output(&output);
        true
    }

    fn drop_layer_focus(&mut self, root: &WlSurface) {
        if self.layer_focus.as_ref() == Some(root) {
            self.layer_focus = None;
        }
        self.changed = true;
    }

    fn fade_layer(&mut self, at: usize) {
        let layer = &self.layers[at];
        let name = layer.output.name();
        let (Some(fade), true) = (self.glide("fadeLayersOut"), layer.mapped) else {
            return;
        };
        let level = layer.surface.layer();
        let parts = self.layer_parts(at);
        let now = self.now();
        let mut alpha = Moving::new(1.);
        alpha.go(0., now, Some(fade));
        self.ghosts.push(Ghost {
            parts,
            screen: name,
            level: Some(level),
            alpha,
            pop: Moving::new(1.),
            rect: Rect::default(),
        });
    }

    /// Keeps a popup on the monitor its window is on.
    fn place_popup(&self, popup: &PopupSurface, positioner: PositionerState) {
        let kind = PopupKind::Xdg(popup.clone());
        let area = find_popup_root_surface(&kind).ok().and_then(|root| {
            let offset = get_popup_toplevel_coords(&kind);
            let layer = self.layers.iter().find(|l| *l.surface.wl_surface() == root);
            let (origin, monitor) = if let Some(layer) = layer {
                let monitor = self.desk.monitor(&layer.output.name())?;
                let map = layer_map_for_output(&layer.output);
                let place = map.layer_geometry(&layer.surface)?;
                let origin = (monitor.rect.x + place.loc.x, monitor.rect.y + place.loc.y);
                (origin, monitor)
            } else {
                let win = self.window_of(&root).and_then(|id| self.desk.win(id))?;
                ((win.geo.x, win.geo.y), self.desk.monitor_of(&win.ws)?)
            };
            let mut area = rectangle(monitor.rect);
            area.loc -= Point::from(origin) + offset;
            Some(area)
        });
        popup.with_pending_state(|state| {
            state.positioner = positioner;
            state.geometry = match area {
                Some(area) => positioner.get_unconstrained_geometry(area),
                None => positioner.get_geometry(),
            };
        });
    }
}

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.proto.compositor
    }

    #[expect(clippy::expect_used, reason = "every client is given one of the two")]
    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        client
            .get_data::<XWaylandClientData>()
            .map(|data| &data.compositor_state)
            .or_else(|| {
                client
                    .get_data::<ClientState>()
                    .map(|data| &data.compositor)
            })
            .expect("a client of this compositor")
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        add_pre_commit_hook::<State, _>(surface, |state, _, surface| state.before_commit(surface));
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<State>(surface);
        self.popups.commit(surface);
        if is_sync_subsurface(surface) {
            return;
        }
        let root = root_of(surface);

        let same = |o: &Opening| o.window.wl_surface().as_deref() == Some(&root);
        if let Some(at) = self.opening.iter().position(same) {
            let started = self.opening[at]
                .window
                .toplevel()
                .is_some_and(ToplevelSurface::is_initial_configure_sent);
            if !started {
                self.greet(at);
            } else if has_buffer(&root) {
                let opening = self.opening.remove(at);
                self.open_window(opening.window, opening.full);
            }
            return;
        }
        if self.commit_layer(&root) {
            return;
        }
        if let Some(popup) = self.popups.find_popup(&root) {
            if let PopupKind::Xdg(popup) = &popup
                && !popup.is_initial_configure_sent()
            {
                self.tell_scale(&root);
                let _ = popup.send_configure();
            }
            self.redraw_surface(&root);
            return;
        }
        if let Some(id) = self.window_of(&root) {
            if let Some(shell) = self.windows.get(&id) {
                shell.window.on_commit();
                let window = shell.window.clone();
                if window.is_wayland() && !has_buffer(&root) {
                    self.close_window(id);
                    if let Some(toplevel) = window.toplevel() {
                        toplevel.reset_initial_configure_sent();
                    }
                    let full = Full::None;
                    self.opening.push(Opening { window, full });
                    return;
                }
            }
            self.follow_size(id);
        }
        if self.drag_icon.as_ref() == Some(&root) {
            self.move_drag_icon(&root);
        }
        self.redraw_surface(&root);
    }

    fn destroyed(&mut self, _: &WlSurface) {
        self.redraw();
    }
}
smithay::delegate_compositor!(State);

impl State {
    /// Holds a commit back until its picture is drawn, and keeps the last one of a window that
    /// is about to show none.
    fn before_commit(&mut self, surface: &WlSurface) {
        let (buffer, acquire, removed) = with_states(surface, |states| {
            let acquire = states
                .cached_state
                .get::<DrmSyncobjCachedState>()
                .pending()
                .acquire_point
                .clone();
            let mut attributes = states.cached_state.get::<SurfaceAttributes>();
            let buffer = &attributes.pending().buffer;
            let removed = matches!(buffer, Some(BufferAssignment::Removed));
            let buffer = match buffer {
                Some(BufferAssignment::NewBuffer(buffer)) => get_dmabuf(buffer).ok().cloned(),
                _ => None,
            };
            (buffer, acquire, removed)
        });
        if removed {
            let window = self.windows.iter().find(|(_, shell)| {
                shell.window.is_wayland() && shell.window.wl_surface().as_deref() == Some(surface)
            });
            let id = window.map(|(id, _)| *id);
            let layer = self
                .layers
                .iter()
                .position(|l| l.surface.wl_surface() == surface);
            if let Some(id) = id {
                self.leave_ghost(id);
            } else if let Some(at) = layer {
                self.fade_layer(at);
            }
        }
        let (Some(buffer), Some(client)) = (buffer, surface.client()) else {
            return;
        };
        let ready = move |state: &mut State| {
            let dh = state.dh.clone();
            state
                .client_compositor_state(&client)
                .blocker_cleared(state, &dh);
        };
        if let Some(acquire) = acquire
            && let Ok((blocker, source)) = acquire.generate_blocker()
        {
            let waiting = self.handle.insert_source(source, move |(), (), state| {
                ready(state);
                Ok(())
            });
            if waiting.is_ok() {
                add_blocker(surface, blocker);
            }
        } else if let Ok((blocker, source)) = buffer.generate_blocker(Interest::READ) {
            let waiting = self.handle.insert_source(source, move |_, _, state| {
                ready(state);
                Ok(())
            });
            if waiting.is_ok() {
                add_blocker(surface, blocker);
            }
        }
    }
}

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.proto.xdg
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        self.opening.push(Opening {
            window: Window::new_wayland_window(surface),
            full: Full::None,
        });
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        self.modals.retain(|other| *other != surface);
        self.opening
            .retain(|o| o.window.toplevel() != Some(&surface));
        let found = self
            .windows
            .iter()
            .find(|(_, shell)| shell.window.toplevel() == Some(&surface));
        if let Some(id) = found.map(|(id, _)| *id) {
            self.close_window(id);
        }
    }

    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        self.place_popup(&surface, positioner);
        if let Err(problem) = self.popups.track_popup(PopupKind::Xdg(surface)) {
            tracing::debug!("a popup without a parent: {problem}");
        }
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        self.place_popup(&surface, positioner);
        surface.send_repositioned(token);
    }

    fn popup_destroyed(&mut self, _: PopupSurface) {
        self.changed = true;
    }

    fn grab(&mut self, surface: PopupSurface, _: WlSeat, serial: Serial) {
        self.grab_popup(PopupKind::Xdg(surface), serial);
    }

    fn move_request(&mut self, surface: ToplevelSurface, _: WlSeat, serial: Serial) {
        if self.pointer.has_grab(serial)
            && let Some(id) = self.window_of(surface.wl_surface())
        {
            self.start_drag(id, None, true);
        }
    }

    fn resize_request(
        &mut self,
        surface: ToplevelSurface,
        _: WlSeat,
        serial: Serial,
        edges: ResizeEdge,
    ) {
        if self.pointer.has_grab(serial)
            && let Some(id) = self.window_of(surface.wl_surface())
        {
            let bits = edges as u32;
            let edges = crate::tiling::Edges {
                top: bits & 1 != 0,
                bottom: bits & 2 != 0,
                left: bits & 4 != 0,
                right: bits & 8 != 0,
            };
            self.start_drag(id, Some(edges), true);
        }
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for(&surface) {
            self.request_full(&window, Full::Maximized);
        }
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for(&surface) {
            self.request_full(&window, Full::None);
        }
    }

    fn fullscreen_request(&mut self, surface: ToplevelSurface, output: Option<WlOutput>) {
        let Some(window) = self.window_for(&surface) else {
            return;
        };
        let wanted = output.as_ref().and_then(Output::from_resource);
        if let Some(name) = wanted.map(|output| output.name())
            && let Some(id) = self.window_of(surface.wl_surface())
            && let Some(ws) = self.desk.monitor(&name).map(|m| m.active.clone())
        {
            let style = self.style();
            self.desk.move_to(id, &ws, true, &style);
        }
        self.request_full(&window, Full::Fullscreen);
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for(&surface) {
            self.request_full(&window, Full::None);
        }
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        if let Some(id) = self.window_of(surface.wl_surface()) {
            self.minimize(id);
        }
    }

    fn app_id_changed(&mut self, surface: ToplevelSurface) {
        self.rename(&surface);
    }

    fn title_changed(&mut self, surface: ToplevelSurface) {
        self.rename(&surface);
    }
}
smithay::delegate_xdg_shell!(State);

impl State {
    /// Puts a terminal away while a window that was started in it is open.
    fn swallow(&mut self, id: WinId) {
        if !self.config.bool("misc.enable_swallow") {
            return;
        }
        let pattern = |name: &str| {
            let text = self.config.text(name);
            crate::pattern::Pattern::new(&text)
                .ok()
                .filter(|_| !text.is_empty())
        };
        let Some(wanted) = pattern("misc.swallow_regex") else {
            return;
        };
        let except = pattern("misc.swallow_exception_regex");
        let Some(pid) = self.desk.win(id).map(|w| w.pid) else {
            return;
        };
        let mut hosts = self.desk.wins.iter().filter(|w| {
            w.id != id
                && w.pid != pid
                && wanted.matches(&w.class)
                && except
                    .as_ref()
                    .is_none_or(|except| !except.matches(&w.title))
        });
        let host = hosts
            .find(|w| crate::session::comes_from(pid, w.pid))
            .map(|w| w.id);
        if let Some(host) = host {
            self.swallow_window(id, host);
        }
    }

    fn swallow_window(&mut self, id: WinId, host: WinId) {
        let Some((ws, floating, float)) = self
            .desk
            .win(host)
            .map(|w| (w.ws.clone(), w.floating, w.float))
        else {
            return;
        };
        let style = self.style();
        self.desk.set_floating(id, Some(floating), &style);
        self.desk.move_to(id, &ws, false, &style);
        if let Some(win) = self.desk.win_mut(id).filter(|_| floating) {
            win.float = float;
        }
        self.desk.swap(id, host, &style);
        self.desk
            .move_to(host, &Ws::Special(SWALLOWED.into()), false, &style);
        if let Some(shell) = self.windows.get_mut(&id) {
            shell.swallows = Some(host);
        }
        self.changed = true;
    }

    /// Brings back the terminal that a window took the place of.
    fn unswallow(&mut self, id: WinId) {
        let host = self
            .windows
            .get_mut(&id)
            .and_then(|shell| shell.swallows.take());
        let Some((host, ws)) = host.zip(self.desk.win(id).map(|w| w.ws.clone())) else {
            return;
        };
        let style = self.style();
        self.desk
            .move_to(host, &ws, self.desk.focused == Some(id), &style);
        self.desk.swap(host, id, &style);
        self.changed = true;
    }

    pub(crate) fn toggle_swallow(&mut self, id: WinId) {
        if self
            .windows
            .get(&id)
            .is_some_and(|shell| shell.swallows.is_some())
        {
            self.unswallow(id);
        } else {
            self.swallow(id);
        }
    }

    /// Puts a window away the way the title bars and the taskbar do.
    pub(crate) fn minimize(&mut self, id: WinId) {
        let Some(ws) = self.desk.win(id).and_then(|w| w.ws.id()) else {
            return;
        };
        let hidden = Ws::Special(format!("tess-minimized-{ws}"));
        let style = self.style();
        self.desk.move_to(id, &hidden, false, &style);
        self.changed = true;
    }

    fn grab_popup(&mut self, popup: PopupKind, serial: Serial) {
        use smithay::desktop::{PopupKeyboardGrab, PopupPointerGrab, PopupUngrabStrategy};
        use smithay::input::pointer::Focus;
        let Ok(root) = find_popup_root_surface(&popup) else {
            return;
        };
        let window = self.window_of(&root).and_then(|id| self.windows.get(&id));
        let focus = window
            .and_then(Shell::focus)
            .unwrap_or(KeyFocus::Surface(root));
        let seat = self.seat.clone();
        let Ok(mut grab) = self.popups.grab_popup(focus, popup, &seat, serial) else {
            return;
        };
        let before = grab.previous_serial().unwrap_or(serial);
        if let Some(keyboard) = seat.get_keyboard() {
            if keyboard.is_grabbed() && !keyboard.has_grab(serial) && !keyboard.has_grab(before) {
                grab.ungrab(PopupUngrabStrategy::All);
                return;
            }
            keyboard.set_focus(self, grab.current_grab(), serial);
            keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        }
        let pointer = self.pointer.clone();
        if pointer.is_grabbed() && !pointer.has_grab(serial) && !pointer.has_grab(before) {
            grab.ungrab(PopupUngrabStrategy::All);
            return;
        }
        pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
    }

    /// Moves the picture under the mouse during a drag as its program asks.
    fn move_drag_icon(&mut self, icon: &WlSurface) {
        let by = with_states(icon, |states| {
            let mut attributes = states.cached_state.get::<SurfaceAttributes>();
            attributes.current().buffer_delta.take()
        });
        if let Some(by) = by {
            self.drag_offset += by;
        }
    }
}

impl WlrLayerShellHandler for State {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.proto.layers
    }

    fn new_layer_surface(
        &mut self,
        surface: WlrLayerSurface,
        output: Option<WlOutput>,
        _: Level,
        namespace: String,
    ) {
        let here = self.desk.here().map(|m| m.name.clone());
        let output = output.as_ref().and_then(Output::from_resource).or_else(|| {
            let screen = self.screens.iter().find(|s| Some(s.output.name()) == here);
            screen.map(|s| s.output.clone())
        });
        let Some(output) = output else {
            surface.send_close();
            return;
        };
        let surface = LayerSurface::new(surface, namespace);
        if let Err(problem) = layer_map_for_output(&output).map_layer(&surface) {
            tracing::warn!("a panel could not be shown: {problem}");
            return;
        }
        self.next_layer += 0x10;
        self.layers.push(Layer {
            surface,
            output,
            mapped: false,
            alpha: Moving::new(0.),
            blur: false,
            ignore_alpha: 0.,
            blur_popups: false,
            xray: None,
            dim_around: false,
            order: 0,
            above_lock: false,
            private: false,
            pop: Moving::new(1.),
            number: self.next_layer,
            look: Look::default(),
        });
    }

    fn new_popup(&mut self, _: WlrLayerSurface, popup: PopupSurface) {
        // Its parent is known only now, so it is placed again.
        let positioner = popup.with_pending_state(|state| state.positioner);
        self.place_popup(&popup, positioner);
        let _ = self.popups.track_popup(PopupKind::Xdg(popup));
    }

    fn layer_destroyed(&mut self, surface: WlrLayerSurface) {
        let same = |l: &Layer| *l.surface.layer_surface() == surface;
        let Some(at) = self.layers.iter().position(same) else {
            return;
        };
        self.fade_layer(at);
        let layer = self.layers.remove(at);
        layer_map_for_output(&layer.output).unmap_layer(&layer.surface);
        if layer.mapped {
            self.ipc.event("closelayer", layer.surface.namespace());
        }
        self.drop_layer_focus(layer.surface.wl_surface());
    }
}
smithay::delegate_layer_shell!(State);

/// The popups of a surface, the last opened first, with where they are from its origin.
pub(crate) fn popups(root: &WlSurface) -> Vec<(PopupKind, Point<i32, Logical>)> {
    let mut found: Vec<_> = PopupManager::popups_for_surface(root).collect();
    found.reverse();
    found
}

/// The surface at a point of a window or panel, and its origin, both from the origin of the root.
pub(crate) fn surface_at(
    root: &WlSurface,
    at: Point<f64, Logical>,
    kind: WindowSurfaceType,
) -> Option<(WlSurface, Point<i32, Logical>)> {
    smithay::desktop::utils::under_from_surface_tree(root, at, (0, 0), kind)
}

/// The next number that tells events apart.
pub(crate) fn serial() -> Serial {
    SERIAL_COUNTER.next_serial()
}
