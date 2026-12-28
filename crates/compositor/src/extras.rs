//! Smaller protocols, most of them Hyprland's own: global shortcuts, focus grabs, color matrices,
//! notice of the lock, and what a surface wants to look like.

use smithay::output::Output;
use smithay::reexports::wayland_protocols::ext::background_effect::v1::server::{
    ext_background_effect_manager_v1::{
        self as effects, Capability, ExtBackgroundEffectManagerV1 as Effects,
    },
    ext_background_effect_surface_v1::{self as effect, ExtBackgroundEffectSurfaceV1 as Effect},
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource, Weak};
use smithay::wayland::compositor::get_region_attributes;

use crate::shell::root_of;
use crate::state::State;
use crate::wayland::Trusted;
use crate::wayland::ctm::hyprland_ctm_control_manager_v1::{
    self as ctm, HyprlandCtmControlManagerV1 as Ctm,
};
use crate::wayland::focus_grab::{
    hyprland_focus_grab_manager_v1::{self as grabs, HyprlandFocusGrabManagerV1 as Grabs},
    hyprland_focus_grab_v1::{self as grab, HyprlandFocusGrabV1 as Grab},
};
use crate::wayland::lock_notify::{
    hyprland_lock_notification_v1::HyprlandLockNotificationV1 as LockNotice,
    hyprland_lock_notifier_v1::{self as notifier, HyprlandLockNotifierV1 as LockNotifier},
};
use crate::wayland::mapping::{
    hyprland_toplevel_mapping_manager_v1::{
        self as mapper, HyprlandToplevelMappingManagerV1 as Mapper,
    },
    hyprland_toplevel_window_mapping_handle_v1::HyprlandToplevelWindowMappingHandleV1 as Mapping,
};
use crate::wayland::shortcuts::{
    hyprland_global_shortcut_v1::HyprlandGlobalShortcutV1 as Shortcut,
    hyprland_global_shortcuts_manager_v1::{
        self as shortcuts, HyprlandGlobalShortcutsManagerV1 as Shortcuts,
    },
};
use crate::wayland::surface::{
    hyprland_surface_manager_v1::{self as looks, HyprlandSurfaceManagerV1 as Looks},
    hyprland_surface_v1::{self as look, HyprlandSurfaceV1 as Look},
};

#[derive(Default)]
pub(crate) struct Extras {
    pub(crate) shortcuts: Vec<Global>,
    grabs: Vec<Grabbed>,
    /// The program that changes colors with matrices, and what it said before it committed.
    ctm: Option<Ctm>,
    pending: Vec<(String, [f64; 3])>,
    matrices: Vec<(String, [f64; 3])>,
    lock_notices: Vec<LockNotice>,
    told_locked: bool,
    opacity: Vec<(WlSurface, f32)>,
    glass: Vec<WlSurface>,
}

/// A shortcut that a program offers, for the config to give a key to.
pub(crate) struct Global {
    object: Shortcut,
    /// The program and the shortcut, as `hl.dsp.global` names them.
    pub(crate) name: String,
    pub(crate) description: String,
}

/// Surfaces that the mouse and the keyboard stay with until a click elsewhere.
struct Grabbed {
    object: Grab,
    surfaces: Vec<WlSurface>,
    on: bool,
}

pub(crate) fn offer(dh: &DisplayHandle) {
    dh.create_global::<State, Ctm, _>(2, Trusted);
    dh.create_global::<State, Grabs, _>(1, Trusted);
    dh.create_global::<State, LockNotifier, _>(1, Trusted);
    dh.create_global::<State, Mapper, _>(1, Trusted);
    dh.create_global::<State, Shortcuts, _>(1, Trusted);
    dh.create_global::<State, Looks, _>(2, Trusted);
    dh.create_global::<State, Effects, _>(1, Trusted);
}
crate::offer_trusted!(Grabs, |_, _, _| {});
crate::offer_trusted!(LockNotifier, |_, _, _| {});
crate::offer_trusted!(Mapper, |_, _, _| {});
crate::offer_trusted!(Shortcuts, |_, _, _| {});
crate::offer_trusted!(Looks, |_, _, _| {});
crate::offer_trusted!(Effects, |_, _, manager| manager
    .capabilities(Capability::Blur));
crate::offer_trusted!(Ctm, |state, _, manager| {
    let taken = state.extras.ctm.as_ref().is_some_and(Resource::is_alive);
    if !taken {
        state.extras.ctm = Some(manager);
    } else if manager.version() >= 2 {
        manager.blocked();
    }
});

impl Extras {
    /// How much of a surface its program wants to be seen.
    pub(crate) fn wished_opacity(&self, surface: &WlSurface) -> f32 {
        let own = self.opacity.iter().find(|(other, _)| other == surface);
        own.map_or(1., |(_, opacity)| *opacity)
    }

    /// Whether a program asked for blur behind a surface.
    pub(crate) fn wants_glass(&self, surface: &WlSurface) -> bool {
        self.glass.contains(surface)
    }
}

impl State {
    /// Tells a program that its shortcut was pressed or let go of. Returns whether there is one.
    pub(crate) fn press_global(&mut self, name: &str, pressed: bool) -> bool {
        self.extras
            .shortcuts
            .retain(|global| global.object.is_alive());
        let now = self.now();
        let secs = now.as_secs();
        let (hi, lo, nanos) = ((secs >> 32) as u32, secs as u32, now.subsec_nanos());
        let mut found = false;
        for global in self
            .extras
            .shortcuts
            .iter()
            .filter(|global| global.name == name)
        {
            found = true;
            if pressed {
                global.object.pressed(hi, lo, nanos);
            } else {
                global.object.released(hi, lo, nanos);
            }
        }
        found
    }

    /// Ends the grabs that a click on `surface`, or on none, is outside of.
    pub(crate) fn click_ends_grab(&mut self, surface: Option<&WlSurface>) -> bool {
        let root = surface.map(root_of);
        let mut ended = false;
        for own in self.extras.grabs.iter_mut().filter(|own| own.on) {
            let inside = root
                .as_ref()
                .is_some_and(|root| own.surfaces.iter().any(|surface| root_of(surface) == *root));
            if !inside {
                own.on = false;
                own.object.cleared();
                ended = true;
            }
        }
        ended
    }

    /// Tells programs that the screen was locked or unlocked.
    pub(crate) fn tell_locked(&mut self) {
        let on = self.lock.on;
        if std::mem::replace(&mut self.extras.told_locked, on) == on {
            return;
        }
        self.extras.lock_notices.retain(Resource::is_alive);
        for notice in &self.extras.lock_notices {
            if on {
                notice.locked();
            } else {
                notice.unlocked();
            }
        }
    }

    pub(crate) fn forget_extras(&mut self) {
        self.extras
            .opacity
            .retain(|(surface, _)| surface.is_alive());
        self.extras.glass.retain(Resource::is_alive);
    }

    /// How much of red, green and blue a monitor shows.
    pub(crate) fn tint_of(&self, output: &str) -> [f64; 3] {
        let own = self.extras.matrices.iter().find(|(name, _)| name == output);
        own.map_or([1.; 3], |(_, tint)| *tint)
    }

    fn tint(&mut self, tints: Vec<(String, [f64; 3])>) {
        let before = std::mem::replace(&mut self.extras.matrices, tints);
        let after = self.extras.matrices.clone();
        let names = self.screens.iter().map(|s| s.output.name());
        let of = |all: &[(String, [f64; 3])], name: &str| {
            all.iter()
                .find(|(other, _)| other == name)
                .map(|(_, tint)| *tint)
        };
        let changed: Vec<String> = names.filter(|n| of(&before, n) != of(&after, n)).collect();
        for name in changed {
            self.show_colors(&name);
        }
    }
}

crate::answer!(
    Ctm,
    (),
    |state, object, request, (), _| {
        if state.extras.ctm.as_ref() != Some(object) {
            return;
        }
        let pending = &mut state.extras.pending;
        match request {
            // A monitor has a curve for each color and no way to mix them, so only what a color
            // takes of itself counts.
            ctm::Request::SetCtmForOutput {
                output,
                mat0,
                mat4,
                mat8,
                ..
            } => {
                let tint = [mat0, mat4, mat8];
                if tint.iter().any(|part| *part < 0.) {
                    object.post_error(ctm::Error::InvalidMatrix, "a color can't be less than none");
                    return;
                }
                let name = Output::from_resource(&output)
                    .map(|o| o.name())
                    .unwrap_or_default();
                pending.retain(|(other, _)| *other != name);
                pending.push((name, tint));
            }
            ctm::Request::Commit => {
                let tints = std::mem::take(pending);
                state.tint(tints);
            }
            ctm::Request::Destroy => pending.clear(),
        }
    },
    |state, object, ()| {
        if state.extras.ctm.as_ref() == Some(object) {
            state.extras.ctm = None;
            state.tint(Vec::new());
        }
    }
);

crate::answer!(Shortcuts, (), |state, object, request, (), init| {
    if let shortcuts::Request::RegisterShortcut {
        shortcut,
        id,
        app_id,
        description,
        ..
    } = request
    {
        let own = init.init(shortcut, ());
        let name = format!("{app_id}:{id}");
        state
            .extras
            .shortcuts
            .retain(|global| global.object.is_alive());
        if state
            .extras
            .shortcuts
            .iter()
            .any(|global| global.name == name)
        {
            object.post_error(shortcuts::Error::AlreadyTaken, "there is one of this name");
            return;
        }
        state.extras.shortcuts.push(Global {
            object: own,
            name,
            description,
        });
    }
});
crate::answer!(Shortcut, (), |_, _, _, (), _| {});

crate::answer!(Grabs, (), |state, _, request, (), init| {
    if let grabs::Request::CreateGrab { grab } = request {
        let object = init.init(grab, ());
        state.extras.grabs.push(Grabbed {
            object,
            surfaces: Vec::new(),
            on: false,
        });
    }
});
crate::answer!(
    Grab,
    (),
    |state, object, request, (), _| {
        let Some(own) = state
            .extras
            .grabs
            .iter_mut()
            .find(|own| own.object == *object)
        else {
            return;
        };
        match request {
            grab::Request::AddSurface { surface } => own.surfaces.push(surface),
            grab::Request::RemoveSurface { surface } => own.surfaces.retain(|s| *s != surface),
            grab::Request::Commit => {
                own.on = !own.surfaces.is_empty();
                let layers = &state.layers;
                let panel = own.surfaces.iter().find(|surface| {
                    layers
                        .iter()
                        .any(|layer| layer.surface.wl_surface() == *surface)
                });
                if own.on
                    && let Some(panel) = panel.cloned()
                {
                    state.layer_focus = Some(panel);
                    state.changed = true;
                }
            }
            grab::Request::Destroy => {}
        }
    },
    |state, object, ()| {
        state.extras.grabs.retain(|own| own.object != *object);
        state.changed = true;
    }
);

crate::answer!(LockNotifier, (), |state, _, request, (), init| {
    if let notifier::Request::GetLockNotification { id } = request {
        let notice = init.init(id, ());
        if state.extras.told_locked {
            notice.locked();
        }
        state.extras.lock_notices.push(notice);
    }
});
crate::answer!(LockNotice, (), |_, _, _, (), _| {});

crate::answer!(Mapper, (), |state, _, request, (), init| {
    let (handle, id) = match request {
        mapper::Request::GetWindowForToplevel { handle, toplevel } => {
            (handle, state.listed_window(&toplevel))
        }
        mapper::Request::GetWindowForToplevelWlr { handle, toplevel } => {
            (handle, crate::lists::window_of(&toplevel))
        }
        mapper::Request::Destroy => return,
    };
    let answer = init.init(handle, ());
    match id.filter(|id| state.windows.contains_key(id)) {
        Some(id) => answer.window_address((id >> 32) as u32, id as u32),
        None => answer.failed(),
    }
});
crate::answer!(Mapping, (), |_, _, _, (), _| {});

crate::answer!(Looks, (), |_, _, request, (), init| {
    if let looks::Request::GetHyprlandSurface { id, surface } = request {
        init.init(id, surface.downgrade());
    }
});
crate::answer!(
    Look,
    Weak<WlSurface>,
    |state, object, request, surface, _| {
        // What is seen of a surface is known already from what covers it.
        let look::Request::SetOpacity { opacity } = request else {
            return;
        };
        let Ok(surface) = surface.upgrade() else {
            object.post_error(look::Error::NoSurface, "the surface is gone");
            return;
        };
        if !(0. ..=1.).contains(&opacity) {
            object.post_error(look::Error::OutOfRange, "it goes from 0 to 1");
            return;
        }
        state.extras.opacity.retain(|(other, _)| *other != surface);
        state.extras.opacity.push((surface, opacity as f32));
        state.changed = true;
    },
    |state, _, surface| {
        if let Ok(surface) = surface.upgrade() {
            state.extras.opacity.retain(|(other, _)| *other != surface);
            state.changed = true;
        }
    }
);

crate::answer!(Effects, (), |_, _, request, (), init| {
    if let effects::Request::GetBackgroundEffect { id, surface } = request {
        init.init(id, surface.downgrade());
    }
});
crate::answer!(
    Effect,
    Weak<WlSurface>,
    |state, object, request, surface, _| {
        let effect::Request::SetBlurRegion { region } = request else {
            return;
        };
        let Ok(surface) = surface.upgrade() else {
            object.post_error(effect::Error::SurfaceDestroyed, "the surface is gone");
            return;
        };
        let some = region.is_some_and(|region| !get_region_attributes(&region).rects.is_empty());
        state.extras.glass.retain(|other| *other != surface);
        state.extras.glass.extend(some.then_some(surface));
        state.changed = true;
    },
    |state, _, surface| {
        if let Ok(surface) = surface.upgrade() {
            state.extras.glass.retain(|other| *other != surface);
            state.changed = true;
        }
    }
);
