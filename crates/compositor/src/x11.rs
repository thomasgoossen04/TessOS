//! Programs that speak X11, through Xwayland.

use std::os::fd::OwnedFd;
use std::process::Stdio;

use smithay::desktop::Window;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::selection::SelectionTarget;
use smithay::wayland::selection::data_device::{
    clear_data_device_selection, current_data_device_selection_userdata,
    request_data_device_client_selection, set_data_device_selection,
};
use smithay::wayland::selection::primary_selection::{
    clear_primary_selection, current_primary_selection_userdata, request_primary_client_selection,
    set_primary_selection,
};
use smithay::wayland::xwayland_shell::{XWaylandShellHandler, XWaylandShellState};
use smithay::xwayland::xwm::{Reorder, ResizeEdge, WmWindowProperty, XwmId};
use smithay::xwayland::{X11Surface, X11Wm, XWayland, XWaylandEvent, XwmHandler};

use crate::desk::{Full, WinId};
use crate::shell::Opening;
use crate::state::State;
use crate::tiling::Edges;

impl State {
    /// Starts Xwayland, and calls `ready` once programs know its number.
    pub(crate) fn start_x11(&mut self) {
        let none: [(&str, &str); 0] = [];
        let started = XWayland::spawn(
            &self.dh,
            None,
            none,
            true,
            Stdio::null(),
            Stdio::null(),
            |_| (),
        );
        let (server, client) = match started {
            Ok(started) => started,
            Err(problem) => {
                tracing::warn!("X11 programs won't run: {problem}");
                return self.ready();
            }
        };
        let watched = self
            .handle
            .insert_source(server, move |event, (), state| match event {
                XWaylandEvent::Ready {
                    x11_socket,
                    display_number,
                } => {
                    match X11Wm::start_wm(state.handle.clone(), x11_socket, client.clone()) {
                        Ok(xwm) => {
                            state.xwm = Some(xwm);
                            state.names.x11 = Some(display_number);
                            state.set_x11_cursor();
                        }
                        Err(problem) => tracing::warn!("X11 programs won't run: {problem}"),
                    }
                    state.ready();
                }
                XWaylandEvent::Error => {
                    tracing::warn!("Xwayland ended as it started");
                    state.ready();
                }
            });
        if let Err(problem) = watched {
            tracing::warn!("X11 programs won't run: {problem}");
        }
    }

    pub(crate) fn set_x11_cursor(&mut self) {
        let frame = self
            .cursors
            .frame(smithay::input::pointer::CursorIcon::Default, 1.);
        if let (Some(xwm), Some(frame)) = (&mut self.xwm, frame) {
            let size = (frame.size.0 as u16, frame.size.1 as u16).into();
            let at = (frame.hot.0 as u16, frame.hot.1 as u16).into();
            if let Err(problem) = xwm.set_cursor(&frame.pixels, size, at) {
                tracing::debug!("X11 has its own mouse cursor: {problem}");
            }
        }
    }

    /// Tells X11 which windows are in front, which it needs to know for the mouse.
    pub(crate) fn stack_x11(&mut self) {
        let Some(xwm) = &mut self.xwm else {
            return;
        };
        let wins = self
            .desk
            .wins
            .iter()
            .filter_map(|w| self.windows.get(&w.id));
        let order: Vec<X11Surface> = wins
            .filter_map(|shell| shell.window.x11_surface().cloned())
            .collect();
        let ids: Vec<u32> = order.iter().map(X11Surface::window_id).collect();
        if ids == self.x11_order {
            return;
        }
        if let Err(problem) = xwm.update_stacking_order_upwards(order.iter()) {
            tracing::debug!("the order of X11 windows: {problem}");
        }
        self.x11_order = ids;
    }

    fn x11_window(&self, window: &X11Surface) -> Option<WinId> {
        let own = |shell: &crate::shell::Shell| shell.window.x11_surface() == Some(window);
        self.windows
            .iter()
            .find(|(_, shell)| own(shell))
            .map(|(id, _)| *id)
    }

    fn x11_full(&mut self, window: &X11Surface, full: Full) {
        let opening = self.opening.iter().map(|o| &o.window);
        let mut all = opening.chain(self.windows.values().map(|s| &s.window));
        let own = all.find(|w| w.x11_surface() == Some(window)).cloned();
        if let Some(own) = own {
            self.request_full(&own, full);
        }
    }

    /// Opens an X11 window once it has its Wayland surface, whichever comes first.
    pub(crate) fn open_x11(&mut self) {
        let ready = |o: &Opening| {
            o.window
                .x11_surface()
                .is_some_and(|x| x.wl_surface().is_some())
        };
        while let Some(at) = self.opening.iter().position(ready) {
            let opening = self.opening.remove(at);
            let full = match opening.window.x11_surface() {
                Some(x11) if x11.is_fullscreen() => Full::Fullscreen,
                Some(x11) if x11.is_maximized() => Full::Maximized,
                _ => opening.full,
            };
            self.open_window(opening.window, full);
        }
    }

    fn unmap_x11(&mut self, window: &X11Surface) {
        self.menus.retain(|menu| menu.x11_surface() != Some(window));
        self.opening
            .retain(|o| o.window.x11_surface() != Some(window));
        if let Some(id) = self.x11_window(window) {
            self.close_window(id);
        }
        self.redraw();
    }
}

impl XWaylandShellHandler for State {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        &mut self.proto.xwayland
    }

    fn surface_associated(&mut self, _: XwmId, _: WlSurface, _: X11Surface) {
        self.open_x11();
    }
}
smithay::delegate_xwayland_shell!(State);

impl XwmHandler for State {
    #[expect(
        clippy::expect_used,
        reason = "smithay calls this for a window manager that is there"
    )]
    fn xwm_state(&mut self, _: XwmId) -> &mut X11Wm {
        self.xwm.as_mut().expect("the window manager that calls")
    }

    fn new_window(&mut self, _: XwmId, _: X11Surface) {}
    fn new_override_redirect_window(&mut self, _: XwmId, _: X11Surface) {}

    fn map_window_request(&mut self, _: XwmId, window: X11Surface) {
        if let Err(problem) = window.set_mapped(true) {
            tracing::warn!("an X11 window could not be shown: {problem}");
            return;
        }
        if self.x11_window(&window).is_none() {
            self.opening.push(Opening {
                window: Window::new_x11_window(window),
                full: Full::None,
            });
            self.open_x11();
        }
    }

    fn mapped_override_redirect_window(&mut self, _: XwmId, window: X11Surface) {
        self.menus.push(Window::new_x11_window(window));
        self.redraw();
    }

    fn unmapped_window(&mut self, _: XwmId, window: X11Surface) {
        self.unmap_x11(&window);
        if !window.is_override_redirect() {
            let _ = window.set_mapped(false);
        }
    }

    fn destroyed_window(&mut self, _: XwmId, window: X11Surface) {
        self.unmap_x11(&window);
    }

    fn configure_request(
        &mut self,
        _: XwmId,
        window: X11Surface,
        x: Option<i32>,
        y: Option<i32>,
        w: Option<u32>,
        h: Option<u32>,
        _: Option<Reorder>,
    ) {
        let id = self.x11_window(&window);
        let mut rect = window.geometry();
        rect.loc.x = x.unwrap_or(rect.loc.x);
        rect.loc.y = y.unwrap_or(rect.loc.y);
        rect.size.w = w.map_or(rect.size.w, |w| w as i32).max(1);
        rect.size.h = h.map_or(rect.size.h, |h| h as i32).max(1);
        let Some(win) = id.and_then(|id| self.desk.win_mut(id)) else {
            let _ = window.configure(rect);
            return;
        };
        if win.floating && win.full == Full::None {
            let (w, h) = win.limit(rect.size.w, rect.size.h);
            win.float = crate::desk::Rect::new(rect.loc.x, rect.loc.y, w, h);
            self.changed = true;
        } else {
            // It stays where the layout has it, and hears that.
            let _ = window.configure(None);
        }
    }

    fn configure_notify(
        &mut self,
        _: XwmId,
        window: X11Surface,
        _: Rectangle<i32, Logical>,
        _: Option<u32>,
    ) {
        if window.is_override_redirect() {
            self.redraw();
        }
    }

    fn property_notify(&mut self, _: XwmId, window: X11Surface, property: WmWindowProperty) {
        if let (WmWindowProperty::Title | WmWindowProperty::Class, Some(id)) =
            (property, self.x11_window(&window))
        {
            self.renamed(id, &window.class(), &window.title());
        }
    }

    fn maximize_request(&mut self, _: XwmId, window: X11Surface) {
        self.x11_full(&window, Full::Maximized);
    }

    fn unmaximize_request(&mut self, _: XwmId, window: X11Surface) {
        self.x11_full(&window, Full::None);
    }

    fn fullscreen_request(&mut self, _: XwmId, window: X11Surface) {
        self.x11_full(&window, Full::Fullscreen);
    }

    fn unfullscreen_request(&mut self, _: XwmId, window: X11Surface) {
        self.x11_full(&window, Full::None);
    }

    fn minimize_request(&mut self, _: XwmId, window: X11Surface) {
        if let Some(id) = self.x11_window(&window) {
            self.minimize(id);
        }
    }

    fn resize_request(&mut self, _: XwmId, window: X11Surface, _: u32, edge: ResizeEdge) {
        let (left, right, top, bottom) = match edge {
            ResizeEdge::Top => (false, false, true, false),
            ResizeEdge::Bottom => (false, false, false, true),
            ResizeEdge::Left => (true, false, false, false),
            ResizeEdge::Right => (false, true, false, false),
            ResizeEdge::TopLeft => (true, false, true, false),
            ResizeEdge::TopRight => (false, true, true, false),
            ResizeEdge::BottomLeft => (true, false, false, true),
            ResizeEdge::BottomRight => (false, true, false, true),
        };
        let edges = Edges {
            left,
            right,
            top,
            bottom,
        };
        if let Some(id) = self.x11_window(&window) {
            self.start_drag(id, Some(edges), true);
        }
    }

    fn move_request(&mut self, _: XwmId, window: X11Surface, _: u32) {
        if let Some(id) = self.x11_window(&window) {
            self.start_drag(id, None, true);
        }
    }

    /// Only the X11 program that has the keyboard may read what others copied.
    fn allow_selection_access(&mut self, _: XwmId, _: SelectionTarget) -> bool {
        let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
        matches!(focus, Some(crate::focus::KeyFocus::X11(_)))
    }

    fn send_selection(&mut self, _: XwmId, kind: SelectionTarget, mime: String, to: OwnedFd) {
        let done = match kind {
            SelectionTarget::Clipboard => {
                request_data_device_client_selection(&self.seat, mime, to)
                    .map_err(|p| p.to_string())
            }
            SelectionTarget::Primary => {
                request_primary_client_selection(&self.seat, mime, to).map_err(|p| p.to_string())
            }
        };
        if let Err(problem) = done {
            tracing::debug!("an X11 program got nothing to paste: {problem}");
        }
    }

    fn new_selection(&mut self, _: XwmId, kind: SelectionTarget, mimes: Vec<String>) {
        match kind {
            SelectionTarget::Clipboard => {
                set_data_device_selection(&self.dh, &self.seat, mimes, ());
            }
            SelectionTarget::Primary => set_primary_selection(&self.dh, &self.seat, mimes, ()),
        }
    }

    fn cleared_selection(&mut self, _: XwmId, kind: SelectionTarget) {
        match kind {
            SelectionTarget::Clipboard => {
                if current_data_device_selection_userdata(&self.seat).is_some() {
                    clear_data_device_selection(&self.dh, &self.seat);
                }
            }
            SelectionTarget::Primary => {
                if current_primary_selection_userdata(&self.seat).is_some() {
                    clear_primary_selection(&self.dh, &self.seat);
                }
            }
        }
    }

    fn disconnected(&mut self, _: XwmId) {
        self.xwm = None;
        self.names.x11 = None;
    }
}
