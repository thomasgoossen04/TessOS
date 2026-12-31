//! The keyboard, the mouse and other devices: where their events go, and what they do to windows.

use std::time::Duration;

use smithay::backend::input::{
    AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, GestureBeginEvent,
    GestureEndEvent, GesturePinchUpdateEvent as _, GestureSwipeUpdateEvent as _, InputEvent,
    KeyState, KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent,
    SwitchState, SwitchToggleEvent, TouchEvent,
};
use smithay::backend::libinput::LibinputInputBackend;
use smithay::desktop::{WindowSurfaceType, layer_map_for_output};
use smithay::input::keyboard::{FilterResult, Keycode, Keysym, Layout, ModifiersState, XkbConfig};
use smithay::input::pointer::{
    AxisFrame, ButtonEvent, CursorIcon, GestureHoldBeginEvent, GestureHoldEndEvent,
    GesturePinchBeginEvent, GesturePinchEndEvent, GesturePinchUpdateEvent, GestureSwipeBeginEvent,
    GestureSwipeEndEvent, GestureSwipeUpdateEvent, MotionEvent, RelativeMotionEvent,
};
use smithay::input::touch::{DownEvent, MotionEvent as TouchMotion, UpEvent};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::input::{self as libinput, Device};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use smithay::wayland::compositor::RegionAttributes;
use smithay::wayland::keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitorSeat;
use smithay::wayland::pointer_constraints::{PointerConstraint, with_pointer_constraint};
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::wlr_layer::{KeyboardInteractivity, Layer as Level};

use crate::anim::Moving;
use crate::config::{Action, Bind, Gesture, Key, Mods, SwitchKind};
use crate::desk::{Full, Rect, Sides, WinId, Ws, reason};
use crate::render::Slide;
use crate::shell::{popups, serial, surface_at};
use crate::state::{State, Taken};
use crate::tiling::Edges;
use crate::titlebar::Button;

const LEFT: u32 = 0x110;
const MIDDLE: u32 = 0x112;
const DOUBLE: Duration = Duration::from_millis(400);

type Spot = Point<f64, Logical>;

/// A window that the mouse moves, or resizes when it has `edges`.
#[derive(Debug, Clone)]
pub(crate) struct Drag {
    pub(crate) id: WinId,
    edges: Option<Edges>,
    from: Spot,
    /// Its place when the drag began.
    rect: Rect,
    /// Where the mouse was at the last step.
    last: Spot,
    /// It was in a layout and goes back there.
    tiled: bool,
    /// Whether the mouse has moved.
    going: bool,
    keep_shape: bool,
    /// It began on the tab of the window, which leaves its group once the mouse moves.
    tab: bool,
}

impl Drag {
    pub(crate) fn resizes(&self) -> bool {
        self.edges.is_some()
    }

    pub(crate) fn icon(&self) -> CursorIcon {
        self.edges.map_or(CursorIcon::Grabbing, edge_icon)
    }
}

fn edge_icon(edges: Edges) -> CursorIcon {
    match (edges.left, edges.right, edges.top, edges.bottom) {
        (true, _, true, _) | (_, true, _, true) => CursorIcon::NwseResize,
        (_, true, true, _) | (true, _, _, true) => CursorIcon::NeswResize,
        (true, ..) | (_, true, ..) => CursorIcon::EwResize,
        _ => CursorIcon::NsResize,
    }
}

/// What of a window is at a point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Zone {
    Content,
    Bar(Option<Button>),
    Tab(WinId),
    Edge(Edges),
}

/// Fingers on a touchpad that do something for the compositor.
pub(crate) struct Swipe {
    fingers: u32,
    pinches: bool,
    by: (f64, f64),
    scale: f64,
    /// `None` until it is clear where they go.
    taken: Option<Option<Gesture>>,
    speed: f64,
}

fn time_of(now: Duration) -> u32 {
    now.as_millis() as u32
}

/// The name Hyprland gives a device.
pub(crate) fn device_name(device: &Device) -> String {
    device.name().trim().to_lowercase().replace([' ', ','], "-")
}

impl State {
    /// Someone is there.
    pub(crate) fn input_happened(&mut self) {
        let seat = self.seat.clone();
        self.proto.idle.notify_activity(&seat);
        self.last_input = self.now();
    }

    /// Where an event of a device goes.
    pub(crate) fn input(&mut self, event: InputEvent<LibinputInputBackend>) {
        self.input_happened();
        match event {
            InputEvent::DeviceAdded { device } => {
                self.set_up_device(&device);
                self.backend.add_device(device);
            }
            InputEvent::DeviceRemoved { device } => self.backend.remove_device(&device),
            InputEvent::Keyboard { event } => {
                let name = device_name(&event.device());
                let pressed = event.state() == KeyState::Pressed;
                self.use_keymap(&name);
                self.key(event.key_code(), pressed, &name);
            }
            InputEvent::PointerMotion { event } => {
                let delta = event.delta();
                let raw = event.delta_unaccel();
                self.move_by(delta, raw, event.time());
            }
            InputEvent::PointerMotionAbsolute { event } => {
                if let Some(rect) = self.desk.here().map(|m| m.rect) {
                    let at = event.position_transformed((rect.w, rect.h).into());
                    self.move_to((at.x + f64::from(rect.x), at.y + f64::from(rect.y)).into());
                }
            }
            InputEvent::PointerButton { event } => {
                let name = device_name(&event.device());
                let pressed = event.state() == ButtonState::Pressed;
                self.button(event.button_code(), pressed, &name);
            }
            InputEvent::PointerAxis { event } => self.scroll(&event),
            InputEvent::GestureSwipeBegin { event } => self.swipe_begin(event.fingers(), false),
            InputEvent::GestureSwipeUpdate { event } => {
                self.swipe_update((event.delta_x(), event.delta_y()), 1., 0.);
            }
            InputEvent::GestureSwipeEnd { event } => self.swipe_end(event.cancelled()),
            InputEvent::GesturePinchBegin { event } => self.swipe_begin(event.fingers(), true),
            InputEvent::GesturePinchUpdate { event } => {
                let by = (event.delta_x(), event.delta_y());
                self.swipe_update(by, event.scale(), event.rotation());
            }
            InputEvent::GesturePinchEnd { event } => self.swipe_end(event.cancelled()),
            InputEvent::GestureHoldBegin { event } => {
                let event = GestureHoldBeginEvent {
                    serial: serial(),
                    time: event.time_msec(),
                    fingers: event.fingers(),
                };
                self.pointer.clone().gesture_hold_begin(self, &event);
            }
            InputEvent::GestureHoldEnd { event } => {
                let event = GestureHoldEndEvent {
                    serial: serial(),
                    time: event.time_msec(),
                    cancelled: event.cancelled(),
                };
                self.pointer.clone().gesture_hold_end(self, &event);
            }
            InputEvent::TouchDown { event } => {
                let at = self.touch_spot(&event, &event.device());
                self.touch_down(event.slot(), at);
            }
            InputEvent::TouchMotion { event } => {
                let location = self.touch_spot(&event, &event.device());
                let focus = self.under(location).map(|u| (u.surface, u.origin));
                if let Some(touch) = self.seat.get_touch() {
                    let event = TouchMotion {
                        slot: event.slot(),
                        location,
                        time: event.time_msec(),
                    };
                    touch.motion(self, focus, &event);
                }
            }
            InputEvent::TouchUp { event } => {
                if let Some(touch) = self.seat.get_touch() {
                    let event = UpEvent {
                        slot: event.slot(),
                        serial: serial(),
                        time: event.time_msec(),
                    };
                    touch.up(self, &event);
                }
            }
            InputEvent::TouchFrame { .. } => {
                if let Some(touch) = self.seat.get_touch() {
                    touch.frame(self);
                }
            }
            InputEvent::TouchCancel { .. } => {
                if let Some(touch) = self.seat.get_touch() {
                    touch.cancel(self);
                }
            }
            InputEvent::SwitchToggle { event } => {
                let kind = match event.switch() {
                    Some(libinput::event::switch::Switch::Lid) => SwitchKind::Lid,
                    _ => SwitchKind::Tablet,
                };
                self.switch(kind, event.state() == SwitchState::On);
            }
            other => self.tablet(other),
        }
    }

    /// Forgets which keys are down, since their release goes to another session.
    pub(crate) fn forget_keys(&mut self) {
        if let Some(keyboard) = self.seat.get_keyboard() {
            for key in keyboard.pressed_keys() {
                let now = time_of(self.now());
                keyboard.input::<(), _>(self, key, KeyState::Released, serial(), now, |_, _, _| {
                    FilterResult::Forward
                });
            }
        }
        self.taken.clear();
        self.stop_repeating();
        self.drag = None;
    }

    // Devices

    /// Gives every device what the config says of it.
    pub(crate) fn set_up_devices(&mut self) {
        for device in self.backend.devices() {
            self.set_up_device(&device);
        }
        self.keymap_of = None;
        self.use_keymap("");
        if let Some(keyboard) = self.seat.get_keyboard() {
            let rate = self.config.int("input.repeat_rate").max(0);
            keyboard.change_repeat_info(rate, self.config.int("input.repeat_delay").max(1));
        }
    }

    fn set_up_device(&self, device: &Device) {
        let name = device_name(device);
        let of = |option: &str| self.config.of_device(&name, option);
        let on = |option: &str| of(option).bool().unwrap_or(false);
        let mut device = device.clone();
        let pad = device.config_tap_finger_count() > 0;
        // A device that lacks something says so, which is no problem.
        let mut done = Vec::new();
        let mode = if of("enabled").bool() == Some(false) {
            libinput::SendEventsMode::DISABLED
        } else {
            libinput::SendEventsMode::ENABLED
        };
        done.push(device.config_send_events_set_mode(mode));
        let natural = if pad {
            "input.touchpad.natural_scroll"
        } else {
            "input.natural_scroll"
        };
        done.push(device.config_scroll_set_natural_scroll_enabled(on(natural)));
        if device.config_left_handed_is_available() {
            done.push(device.config_left_handed_set(on("input.left_handed")));
        }
        if device.config_accel_is_available() {
            let speed = of("input.sensitivity").num().unwrap_or(0.).clamp(-1., 1.);
            done.push(device.config_accel_set_speed(speed));
            let profile = match of("input.accel_profile").str() {
                Some("flat") => Some(libinput::AccelProfile::Flat),
                Some("adaptive") => Some(libinput::AccelProfile::Adaptive),
                _ if on("input.force_no_accel") => Some(libinput::AccelProfile::Flat),
                _ => device.config_accel_default_profile(),
            };
            if let Some(profile) = profile {
                done.push(device.config_accel_set_profile(profile));
            }
        }
        if device.config_rotation_is_available() {
            let angle = of("input.rotation").int().unwrap_or(0).rem_euclid(360);
            done.push(device.config_rotation_set_angle(angle as u32));
        }
        let method = match of("input.scroll_method").str() {
            Some("2fg") => Some(libinput::ScrollMethod::TwoFinger),
            Some("edge") => Some(libinput::ScrollMethod::Edge),
            Some("on_button_down") => Some(libinput::ScrollMethod::OnButtonDown),
            Some("no_scroll") => Some(libinput::ScrollMethod::NoScroll),
            _ => device.config_scroll_default_method(),
        };
        if let Some(method) = method {
            done.push(device.config_scroll_set_method(method));
        }
        if let Some(button) = of("input.scroll_button").int().filter(|b| *b > 0) {
            done.push(device.config_scroll_set_button(button as u32));
        }
        let lock = if on("input.scroll_button_lock") {
            libinput::ScrollButtonLockState::Enabled
        } else {
            libinput::ScrollButtonLockState::Disabled
        };
        done.push(device.config_scroll_set_button_lock(lock));
        let middle = on("input.touchpad.middle_button_emulation");
        done.push(device.config_middle_emulation_set_enabled(middle));
        if pad {
            done.push(device.config_tap_set_enabled(on("input.touchpad.tap_to_click")));
            done.push(device.config_tap_set_drag_enabled(on("input.touchpad.tap_and_drag")));
            let lock = of("input.touchpad.drag_lock").int().unwrap_or(0) != 0;
            done.push(device.config_tap_set_drag_lock_enabled(lock));
            let map = match of("input.touchpad.tap_button_map").str() {
                Some("lmr") => libinput::TapButtonMap::LeftMiddleRight,
                _ => libinput::TapButtonMap::LeftRightMiddle,
            };
            done.push(device.config_tap_set_button_map(map));
            let still = on("input.touchpad.disable_while_typing");
            done.push(device.config_dwt_set_enabled(still));
            let click = if on("input.touchpad.clickfinger_behavior") {
                libinput::ClickMethod::Clickfinger
            } else {
                libinput::ClickMethod::ButtonAreas
            };
            done.push(device.config_click_set_method(click));
        }
        let refused = done.iter().filter(|d| d.is_err()).count();
        tracing::debug!("{name}: {refused} settings it doesn't have");
    }

    /// Keyboards can have layouts of their own; the seat has the one of the last key.
    fn use_keymap(&mut self, device: &str) {
        if !device.is_empty() && device != self.last_keyboard {
            self.last_keyboard = device.into();
        }
        let of = |name: &str| {
            let value = self.config.of_device(device, &format!("input.{name}"));
            value.text().unwrap_or_default()
        };
        let wanted = [
            "kb_layout",
            "kb_variant",
            "kb_model",
            "kb_rules",
            "kb_options",
            "kb_file",
        ]
        .map(of);
        if self.keymap_of.as_ref() == Some(&wanted) {
            return;
        }
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let [layout, variant, model, rules, options, file] = &wanted;
        let mut own = false;
        if !file.is_empty() {
            let home = std::env::var("HOME").unwrap_or_default();
            match std::fs::read_to_string(file.replacen('~', &home, 1)) {
                Ok(map) => own = keyboard.set_keymap_from_string(self, map).is_ok(),
                Err(problem) => self.complain(format!("{file}: {problem}")),
            }
        }
        if !own {
            let config = XkbConfig {
                rules,
                model,
                layout,
                variant,
                options: Some(options.clone()).filter(|o| !o.is_empty()),
            };
            if keyboard.set_xkb_config(self, config).is_err() {
                self.complain(format!(
                    "there is no keyboard layout `{layout}` `{variant}`"
                ));
            }
        }
        if self.keymap_of.is_none() && self.config.bool("input.numlock_by_default") {
            let mods = ModifiersState {
                num_lock: true,
                ..keyboard.modifier_state()
            };
            keyboard.set_modifier_state(mods);
        }
        self.keymap_of = Some(wanted);
        self.note_layout();
    }

    /// Goes to the next, the previous or a numbered layout of the keyboard.
    pub(crate) fn switch_layout(&mut self, to: &str) -> Result<(), String> {
        let keyboard = self.seat.get_keyboard().ok_or("there is no keyboard")?;
        let number = to.parse::<u32>().ok();
        if number.is_none() && !matches!(to, "next" | "prev") {
            return Err("arg 2 should be next, prev or a number".into());
        }
        let done = keyboard.with_xkb_state(self, |mut context| {
            let count = context.xkb().lock().map_or(0, |xkb| xkb.layouts().count());
            match number {
                Some(n) if n as usize >= count => return false,
                Some(n) => context.set_layout(Layout(n)),
                None if to == "next" => context.cycle_next_layout(),
                None => context.cycle_prev_layout(),
            }
            true
        });
        self.note_layout();
        if done {
            Ok(())
        } else {
            Err("layout idx out of range".into())
        }
    }

    /// Notices that the keyboard has another layout than before.
    fn note_layout(&mut self) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let now = keyboard.with_xkb_state(self, |context| {
            let xkb = context.xkb().lock().ok()?;
            let layout = xkb.active_layout();
            Some((layout.0 as i32, xkb.layout_name(layout).to_owned()))
        });
        if let Some(now) = now.filter(|now| *now != self.keymap) {
            let line = format!("{},{}", self.last_keyboard, now.1);
            self.keymap = now;
            self.ipc.event("activelayout", &line);
        }
    }

    // The keyboard

    pub(crate) fn key(&mut self, code: Keycode, pressed: bool, device: &str) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        if pressed && self.config.bool("misc.key_press_enables_dpms") {
            self.set_power(None, Some(true));
        }
        if pressed && self.config.bool("cursor.hide_on_key_press") && !self.pointer_hidden {
            self.pointer_hidden = true;
            self.redraw_pointer();
        }
        let state = if pressed {
            KeyState::Pressed
        } else {
            KeyState::Released
        };
        let before = keyboard.modifier_state();
        let (syms, changed) = keyboard.input_intercept(self, code, state, |_, _, key| {
            let mut syms = key.raw_syms();
            let own = key.modified_sym();
            if !syms.contains(&own) {
                syms.push(own);
            }
            syms
        });
        let raw = code.raw();
        let sym = syms.first().map_or(0, |sym| sym.raw());
        self.emit_plain(
            "input.keyboard.key",
            &[
                i64::from(raw).into(),
                i64::from(sym).into(),
                i64::from(pressed).into(),
            ],
        );
        if self.lock.on && self.lock.owner.is_none() {
            return;
        }
        if pressed && let Some(vt) = syms.iter().find_map(|sym| terminal(*sym)) {
            self.backend.change_vt(vt);
            return;
        }
        let taken = Taken::Key(raw);
        // The key itself doesn't count as held while it goes down.
        let mods = Mods::of(&before);
        // It does when it comes up, which is when a tap of it counts.
        let up = syms.iter().fold(mods, |mods, sym| mods.with_key(*sym));
        let fits = |key: Key| match key {
            Key::Sym(sym) => syms.contains(&sym) || syms.contains(&upper(sym)),
            Key::Code(code) => code == raw,
            _ => false,
        };
        if self.press(taken, pressed, (mods, up), &fits, device) {
            return;
        }
        if pressed && self.kill_mode && syms.contains(&Keysym::Escape) {
            self.kill_mode = false;
            return;
        }
        let time = time_of(self.now());
        keyboard.input_forward(self, code, state, serial(), time, changed);
        if changed {
            self.note_layout();
        }
    }

    /// Runs what is bound to a key or button. Returns whether programs shouldn't see it.
    fn press(
        &mut self,
        what: Taken,
        pressed: bool,
        mods: (Mods, Mods),
        fits: &dyn Fn(Key) -> bool,
        device: &str,
    ) -> bool {
        if pressed {
            self.last_press = Some(what);
            self.stop_repeating();
            let binds = self.binds_for(mods, fits, device);
            let mut takes = false;
            let mut held = Vec::new();
            for bind in binds {
                if bind.release || bind.click || bind.drag || bind.long_press {
                    held.push(bind);
                    continue;
                }
                takes |= !bind.non_consuming;
                self.run_bind(&bind);
                if bind.repeating {
                    self.repeat(&bind);
                }
                let mouse = bind.mouse || self.drag.is_some();
                if mouse || bind.global().is_some() {
                    held.push(bind.clone());
                }
                if !bind.transparent && !bind.non_consuming {
                    break;
                }
            }
            for bind in held.iter().filter(|b| b.long_press) {
                self.press_long(what, bind.clone());
            }
            if takes || !held.is_empty() {
                let at = self.pointer.current_location();
                self.taken.push(crate::state::Held {
                    what,
                    binds: held,
                    takes,
                    at,
                    moved: false,
                });
            }
            return takes;
        }
        self.stop_repeating();
        let found = self.taken.iter().position(|held| held.what == what);
        let Some(held) = found.map(|at| self.taken.remove(at)) else {
            return false;
        };
        let alone = self.last_press == Some(what);
        for bind in &held.binds {
            if let Some(name) = bind.global() {
                self.press_global(&name, false);
            } else if bind.mouse || (self.drag.is_some() && !bind.release) {
                self.end_drag();
            } else if bind.click && !held.moved || bind.release && !bind.click && alone {
                self.run_bind(bind);
            }
        }
        if held.binds.is_empty() && self.drag.is_some() && held.takes {
            self.end_drag();
        }
        held.takes
    }

    /// `mods` are the ones for a press and those for a release.
    fn binds_for(&self, mods: (Mods, Mods), fits: &dyn Fn(Key) -> bool, device: &str) -> Vec<Bind> {
        let inhibited = self.inhibits_shortcuts();
        let all = self.config.binds.iter();
        all.filter(|bind| {
            bind.enabled
                && (bind.submap == self.submap || bind.in_all_submaps)
                && (bind.ignore_mods || bind.mods == mods.0 || bind.release && bind.mods == mods.1)
                && (bind.locked || !self.lock.on)
                && (bind.dont_inhibit || !inhibited)
                && bind
                    .devices
                    .as_ref()
                    .is_none_or(|(only, names)| names.iter().any(|name| name == device) == *only)
                && fits(bind.key)
        })
        .cloned()
        .collect()
    }

    fn inhibits_shortcuts(&self) -> bool {
        let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
        let surface = focus.as_ref().and_then(WaylandFocus::wl_surface);
        surface.is_some_and(|surface| {
            let inhibitor = self.seat.keyboard_shortcuts_inhibitor_for_surface(&surface);
            inhibitor.is_some_and(|inhibitor| inhibitor.is_active())
        })
    }

    pub(crate) fn run_bind(&mut self, bind: &Bind) {
        match &bind.action {
            Action::Run(id) => self.run_function(*id, false),
            Action::Dispatch(name, argument) => {
                if let Err(problem) = self.dispatch(name, argument) {
                    self.complain(format!("{}: {problem}", bind.keys));
                }
            }
        }
    }

    fn repeat(&mut self, bind: &Bind) {
        let delay = self.config.int("input.repeat_delay").max(1) as u64;
        let rate = self.config.int("input.repeat_rate");
        if rate <= 0 {
            return;
        }
        let bind = bind.clone();
        let every = Duration::from_millis((1000 / rate as u64).max(1));
        let timer = Timer::from_duration(Duration::from_millis(delay));
        let started = self.handle.insert_source(timer, move |_, (), state| {
            state.run_bind(&bind);
            TimeoutAction::ToDuration(every)
        });
        self.repeating = started.ok();
    }

    fn press_long(&mut self, what: Taken, bind: Bind) {
        let delay = self.config.int("input.repeat_delay").max(1) as u64;
        let timer = Timer::from_duration(Duration::from_millis(delay));
        let _ = self.handle.insert_source(timer, move |_, (), state| {
            let down = state.taken.iter().any(|held| held.what == what);
            if down && state.last_press == Some(what) {
                state.run_bind(&bind);
            }
            TimeoutAction::Drop
        });
    }

    pub(crate) fn stop_repeating(&mut self) {
        if let Some(token) = self.repeating.take() {
            self.handle.remove(token);
        }
    }

    /// A lid that closes, or a laptop that turns into a tablet.
    pub(crate) fn switch(&mut self, kind: SwitchKind, on: bool) {
        let fits = |key: Key| {
            matches!(key, Key::Switch(own, state)
                if own == kind && state.is_none_or(|state| state == on))
        };
        let all = self.config.binds.iter();
        let binds: Vec<Bind> = all
            .filter(|bind| bind.enabled && (bind.locked || !self.lock.on) && fits(bind.key))
            .cloned()
            .collect();
        for bind in binds {
            self.run_bind(&bind);
        }
    }

    // What is where

    /// What a point of the desktop shows, the front first.
    pub(crate) fn under(&self, at: Spot) -> Option<Under> {
        let all = WindowSurfaceType::ALL;
        let found = |root: &WlSurface, origin: Spot| {
            for (popup, offset) in popups(root) {
                let place = origin + (offset - popup.geometry().loc).to_f64();
                if let Some((surface, inner)) = surface_at(popup.wl_surface(), at - place, all) {
                    return Some((surface, place + inner.to_f64()));
                }
            }
            let (surface, inner) = surface_at(root, at - origin, all)?;
            Some((surface, origin + inner.to_f64()))
        };
        let monitor = self.desk.monitor_at(at.x, at.y)?;
        let corner = Point::<i32, Logical>::from((monitor.rect.x, monitor.rect.y));
        let in_layers = |level: Level, over_lock: bool| {
            let layers = self.layers.iter().enumerate().rev();
            let mut layers = layers.filter(|(_, l)| {
                l.mapped
                    && l.surface.layer() == level
                    && l.output.name() == monitor.name
                    && (!over_lock || l.above_lock)
            });
            layers.find_map(|(index, layer)| {
                let place = layer_map_for_output(&layer.output).layer_geometry(&layer.surface)?;
                // The root counts from its own corner, popups from that of its geometry.
                let origin = (corner + place.loc).to_f64();
                let (surface, origin) = found(layer.surface.wl_surface(), origin)?;
                Some(Under {
                    surface,
                    origin,
                    owner: Owner::Layer(index),
                })
            })
        };
        if self.lock.on {
            let over = in_layers(Level::Overlay, true).or_else(|| in_layers(Level::Top, true));
            return over.or_else(|| {
                let own = |(output, _): &&(_, _)| {
                    let output: &smithay::output::Output = output;
                    output.name() == monitor.name
                };
                let (_, lock) = self.lock.surfaces.iter().find(own)?;
                let (surface, origin) = found(lock.wl_surface(), corner.to_f64())?;
                Some(Under {
                    surface,
                    origin,
                    owner: Owner::Lock,
                })
            });
        }
        let filled = self.desk.is_filled(monitor);
        let front = in_layers(Level::Overlay, false).or_else(|| {
            let menus = self.menus.iter().rev();
            menus
                .filter_map(|menu| {
                    let place = menu.x11_surface()?.geometry().loc.to_f64();
                    let (surface, origin) = found(&*menu.wl_surface()?, place)?;
                    Some(Under {
                        surface,
                        origin,
                        owner: Owner::Menu,
                    })
                })
                .next()
        });
        let front = front.or_else(|| (!filled).then(|| in_layers(Level::Top, false)).flatten());
        if front.is_some() {
            return front;
        }
        let style = self.style();
        for win in self.desk.stack(monitor).into_iter().rev() {
            let Some(shell) = self.windows.get(&win.id) else {
                continue;
            };
            let Some(root) = shell.window.wl_surface() else {
                continue;
            };
            if shell.no_focus {
                continue;
            }
            let offset = shell.window.geometry().loc;
            let content = Point::<i32, Logical>::from((win.geo.x, win.geo.y)).to_f64();
            let origin = content - offset.to_f64();
            for (popup, offset) in popups(&root) {
                let place = content + (offset - popup.geometry().loc).to_f64();
                if let Some((surface, inner)) = surface_at(popup.wl_surface(), at - place, all) {
                    return Some(Under {
                        surface,
                        origin: place + inner.to_f64(),
                        owner: Owner::Window(win.id),
                    });
                }
            }
            if win.geo.contains(at.x, at.y) {
                let inner = surface_at(&root, at - origin, all);
                if let Some((surface, inner)) = inner {
                    return Some(Under {
                        surface,
                        origin: origin + inner.to_f64(),
                        owner: Owner::Window(win.id),
                    });
                }
            }
            if self.desk.frame(win, &style).contains(at.x, at.y) {
                return None;
            }
        }
        in_layers(Level::Bottom, false).or_else(|| in_layers(Level::Background, false))
    }

    /// The part of a window's frame at a point, for windows that nothing else is in front of.
    pub(crate) fn zone(&self, at: Spot) -> Option<(WinId, Zone)> {
        if self.lock.on {
            return None;
        }
        let front = self.under(at);
        let front = match front.map(|under| under.owner) {
            Some(Owner::Window(id)) => Some(id),
            Some(Owner::Layer(index)) => {
                let level = self.layers[index].surface.layer();
                if matches!(level, Level::Top | Level::Overlay) {
                    return None;
                }
                None
            }
            Some(_) => return None,
            None => None,
        };
        let style = self.style();
        let monitor = self.desk.monitor_at(at.x, at.y)?;
        let grabs = self.config.bool("general.resize_on_border");
        let reach = self.config.int("general.extend_border_grab_area").max(0);
        for win in self.desk.stack(monitor).into_iter().rev() {
            if self
                .windows
                .get(&win.id)
                .is_some_and(|shell| shell.no_focus)
            {
                continue;
            }
            let frame = self.desk.frame(win, &style);
            let sides = self.desk.frame_sides(win, &style, win.floating);
            let border = sides.bottom;
            let inner = frame.shrink(Sides::all(border));
            if inner.contains(at.x, at.y) {
                let bar = style
                    .bar
                    .filter(|_| win.floating && sides.top > border)
                    .unwrap_or(0);
                let y = at.y - f64::from(inner.y);
                if y < bar.into() {
                    let x = at.x - f64::from(inner.x);
                    return Some((win.id, Zone::Bar(self.titlebars.button_at(inner.w, x, y))));
                }
                if win.group.is_some() && y < f64::from(sides.top - border) {
                    let tabs = self.desk.tabs(win.id);
                    let part = (at.x - f64::from(inner.x)) / f64::from(inner.w);
                    let index = (part * tabs.len() as f64) as usize;
                    return Some((win.id, Zone::Tab(*tabs.get(index)?)));
                }
                return Some((win.id, Zone::Content));
            }
            if front == Some(win.id) {
                return Some((win.id, Zone::Content));
            }
            let still = win.full != Full::None || !grabs;
            if !still && frame.grow(Sides::all(reach)).contains(at.x, at.y) {
                return Some((win.id, Zone::Edge(edges_at(frame, at))));
            }
            if frame.contains(at.x, at.y) {
                return Some((win.id, Zone::Content));
            }
        }
        None
    }

    // The mouse

    pub(crate) fn move_by(&mut self, delta: Spot, raw: Spot, utime: u64) {
        if self.config.bool("misc.mouse_move_enables_dpms") {
            self.set_power(None, Some(true));
        }
        let pointer = self.pointer.clone();
        let before = pointer.current_location();
        let under = self.under(before).map(|u| (u.surface, u.origin));
        let event = RelativeMotionEvent {
            delta,
            delta_unaccel: raw,
            utime,
        };
        pointer.relative_motion(self, under.clone(), &event);
        let mut to = self.keep_on(before + delta);
        if let Some((surface, origin)) = &under {
            let mut stays = false;
            let mut limit: Option<RegionAttributes> = None;
            with_pointer_constraint(surface, &pointer, |constraint| {
                let Some(constraint) = constraint.filter(|c| c.is_active()) else {
                    return;
                };
                match &*constraint {
                    PointerConstraint::Locked(_) => stays = true,
                    PointerConstraint::Confined(confined) => {
                        stays = false;
                        limit = Some(confined.region().cloned().unwrap_or_default());
                    }
                }
            });
            if let Some(region) = limit {
                let inside = |at: Spot| {
                    let own = self.under(at).is_some_and(|u| u.surface == *surface);
                    let local = (at - *origin).to_i32_round();
                    own && (region.rects.is_empty() || region.contains(local))
                };
                if !inside(to) {
                    // Along the edge, if only one of the directions leads out.
                    let (x, y) = ((to.x, before.y).into(), (before.x, to.y).into());
                    to = if inside(x) {
                        x
                    } else if inside(y) {
                        y
                    } else {
                        before
                    };
                }
            }
            if stays {
                pointer.frame(self);
                return;
            }
        }
        self.move_to(to);
    }

    /// The nearest point that a monitor shows.
    pub(crate) fn keep_on(&self, at: Spot) -> Spot {
        if self.desk.monitor_at(at.x, at.y).is_some() {
            return at;
        }
        let near = |rect: Rect| -> Spot {
            let side = |v: f64, low: i32, size: i32| {
                v.clamp(low.into(), f64::from(low + size.max(1)) - 0.01)
            };
            (side(at.x, rect.x, rect.w), side(at.y, rect.y, rect.h)).into()
        };
        let spots = self.desk.monitors.iter().map(|m| near(m.rect));
        let far = |spot: &Spot| (spot.x - at.x).hypot(spot.y - at.y);
        spots.min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(at)
    }

    /// Keeps the mouse on a monitor after they changed.
    pub(crate) fn keep_pointer(&mut self) {
        let at = self.pointer.current_location();
        let to = self.keep_on(at);
        if to != at {
            self.pointer.set_location(to);
        }
    }

    /// Hides the pointer once it has rested for `cursor.inactive_timeout` seconds.
    fn watch_pointer(&mut self) {
        let rest = |state: &State| {
            let seconds = state.config.num("cursor.inactive_timeout");
            (seconds > 0.).then(|| Duration::from_secs_f64(seconds))
        };
        let Some(first) = rest(self).filter(|_| !self.pointer_watched) else {
            return;
        };
        let timer = Timer::from_duration(first);
        let watched = self.handle.insert_source(timer, move |_, (), state| {
            let rested = state.now().saturating_sub(state.pointer_rests);
            match rest(state) {
                Some(rest) if rested < rest => TimeoutAction::ToDuration(rest - rested),
                wanted => {
                    state.pointer_watched = false;
                    if wanted.is_some() && !state.pointer_hidden {
                        state.pointer_hidden = true;
                        state.redraw_pointer();
                    }
                    TimeoutAction::Drop
                }
            }
        });
        self.pointer_watched = watched.is_ok();
    }

    /// Moves the mouse there, with everything that follows from it.
    pub(crate) fn move_to(&mut self, to: Spot) {
        self.redraw_pointer();
        if self.pointer_hidden {
            self.pointer_hidden = false;
        }
        self.pointer_rests = self.now();
        self.watch_pointer();
        let threshold = f64::from(self.config.int("binds.drag_threshold").max(0));
        let mut dragged = Vec::new();
        for held in self.taken.iter_mut().filter(|held| !held.moved) {
            let far = (to.x - held.at.x).hypot(to.y - held.at.y);
            if far > threshold {
                held.moved = true;
                dragged.extend(held.binds.iter().filter(|b| b.drag).cloned());
            }
        }
        let time = time_of(self.now());
        let pointer = self.pointer.clone();
        if self.drag.is_some() {
            let event = MotionEvent {
                location: to,
                serial: serial(),
                time,
            };
            pointer.motion(self, None, &event);
            pointer.frame(self);
            self.step_drag(to);
            self.redraw_pointer();
            return;
        }
        let under = self.under(to);
        let event = MotionEvent {
            location: to,
            serial: serial(),
            time,
        };
        let focus = under.as_ref().map(|u| (u.surface.clone(), u.origin));
        pointer.motion(self, focus, &event);
        pointer.frame(self);
        self.wake_constraint();
        if let Some(monitor) = self.desk.monitor_at(to.x, to.y).map(|m| m.name.clone())
            && self.config.bool("misc.mouse_move_focuses_monitor")
        {
            self.desk.focus_monitor(&monitor);
        }
        self.hover(to, under.as_ref());
        self.redraw_pointer();
        for bind in dragged {
            self.run_bind(&bind);
        }
    }

    /// Follows the mouse with the keyboard, and lights up buttons.
    fn hover(&mut self, at: Spot, under: Option<&Under>) {
        let zone = self.zone(at);
        let button = match zone {
            Some((id, Zone::Bar(button))) => button.map(|button| (id, button)),
            _ => None,
        };
        for (id, shell) in &mut self.windows {
            let hover = button
                .filter(|(own, _)| own == id)
                .map(|(_, button)| button);
            shell.bar.hover = hover;
        }
        self.edge_icon = match zone {
            Some((_, Zone::Edge(edges))) if self.config.bool("general.hover_icon_on_border") => {
                Some(edge_icon(edges))
            }
            Some((_, Zone::Bar(_) | Zone::Tab(_))) => Some(CursorIcon::Default),
            _ if under.is_none() => Some(CursorIcon::Default),
            _ => None,
        };
        let owner = match (under.map(|u| u.owner), zone) {
            (Some(owner), _) => Some(owner),
            (None, Some((id, _))) => Some(Owner::Window(id)),
            (None, None) => None,
        };
        let key = match owner {
            Some(Owner::Window(id)) => Some(id),
            Some(Owner::Layer(at)) => Some(u64::from(self.layers[at].number)),
            _ => None,
        };
        if std::mem::replace(&mut self.hovered, key) == key || self.pointer.is_grabbed() {
            return;
        }
        if self.lock.on || self.config.int("input.follow_mouse") != 1 {
            return;
        }
        match owner {
            Some(Owner::Window(id)) if self.may_focus(id) => {
                if self.layer_focus.take().is_some() {
                    self.changed = true;
                }
                self.desk.focus(Some(id), reason::HOVER);
            }
            Some(Owner::Layer(at)) => {
                let layer = &self.layers[at].surface;
                let keys = layer.cached_state().keyboard_interactivity;
                if keys != KeyboardInteractivity::None {
                    self.layer_focus = Some(layer.wl_surface().clone());
                    self.changed = true;
                }
            }
            _ => {}
        }
    }

    /// Whether a window can have the keyboard now: a dialog keeps it from the one it belongs to.
    fn may_focus(&self, id: WinId) -> bool {
        !self.config.bool("general.modal_parent_blocking") || self.dialog_of(id).is_none()
    }

    /// Gives the mouse to what is under it after windows moved, without moving the keyboard.
    pub(crate) fn sync_pointer(&mut self) {
        if self.drag.is_some() {
            return;
        }
        let pointer = self.pointer.clone();
        if pointer.is_grabbed() {
            return;
        }
        let location = pointer.current_location();
        let under = self.under(location).map(|u| (u.surface, u.origin));
        let event = MotionEvent {
            location,
            serial: serial(),
            time: time_of(self.now()),
        };
        pointer.motion(self, under, &event);
        pointer.frame(self);
        self.wake_constraint();
    }

    /// Lets a game have the mouse that asked for it before the mouse was there.
    fn wake_constraint(&self) {
        if let Some(surface) = self.pointer.current_focus() {
            with_pointer_constraint(&surface, &self.pointer, |constraint| {
                if let Some(constraint) = constraint.filter(|c| !c.is_active()) {
                    constraint.activate();
                }
            });
        }
    }

    pub(crate) fn button(&mut self, button: u32, pressed: bool, device: &str) {
        let keyboard = self.seat.get_keyboard();
        let mods = keyboard
            .map(|k| Mods::of(&k.modifier_state()))
            .unwrap_or_default();
        let at = self.pointer.current_location();
        if pressed && self.kill_mode {
            self.kill_mode = false;
            if let Some((id, _)) = self.zone(at) {
                self.kill_window(id);
            }
            return;
        }
        let fits = |key: Key| key == Key::Button(button);
        if self.press(Taken::Button(button), pressed, (mods, mods), &fits, device) {
            return;
        }
        if !pressed && self.drag.is_some() && button == LEFT {
            self.end_drag();
            return;
        }
        if button == LEFT && !pressed && self.release_bar(at) {
            return;
        }
        if pressed && !self.pointer.is_grabbed() && self.click(button, at) {
            return;
        }
        let state = if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        };
        let event = ButtonEvent {
            serial: serial(),
            time: time_of(self.now()),
            button,
            state,
        };
        let pointer = self.pointer.clone();
        pointer.button(self, &event);
        pointer.frame(self);
    }

    /// Focuses what is clicked. Returns whether the click was on something of ours.
    fn click(&mut self, button: u32, at: Spot) -> bool {
        if self.lock.on {
            return false;
        }
        let under = self.under(at);
        if self.click_ends_grab(under.as_ref().map(|u| &u.surface)) {
            return true;
        }
        if let Some(Owner::Layer(index)) = under.as_ref().map(|u| u.owner) {
            let layer = &self.layers[index].surface;
            let keys = layer.cached_state().keyboard_interactivity;
            self.layer_focus =
                (keys != KeyboardInteractivity::None).then(|| layer.wl_surface().clone());
            self.changed = true;
            return false;
        }
        if matches!(under.as_ref().map(|u| u.owner), Some(Owner::Menu)) {
            return false;
        }
        let Some((id, zone)) = self.zone(at) else {
            if self.layer_focus.take().is_some() {
                self.changed = true;
            }
            return false;
        };
        let id = self.dialog_of(id).unwrap_or(id);
        self.layer_focus = None;
        self.changed = true;
        let was = self.desk.focused == Some(id);
        if self.config.int("input.follow_mouse") != 3 {
            self.desk.focus(Some(id), reason::CLICK);
        }
        if self.desk.win(id).is_some_and(|w| w.floating) {
            self.desk.raise(id);
        }
        match zone {
            Zone::Content => !was && self.config.bool("input.swallow_focus_click"),
            Zone::Edge(edges) => {
                if button == LEFT {
                    self.start_drag(id, Some(edges), false);
                }
                button == LEFT
            }
            Zone::Tab(tab) => {
                if button == MIDDLE && self.config.bool("group.groupbar.middle_click_close") {
                    if let Some(shell) = self.windows.get(&tab) {
                        shell.close();
                    }
                } else if button == LEFT {
                    self.desk.focus(Some(tab), reason::CLICK);
                    self.start_drag(tab, None, false);
                    if let Some(drag) = &mut self.drag {
                        drag.tab = true;
                    }
                }
                true
            }
            Zone::Bar(on) => {
                if button == LEFT {
                    self.press_bar(id, on);
                }
                true
            }
        }
    }

    fn press_bar(&mut self, id: WinId, on: Option<Button>) {
        let now = self.now();
        let full = self.desk.win(id).map_or(Full::None, |w| w.full);
        if full != Full::None {
            self.raise_with_config();
        }
        let Some(shell) = self.windows.get_mut(&id) else {
            return;
        };
        let double = shell.bar.pressed.is_some_and(|last| now - last < DOUBLE);
        shell.bar.pressed = (on.is_none() && !double).then_some(now);
        self.bar_press = Some((id, on));
        if on.is_none() {
            if double {
                self.toggle_maximized(id);
            } else {
                self.start_drag(id, None, false);
            }
        }
    }

    /// The config keeps windows that belong on top there after another one was clicked.
    fn raise_with_config(&mut self) {
        let lua = self.lua.clone();
        let code = "if tess_raise then tess_raise(hl.get_active_window()) end";
        if let Err(problem) = lua.run(self, code, "title bar") {
            self.complain(problem);
        }
    }

    fn release_bar(&mut self, at: Spot) -> bool {
        let Some((id, on)) = self.bar_press.take() else {
            return false;
        };
        let there = self.zone(at) == Some((id, Zone::Bar(on)));
        if let Some(on) = on.filter(|_| there) {
            match on {
                Button::Close => {
                    if let Some(shell) = self.windows.get(&id) {
                        shell.close();
                    }
                }
                Button::Maximize => self.toggle_maximized(id),
                Button::Minimize => self.minimize(id),
            }
        }
        true
    }

    pub(crate) fn toggle_maximized(&mut self, id: WinId) {
        let full = self.desk.win(id).map(|w| w.full);
        let to = if full == Some(Full::Maximized) {
            Full::None
        } else {
            Full::Maximized
        };
        self.desk.set_full(id, to);
        self.changed = true;
    }

    // Moving and resizing windows

    /// Lets the mouse move a window, or resize it from `edges`. `asked` when its program wants it.
    pub(crate) fn start_drag(&mut self, id: WinId, edges: Option<Edges>, asked: bool) {
        let Some(win) = self.desk.win(id) else {
            return;
        };
        if win.full == Full::Fullscreen {
            return;
        }
        let from = self.pointer.current_location();
        let drag = Drag {
            id,
            edges,
            from,
            rect: win.geo,
            last: from,
            tiled: !win.floating,
            going: false,
            keep_shape: false,
            tab: false,
        };
        self.drag = Some(drag);
        if asked {
            // The button belongs to the drag from now on.
            let pointer = self.pointer.clone();
            pointer.unset_grab(self, serial(), time_of(self.now()));
            let event = MotionEvent {
                location: from,
                serial: serial(),
                time: time_of(self.now()),
            };
            pointer.motion(self, None, &event);
            pointer.frame(self);
        }
        self.redraw_pointer();
    }

    /// Resizes the window under the mouse from the corner that is nearest.
    pub(crate) fn drag_under(&mut self, resize: bool, keep_shape: bool) {
        let at = self.pointer.current_location();
        let Some((id, _)) = self.zone(at) else {
            return;
        };
        let edges = resize.then(|| {
            let own = self.desk.win(id).map(|w| w.geo).unwrap_or_default();
            match self.config.int("general.resize_corner") {
                1 => corner(true, true),
                2 => corner(false, true),
                3 => corner(false, false),
                4 => corner(true, false),
                _ => {
                    let (x, y) = own.center();
                    corner(at.x < x.into(), at.y < y.into())
                }
            }
        });
        self.desk.focus(Some(id), reason::CLICK);
        if self.desk.win(id).is_some_and(|w| w.floating) {
            self.desk.raise(id);
        }
        self.start_drag(id, edges, false);
        if let Some(drag) = &mut self.drag {
            drag.keep_shape = keep_shape;
        }
        self.changed = true;
    }

    fn step_drag(&mut self, at: Spot) {
        let Some(mut drag) = self.drag.clone() else {
            return;
        };
        let style = self.style();
        let by = at - drag.from;
        if !drag.going {
            // A click that trembles isn't a drag.
            if by.x.abs().max(by.y.abs()) < 3. {
                return;
            }
            drag.going = true;
            if drag.tab && self.desk.tabs(drag.id).len() > 1 {
                self.desk.out_of_group(drag.id, &style);
            }
            let win = self.desk.win(drag.id);
            let full = win.is_some_and(|w| w.full == Full::Maximized);
            if drag.edges.is_none() && (drag.tiled || full) {
                self.desk.set_full(drag.id, Full::None);
                // It leaves its place in the size it has, or in its own, still under the mouse.
                let own = self.desk.win(drag.id).map(|w| w.float).unwrap_or_default();
                let size = if own.w > 0 {
                    (own.w, own.h)
                } else {
                    (drag.rect.w * 3 / 4, drag.rect.h * 3 / 4)
                };
                let part = (at.x - f64::from(drag.rect.x)) / f64::from(drag.rect.w.max(1));
                let x = at.x - part.clamp(0., 1.) * f64::from(size.0);
                let y = (at.y - f64::from(size.1) / 2.).max(f64::from(drag.rect.y));
                let y = if full && !drag.tiled {
                    f64::from(drag.rect.y) + by.y
                } else {
                    y
                };
                self.desk.set_floating(drag.id, Some(true), &style);
                let rect = Rect::new(x as i32, y as i32, size.0, size.1);
                if let Some(win) = self.desk.win_mut(drag.id) {
                    win.float = rect;
                }
                drag.rect = rect;
                drag.from = at;
            }
        }
        let by = at - drag.from;
        let step = at - drag.last;
        drag.last = at;
        match drag.edges {
            None => {
                let mut rect = drag.rect;
                rect.x += by.x.round() as i32;
                rect.y += by.y.round() as i32;
                let rect = self.snap(drag.id, rect);
                if let Some(win) = self.desk.win_mut(drag.id) {
                    win.float = rect;
                }
                self.follow_monitor(drag.id, at);
            }
            Some(edges) if drag.tiled => {
                self.desk
                    .resize_tiled(drag.id, edges, step.x, step.y, &style);
            }
            Some(edges) => {
                if let Some(win) = self.desk.win_mut(drag.id) {
                    win.full = Full::None;
                    let old = drag.rect;
                    let grow = |by: f64, low: bool, high: bool| match (low, high) {
                        (true, _) => -by.round() as i32,
                        (_, true) => by.round() as i32,
                        _ => 0,
                    };
                    let mut w = old.w + grow(by.x, edges.left, edges.right);
                    let mut h = old.h + grow(by.y, edges.top, edges.bottom);
                    if drag.keep_shape && old.w > 0 && old.h > 0 {
                        let part =
                            (f64::from(w) / f64::from(old.w)).max(f64::from(h) / f64::from(old.h));
                        w = (f64::from(old.w) * part) as i32;
                        h = (f64::from(old.h) * part) as i32;
                    }
                    let (w, h) = win.limit(w, h);
                    let x = if edges.left { old.right() - w } else { old.x };
                    let y = if edges.top { old.bottom() - h } else { old.y };
                    win.float = Rect::new(x, y, w, h);
                }
            }
        }
        self.drag = Some(drag);
        self.changed = true;
    }

    /// A window that is dragged belongs to the monitor the mouse is on.
    fn follow_monitor(&mut self, id: WinId, at: Spot) {
        let to = self.desk.monitor_at(at.x, at.y);
        let from = self.desk.win(id).and_then(|w| self.desk.monitor_of(&w.ws));
        if let (Some(from), Some(to)) = (from, to)
            && from.name != to.name
        {
            let ws = match &to.special {
                Some(name) => Ws::Special(name.clone()),
                None => to.active.clone(),
            };
            self.desk.rehome(id, &ws);
        }
    }

    /// Sticks a window to edges it is near of.
    fn snap(&self, id: WinId, rect: Rect) -> Rect {
        let Some(win) = self.desk.win(id) else {
            return rect;
        };
        if !self.config.bool("general.snap.enabled") {
            return rect;
        }
        let style = self.style();
        let sides = self.desk.frame_sides(win, &style, true);
        let own = rect.grow(sides);
        let mut best = [(i32::MAX, 0); 2];
        let mut near = |axis: usize, by: i32, gap: i32| {
            if by.abs() <= gap && by.abs() < best[axis].0 {
                best[axis] = (by.abs(), by);
            }
        };
        let gap = self.config.int("general.snap.monitor_gap");
        if let Some(area) = self.desk.monitor_of(&win.ws).map(|m| m.work()) {
            near(0, area.x - own.x, gap);
            near(0, area.right() - own.right(), gap);
            near(1, area.y - own.y, gap);
            near(1, area.bottom() - own.bottom(), gap);
        }
        let gap = self.config.int("general.snap.window_gap");
        for other in &self.desk.wins {
            if other.id == id || !self.desk.is_visible(other) {
                continue;
            }
            let other = self.desk.frame(other, &style);
            if own.y < other.bottom() && other.y < own.bottom() {
                near(0, other.right() - own.x, gap);
                near(0, other.x - own.right(), gap);
            }
            if own.x < other.right() && other.x < own.right() {
                near(1, other.bottom() - own.y, gap);
                near(1, other.y - own.bottom(), gap);
            }
        }
        Rect {
            x: rect.x + best[0].1,
            y: rect.y + best[1].1,
            ..rect
        }
    }

    /// Lets go of the window the mouse holds.
    pub(crate) fn end_drag(&mut self) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        self.bar_press = None;
        self.changed = true;
        if !drag.going || drag.edges.is_some() {
            return;
        }
        let at = self.pointer.current_location();
        let style = self.style();
        // Onto the tabs of a group it becomes one of them.
        if self.config.int("group.drag_into_group") != 0 {
            let others = self.desk.wins.iter().rev();
            let mut others =
                others.filter(|w| w.id != drag.id && w.group.is_some() && self.desk.is_visible(w));
            let target = others.find(|w| {
                let frame = self.desk.frame(w, &style);
                let strip = Rect::new(frame.x, frame.y, frame.w, w.geo.y - frame.y);
                strip.contains(at.x, at.y)
            });
            if let Some(target) = target.map(|w| w.id)
                && self.desk.join_group(drag.id, target)
            {
                return;
            }
        }
        if drag.tiled {
            let below = self.desk.wins.iter().rev().find(|w| {
                w.id != drag.id
                    && !w.floating
                    && self.desk.is_visible(w)
                    && w.geo.contains(at.x, at.y)
            });
            let below = below.map(|w| {
                let (x, y) = w.geo.center();
                let after = if w.geo.w >= w.geo.h {
                    at.x >= x.into()
                } else {
                    at.y >= y.into()
                };
                (w.id, after)
            });
            self.desk.drop_tiled(drag.id, below, &style);
        }
    }

    /// Lets go of a window that is no more.
    pub(crate) fn stop_drag(&mut self, id: WinId) {
        if self.drag.as_ref().is_some_and(|drag| drag.id == id) {
            self.drag = None;
        }
        if self.bar_press.is_some_and(|(own, _)| own == id) {
            self.bar_press = None;
        }
    }

    // Scrolling and gestures

    fn scroll(
        &mut self,
        event: &<LibinputInputBackend as smithay::backend::input::InputBackend>::PointerAxisEvent,
    ) {
        let name = device_name(&event.device());
        let own = self.config.of_device(&name, "input.scroll_factor").num();
        let source = event.source();
        let finger = source == AxisSource::Finger;
        let factor = if finger {
            "input.touchpad.scroll_factor"
        } else {
            "input.scroll_factor"
        };
        let factor = own
            .filter(|_| !finger)
            .unwrap_or_else(|| self.config.num(factor));
        let (x, y) = (Axis::Horizontal, Axis::Vertical);
        let steps = [x, y].map(|axis| event.amount_v120(axis));
        let amounts = [x, y].map(|axis| {
            let steps = event.amount_v120(axis).map(|steps| steps * 15. / 120.);
            event.amount(axis).or(steps)
        });
        let mut frame = AxisFrame::new(event.time_msec()).source(source);
        for (at, axis) in [x, y].into_iter().enumerate() {
            frame = frame.relative_direction(axis, event.relative_direction(axis));
            if let Some(amount) = amounts[at].filter(|a| *a != 0.) {
                frame = frame.value(axis, amount * factor);
                if let Some(steps) = steps[at] {
                    frame = frame.v120(axis, (steps * factor) as i32);
                }
            } else if finger && amounts[at] == Some(0.) {
                frame = frame.stop(axis);
            }
        }
        self.wheel(amounts.map(Option::unwrap_or_default), frame, &name);
    }

    /// Turns the wheel, for binds and then for programs.
    pub(crate) fn wheel(&mut self, by: [f64; 2], frame: AxisFrame, device: &str) {
        let key = match by {
            [_, y] if y < 0. => Some(Key::WheelUp),
            [_, y] if y > 0. => Some(Key::WheelDown),
            [x, _] if x < 0. => Some(Key::WheelLeft),
            [x, _] if x > 0. => Some(Key::WheelRight),
            _ => None,
        };
        if let Some(key) = key {
            let keyboard = self.seat.get_keyboard();
            let mods = keyboard
                .map(|k| Mods::of(&k.modifier_state()))
                .unwrap_or_default();
            let binds = self.binds_for((mods, mods), &|other| other == key, device);
            if !binds.is_empty() {
                // It counts as a key in between, so that letting go of Super does nothing.
                self.last_press = None;
                let now = self.now();
                let delay = self.config.int("binds.scroll_event_delay").max(0) as u64;
                if now.saturating_sub(self.last_wheel) >= Duration::from_millis(delay) {
                    self.last_wheel = now;
                    binds.iter().for_each(|bind| self.run_bind(bind));
                }
                if binds.iter().any(|bind| !bind.non_consuming) {
                    return;
                }
            }
        }
        let pointer = self.pointer.clone();
        pointer.axis(self, frame);
        pointer.frame(self);
    }

    pub(crate) fn swipe_begin(&mut self, fingers: u32, pinches: bool) {
        let known = self.config.gestures.iter().any(|g| g.fingers == fingers);
        self.swipe = Some(Swipe {
            fingers,
            pinches,
            by: (0., 0.),
            scale: 1.,
            taken: (!known || self.lock.on).then_some(None),
            speed: 0.,
        });
        if !known {
            self.forward_begin(fingers, pinches);
        }
    }

    fn forward_begin(&mut self, fingers: u32, pinches: bool) {
        let (serial, time) = (serial(), time_of(self.now()));
        let pointer = self.pointer.clone();
        if pinches {
            let event = GesturePinchBeginEvent {
                serial,
                time,
                fingers,
            };
            pointer.gesture_pinch_begin(self, &event);
        } else {
            let event = GestureSwipeBeginEvent {
                serial,
                time,
                fingers,
            };
            pointer.gesture_swipe_begin(self, &event);
        }
    }

    pub(crate) fn swipe_update(&mut self, by: (f64, f64), scale: f64, rotation: f64) {
        let Some(mut swipe) = self.swipe.take() else {
            return;
        };
        swipe.by.0 += by.0;
        swipe.by.1 += by.1;
        swipe.scale = scale;
        if swipe.taken.is_none() {
            let (x, y) = swipe.by;
            let far = x.hypot(y) > 10. || (scale - 1.).abs() > 0.1;
            if far {
                let gesture = self.gesture_for(&swipe);
                if gesture.is_none() {
                    self.forward_begin(swipe.fingers, swipe.pinches);
                }
                swipe.taken = Some(gesture.clone());
                if let Some(gesture) = gesture {
                    self.begin_gesture(&gesture, swipe.by);
                }
            }
        }
        match &swipe.taken {
            Some(Some(gesture)) => {
                let across = is_across(gesture, swipe.by);
                let step = if across { by.0 } else { by.1 };
                swipe.speed = swipe.speed * 0.7 + step * 0.3;
                let gesture = gesture.clone();
                self.move_gesture(&gesture, by, swipe.by);
            }
            Some(None) => {
                let time = time_of(self.now());
                let pointer = self.pointer.clone();
                if swipe.pinches {
                    let event = GesturePinchUpdateEvent {
                        time,
                        delta: by.into(),
                        scale,
                        rotation,
                    };
                    pointer.gesture_pinch_update(self, &event);
                } else {
                    let delta = by.into();
                    pointer.gesture_swipe_update(self, &GestureSwipeUpdateEvent { time, delta });
                }
            }
            None => {}
        }
        self.swipe = Some(swipe);
    }

    fn gesture_for(&self, swipe: &Swipe) -> Option<Gesture> {
        let keyboard = self.seat.get_keyboard();
        let mods = keyboard
            .map(|k| Mods::of(&k.modifier_state()))
            .unwrap_or_default();
        let (x, y) = swipe.by;
        let across = x.abs() >= y.abs();
        let exact = match (swipe.pinches, across) {
            (true, _) if swipe.scale > 1. => "pinchout",
            (true, _) => "pinchin",
            (false, true) if x < 0. => "left",
            (false, true) => "right",
            (false, false) if y < 0. => "up",
            (false, false) => "down",
        };
        let wide = match (swipe.pinches, across) {
            (true, _) => "pinch",
            (false, true) => "horizontal",
            (false, false) => "vertical",
        };
        let own = |g: &&Gesture| {
            g.fingers == swipe.fingers
                && g.mods == mods
                && (g.direction == exact
                    || g.direction == wide
                    || g.direction == "swipe" && !swipe.pinches)
        };
        self.config.gestures.iter().find(own).cloned()
    }

    fn begin_gesture(&mut self, gesture: &Gesture, by: (f64, f64)) {
        match gesture.action.as_ref().map_err(String::as_str) {
            Err("workspace") => self.begin_slide(gesture, by),
            Err("move") => self.drag_under(false, false),
            Err("resize") => self.drag_under(true, false),
            _ => {}
        }
    }

    /// The workspaces on both sides of the shown one, that fingers move to.
    fn beside_ws(&self, side: i32) -> Option<Ws> {
        let here = self.desk.here()?;
        let open = self.desk.homes.iter();
        let open: Vec<&Ws> = open
            .filter(|(ws, home)| !ws.is_special() && **home == here.name)
            .map(|(ws, _)| ws)
            .collect();
        let at = open.iter().position(|ws| **ws == here.active)? as i32 + side;
        if at >= 0 && (at as usize) < open.len() {
            return Some(open[at as usize].clone());
        }
        let creates = self.config.bool("gestures.workspace_swipe_create_new");
        let empty = self.desk.windows_of(&here.active).next().is_none();
        if side > 0 && creates && !empty {
            let last = self.desk.homes.keys().filter_map(Ws::id).max().unwrap_or(0);
            return Some(Ws::Num(last + 1));
        }
        None
    }

    fn begin_slide(&mut self, gesture: &Gesture, by: (f64, f64)) {
        let far = if is_across(gesture, by) { by.0 } else { by.1 };
        let invert = self.config.bool("gestures.workspace_swipe_invert");
        let side = if (far < 0.) == invert { 1 } else { -1 };
        let Some(to) = self.beside_ws(side) else {
            return;
        };
        let Some((name, from)) = self.desk.here().map(|m| (m.name.clone(), m.active.clone()))
        else {
            return;
        };
        if let Some(at) = self.screen(&name) {
            self.screens[at].slide = Some(Slide {
                from,
                to,
                side: f64::from(side),
                at: Moving::new(0.),
                held: true,
            });
        }
    }

    fn move_gesture(&mut self, gesture: &Gesture, by: (f64, f64), all: (f64, f64)) {
        let scale = gesture.scale;
        match gesture.action.as_ref().map_err(String::as_str) {
            Err("workspace") => {
                let far = if is_across(gesture, all) {
                    all.0
                } else {
                    all.1
                };
                let whole = f64::from(self.config.int("gestures.workspace_swipe_distance").max(1));
                let held = self
                    .screens
                    .iter_mut()
                    .find(|s| s.slide.as_ref().is_some_and(|slide| slide.held));
                if let Some(screen) = held
                    && let Some(slide) = &mut screen.slide
                {
                    slide.at.jump((far.abs() * scale / whole).clamp(0., 1.));
                    screen.dirty = true;
                }
            }
            Err("move" | "resize") if self.drag.is_some() => {
                let at = self.pointer.current_location();
                let to = self.keep_on((at.x + by.0 * scale, at.y + by.1 * scale).into());
                self.move_to(to);
            }
            Err("cursor_zoom" | "cursorZoom") => {}
            _ => {}
        }
    }

    pub(crate) fn swipe_end(&mut self, cancelled: bool) {
        let Some(swipe) = self.swipe.take() else {
            return;
        };
        let gesture = match swipe.taken {
            Some(Some(gesture)) => gesture,
            Some(None) => {
                let (serial, time) = (serial(), time_of(self.now()));
                let pointer = self.pointer.clone();
                if swipe.pinches {
                    let event = GesturePinchEndEvent {
                        serial,
                        time,
                        cancelled,
                    };
                    pointer.gesture_pinch_end(self, &event);
                } else {
                    let event = GestureSwipeEndEvent {
                        serial,
                        time,
                        cancelled,
                    };
                    pointer.gesture_swipe_end(self, &event);
                }
                return;
            }
            None => return,
        };
        let focused = self.desk.focused;
        match gesture.action.as_ref().map_err(String::as_str) {
            Err("workspace") => self.end_slide(swipe.speed, cancelled),
            Err("move" | "resize") => self.end_drag(),
            _ if cancelled => {}
            Ok(id) => self.run_function(*id, false),
            Err("close") => {
                if let Some(shell) = focused.and_then(|id| self.windows.get(&id)) {
                    shell.close();
                }
            }
            Err("fullscreen") => {
                if let Some(id) = focused {
                    let to = if gesture.argument == "maximize" {
                        Full::Maximized
                    } else {
                        Full::Fullscreen
                    };
                    let is = self.desk.win(id).is_some_and(|w| w.full == to);
                    self.desk.set_full(id, if is { Full::None } else { to });
                }
            }
            Err("float") => {
                if let Some(id) = focused {
                    let to = match gesture.argument.as_str() {
                        "float" => Some(true),
                        "tile" => Some(false),
                        _ => None,
                    };
                    let style = self.style();
                    self.desk.set_floating(id, to, &style);
                }
            }
            Err("special") => {
                let name = if gesture.argument.is_empty() {
                    "special"
                } else {
                    &gesture.argument
                };
                self.desk.toggle_special(name);
            }
            Err(_) => {}
        }
        self.changed = true;
    }

    fn end_slide(&mut self, speed: f64, cancelled: bool) {
        let now = self.now();
        let glide = self.glide("workspacesIn");
        let enough = self.config.num("gestures.workspace_swipe_cancel_ratio");
        let fast = f64::from(
            self.config
                .int("gestures.workspace_swipe_min_speed_to_force"),
        );
        let held = self
            .screens
            .iter_mut()
            .find(|s| s.slide.as_ref().is_some_and(|s| s.held));
        let Some(slide) = held.and_then(|screen| screen.slide.as_mut()) else {
            return;
        };
        let far = slide.at.at(now) > enough || fast > 0. && speed.abs() > fast;
        if far && !cancelled {
            let to = slide.to.clone();
            self.desk.show(&to, reason::KEY);
        } else {
            slide.held = false;
            slide.at.go(0., now, glide);
        }
        self.changed = true;
    }

    // Touch

    fn touch_spot<E>(&self, event: &E, device: &Device) -> Spot
    where
        E: AbsolutePositionEvent<LibinputInputBackend>,
    {
        let name = device_name(device);
        let output = self
            .config
            .of_device(&name, "input.touchdevice.output")
            .text();
        let own = output.and_then(|output| self.desk.monitor(&output));
        let built_in = || {
            self.desk
                .monitors
                .iter()
                .find(|m| m.name.starts_with("eDP"))
        };
        let Some(monitor) = own.or_else(built_in).or(self.desk.monitors.first()) else {
            return Point::default();
        };
        let at = event.position_transformed((monitor.rect.w, monitor.rect.h).into());
        (
            at.x + f64::from(monitor.rect.x),
            at.y + f64::from(monitor.rect.y),
        )
            .into()
    }

    pub(crate) fn touch_down(&mut self, slot: smithay::backend::input::TouchSlot, at: Spot) {
        if self.config.bool("cursor.hide_on_touch") {
            self.pointer_hidden = true;
        }
        self.click(LEFT, at);
        self.drag = None;
        let focus = self.under(at).map(|u| (u.surface, u.origin));
        if let Some(touch) = self.seat.get_touch() {
            let event = DownEvent {
                slot,
                location: at,
                serial: SERIAL_COUNTER.next_serial(),
                time: time_of(self.now()),
            };
            touch.down(self, focus, &event);
        }
    }

    // Tablets with a pen

    fn tablet(&mut self, event: InputEvent<LibinputInputBackend>) {
        use smithay::backend::input::{
            ProximityState, TabletToolButtonEvent, TabletToolEvent, TabletToolProximityEvent,
            TabletToolTipEvent, TabletToolTipState,
        };
        use smithay::wayland::tablet_manager::{TabletDescriptor, TabletSeatTrait};
        let seat = self.seat.tablet_seat();
        let dh = self.dh.clone();
        match event {
            InputEvent::TabletToolProximity { event } => {
                let tablet = TabletDescriptor::from(&event.device());
                let tool = event.tool();
                seat.add_tablet::<State>(&dh, &tablet);
                let pen = seat.add_tool::<State>(self, &dh, &tool);
                if event.state() == ProximityState::Out {
                    pen.proximity_out(event.time_msec());
                    return;
                }
                let at = self.pen_spot(&event, &event.device());
                self.move_to(at);
                let under = self.under(at).map(|u| (u.surface, u.origin));
                if let (Some(under), Some(tablet)) = (under, seat.get_tablet(&tablet)) {
                    pen.proximity_in(at, under, &tablet, serial(), event.time_msec());
                }
            }
            InputEvent::TabletToolAxis { event } => {
                let tablet = seat.get_tablet(&TabletDescriptor::from(&event.device()));
                let at = self.pen_spot(&event, &event.device());
                self.move_to(at);
                let under = self.under(at).map(|u| (u.surface, u.origin));
                if let (Some(pen), Some(tablet)) = (seat.get_tool(&event.tool()), tablet) {
                    if event.pressure_has_changed() {
                        pen.pressure(event.pressure());
                    }
                    if event.distance_has_changed() {
                        pen.distance(event.distance());
                    }
                    if event.tilt_has_changed() {
                        pen.tilt(event.tilt());
                    }
                    if event.slider_has_changed() {
                        pen.slider_position(event.slider_position());
                    }
                    if event.rotation_has_changed() {
                        pen.rotation(event.rotation());
                    }
                    if event.wheel_has_changed() {
                        pen.wheel(event.wheel_delta(), event.wheel_delta_discrete());
                    }
                    pen.motion(at, under, &tablet, serial(), event.time_msec());
                }
            }
            InputEvent::TabletToolTip { event } => {
                let Some(pen) = seat.get_tool(&event.tool()) else {
                    return;
                };
                if TabletToolTipEvent::<LibinputInputBackend>::tip_state(&event)
                    == TabletToolTipState::Down
                {
                    let at = self.pointer.current_location();
                    if !self.click(LEFT, at) {
                        pen.tip_down(serial(), event.time_msec());
                    }
                } else {
                    self.end_drag();
                    pen.tip_up(event.time_msec());
                }
            }
            InputEvent::TabletToolButton { event } => {
                if let Some(pen) = seat.get_tool(&event.tool()) {
                    type Backend = LibinputInputBackend;
                    let button = TabletToolButtonEvent::<Backend>::button(&event);
                    let state = TabletToolButtonEvent::<Backend>::button_state(&event);
                    pen.button(button, state, serial(), event.time_msec());
                }
            }
            _ => {}
        }
    }

    fn pen_spot<E>(&self, event: &E, device: &Device) -> Spot
    where
        E: AbsolutePositionEvent<LibinputInputBackend>,
    {
        let output = self
            .config
            .of_device(&device_name(device), "input.tablet.output")
            .text();
        let rect = match output.as_deref() {
            Some("current") => self.desk.here().map(|m| m.rect),
            Some(name) if !name.is_empty() => self.desk.monitor(name).map(|m| m.rect),
            _ => {
                // All monitors together.
                let all = self.desk.monitors.iter().map(|m| m.rect);
                all.reduce(|a, b| {
                    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
                    let (right, bottom) = (a.right().max(b.right()), a.bottom().max(b.bottom()));
                    Rect::new(x, y, right - x, bottom - y)
                })
            }
        };
        let rect = rect.unwrap_or_default();
        let at = event.position_transformed((rect.w, rect.h).into());
        self.keep_on((at.x + f64::from(rect.x), at.y + f64::from(rect.y)).into())
    }
}

/// What the mouse is over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Owner {
    Lock,
    Layer(usize),
    Menu,
    Window(WinId),
}

pub(crate) struct Under {
    pub(crate) surface: WlSurface,
    /// Where its top left corner is on the desktop.
    pub(crate) origin: Spot,
    pub(crate) owner: Owner,
}

/// `Alt+Ctrl+F2` and the like, which show another terminal.
fn terminal(sym: Keysym) -> Option<i32> {
    let first = Keysym::XF86_Switch_VT_1.raw();
    let at = sym.raw().checked_sub(first)?;
    (at < 12).then_some(at as i32 + 1)
}

/// The capital of a letter, which a keyboard with Shift or caps lock has.
fn upper(sym: Keysym) -> Keysym {
    match sym.raw() {
        small @ 0x61..=0x7a => Keysym::new(small - 0x20),
        _ => sym,
    }
}

fn is_across(gesture: &Gesture, by: (f64, f64)) -> bool {
    match gesture.direction.as_str() {
        "horizontal" | "left" | "right" => true,
        "vertical" | "up" | "down" => false,
        _ => by.0.abs() >= by.1.abs(),
    }
}

fn corner(left: bool, top: bool) -> Edges {
    Edges {
        left,
        right: !left,
        top,
        bottom: !top,
    }
}

/// The sides of a window's frame that a point near them is at. Corners reach along both sides.
fn edges_at(frame: Rect, at: Spot) -> Edges {
    let reach = f64::from((frame.w.min(frame.h) / 4).clamp(4, 24));
    let edges = Edges {
        left: at.x < f64::from(frame.x) + reach,
        right: at.x > f64::from(frame.right()) - reach,
        top: at.y < f64::from(frame.y) + reach,
        bottom: at.y > f64::from(frame.bottom()) - reach,
    };
    // In the middle of a side only that side is near.
    let out = |edge: bool, by: f64| edge && by >= 0.;
    let (left, right) = (f64::from(frame.x) - at.x, at.x - f64::from(frame.right()));
    let (top, bottom) = (f64::from(frame.y) - at.y, at.y - f64::from(frame.bottom()));
    let any = [
        out(edges.left, left),
        out(edges.right, right),
        out(edges.top, top),
        out(edges.bottom, bottom),
    ];
    if any.contains(&true) || edges.any() {
        edges
    } else {
        Edges {
            bottom: true,
            ..Edges::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_resize_two_sides() {
        let frame = Rect::new(100, 100, 400, 300);
        let at = |x: f64, y: f64| edges_at(frame, (x, y).into());
        let names = |e: Edges| (e.left, e.right, e.top, e.bottom);
        assert_eq!(names(at(98., 98.)), (true, false, true, false));
        assert_eq!(names(at(98., 250.)), (true, false, false, false));
        assert_eq!(names(at(300., 402.)), (false, false, false, true));
        assert_eq!(names(at(502., 402.)), (false, true, false, true));
        assert_eq!(edge_icon(at(98., 98.)), CursorIcon::NwseResize);
        assert_eq!(edge_icon(at(502., 98.)), CursorIcon::NeswResize);
    }

    #[test]
    fn terminals_have_their_keys() {
        assert_eq!(terminal(Keysym::XF86_Switch_VT_3), Some(3));
        assert_eq!(terminal(Keysym::a), None);
        assert_eq!(upper(Keysym::q), Keysym::Q);
    }
}
