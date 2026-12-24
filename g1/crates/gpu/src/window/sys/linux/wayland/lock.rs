//! `ext_session_lock_v1`: a locked session with a lock surface on every output, all on one
//! connection. One `Inner` takes the seat's input and notes which surface each event is for; each
//! surface has its own for its size and scale. Disconnecting without `unlock_and_destroy` leaves
//! the session locked, so nothing here sends it except `Lock::unlock`.

use std::ffi::c_void;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{
    Described, Inner, Interfaces, Lib, SCALE_UNIT, WlInterface, add_listener, describe, dispatch,
    input_listeners, interfaces, marshal, pixel_size, preferred_scale, registry_global,
    registry_remove, window_error,
};
use crate::error::Result;
use crate::window::sys::linux::Window as LinuxWindow;
use crate::window::sys::linux::monitors::Outputs;
use crate::window::{Event, LockEvent, LockId, Monitor, NativeHandle, NativeWindow};

/// How long the compositor gets to answer a request that has to be answered.
const PATIENCE: Duration = Duration::from_secs(10);

struct LockInterfaces {
    manager: Described,
    lock: Described,
    surface: Described,
}

fn lock_interfaces() -> LockInterfaces {
    LockInterfaces {
        manager: describe(
            c"ext_session_lock_manager_v1",
            1,
            &[(c"destroy", c""), (c"lock", c"n")],
            &[],
        ),
        lock: describe(
            c"ext_session_lock_v1",
            1,
            &[
                (c"destroy", c""),
                (c"get_lock_surface", c"noo"),
                (c"unlock_and_destroy", c""),
            ],
            &[(c"locked", c""), (c"finished", c"")],
        ),
        surface: describe(
            c"ext_session_lock_surface_v1",
            1,
            &[(c"destroy", c""), (c"ack_configure", c"u")],
            &[(c"configure", c"uuu")],
        ),
    }
}

/// What the lock object has said.
#[derive(Default)]
struct Status {
    locked: bool,
    finished: bool,
}

/// The connection, kept alive by the lock and by every surface made on it.
struct Shared {
    /// Declared first: its drop uses the connection.
    outputs: Option<Outputs>,
    display: *mut c_void,
    compositor: *mut c_void,
    viewporter: *mut c_void,
    scale_manager: *mut c_void,
    interfaces: Box<Interfaces>,
    lock_interfaces: LockInterfaces,
    /// Owned; holds the seat's state.
    seat: *mut Inner,
    status: *mut Status,
    listeners: Vec<Box<[*const c_void]>>,
    surface_listener: [*const c_void; 1],
    scale_listener: [*const c_void; 1],
    lib: Box<Lib>,
}

// SAFETY: the proxies and the states behind the raw pointers are used through the `Lock` that owns
// the connection, from one thread at a time; surfaces elsewhere only hand `display` and their
// `wl_surface` to graphics APIs, which libwayland allows from any thread.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Sync for Shared {}

impl Drop for Shared {
    fn drop(&mut self) {
        self.outputs = None;
        // SAFETY: every surface held this value, so none is left; the states are freed once, and
        // disconnecting discards the remaining proxies.
        unsafe {
            (self.lib.disconnect)(self.display);
            if !self.seat.is_null() {
                drop(Box::from_raw(self.seat));
            }
            if !self.status.is_null() {
                drop(Box::from_raw(self.status));
            }
        }
    }
}

pub(crate) struct Surface {
    wl_surface: *mut c_void,
    lock_surface: *mut c_void,
    viewport: *mut c_void,
    fractional_scale: *mut c_void,
    /// Owned: this surface's size, scale and resize events.
    inner: *mut Inner,
    shared: Arc<Shared>,
}

// SAFETY: as for `Shared`.
unsafe impl Send for Surface {}
// SAFETY: as above.
unsafe impl Sync for Surface {}

impl Surface {
    fn inner(&self) -> &Inner {
        // SAFETY: listeners write only during a dispatch, which takes the `Lock` mutably.
        unsafe { &*self.inner }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        pixel_size(self.inner().size, self.inner().scale)
    }

    pub(crate) fn scale(&self) -> f32 {
        self.inner().scale as f32 / SCALE_UNIT as f32
    }

    pub(crate) fn native_window(self: &Arc<Surface>) -> NativeWindow {
        NativeWindow {
            handle: NativeHandle::Wayland {
                display: self.shared.display,
                surface: self.wl_surface,
            },
            size: self.size(),
            // A lock screen hides what is behind it.
            transparent: false,
            keep_alive: self.clone(),
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        let lib = &self.shared.lib;
        // SAFETY: this value's proxies, destroyed once, the role before its surface.
        unsafe {
            for (proxy, opcode) in [
                (self.fractional_scale, 0),
                (self.viewport, 0),
                (self.lock_surface, 0),
                (self.wl_surface, 0),
            ] {
                if !proxy.is_null() {
                    (lib.marshal_flags)(proxy, opcode, std::ptr::null(), lib.version(proxy), 1);
                }
            }
            (lib.flush)(self.shared.display);
            drop(Box::from_raw(self.inner));
        }
    }
}

struct Entry {
    id: LockId,
    global: u32,
    monitor: Monitor,
    window: crate::window::Window,
    surface: Arc<Surface>,
    opened: bool,
}

pub(crate) struct Lock {
    entries: Vec<Entry>,
    lock: *mut c_void,
    next_id: u32,
    pointer: *mut c_void,
    keyboard: *mut c_void,
    told_locked: bool,
    told_finished: bool,
    shared: Arc<Shared>,
}

// SAFETY: as for `Shared`; the focus pointers are only compared.
unsafe impl Send for Lock {}
// SAFETY: as above.
unsafe impl Sync for Lock {}

unsafe extern "C" fn locked(data: *mut c_void, _: *mut c_void) {
    // SAFETY: `data` is the connection's `Status`.
    unsafe { (*data.cast::<Status>()).locked = true };
}

unsafe extern "C" fn finished(data: *mut c_void, _: *mut c_void) {
    // SAFETY: as above.
    unsafe { (*data.cast::<Status>()).finished = true };
}

unsafe extern "C" fn configure(
    data: *mut c_void,
    lock_surface: *mut c_void,
    serial: u32,
    width: u32,
    height: u32,
) {
    // SAFETY: `data` is the surface's `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    // SAFETY: the lib outlives the connection.
    let lib = unsafe { &*inner.lib };
    // SAFETY: `ack_configure` is request 1 with one uint argument.
    unsafe {
        (lib.marshal_flags)(
            lock_surface,
            1,
            std::ptr::null(),
            lib.version(lock_surface),
            0,
            serial,
        );
    }
    if (width, height) != inner.size {
        inner.size = (width, height);
        inner.resized();
    }
    inner.configured = true;
}

/// Connects and binds what a lock needs, without locking.
fn connect() -> Result<(Shared, *mut c_void)> {
    let lib = Box::new(Lib::load()?);
    // SAFETY: a null name connects to `$WAYLAND_DISPLAY`.
    let display = unsafe { (lib.connect)(std::ptr::null()) };
    if display.is_null() {
        return Err(window_error("no Wayland compositor is running"));
    }
    let mut shared = Shared {
        outputs: None,
        display,
        compositor: std::ptr::null_mut(),
        viewporter: std::ptr::null_mut(),
        scale_manager: std::ptr::null_mut(),
        interfaces: Box::new(interfaces()),
        lock_interfaces: lock_interfaces(),
        seat: std::ptr::null_mut(),
        status: Box::into_raw(Box::default()),
        listeners: Vec::new(),
        surface_listener: [configure as *const c_void],
        scale_listener: [preferred_scale as *const c_void],
        lib,
    };
    let seat = Box::into_raw(Box::new(Inner::new(
        &shared.lib,
        &shared.interfaces,
        (0, 0),
        false,
    )));
    shared.seat = seat;
    let mut listeners: Vec<Box<[*const c_void]>> = Vec::new();
    let mut keep = |entries: Vec<*const c_void>| -> *const c_void {
        let boxed = entries.into_boxed_slice();
        let pointer = boxed.as_ptr().cast();
        listeners.push(boxed);
        pointer
    };
    let registry_listener = keep(vec![
        registry_global as *const c_void,
        registry_remove as *const c_void,
    ]);
    // SAFETY: just made, and no callback runs yet.
    let seat_listener = input_listeners(unsafe { &mut *seat }, &mut keep);
    shared.listeners = listeners;
    let lib = &shared.lib;
    // SAFETY: `get_registry` is request 1 of wl_display.
    let registry = unsafe { marshal(lib, display, 1, lib.registry, 1) };
    add_listener(lib, registry, registry_listener, seat);
    // SAFETY: the display is connected.
    unsafe { (lib.roundtrip)(display) };
    // SAFETY: the roundtrip's callbacks have returned.
    let inner = unsafe { &mut *seat };
    inner.registry = registry;
    let (Some(compositor), Some(manager)) = (inner.compositor, inner.lock_manager) else {
        return Err(window_error(
            "the compositor lacks ext_session_lock_manager_v1",
        ));
    };
    let bind = |(name, version): (u32, u32), interface: *const WlInterface| -> *mut c_void {
        // SAFETY: `bind` is request 0 of wl_registry: name, interface name, version, new id.
        unsafe {
            (lib.marshal_flags)(
                registry,
                0,
                interface,
                version,
                0,
                name,
                (*interface).name,
                version,
                std::ptr::null::<c_void>(),
            )
        }
    };
    shared.compositor = bind(compositor, lib.compositor);
    if let Some(global) = inner.seat {
        inner.seat_proxy = bind(global, lib.seat);
        add_listener(lib, inner.seat_proxy, seat_listener, seat);
    }
    let interfaces = &shared.interfaces;
    if let (Some(viewporter), Some(scale)) = (inner.viewporter, inner.scale_manager) {
        shared.viewporter = bind(viewporter, &*interfaces.viewporter.interface);
        shared.scale_manager = bind(scale, &*interfaces.scale_manager.interface);
    }
    let manager = bind(manager, &*shared.lock_interfaces.manager.interface);
    shared.outputs = Some(Outputs::bind(&shared.lib, display)?);
    Ok((shared, manager))
}

impl Lock {
    pub(crate) fn open() -> Result<Lock> {
        let (mut shared, manager) = connect()?;
        let lib = &shared.lib;
        // SAFETY: `lock` is request 1 of the manager (new id).
        let lock = unsafe { marshal(lib, manager, 1, &*shared.lock_interfaces.lock.interface, 1) };
        let listener = Box::new([locked as *const c_void, finished as *const c_void]);
        add_listener(lib, lock, listener.as_ptr().cast(), shared.status);
        shared.listeners.push(listener);
        let mut this = Lock {
            entries: Vec::new(),
            lock,
            next_id: 0,
            pointer: std::ptr::null_mut(),
            keyboard: std::ptr::null_mut(),
            told_locked: false,
            told_finished: false,
            shared: Arc::new(shared),
        };
        // The compositor wants a surface per output right away, and may hold `locked` back until
        // they have content.
        this.follow_outputs(&mut Vec::new());
        // SAFETY: the display is connected.
        unsafe { (this.shared.lib.roundtrip)(this.shared.display) };
        if this.status().finished && !this.status().locked {
            return Err(window_error(
                "the compositor refused to lock the session; another lock may hold it",
            ));
        }
        Ok(this)
    }

    fn status(&self) -> &Status {
        // SAFETY: written only during a dispatch, which takes `self` mutably.
        unsafe { &*self.shared.status }
    }

    pub(crate) fn window(&self, id: LockId) -> Option<&crate::window::Window> {
        self.entries.iter().find(|e| e.id == id).map(|e| &e.window)
    }

    pub(crate) fn monitor(&self, id: LockId) -> Option<&Monitor> {
        self.entries.iter().find(|e| e.id == id).map(|e| &e.monitor)
    }

    /// Drops the surfaces of outputs that left and makes them for outputs that came.
    fn follow_outputs(&mut self, out: &mut Vec<LockEvent>) {
        let outputs = self
            .shared
            .outputs
            .as_ref()
            .map_or_else(Vec::new, Outputs::described);
        self.entries.retain(|entry| {
            let stays = outputs.iter().any(|(global, ..)| *global == entry.global);
            if !stays && entry.opened {
                out.push(LockEvent::Closed(entry.id));
            }
            stays
        });
        for (global, output, monitor) in outputs {
            if let Some(entry) = self.entries.iter_mut().find(|e| e.global == global) {
                entry.monitor = monitor;
                continue;
            }
            let surface = Arc::new(self.surface(output));
            self.next_id += 1;
            self.entries.push(Entry {
                id: LockId(self.next_id),
                global,
                monitor,
                window: crate::window::Window {
                    sys: LinuxWindow::lock(surface.clone()),
                },
                surface,
                opened: false,
            });
        }
    }

    fn surface(&self, output: *mut c_void) -> Surface {
        let shared = &self.shared;
        let lib = &shared.lib;
        let mut inner = Box::new(Inner::new(lib, &shared.interfaces, (0, 0), false));
        // SAFETY: `create_surface` is request 0 of wl_compositor; `get_lock_surface` is request 1
        // of the lock (new id, wl_surface, wl_output), and the output has no surface yet.
        let (wl_surface, lock_surface) = unsafe {
            let wl_surface = marshal(
                lib,
                shared.compositor,
                0,
                lib.surface,
                lib.version(shared.compositor),
            );
            let lock_surface = (lib.marshal_flags)(
                self.lock,
                1,
                &*shared.lock_interfaces.surface.interface,
                1,
                0,
                std::ptr::null::<c_void>(),
                wl_surface,
                output,
            );
            (wl_surface, lock_surface)
        };
        let mut viewport = std::ptr::null_mut();
        let mut fractional_scale = std::ptr::null_mut();
        if !shared.viewporter.is_null() {
            // SAFETY: `get_viewport` and `get_fractional_scale` are request 1 of their managers
            // (new id, wl_surface).
            unsafe {
                viewport = (lib.marshal_flags)(
                    shared.viewporter,
                    1,
                    &*shared.interfaces.viewport.interface,
                    1,
                    0,
                    std::ptr::null::<c_void>(),
                    wl_surface,
                );
                fractional_scale = (lib.marshal_flags)(
                    shared.scale_manager,
                    1,
                    &*shared.interfaces.fractional_scale.interface,
                    1,
                    0,
                    std::ptr::null::<c_void>(),
                    wl_surface,
                );
            }
            inner.viewport = viewport;
        }
        let inner = Box::into_raw(inner);
        add_listener(
            lib,
            lock_surface,
            shared.surface_listener.as_ptr().cast(),
            inner,
        );
        if !fractional_scale.is_null() {
            add_listener(
                lib,
                fractional_scale,
                shared.scale_listener.as_ptr().cast(),
                inner,
            );
        }
        Surface {
            wl_surface,
            lock_surface,
            viewport,
            fractional_scale,
            inner,
            shared: shared.clone(),
        }
    }

    pub(crate) fn wait_events(
        &mut self,
        out: &mut Vec<LockEvent>,
        timeout: Duration,
    ) -> Result<()> {
        let before = out.len();
        let deadline = Instant::now().checked_add(timeout);
        self.collect(out);
        loop {
            let now = Instant::now();
            let mut left = if out.len() > before {
                Duration::ZERO
            } else {
                deadline.map_or(timeout, |d| d.saturating_duration_since(now))
            };
            // SAFETY: no callback runs outside of a dispatch.
            if let Some(repeat) = unsafe { (*self.shared.seat).until_next_repeat(now) } {
                left = left.min(repeat);
            }
            dispatch(&self.shared.lib, self.shared.display, left)?;
            // SAFETY: as above.
            unsafe { (*self.shared.seat).repeat_held_keys(Instant::now()) };
            self.collect(out);
            if out.len() > before || deadline.is_some_and(|d| d <= Instant::now()) {
                return Ok(());
            }
        }
    }

    /// Turns what the listeners noted into events.
    fn collect(&mut self, out: &mut Vec<LockEvent>) {
        self.follow_outputs(out);
        if self.status().locked && !self.told_locked {
            self.told_locked = true;
            out.push(LockEvent::Locked);
        }
        for entry in &mut self.entries {
            // SAFETY: no callback runs outside of a dispatch.
            let inner = unsafe { &mut *entry.surface.inner };
            if !inner.configured {
                continue;
            }
            if !entry.opened {
                entry.opened = true;
                inner.events.clear();
                out.push(LockEvent::Opened(entry.id));
            }
            out.extend(
                inner
                    .events
                    .drain(..)
                    .map(|event| LockEvent::Surface(entry.id, event)),
            );
        }
        self.route_input(out);
        if self.status().finished && !self.told_finished {
            self.told_finished = true;
            out.push(LockEvent::Finished);
        }
    }

    fn route_input(&mut self, out: &mut Vec<LockEvent>) {
        // SAFETY: no callback runs outside of a dispatch.
        let seat = unsafe { &mut *self.shared.seat };
        let mut changes = seat.focus_changes.drain(..).peekable();
        for (index, mut event) in seat.events.drain(..).enumerate() {
            while let Some(change) = changes.next_if(|c| c.at <= index) {
                if change.keyboard {
                    self.keyboard = change.surface;
                } else {
                    self.pointer = change.surface;
                }
            }
            let pointer = matches!(
                event,
                Event::MouseMoved { .. }
                    | Event::MouseDown(_)
                    | Event::MouseUp(_)
                    | Event::Scroll { .. }
            );
            let focus = if pointer { self.pointer } else { self.keyboard };
            let Some(entry) = self
                .entries
                .iter()
                .find(|e| e.opened && e.surface.wl_surface == focus)
            else {
                continue;
            };
            // The seat's state counts in logical pixels.
            if let Event::MouseMoved { x, y } = &mut event {
                let scale = f64::from(entry.surface.scale());
                *x *= scale;
                *y *= scale;
            }
            out.push(LockEvent::Surface(entry.id, event));
        }
        for change in changes {
            if change.keyboard {
                self.keyboard = change.surface;
            } else {
                self.pointer = change.surface;
            }
        }
    }

    pub(crate) fn unlock(mut self) -> Result<()> {
        // `unlock_and_destroy` before `locked` is a protocol error.
        let deadline = Instant::now() + PATIENCE;
        while !self.status().locked && !self.status().finished {
            if Instant::now() >= deadline {
                return Err(window_error("the compositor never confirmed the lock"));
            }
            let mut ignored = Vec::new();
            self.wait_events(&mut ignored, Duration::from_millis(50))?;
        }
        let lib = &self.shared.lib;
        // `unlock_and_destroy` is request 2 and `destroy` request 0.
        let opcode = if self.status().locked { 2 } else { 0 };
        // SAFETY: the lock object is destroyed once, as `self` is consumed. The roundtrip makes
        // sure the compositor has the request before the connection can close.
        unsafe {
            (lib.marshal_flags)(self.lock, opcode, std::ptr::null(), 1, 1);
            if (lib.roundtrip)(self.shared.display) < 0 {
                return Err(window_error("the Wayland connection broke while unlocking"));
            }
        }
        Ok(())
    }
}
