//! What has the keyboard.

use std::borrow::Cow;

use smithay::backend::input::KeyState;
use smithay::desktop::PopupKind;
use smithay::input::Seat;
use smithay::input::keyboard::{KeyboardTarget, KeysymHandle, ModifiersState};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, Serial};
use smithay::wayland::seat::WaylandFocus;
use smithay::xwayland::X11Surface;

use crate::state::State;

/// X11 windows are asked through the X server as well, so they are not only their surface.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum KeyFocus {
    Surface(WlSurface),
    X11(X11Surface),
}

/// Does the same with whichever it is.
macro_rules! target {
    ($focus:expr, $it:ident => $do:expr) => {
        match $focus {
            KeyFocus::Surface($it) => $do,
            KeyFocus::X11($it) => $do,
        }
    };
}

impl IsAlive for KeyFocus {
    fn alive(&self) -> bool {
        match self {
            KeyFocus::Surface(surface) => surface.alive(),
            KeyFocus::X11(window) => window.alive(),
        }
    }
}

impl WaylandFocus for KeyFocus {
    fn wl_surface(&self) -> Option<Cow<'_, WlSurface>> {
        match self {
            KeyFocus::Surface(surface) => Some(Cow::Borrowed(surface)),
            KeyFocus::X11(window) => window.wl_surface().map(Cow::Owned),
        }
    }
}

impl From<PopupKind> for KeyFocus {
    fn from(popup: PopupKind) -> KeyFocus {
        KeyFocus::Surface(popup.wl_surface().clone())
    }
}

/// The mouse knows surfaces only. An X11 window that has the keyboard has one.
impl From<KeyFocus> for WlSurface {
    #[expect(
        clippy::expect_used,
        reason = "smithay asks this of popup grabs only, which are Wayland's"
    )]
    fn from(focus: KeyFocus) -> WlSurface {
        match focus {
            KeyFocus::Surface(surface) => surface,
            KeyFocus::X11(window) => window.wl_surface().expect("a mapped window"),
        }
    }
}

impl KeyboardTarget<State> for KeyFocus {
    fn enter(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        keys: Vec<KeysymHandle<'_>>,
        serial: Serial,
    ) {
        target!(self, to => KeyboardTarget::<State>::enter(to, seat, state, keys, serial));
    }

    fn leave(&self, seat: &Seat<State>, state: &mut State, serial: Serial) {
        target!(self, to => KeyboardTarget::<State>::leave(to, seat, state, serial));
    }

    fn key(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        key: KeysymHandle<'_>,
        action: KeyState,
        serial: Serial,
        time: u32,
    ) {
        target!(self, to => KeyboardTarget::<State>::key(to, seat, state, key, action, serial, time));
    }

    fn modifiers(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        modifiers: ModifiersState,
        serial: Serial,
    ) {
        target!(self, to => KeyboardTarget::<State>::modifiers(to, seat, state, modifiers, serial));
    }
}
