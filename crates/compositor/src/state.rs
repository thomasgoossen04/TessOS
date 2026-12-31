//! The compositor: what it holds, and how a round of the event loop ends.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use smithay::backend::renderer::ImportDma;
use smithay::desktop::{PopupManager, Window};
use smithay::input::keyboard::{Keysym, XkbConfig};
use smithay::input::pointer::{CursorIcon, CursorImageStatus, PointerHandle};
use smithay::input::{Seat, SeatState};
use smithay::output::Output;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{
    Interest, LoopHandle, LoopSignal, Mode, PostAction, RegistrationToken,
};
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Display, DisplayHandle};
use smithay::utils::{Clock, IsAlive, Logical, Monotonic, Point, SERIAL_COUNTER};
use smithay::wayland::compositor::{CompositorClientState, CompositorState};
use smithay::wayland::dmabuf::{DmabufFeedbackBuilder, DmabufGlobal, DmabufState};
use smithay::wayland::drm_syncobj::{DrmSyncobjState, supports_syncobj_eventfd};
use smithay::wayland::foreign_toplevel_list::ForeignToplevelListState;
use smithay::wayland::idle_notify::IdleNotifierState;
use smithay::wayland::keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitState;
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::security_context::SecurityContext;
use smithay::wayland::selection::data_device::DataDeviceState;
use smithay::wayland::selection::primary_selection::PrimarySelectionState;
use smithay::wayland::selection::{ext_data_control, wlr_data_control};
use smithay::wayland::session_lock::{LockSurface, SessionLockManagerState, SessionLocker};
use smithay::wayland::shell::wlr_layer::WlrLayerShellState;
use smithay::wayland::shell::xdg::{ToplevelSurface, XdgShellState};
use smithay::wayland::shm::ShmState;
use smithay::wayland::socket::ListeningSocketSource;
use smithay::wayland::xdg_activation::XdgActivationState;
use smithay::wayland::xdg_foreign::XdgForeignState;
use smithay::wayland::xwayland_shell::XWaylandShellState;
use smithay::xwayland::X11Wm;

use crate::backend::Backend;
use crate::capture::Captures;
use crate::config::{Bind, Config, MonitorRule};
use crate::cursor::Cursors;
use crate::desk::{Desk, Note, Style, WinId, Ws};
use crate::extras::Extras;
use crate::gamma::Gamma;
use crate::heads::Heads;
use crate::input::{Drag, Swipe};
use crate::ipc::Ipc;
use crate::lists::Lists;
use crate::lua::Lua;
use crate::notice::Notice;
use crate::render::{Gfx, Look, Screen};
use crate::session::Names;
use crate::shell::{Ghost, Layer, Opening, Shell};
use crate::titlebar::Button;
use crate::titlebar::Titlebars;
use crate::value::Value;

/// What is kept for each program that is connected.
#[derive(Debug, Default)]
pub(crate) struct ClientState {
    pub(crate) compositor: CompositorClientState,
    pub(crate) security: Option<SecurityContext>,
}

impl ClientData for ClientState {
    fn initialized(&self, _: ClientId) {}
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {}
}

/// The protocols, each with the state Smithay keeps for it.
pub(crate) struct Protocols {
    pub(crate) compositor: CompositorState,
    pub(crate) shm: ShmState,
    pub(crate) dmabuf: DmabufState,
    pub(crate) dmabuf_global: Option<DmabufGlobal>,
    pub(crate) syncobj: Option<DrmSyncobjState>,
    pub(crate) xdg: XdgShellState,
    pub(crate) layers: WlrLayerShellState,
    pub(crate) lock: SessionLockManagerState,
    pub(crate) seats: SeatState<State>,
    pub(crate) data: DataDeviceState,
    pub(crate) primary: PrimarySelectionState,
    pub(crate) wlr_data: wlr_data_control::DataControlState,
    pub(crate) ext_data: ext_data_control::DataControlState,
    pub(crate) activation: XdgActivationState,
    pub(crate) foreign: XdgForeignState,
    pub(crate) list: ForeignToplevelListState,
    pub(crate) idle: IdleNotifierState<State>,
    pub(crate) inhibit_keys: KeyboardShortcutsInhibitState,
    pub(crate) xwayland: XWaylandShellState,
    pub(crate) _outputs: OutputManagerState,
}

/// The screen lock. It stays when the program that locks goes away: the next one takes over.
#[derive(Default)]
pub(crate) struct Lock {
    pub(crate) on: bool,
    /// Hears that the screen is locked once every monitor shows that.
    pub(crate) waiting: Option<SessionLocker>,
    pub(crate) owner: Option<
        smithay::reexports::wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::ExtSessionLockV1,
    >,
    pub(crate) surfaces: Vec<(Output, LockSurface)>,
}

pub(crate) struct State {
    pub(crate) dh: DisplayHandle,
    pub(crate) handle: LoopHandle<'static, State>,
    pub(crate) signal: LoopSignal,
    pub(crate) clock: Clock<Monotonic>,
    pub(crate) proto: Protocols,
    pub(crate) backend: Backend,
    pub(crate) gfx: Gfx,
    pub(crate) screens: Vec<Screen>,

    pub(crate) desk: Desk,
    pub(crate) config: Config,
    pub(crate) lua: Rc<Lua>,
    pub(crate) ipc: Ipc,
    pub(crate) started: bool,
    pub(crate) config_file: std::path::PathBuf,
    /// The files the config is made of, and what watches them.
    pub(crate) sources: Vec<std::path::PathBuf>,
    pub(crate) watch: Option<RegistrationToken>,
    pub(crate) reload_soon: bool,
    /// Whether options or monitors changed since the config was read.
    pub(crate) stale: bool,
    pub(crate) stale_monitors: bool,
    /// What programs said about monitors, which wins over the config.
    pub(crate) monitor_rules: BTreeMap<String, MonitorRule>,
    pub(crate) names: Names,
    pub(crate) children: Vec<std::process::Child>,
    pub(crate) at_start: Vec<String>,
    /// Rules for the windows of programs, by the number of the program.
    pub(crate) exec_rules: Vec<(i32, Value)>,
    pub(crate) timers: BTreeMap<i64, RegistrationToken>,
    /// The layouts of the config, and the workspaces that it arranges now.
    pub(crate) layouts: Vec<String>,
    pub(crate) laying: Vec<Ws>,
    pub(crate) notices: Vec<Notice>,
    pub(crate) error: Option<Notice>,
    pub(crate) next_notice: i32,
    /// What windows were like that closed, for the functions that hear of it.
    pub(crate) closed: Vec<(WinId, Value)>,

    pub(crate) windows: BTreeMap<WinId, Shell>,
    /// Windows that haven't shown anything.
    pub(crate) opening: Vec<Opening>,
    /// Windows and panels on their way out.
    pub(crate) ghosts: Vec<Ghost>,
    pub(crate) next_window: WinId,
    pub(crate) layers: Vec<Layer>,
    /// The panel that has the keyboard, over the focused window.
    pub(crate) layer_focus: Option<WlSurface>,
    /// X11 menus and the like, which place themselves.
    pub(crate) menus: Vec<Window>,
    pub(crate) popups: PopupManager,
    pub(crate) lock: Lock,
    pub(crate) captures: Captures,
    pub(crate) extras: Extras,
    pub(crate) heads: Heads,
    pub(crate) lists: Lists,
    /// The colors programs gave to monitors.
    pub(crate) gammas: Vec<Gamma>,
    pub(crate) titlebars: Titlebars,
    pub(crate) xwm: Option<X11Wm>,
    pub(crate) x11_order: Vec<u32>,
    pub(crate) next_layer: u32,

    pub(crate) seat: Seat<State>,
    pub(crate) pointer: PointerHandle<State>,
    pub(crate) cursor: CursorImageStatus,
    pub(crate) cursors: Cursors,
    pub(crate) drag_icon: Option<WlSurface>,
    pub(crate) drag_offset: Point<i32, Logical>,
    /// The window the mouse moves or resizes.
    pub(crate) drag: Option<Drag>,
    pub(crate) inhibitors: Vec<WlSurface>,
    /// Dialogs that the window they belong to waits for.
    pub(crate) modals: Vec<ToplevelSurface>,
    /// Whether something keeps the computer awake.
    pub(crate) awake: bool,
    /// Keys and buttons that are down and that binds have to do with.
    pub(crate) taken: Vec<Held>,
    pub(crate) last_press: Option<Taken>,
    pub(crate) repeating: Option<RegistrationToken>,
    pub(crate) last_input: Duration,
    pub(crate) last_wheel: Duration,
    pub(crate) submap: String,
    pub(crate) swipe: Option<Swipe>,
    /// The next click ends the program of a window.
    pub(crate) kill_mode: bool,
    /// The layout of the keyboard as the config wrote it, and the one in use by name.
    pub(crate) keymap_of: Option<[String; 6]>,
    pub(crate) keymap: (i32, String),
    pub(crate) last_keyboard: String,

    /// The monitor the mouse was last drawn on.
    pub(crate) pointer_was: Option<i32>,
    pub(crate) pointer_hidden: bool,
    /// It has to be drawn again.
    pub(crate) pointer_stale: bool,
    /// When the mouse last moved.
    pub(crate) pointer_rests: Duration,
    /// A timer waits to hide a pointer that rests.
    pub(crate) pointer_watched: bool,
    pub(crate) hovered: Option<u64>,
    pub(crate) edge_icon: Option<CursorIcon>,
    pub(crate) cursor_look: Look,
    /// The cursor theme that a program chose.
    pub(crate) own_cursor: Option<(String, i32)>,
    /// The title bar that was pressed, and which button of it.
    pub(crate) bar_press: Option<(WinId, Option<Button>)>,

    /// Whether windows may have to move, or the focus.
    pub(crate) changed: bool,
}

/// A key or button that is down.
pub(crate) struct Held {
    pub(crate) what: Taken,
    /// Those that wait for what happens until it is let go of.
    pub(crate) binds: Vec<Bind>,
    /// Whether programs don't know of it.
    pub(crate) takes: bool,
    pub(crate) at: Point<f64, Logical>,
    pub(crate) moved: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Taken {
    Key(u32),
    Button(u32),
}

pub(crate) struct Setup {
    pub(crate) display: Display<State>,
    pub(crate) handle: LoopHandle<'static, State>,
    pub(crate) signal: LoopSignal,
    pub(crate) backend: Backend,
    pub(crate) gfx: Gfx,
}

impl State {
    /// The compositor without a monitor and without a socket.
    pub(crate) fn new(setup: Setup) -> Result<State, Box<dyn std::error::Error>> {
        let Setup {
            display,
            handle,
            signal,
            backend,
            gfx,
        } = setup;
        let dh = display.handle();
        let clock = Clock::new();

        handle.insert_source(
            Generic::new(display, Interest::READ, Mode::Level),
            |_, display, state| {
                // SAFETY: the display stays where it is.
                unsafe { display.get_mut() }.dispatch_clients(state)?;
                Ok(PostAction::Continue)
            },
        )?;

        let mut seats = SeatState::new();
        let mut seat = seats.new_wl_seat(&dh, "seat0");
        let pointer = seat.add_pointer();
        seat.add_keyboard(XkbConfig::default(), 600, 25)?;
        seat.add_touch();
        crate::protocols::globals(&dh, clock.id() as u32);
        let primary = PrimarySelectionState::new::<State>(&dh);
        let trusted = crate::wayland::is_trusted;
        let proto = Protocols {
            compositor: CompositorState::new_v6::<State>(&dh),
            shm: ShmState::new::<State>(&dh, gfx.shm_formats()),
            dmabuf: DmabufState::new(),
            dmabuf_global: None,
            syncobj: None,
            xdg: XdgShellState::new::<State>(&dh),
            layers: WlrLayerShellState::new_with_filter::<State, _>(&dh, trusted),
            lock: SessionLockManagerState::new::<State, _>(&dh, trusted),
            data: DataDeviceState::new::<State>(&dh),
            wlr_data: wlr_data_control::DataControlState::new::<State, _>(
                &dh,
                Some(&primary),
                trusted,
            ),
            ext_data: ext_data_control::DataControlState::new::<State, _>(
                &dh,
                Some(&primary),
                trusted,
            ),
            primary,
            activation: XdgActivationState::new::<State>(&dh),
            foreign: XdgForeignState::new::<State>(&dh),
            list: ForeignToplevelListState::new_with_filter::<State>(&dh, trusted),
            idle: IdleNotifierState::new(&dh, handle.clone()),
            inhibit_keys: KeyboardShortcutsInhibitState::new::<State>(&dh),
            xwayland: XWaylandShellState::new::<State>(&dh),
            _outputs: OutputManagerState::new_with_xdg_output::<State>(&dh),
            seats,
        };

        let state = State {
            dh,
            handle,
            signal,
            clock,
            proto,
            backend,
            gfx,
            screens: Vec::new(),
            desk: Desk::default(),
            config: Config::default(),
            lua: Rc::new(Lua::new()?),
            ipc: Ipc::default(),
            started: false,
            config_file: crate::session::config_path(),
            sources: Vec::new(),
            watch: None,
            reload_soon: false,
            stale: false,
            stale_monitors: false,
            monitor_rules: BTreeMap::new(),
            names: Names::default(),
            children: Vec::new(),
            at_start: Vec::new(),
            exec_rules: Vec::new(),
            timers: BTreeMap::new(),
            layouts: Vec::new(),
            laying: Vec::new(),
            notices: Vec::new(),
            error: None,
            next_notice: 0,
            closed: Vec::new(),
            windows: BTreeMap::new(),
            opening: Vec::new(),
            ghosts: Vec::new(),
            next_window: 0x5e55_0000_1000,
            layers: Vec::new(),
            layer_focus: None,
            menus: Vec::new(),
            popups: PopupManager::default(),
            lock: Lock::default(),
            captures: Captures::default(),
            extras: Extras::default(),
            heads: Heads::default(),
            lists: Lists::default(),
            gammas: Vec::new(),
            titlebars: Titlebars::default(),
            xwm: None,
            x11_order: Vec::new(),
            next_layer: 0x1000,
            seat,
            pointer,
            cursor: CursorImageStatus::default_named(),
            cursors: Cursors::default(),
            drag_icon: None,
            drag_offset: Point::default(),
            drag: None,
            inhibitors: Vec::new(),
            modals: Vec::new(),
            awake: false,
            taken: Vec::new(),
            last_press: None,
            repeating: None,
            last_input: Duration::ZERO,
            last_wheel: Duration::ZERO,
            submap: String::new(),
            swipe: None,
            kill_mode: false,
            keymap_of: None,
            keymap: (0, String::new()),
            last_keyboard: String::new(),
            pointer_was: None,
            pointer_hidden: false,
            pointer_stale: false,
            pointer_rests: Duration::ZERO,
            pointer_watched: false,
            hovered: None,
            edge_icon: None,
            cursor_look: Look::default(),
            own_cursor: None,
            bar_press: None,
            changed: true,
        };
        Ok(state)
    }

    /// Opens the socket that programs connect to.
    pub(crate) fn listen(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let socket = ListeningSocketSource::new_auto()?;
        self.names.wayland = socket.socket_name().to_string_lossy().into_owned();
        self.handle.insert_source(socket, |stream, (), state| {
            let client = Arc::new(ClientState::default());
            if let Err(problem) = state.dh.insert_client(stream, client) {
                tracing::warn!("a program could not connect: {problem}");
            }
        })?;
        self.open_ipc()
    }

    pub(crate) fn now(&self) -> Duration {
        self.clock.now().into()
    }

    pub(crate) fn style(&self) -> Style {
        self.config.style(Some(self.titlebars.height()))
    }

    /// Whether `key` is held down.
    pub(crate) fn is_down(&self, key: Keysym) -> bool {
        self.seat.get_keyboard().is_some_and(|keyboard| {
            keyboard.with_pressed_keysyms(|keys| {
                keys.iter().any(|pressed| pressed.modified_sym() == key)
            })
        })
    }

    /// Ends a round of the event loop: moves windows, tells everyone what happened, and draws.
    pub(crate) fn settle(&mut self) {
        self.popups.cleanup();
        self.forget_the_dead();
        if std::mem::take(&mut self.reload_soon) {
            self.load_config();
        }
        // What a config does on an event can cause the next one.
        for _ in 0..8 {
            self.apply_stale();
            if !self.changed && self.desk.notes.is_empty() {
                break;
            }
            self.refresh();
            self.tell();
            self.lists.stale = true;
        }
        self.tell_locked();
        self.tell_lists();
        self.mark_pointer();
        self.draw_due();
        self.take_shots();
        if let Err(problem) = self.dh.flush_clients() {
            tracing::warn!("programs could not be answered: {problem}");
        }
    }

    fn forget_the_dead(&mut self) {
        self.menus.retain(|window| window.alive());
        self.opening.retain(|opening| opening.window.alive());
        let before = self.inhibitors.len();
        self.inhibitors.retain(|surface| surface.alive());
        self.forget_extras();
        if before != self.inhibitors.len() {
            self.sync_idle();
        }
        if self.drag_icon.as_ref().is_some_and(|icon| !icon.alive()) {
            self.drag_icon = None;
        }
        let gone = |surface: &WlSurface| !surface.alive();
        if let CursorImageStatus::Surface(surface) = &self.cursor
            && gone(surface)
        {
            self.cursor = CursorImageStatus::default_named();
        }
        if self.layer_focus.as_ref().is_some_and(gone) {
            self.layer_focus = None;
            self.changed = true;
        }
    }

    /// Gives windows their places and the keyboard to what should have it.
    pub(crate) fn refresh(&mut self) {
        if !std::mem::take(&mut self.changed) {
            return;
        }
        let style = self.style();
        self.reserve();
        self.desk.arrange(&style);
        self.run_layouts();
        self.place_windows();
        self.sync_idle();
        self.slide_workspaces();
        self.sync_focus();
        self.sync_pointer();
        self.redraw();
    }

    /// Passes on what happened on the desktop.
    fn tell(&mut self) {
        for note in std::mem::take(&mut self.desk.notes) {
            match note {
                Note::Event(name, data) => self.pass_on(name, &data),
                Note::Run(command) => self.spawn(&command, Value::Nil),
                Note::Focused(id, why) => {
                    self.changed = true;
                    let window = id.map(crate::ipc::address);
                    self.emit("window.active", window, &[i64::from(why).into()]);
                }
                Note::Opened(id) => {
                    self.changed = true;
                    self.emit("window.open", Some(crate::ipc::address(id)), &[]);
                }
                Note::Closed(id) => {
                    self.changed = true;
                    let address = crate::ipc::address(id);
                    self.emit("window.close", Some(address.clone()), &[]);
                    self.emit("window.destroy", Some(address), &[]);
                }
            }
        }
        self.closed.clear();
    }

    /// An event for the socket, and for the config by the name it has there.
    fn pass_on(&mut self, name: &'static str, data: &str) {
        self.ipc.event(name, data);
        let window = || {
            let address = data.split(',').next().unwrap_or_default();
            Some(format!("0x{address}"))
        };
        let workspace = |state: &State| {
            let ws = state
                .desk
                .find_ws(data.split(',').next().unwrap_or_default());
            ws.map_or(Value::Nil, |ws| state.workspace_info(&ws))
        };
        match name {
            "workspacev2" => {
                let ws = workspace(self);
                self.emit_plain("workspace.active", &[ws]);
            }
            "createworkspacev2" => {
                let ws = workspace(self);
                self.emit_plain("workspace.created", &[ws]);
            }
            "destroyworkspacev2" => {
                let name = data.split_once(',').map_or(data, |(_, name)| name);
                self.emit_plain(
                    "workspace.removed",
                    &[crate::value::map! { "name" => name }],
                );
            }
            "moveworkspace" => {
                let ws = workspace(self);
                self.emit_plain("workspace.move_to_monitor", &[ws]);
            }
            "activespecial" => {
                let ws = workspace(self);
                self.emit_plain("workspace.special_active", &[ws]);
            }
            "focusedmon" => {
                let monitor = self.monitor_info(data.split(',').next().unwrap_or_default());
                self.emit_plain("monitor.focused", &[monitor]);
            }
            "monitoradded" => {
                let monitor = self.monitor_info(data);
                self.emit_plain("monitor.added", &[monitor]);
            }
            "monitorremoved" => {
                self.emit_plain("monitor.removed", &[crate::value::map! { "name" => data }]);
            }
            "movewindow" => self.emit("window.move_to_workspace", window(), &[]),
            "windowtitle" => self.emit("window.title", window(), &[]),
            "fullscreen" => {
                let focused = self.desk.focused.map(crate::ipc::address);
                self.emit("window.fullscreen", focused, &[]);
            }
            _ => {}
        }
    }

    /// What a window was like that just closed.
    pub(crate) fn closed_info(&self, address: &str) -> Value {
        let own = |id: WinId| crate::ipc::address(id) == address;
        let found = self.closed.iter().find(|(id, _)| own(*id));
        found.map_or(Value::Nil, |(_, info)| info.clone())
    }

    /// Tells of something that isn't about a window.
    pub(crate) fn emit_plain(&mut self, event: &str, all: &[Value]) {
        self.emit(event, None, all);
    }

    /// Tells the functions the config registered with `hl.on`.
    pub(crate) fn emit(&mut self, event: &str, window: Option<String>, more: &[Value]) {
        let mut arguments = vec![event.into(), window.into()];
        arguments.extend_from_slice(more);
        let lua = self.lua.clone();
        if let Err(problem) = lua.call(self, c"_tess_emit", &arguments) {
            self.complain(problem);
        }
    }

    /// Runs a function of the config by its number.
    pub(crate) fn run_function(&mut self, id: i64, once: bool) {
        let lua = self.lua.clone();
        if let Err(problem) = lua.call(self, c"_tess_run", &[id.into(), once.into()]) {
            self.complain(problem);
        }
    }

    /// Keeps a problem with the config for `hyprctl configerrors`.
    pub(crate) fn complain(&mut self, problem: String) {
        tracing::warn!("the config: {problem}");
        if self.config.errors.len() < 50 {
            self.config.errors.push(problem);
        }
    }

    /// Lets programs use the graphics card for their pictures.
    pub(crate) fn offer_buffers(&mut self) {
        let Some(node) = self.gfx.node else {
            return;
        };
        let formats = self.gfx.renderer.dmabuf_formats();
        let feedback = DmabufFeedbackBuilder::new(node.dev_id(), formats).build();
        match feedback {
            Ok(feedback) => {
                let global = self
                    .proto
                    .dmabuf
                    .create_global_with_default_feedback::<State>(&self.dh, &feedback);
                self.proto.dmabuf_global = Some(global);
                self.gfx.feedback = Some(feedback);
            }
            Err(problem) => tracing::warn!("programs can't draw with the graphics card: {problem}"),
        }
        if let Some(device) = self.backend.sync_device()
            && supports_syncobj_eventfd(&device)
        {
            self.proto.syncobj = Some(DrmSyncobjState::new::<State>(&self.dh, device));
        }
    }

    /// Programs can start: the config has said which.
    pub(crate) fn ready(&mut self) {
        self.start_session();
    }

    pub(crate) fn set_cursor_theme(&mut self, theme: &str, size: i32) {
        self.own_cursor = Some((theme.into(), size));
        self.cursors.set_theme(theme, size);
        self.set_x11_cursor();
        self.redraw_pointer();
    }

    pub(crate) fn sync_focus(&mut self) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let wanted = self.wanted_focus();
        if keyboard.current_focus() != wanted {
            keyboard.set_focus(self, wanted, SERIAL_COUNTER.next_serial());
        }
    }
}
