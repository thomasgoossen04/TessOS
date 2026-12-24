//! The outputs of a Wayland display: `wl_output` for the mode, name and description, and
//! `xdg_output` for where each lies in the desktop's logical pixels. `Outputs` follows them on a
//! display somebody else dispatches; `Monitors` is that on a connection of its own.

use std::ffi::{CStr, c_char, c_void};
use std::time::{Duration, Instant};

use super::wayland::{
    Described, Lib, WlInterface, add_listener, describe, dispatch, marshal, window_error,
};
use crate::error::Result;
use crate::window::{Monitor, MonitorEvent};

/// Versions bound: `wl_output` 4 and `zxdg_output_manager_v1` 3 name outputs.
const OUTPUT_VERSION: u32 = 4;
const MANAGER_VERSION: u32 = 3;

struct Interfaces {
    manager: Described,
    xdg_output: Described,
}

/// What the listeners of one output have heard.
#[derive(Default)]
struct Heard {
    name: String,
    description: String,
    geometry: (i32, i32),
    transform: i32,
    mode: (u32, u32),
    scale: u32,
    logical_position: Option<(i32, i32)>,
    logical_size: Option<(u32, u32)>,
    done: bool,
}

struct Output {
    global: u32,
    proxy: *mut c_void,
    xdg: *mut c_void,
    heard: Heard,
}

struct State {
    lib: *const Lib,
    manager: *mut c_void,
    manager_global: Option<(u32, u32)>,
    interfaces: Interfaces,
    registry_listener: [*const c_void; 2],
    output_listener: [*const c_void; 6],
    xdg_listener: [*const c_void; 5],
    #[expect(clippy::vec_box, reason = "listeners hold a pointer to each")]
    outputs: Vec<Box<Output>>,
    /// Outputs announced but not bound: binding waits for the manager.
    announced: Vec<(u32, u32)>,
    bound: bool,
}

pub(super) struct Outputs {
    /// Owned, and freed in `Drop`; the listeners write to it while the display is dispatched.
    state: *mut State,
    registry: *mut c_void,
    lib: *const Lib,
}

impl Outputs {
    /// Binds the outputs of `display` and waits until each has described itself. `lib` and
    /// `display` must outlive the returned value.
    pub(super) fn bind(lib: &Lib, display: *mut c_void) -> Result<Outputs> {
        let state = Box::into_raw(Box::new(State {
            lib,
            manager: std::ptr::null_mut(),
            manager_global: None,
            interfaces: interfaces(),
            registry_listener: [global as *const c_void, global_remove as *const c_void],
            output_listener: [
                geometry as *const c_void,
                mode as *const c_void,
                done as *const c_void,
                scale as *const c_void,
                name as *const c_void,
                description as *const c_void,
            ],
            xdg_listener: [
                logical_position as *const c_void,
                logical_size as *const c_void,
                xdg_done as *const c_void,
                xdg_name as *const c_void,
                xdg_description as *const c_void,
            ],
            outputs: Vec::new(),
            announced: Vec::new(),
            bound: false,
        }));
        // SAFETY: `get_registry` is request 1 of wl_display.
        let registry = unsafe { marshal(lib, display, 1, lib.registry, 1) };
        let outputs = Outputs {
            state,
            registry,
            lib,
        };
        // SAFETY: the state was just made and no callback runs yet.
        let listener = unsafe { (*state).registry_listener.as_ptr() };
        add_listener(lib, registry, listener.cast(), state);
        // SAFETY: the display is connected.
        if unsafe { (lib.roundtrip)(display) } < 0 {
            return Err(window_error("the Wayland connection broke"));
        }
        // SAFETY: no callback runs outside of a dispatch.
        let this = unsafe { &mut *state };
        if let Some((global, version)) = this.manager_global {
            let interface: *const WlInterface = &*this.interfaces.manager.interface;
            // SAFETY: a global the registry announced, with its interface.
            this.manager = unsafe { bind_global(lib, registry, global, interface, version) };
        }
        this.bound = true;
        for (global, version) in std::mem::take(&mut this.announced) {
            // SAFETY: the registry is this state's.
            unsafe { add_output(state, registry, global, version) };
        }
        // SAFETY: the display is connected.
        if unsafe { (lib.roundtrip)(display) } < 0 {
            return Err(window_error("the Wayland connection broke"));
        }
        Ok(outputs)
    }

    /// The outputs that have described themselves completely, with their global's name and their
    /// `wl_output`.
    pub(super) fn described(&self) -> Vec<(u32, *mut c_void, Monitor)> {
        // SAFETY: no callback runs outside of a dispatch.
        let state = unsafe { &*self.state };
        let manager = !state.manager.is_null();
        state
            .outputs
            .iter()
            .filter(|o| o.heard.done && (!manager || o.heard.logical_size.is_some()))
            .map(|o| (o.global, o.proxy, monitor(o.global, &o.heard)))
            .collect()
    }

    pub(super) fn monitors(&self) -> Vec<Monitor> {
        self.described().into_iter().map(|(_, _, m)| m).collect()
    }

    /// The `wl_output` of the monitor called `name`.
    pub(super) fn proxy(&self, name: &str) -> Option<*mut c_void> {
        // SAFETY: as in `monitors`.
        let state = unsafe { &*self.state };
        state
            .outputs
            .iter()
            .find(|o| monitor(o.global, &o.heard).name == name)
            .map(|o| o.proxy)
    }
}

impl Drop for Outputs {
    fn drop(&mut self) {
        // SAFETY: `lib` outlives this value and the state is dropped once, after its proxies,
        // so no listener can reach it.
        unsafe {
            let lib = &*self.lib;
            let mut state = Box::from_raw(self.state);
            for output in state.outputs.drain(..) {
                release(lib, &output);
            }
            if !state.manager.is_null() {
                (lib.marshal_flags)(
                    state.manager,
                    0,
                    std::ptr::null(),
                    lib.version(state.manager),
                    1,
                );
            }
            (lib.proxy_destroy)(self.registry);
        }
    }
}

fn interfaces() -> Interfaces {
    Interfaces {
        manager: describe(
            c"zxdg_output_manager_v1",
            3,
            &[(c"destroy", c""), (c"get_xdg_output", c"no")],
            &[],
        ),
        xdg_output: describe(
            c"zxdg_output_v1",
            3,
            &[(c"destroy", c"")],
            &[
                (c"logical_position", c"ii"),
                (c"logical_size", c"ii"),
                (c"done", c""),
                (c"name", c"2s"),
                (c"description", c"2s"),
            ],
        ),
    }
}

/// # Safety
///
/// `registry` announced `global` with `interface`.
unsafe fn bind_global(
    lib: &Lib,
    registry: *mut c_void,
    global: u32,
    interface: *const WlInterface,
    version: u32,
) -> *mut c_void {
    // SAFETY: `bind` is request 0 of wl_registry: name, interface name, version, new id.
    unsafe {
        (lib.marshal_flags)(
            registry,
            0,
            interface,
            version,
            0,
            global,
            (*interface).name,
            version,
            std::ptr::null::<c_void>(),
        )
    }
}

/// # Safety
///
/// `state` is live, `registry` is its registry and announced the `wl_output` `global`.
unsafe fn add_output(state: *mut State, registry: *mut c_void, global: u32, version: u32) {
    // SAFETY: the caller's state, used by one callback at a time.
    let state = unsafe { &mut *state };
    // SAFETY: the lib outlives the state.
    let lib = unsafe { &*state.lib };
    // SAFETY: an announced global with its interface.
    let proxy = unsafe { bind_global(lib, registry, global, lib.output, version) };
    let mut output = Box::new(Output {
        global,
        proxy,
        xdg: std::ptr::null_mut(),
        heard: Heard {
            scale: 1,
            ..Heard::default()
        },
    });
    let data: *mut Output = &mut *output;
    add_listener(lib, proxy, state.output_listener.as_ptr().cast(), data);
    if !state.manager.is_null() {
        // SAFETY: `get_xdg_output` is request 1 of the manager (new id, wl_output).
        output.xdg = unsafe {
            (lib.marshal_flags)(
                state.manager,
                1,
                &*state.interfaces.xdg_output.interface,
                lib.version(state.manager),
                0,
                std::ptr::null::<c_void>(),
                proxy,
            )
        };
        add_listener(lib, output.xdg, state.xdg_listener.as_ptr().cast(), data);
    }
    state.outputs.push(output);
}

/// # Safety
///
/// The output's proxies are live and not used again.
unsafe fn release(lib: &Lib, output: &Output) {
    // SAFETY: `destroy` is request 0 of zxdg_output_v1; `release` is request 0 of wl_output,
    // which came with version 3.
    unsafe {
        if !output.xdg.is_null() {
            (lib.marshal_flags)(output.xdg, 0, std::ptr::null(), lib.version(output.xdg), 1);
        }
        if lib.version(output.proxy) >= 3 {
            (lib.marshal_flags)(
                output.proxy,
                0,
                std::ptr::null(),
                lib.version(output.proxy),
                1,
            );
        } else {
            (lib.proxy_destroy)(output.proxy);
        }
    }
}

unsafe extern "C" fn global(
    data: *mut c_void,
    registry: *mut c_void,
    name: u32,
    interface: *const c_char,
    version: u32,
) {
    let state = data.cast::<State>();
    // SAFETY: `interface` is a C string.
    match unsafe { CStr::from_ptr(interface) }.to_bytes() {
        b"zxdg_output_manager_v1" => {
            // SAFETY: `data` is the live state.
            unsafe { (*state).manager_global = Some((name, version.min(MANAGER_VERSION))) };
        }
        b"wl_output" => {
            let version = version.min(OUTPUT_VERSION);
            // SAFETY: as above.
            if unsafe { (*state).bound } {
                // SAFETY: this registry announced the output.
                unsafe { add_output(state, registry, name, version) };
            } else {
                // SAFETY: as above.
                unsafe { (*state).announced.push((name, version)) };
            }
        }
        _ => {}
    }
}

unsafe extern "C" fn global_remove(data: *mut c_void, _: *mut c_void, name: u32) {
    // SAFETY: `data` is the live state.
    let state = unsafe { &mut *data.cast::<State>() };
    state.announced.retain(|(global, _)| *global != name);
    if let Some(index) = state.outputs.iter().position(|o| o.global == name) {
        let output = state.outputs.remove(index);
        // SAFETY: the lib outlives the state, and the output is gone from the list.
        unsafe { release(&*state.lib, &output) };
    }
}

/// # Safety
///
/// `data` is the `Output` a listener was added with.
unsafe fn heard<'a>(data: *mut c_void) -> &'a mut Heard {
    // SAFETY: the caller's contract; the box lives as long as its proxies.
    unsafe { &mut (*data.cast::<Output>()).heard }
}

/// # Safety
///
/// `text` is a C string.
unsafe fn owned(text: *const c_char) -> String {
    // SAFETY: the caller's contract.
    unsafe { CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned()
}

unsafe extern "C" fn geometry(
    data: *mut c_void,
    _: *mut c_void,
    x: i32,
    y: i32,
    _: i32,
    _: i32,
    _: i32,
    _: *const c_char,
    _: *const c_char,
    transform: i32,
) {
    // SAFETY: a listener of this output.
    let heard = unsafe { heard(data) };
    heard.geometry = (x, y);
    heard.transform = transform;
}

unsafe extern "C" fn mode(
    data: *mut c_void,
    _: *mut c_void,
    flags: u32,
    width: i32,
    height: i32,
    _: i32,
) {
    const CURRENT: u32 = 1;
    if flags & CURRENT != 0 {
        // SAFETY: a listener of this output.
        unsafe { heard(data) }.mode = (width.max(0) as u32, height.max(0) as u32);
    }
}

unsafe extern "C" fn done(data: *mut c_void, _: *mut c_void) {
    // SAFETY: a listener of this output.
    unsafe { heard(data) }.done = true;
}

unsafe extern "C" fn scale(data: *mut c_void, _: *mut c_void, factor: i32) {
    // SAFETY: a listener of this output.
    unsafe { heard(data) }.scale = factor.max(1) as u32;
}

unsafe extern "C" fn name(data: *mut c_void, _: *mut c_void, text: *const c_char) {
    // SAFETY: a listener of this output, with a C string.
    unsafe { heard(data).name = owned(text) };
}

unsafe extern "C" fn description(data: *mut c_void, _: *mut c_void, text: *const c_char) {
    // SAFETY: as in `name`.
    unsafe { heard(data).description = owned(text) };
}

unsafe extern "C" fn logical_position(data: *mut c_void, _: *mut c_void, x: i32, y: i32) {
    // SAFETY: a listener of this output.
    unsafe { heard(data) }.logical_position = Some((x, y));
}

unsafe extern "C" fn logical_size(data: *mut c_void, _: *mut c_void, width: i32, height: i32) {
    // SAFETY: a listener of this output.
    unsafe { heard(data) }.logical_size = Some((width.max(0) as u32, height.max(0) as u32));
}

unsafe extern "C" fn xdg_done(_: *mut c_void, _: *mut c_void) {}

/// `wl_output` names the output from version 4 on; this fills in below that.
unsafe extern "C" fn xdg_name(data: *mut c_void, _: *mut c_void, text: *const c_char) {
    // SAFETY: a listener of this output, with a C string.
    let heard = unsafe { heard(data) };
    if heard.name.is_empty() {
        // SAFETY: as above.
        heard.name = unsafe { owned(text) };
    }
}

unsafe extern "C" fn xdg_description(data: *mut c_void, _: *mut c_void, text: *const c_char) {
    // SAFETY: a listener of this output, with a C string.
    let heard = unsafe { heard(data) };
    if heard.description.is_empty() {
        // SAFETY: as above.
        heard.description = unsafe { owned(text) };
    }
}

fn monitor(global: u32, heard: &Heard) -> Monitor {
    // Odd transforms turn the output by a quarter.
    let pixel_size = if heard.transform % 2 == 1 {
        (heard.mode.1, heard.mode.0)
    } else {
        heard.mode
    };
    let size = heard.logical_size.unwrap_or((
        pixel_size.0 / heard.scale.max(1),
        pixel_size.1 / heard.scale.max(1),
    ));
    let scale = if size.0 > 0 {
        pixel_size.0 as f32 / size.0 as f32
    } else {
        1.0
    };
    Monitor {
        name: match heard.name.as_str() {
            "" => format!("output-{global}"),
            name => name.to_owned(),
        },
        description: heard.description.clone(),
        position: heard.logical_position.unwrap_or(heard.geometry),
        size,
        pixel_size,
        scale,
    }
}

/// What turns the list `old` into `new`, matching monitors by name.
fn changes(old: &[Monitor], new: &[Monitor], out: &mut Vec<MonitorEvent>) {
    for monitor in old {
        if !new.iter().any(|m| m.name == monitor.name) {
            out.push(MonitorEvent::Removed(monitor.clone()));
        }
    }
    for monitor in new {
        match old.iter().find(|m| m.name == monitor.name) {
            None => out.push(MonitorEvent::Added(monitor.clone())),
            Some(before) if before != monitor => {
                out.push(MonitorEvent::Changed(monitor.clone()));
            }
            Some(_) => {}
        }
    }
}

pub(crate) struct Monitors {
    /// Declared before the connection's parts, which its drop uses.
    outputs: Option<Outputs>,
    list: Vec<Monitor>,
    display: *mut c_void,
    lib: Box<Lib>,
}

// SAFETY: the connection and its proxies are only used through `&mut self` and `Drop`, so from one
// thread at a time.
unsafe impl Send for Monitors {}
// SAFETY: `&Monitors` only reaches `list`.
unsafe impl Sync for Monitors {}

impl Monitors {
    pub(crate) fn open() -> Result<Monitors> {
        let lib = Box::new(Lib::load()?);
        // SAFETY: a null name connects to `$WAYLAND_DISPLAY`.
        let display = unsafe { (lib.connect)(std::ptr::null()) };
        if display.is_null() {
            return Err(window_error("no Wayland compositor is running"));
        }
        let mut monitors = Monitors {
            outputs: None,
            list: Vec::new(),
            display,
            lib,
        };
        let outputs = Outputs::bind(&monitors.lib, display)?;
        monitors.list = outputs.monitors();
        monitors.outputs = Some(outputs);
        Ok(monitors)
    }

    pub(crate) fn list(&self) -> &[Monitor] {
        &self.list
    }

    pub(crate) fn wait_events(
        &mut self,
        out: &mut Vec<MonitorEvent>,
        timeout: Duration,
    ) -> Result<()> {
        let deadline = Instant::now().checked_add(timeout);
        loop {
            let left = deadline.map_or(timeout, |d| d.saturating_duration_since(Instant::now()));
            dispatch(&self.lib, self.display, left)?;
            let new = self
                .outputs
                .as_ref()
                .map_or_else(Vec::new, Outputs::monitors);
            let before = out.len();
            changes(&self.list, &new, out);
            self.list = new;
            if out.len() > before || left.is_zero() {
                return Ok(());
            }
        }
    }
}

impl Drop for Monitors {
    fn drop(&mut self) {
        self.outputs = None;
        // SAFETY: the proxies are destroyed, and the display is disconnected once.
        unsafe { (self.lib.disconnect)(self.display) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard() -> Heard {
        Heard {
            name: "DP-1".into(),
            mode: (3840, 2160),
            scale: 2,
            ..Heard::default()
        }
    }

    #[test]
    fn a_fractional_scale_comes_from_the_logical_size() {
        let mut h = heard();
        h.logical_size = Some((2560, 1440));
        let m = monitor(1, &h);
        assert_eq!((m.size, m.scale), ((2560, 1440), 1.5));
    }

    #[test]
    fn a_rotated_monitor_swaps_its_pixel_size() {
        let mut h = heard();
        h.transform = 1;
        let m = monitor(1, &h);
        assert_eq!((m.pixel_size, m.size), ((2160, 3840), (1080, 1920)));
    }

    #[test]
    fn changes_name_what_came_went_and_moved() {
        let at = |name: &str, x| Monitor {
            name: name.into(),
            position: (x, 0),
            ..Monitor::default()
        };
        let mut out = Vec::new();
        changes(
            &[at("a", 0), at("b", 1)],
            &[at("b", 0), at("c", 1)],
            &mut out,
        );
        assert_eq!(
            out,
            [
                MonitorEvent::Removed(at("a", 0)),
                MonitorEvent::Changed(at("b", 0)),
                MonitorEvent::Added(at("c", 1)),
            ]
        );
    }
}
