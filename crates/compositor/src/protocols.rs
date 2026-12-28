//! Answers to the Wayland protocols that need little of the compositor.

use std::os::fd::OwnedFd;
use std::sync::Arc;

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::ImportDma;
use smithay::desktop::{PopupKind, PopupManager};
use smithay::input::keyboard::LedState;
use smithay::input::pointer::{CursorImageStatus, PointerHandle};
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, DisplayHandle, Resource};
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::alpha_modifier::AlphaModifierState;
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::commit_timing::CommitTimingManagerState;
use smithay::wayland::content_type::ContentTypeState;
use smithay::wayland::cursor_shape::CursorShapeManagerState;
use smithay::wayland::dmabuf::{DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier};
use smithay::wayland::drm_syncobj::{DrmSyncobjHandler, DrmSyncobjState};
use smithay::wayland::fifo::FifoManagerState;
use smithay::wayland::foreign_toplevel_list::{ForeignToplevelListHandler, ForeignToplevelListState};
use smithay::wayland::fractional_scale::{FractionalScaleHandler, FractionalScaleManagerState};
use smithay::wayland::idle_inhibit::{IdleInhibitHandler, IdleInhibitManagerState};
use smithay::wayland::idle_notify::{IdleNotifierHandler, IdleNotifierState};
use smithay::wayland::input_method::{InputMethodHandler, InputMethodManagerState, PopupSurface};
use smithay::wayland::keyboard_shortcuts_inhibit::{
    KeyboardShortcutsInhibitHandler, KeyboardShortcutsInhibitState, KeyboardShortcutsInhibitor,
};
use smithay::wayland::output::OutputHandler;
use smithay::wayland::pointer_constraints::{
    PointerConstraintsHandler, PointerConstraintsState, with_pointer_constraint,
};
use smithay::wayland::pointer_gestures::PointerGesturesState;
use smithay::wayland::presentation::PresentationState;
use smithay::wayland::relative_pointer::RelativePointerManagerState;
use smithay::wayland::security_context::{
    SecurityContext, SecurityContextHandler, SecurityContextListenerSource, SecurityContextState,
};
use smithay::wayland::selection::data_device::{
    ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
    set_data_device_focus,
};
use smithay::wayland::selection::primary_selection::{
    PrimarySelectionHandler, PrimarySelectionState, set_primary_focus,
};
use smithay::wayland::selection::{
    SelectionHandler, SelectionSource, SelectionTarget, ext_data_control, wlr_data_control,
};
use smithay::wayland::session_lock::{
    LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker,
};
use smithay::wayland::shell::xdg::ToplevelSurface;
use smithay::wayland::shell::xdg::decoration::{XdgDecorationHandler, XdgDecorationState};
use smithay::wayland::shm::{ShmHandler, ShmState};
use smithay::wayland::single_pixel_buffer::SinglePixelBufferState;
use smithay::wayland::tablet_manager::{TabletManagerState, TabletSeatHandler};
use smithay::wayland::text_input::TextInputManagerState;
use smithay::wayland::viewporter::ViewporterState;
use smithay::wayland::virtual_keyboard::VirtualKeyboardManagerState;
use smithay::wayland::xdg_activation::{
    XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
};
use smithay::wayland::shell::xdg::dialog::{XdgDialogHandler, XdgDialogState};
use smithay::wayland::xdg_foreign::{XdgForeignHandler, XdgForeignState};
use smithay::wayland::xdg_system_bell::{XdgSystemBellHandler, XdgSystemBellState};
use smithay::wayland::xdg_toplevel_icon::{XdgToplevelIconHandler, XdgToplevelIconManager};
use smithay::wayland::xdg_toplevel_tag::{XdgToplevelTagHandler, XdgToplevelTagManager};
use smithay::wayland::xwayland_keyboard_grab::{
    XWaylandKeyboardGrabHandler, XWaylandKeyboardGrabState,
};

use crate::focus::KeyFocus;
use crate::state::{ClientState, State};

/// Whether a program may see and steer others. One in a sandbox that says so may not.
pub(crate) fn is_trusted(client: &Client) -> bool {
    client
        .get_data::<ClientState>()
        .is_none_or(|state| state.security.is_none())
}

/// What a protocol keeps for a global that only trusted programs see.
pub(crate) struct Trusted;

/// Offers a protocol to programs that aren't in a sandbox.
#[macro_export]
macro_rules! offer_trusted {
    ($manager:ty, $bound:expr) => {
        impl
            smithay::reexports::wayland_server::GlobalDispatch<$manager, $crate::protocols::Trusted>
            for $crate::state::State
        {
            fn bind(
                state: &mut Self,
                _: &DisplayHandle,
                client: &Client,
                new: smithay::reexports::wayland_server::New<$manager>,
                _: &$crate::protocols::Trusted,
                init: &mut DataInit<'_, Self>,
            ) {
                let manager = init.init(new, ());
                let bound: fn(&mut $crate::state::State, &Client, $manager) = $bound;
                bound(state, client, manager);
            }

            fn can_view(client: Client, _: &$crate::protocols::Trusted) -> bool {
                $crate::protocols::is_trusted(&client)
            }
        }
    };
}

/// Offers the protocols that keep nothing here.
pub(crate) fn globals(dh: &DisplayHandle, clock: u32) {
    AlphaModifierState::new::<State>(dh);
    CommitTimingManagerState::new::<State>(dh);
    ContentTypeState::new::<State>(dh);
    CursorShapeManagerState::new::<State>(dh);
    FifoManagerState::new::<State>(dh);
    FractionalScaleManagerState::new::<State>(dh);
    crate::gamma::offer(dh);
    IdleInhibitManagerState::new::<State>(dh);
    InputMethodManagerState::new::<State, _>(dh, is_trusted);
    PointerConstraintsState::new::<State>(dh);
    PointerGesturesState::new::<State>(dh);
    PresentationState::new::<State>(dh, clock);
    RelativePointerManagerState::new::<State>(dh);
    SecurityContextState::new::<State, _>(dh, is_trusted);
    SinglePixelBufferState::new::<State>(dh);
    TabletManagerState::new::<State>(dh);
    TextInputManagerState::new::<State>(dh);
    ViewporterState::new::<State>(dh);
    VirtualKeyboardManagerState::new::<State, _>(dh, is_trusted);
    XdgDecorationState::new::<State>(dh);
    XdgDialogState::new::<State>(dh);
    XdgSystemBellState::new::<State>(dh);
    XdgToplevelIconManager::new::<State>(dh);
    XdgToplevelTagManager::new::<State>(dh);
    XWaylandKeyboardGrabState::new::<State>(dh);
}

impl BufferHandler for State {
    fn buffer_destroyed(&mut self, _: &WlBuffer) {}
}

impl ShmHandler for State {
    fn shm_state(&self) -> &ShmState {
        &self.proto.shm
    }
}
smithay::delegate_shm!(State);

impl DmabufHandler for State {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.proto.dmabuf
    }

    fn dmabuf_imported(&mut self, _: &DmabufGlobal, buffer: Dmabuf, notifier: ImportNotifier) {
        match self.gfx.renderer.import_dmabuf(&buffer, None) {
            Ok(_) => drop(notifier.successful::<State>()),
            Err(problem) => {
                tracing::debug!("a buffer was refused: {problem}");
                notifier.failed();
            }
        }
    }
}
smithay::delegate_dmabuf!(State);

impl DrmSyncobjHandler for State {
    fn drm_syncobj_state(&mut self) -> Option<&mut DrmSyncobjState> {
        self.proto.syncobj.as_mut()
    }
}
smithay::delegate_drm_syncobj!(State);

impl OutputHandler for State {}
smithay::delegate_output!(State);

impl SeatHandler for State {
    type KeyboardFocus = KeyFocus;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<State> {
        &mut self.proto.seats
    }

    fn focus_changed(&mut self, seat: &Seat<State>, focus: Option<&KeyFocus>) {
        use smithay::wayland::seat::WaylandFocus;
        let surface = focus.and_then(WaylandFocus::wl_surface);
        let client = surface.and_then(|surface| self.dh.get_client(surface.id()).ok());
        set_data_device_focus(&self.dh, seat, client.clone());
        set_primary_focus(&self.dh, seat, client);
    }

    fn cursor_image(&mut self, _: &Seat<State>, image: CursorImageStatus) {
        self.cursor = image;
        self.redraw_pointer();
    }

    fn led_state_changed(&mut self, _: &Seat<State>, leds: LedState) {
        self.backend.set_leds(leds);
    }
}
smithay::delegate_seat!(State);
smithay::delegate_cursor_shape!(State);

impl TabletSeatHandler for State {}
smithay::delegate_tablet_manager!(State);

impl SelectionHandler for State {
    /// Selections the compositor offers itself come from X11 programs.
    type SelectionUserData = ();

    fn new_selection(
        &mut self,
        kind: SelectionTarget,
        source: Option<SelectionSource>,
        _: Seat<State>,
    ) {
        if let Some(xwm) = &mut self.xwm
            && let Err(problem) = xwm.new_selection(kind, source.map(|source| source.mime_types()))
        {
            tracing::warn!("X11 programs could not be told of the clipboard: {problem}");
        }
    }

    fn send_selection(
        &mut self,
        kind: SelectionTarget,
        mime: String,
        to: OwnedFd,
        _: Seat<State>,
        (): &(),
    ) {
        if let Some(xwm) = &mut self.xwm
            && let Err(problem) = xwm.send_selection(kind, mime, to, self.handle.clone())
        {
            tracing::warn!("the clipboard of an X11 program could not be read: {problem}");
        }
    }
}

impl DataDeviceHandler for State {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.proto.data
    }
}

impl ClientDndGrabHandler for State {
    fn started(&mut self, _: Option<WlDataSource>, icon: Option<WlSurface>, _: Seat<State>) {
        self.drag_icon = icon;
        self.redraw_pointer();
    }

    fn dropped(&mut self, _: Option<WlSurface>, _: bool, _: Seat<State>) {
        self.drag_icon = None;
        self.redraw();
    }
}
impl ServerDndGrabHandler for State {}
smithay::delegate_data_device!(State);

impl PrimarySelectionHandler for State {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.proto.primary
    }
}
smithay::delegate_primary_selection!(State);

impl wlr_data_control::DataControlHandler for State {
    fn data_control_state(&self) -> &wlr_data_control::DataControlState {
        &self.proto.wlr_data
    }
}
smithay::delegate_data_control!(State);

impl ext_data_control::DataControlHandler for State {
    fn data_control_state(&self) -> &ext_data_control::DataControlState {
        &self.proto.ext_data
    }
}
smithay::delegate_ext_data_control!(State);

impl InputMethodHandler for State {
    fn new_popup(&mut self, surface: PopupSurface) {
        if let Err(problem) = self.popups.track_popup(PopupKind::from(surface)) {
            tracing::debug!("an input method popup without a parent: {problem}");
        }
    }

    fn popup_repositioned(&mut self, _: PopupSurface) {}

    fn dismiss_popup(&mut self, surface: PopupSurface) {
        if let Some(parent) = surface.get_parent().map(|parent| parent.surface.clone()) {
            let _ = PopupManager::dismiss_popup(&parent, &PopupKind::from(surface));
        }
    }

    fn parent_geometry(&self, parent: &WlSurface) -> Rectangle<i32, Logical> {
        self.window_of(parent)
            .and_then(|id| self.windows.get(&id))
            .map(|shell| shell.window.geometry())
            .unwrap_or_default()
    }
}
smithay::delegate_input_method_manager!(State);
smithay::delegate_text_input_manager!(State);
smithay::delegate_virtual_keyboard_manager!(State);

impl KeyboardShortcutsInhibitHandler for State {
    fn keyboard_shortcuts_inhibit_state(&mut self) -> &mut KeyboardShortcutsInhibitState {
        &mut self.proto.inhibit_keys
    }

    fn new_inhibitor(&mut self, inhibitor: KeyboardShortcutsInhibitor) {
        inhibitor.activate();
    }
}
smithay::delegate_keyboard_shortcuts_inhibit!(State);

impl PointerConstraintsHandler for State {
    fn new_constraint(&mut self, surface: &WlSurface, pointer: &PointerHandle<State>) {
        if pointer.current_focus().as_ref() == Some(surface) {
            with_pointer_constraint(surface, pointer, |constraint| {
                if let Some(constraint) = constraint {
                    constraint.activate();
                }
            });
        }
    }

    fn cursor_position_hint(
        &mut self,
        surface: &WlSurface,
        pointer: &PointerHandle<State>,
        location: Point<f64, Logical>,
    ) {
        let active = with_pointer_constraint(surface, pointer, |constraint| {
            constraint.is_some_and(|constraint| constraint.is_active())
        });
        if active && let Some(origin) = self.origin_of(surface) {
            pointer.set_location(origin + location);
            self.redraw_pointer();
        }
    }
}
smithay::delegate_pointer_constraints!(State);

impl XdgActivationHandler for State {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.proto.activation
    }

    fn request_activation(
        &mut self,
        token: XdgActivationToken,
        data: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        self.proto.activation.remove_token(&token);
        if data.timestamp.elapsed().as_secs() < 10
            && let Some(id) = self.window_of(&surface)
        {
            self.ask_for_focus(id);
        }
    }
}
smithay::delegate_xdg_activation!(State);

/// The compositor draws what stands around windows, whatever they would like.
impl XdgDecorationHandler for State {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        toplevel.with_pending_state(|state| state.decoration_mode = Some(Mode::ServerSide));
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, _: Mode) {
        toplevel.with_pending_state(|state| state.decoration_mode = Some(Mode::ServerSide));
        if toplevel.is_initial_configure_sent() {
            toplevel.send_configure();
        }
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        self.new_decoration(toplevel);
    }
}
smithay::delegate_xdg_decoration!(State);

impl FractionalScaleHandler for State {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        self.tell_scale(&surface);
    }
}
smithay::delegate_fractional_scale!(State);

impl SecurityContextHandler for State {
    fn context_created(
        &mut self,
        source: SecurityContextListenerSource,
        security: SecurityContext,
    ) {
        let listening = self.handle.insert_source(source, move |stream, (), state| {
            let client = ClientState {
                security: Some(security.clone()),
                ..ClientState::default()
            };
            if let Err(problem) = state.dh.insert_client(stream, Arc::new(client)) {
                tracing::warn!("a program in a sandbox could not connect: {problem}");
            }
        });
        if let Err(problem) = listening {
            tracing::warn!("no programs from this sandbox: {problem}");
        }
    }
}
smithay::delegate_security_context!(State);

impl XdgForeignHandler for State {
    fn xdg_foreign_state(&mut self) -> &mut XdgForeignState {
        &mut self.proto.foreign
    }
}
smithay::delegate_xdg_foreign!(State);

impl ForeignToplevelListHandler for State {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.proto.list
    }
}
smithay::delegate_foreign_toplevel_list!(State);

impl IdleNotifierHandler for State {
    fn idle_notifier_state(&mut self) -> &mut IdleNotifierState<State> {
        &mut self.proto.idle
    }
}
smithay::delegate_idle_notify!(State);

impl IdleInhibitHandler for State {
    fn inhibit(&mut self, surface: WlSurface) {
        self.inhibitors.push(surface);
        self.sync_idle();
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        self.inhibitors.retain(|other| *other != surface);
        self.sync_idle();
    }
}
smithay::delegate_idle_inhibit!(State);

impl SessionLockHandler for State {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.proto.lock
    }

    fn lock(&mut self, locker: SessionLocker) {
        let taken = self.lock.owner.as_ref().is_some_and(Resource::is_alive);
        if self.lock.on && taken {
            // Dropping the locker tells the program that another one has the screen.
            return;
        }
        self.lock.owner = Some(locker.ext_session_lock().clone());
        self.lock.surfaces.clear();
        self.lock.on = true;
        self.lock.waiting = Some(locker);
        for screen in &mut self.screens {
            screen.shows_lock = false;
        }
        self.changed = true;
    }

    fn unlock(&mut self) {
        self.lock = crate::state::Lock::default();
        self.changed = true;
    }

    fn new_surface(&mut self, surface: LockSurface, output: WlOutput) {
        let Some(output) = smithay::output::Output::from_resource(&output) else {
            return;
        };
        if let Some(monitor) = self.desk.monitor(&output.name()) {
            let size = (monitor.rect.w as u32, monitor.rect.h as u32);
            surface.with_pending_state(|state| state.size = Some(size.into()));
        }
        surface.send_configure();
        self.lock.surfaces.push((output, surface));
        self.changed = true;
    }
}
smithay::delegate_session_lock!(State);

smithay::delegate_alpha_modifier!(State);
smithay::delegate_commit_timing!(State);
smithay::delegate_content_type!(State);
smithay::delegate_fifo!(State);
smithay::delegate_pointer_gestures!(State);
smithay::delegate_presentation!(State);
smithay::delegate_relative_pointer!(State);
smithay::delegate_single_pixel_buffer!(State);
smithay::delegate_viewporter!(State);

impl XdgDialogHandler for State {
    fn modal_changed(&mut self, toplevel: ToplevelSurface, is_modal: bool) {
        self.modals.retain(|other| *other != toplevel);
        if is_modal {
            self.modals.push(toplevel);
        }
        self.changed = true;
    }
}
smithay::delegate_xdg_dialog!(State);

impl XdgToplevelTagHandler for State {
    fn set_tag(&mut self, toplevel: XdgToplevel, tag: String) {
        if let Some(shell) = self.shell_of(&toplevel) {
            shell.tag.0 = tag;
        }
    }

    fn set_description(&mut self, toplevel: XdgToplevel, text: String) {
        if let Some(shell) = self.shell_of(&toplevel) {
            shell.tag.1 = text;
        }
    }
}
smithay::delegate_xdg_toplevel_tag!(State);

impl XdgToplevelIconHandler for State {}
smithay::delegate_xdg_toplevel_icon!(State);

impl XdgSystemBellHandler for State {
    fn ring(&mut self, surface: Option<WlSurface>) {
        let id = surface.and_then(|surface| self.window_of(&surface));
        self.ipc
            .event("bell", &id.map(|id| format!("{id:x}")).unwrap_or_default());
        self.emit("window.bell", id.map(crate::ipc::address), &[]);
    }
}
smithay::delegate_xdg_system_bell!(State);

impl XWaylandKeyboardGrabHandler for State {
    fn keyboard_focus_for_xsurface(&self, surface: &WlSurface) -> Option<KeyFocus> {
        self.windows.get(&self.window_of(surface)?)?.focus()
    }
}
smithay::delegate_xwayland_keyboard_grab!(State);
