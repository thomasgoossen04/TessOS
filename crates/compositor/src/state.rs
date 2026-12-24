//! The compositor: what it holds, and how a round of the event loop ends.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use smithay::desktop::{PopupManager, Window};
use smithay::input::keyboard::{Keysym, XkbConfig};
use smithay::input::pointer::{CursorImageStatus, PointerHandle};
use smithay::input::{Seat, SeatState};
use smithay::output::Output;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, LoopSignal, Mode, PostAction};
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Display, DisplayHandle};
use smithay::utils::{Clock, IsAlive, Logical, Monotonic, Point, SERIAL_COUNTER};
use smithay::wayland::compositor::{CompositorClientState, CompositorState};
use smithay::wayland::dmabuf::{DmabufGlobal, DmabufState};
use smithay::wayland::drm_syncobj::DrmSyncobjState;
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
use crate::config::{Bind, Config};
use crate::cursor::Cursors;
use crate::desk::{Desk, Note, Style, WinId};
use crate::input::Drag;
use crate::ipc::Ipc;
use crate::lua::Lua;
use crate::render::{Gfx, Screen};
use crate::shell::{Ghost, Layer, Opening, Shell};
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
    pub(crate) titlebars: Titlebars,
    pub(crate) xwm: Option<X11Wm>,

    pub(crate) seat: Seat<State>,
    pub(crate) pointer: PointerHandle<State>,
    pub(crate) cursor: CursorImageStatus,
    pub(crate) cursors: Cursors,
    pub(crate) drag_icon: Option<WlSurface>,
    pub(crate) drag_offset: Point<i32, Logical>,
    /// The window the mouse moves or resizes.
    pub(crate) drag: Option<Drag>,
    pub(crate) inhibitors: Vec<WlSurface>,
    /// Keys and buttons whose press a bind took, with the binds that wait for the release.
    pub(crate) taken: Vec<(Taken, Vec<Bind>)>,
    pub(crate) repeating: Option<smithay::reexports::calloop::RegistrationToken>,
    pub(crate) last_input: Duration,

    /// Whether windows may have to move, or the focus.
    pub(crate) changed: bool,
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
    /// The compositor without a monitor, and the name of its Wayland socket.
    pub(crate) fn new(setup: Setup) -> Result<(State, String), Box<dyn std::error::Error>> {
        let Setup {
            display,
            handle,
            signal,
            backend,
            gfx,
        } = setup;
        let dh = display.handle();
        let clock = Clock::new();

        let socket = ListeningSocketSource::new_auto()?;
        let name = socket.socket_name().to_string_lossy().into_owned();
        handle.insert_source(socket, |stream, (), state| {
            let client = Arc::new(ClientState::default());
            if let Err(problem) = state.dh.insert_client(stream, client) {
                tracing::warn!("a program could not connect: {problem}");
            }
        })?;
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
        let trusted = crate::protocols::is_trusted;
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
            windows: BTreeMap::new(),
            opening: Vec::new(),
            ghosts: Vec::new(),
            next_window: 0x5e55_0000_1000,
            layers: Vec::new(),
            layer_focus: None,
            menus: Vec::new(),
            popups: PopupManager::default(),
            lock: Lock::default(),
            titlebars: Titlebars::default(),
            xwm: None,
            seat,
            pointer,
            cursor: CursorImageStatus::default_named(),
            cursors: Cursors::default(),
            drag_icon: None,
            drag_offset: Point::default(),
            drag: None,
            inhibitors: Vec::new(),
            taken: Vec::new(),
            repeating: None,
            last_input: Duration::ZERO,
            changed: true,
        };
        Ok((state, name))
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
        // What a config does on an event can cause the next one.
        for _ in 0..8 {
            if !self.changed && self.desk.notes.is_empty() {
                break;
            }
            self.refresh();
            self.tell();
        }
        self.draw_due();
        if let Err(problem) = self.dh.flush_clients() {
            tracing::warn!("programs could not be answered: {problem}");
        }
    }

    fn forget_the_dead(&mut self) {
        self.menus.retain(|window| window.alive());
        self.opening.retain(|opening| opening.window.alive());
        let before = self.inhibitors.len();
        self.inhibitors.retain(|surface| surface.alive());
        if before != self.inhibitors.len() {
            self.proto
                .idle
                .set_is_inhibited(!self.inhibitors.is_empty());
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
        self.place_windows();
        self.slide_workspaces();
        self.sync_focus();
        self.sync_pointer();
        self.redraw();
    }

    /// Passes on what happened on the desktop.
    fn tell(&mut self) {
        for note in std::mem::take(&mut self.desk.notes) {
            match note {
                Note::Event(name, data) => self.ipc.event(name, &data),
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
                    self.emit("window.close", Some(crate::ipc::address(id)), &[]);
                }
            }
        }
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
