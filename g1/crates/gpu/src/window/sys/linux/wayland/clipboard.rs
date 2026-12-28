//! The clipboard of a Wayland window: its seat's `wl_data_device`. Setting text makes a data
//! source that answers each paste through a pipe; reading asks the selection's offer for one.
//! A drag of files is another data source, started with the serial of the press that began it.

use std::ffi::{CStr, c_char, c_void};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

use super::super::wait_ready;
use super::{Inner, Lib, add_listener, marshal};

const TEXT_TYPES: [&CStr; 3] = [c"text/plain;charset=utf-8", c"UTF8_STRING", c"text/plain"];
const URI_LIST: &CStr = c"text/uri-list";
const READ_TIMEOUT: Duration = Duration::from_secs(2);
const O_CLOEXEC: i32 = 0o2000000;

unsafe extern "C" {
    fn pipe2(fds: *mut i32, flags: i32) -> i32;
}

#[derive(Default)]
struct Offer {
    proxy: usize,
    /// The index in `TEXT_TYPES` of the best type offered.
    text: Option<usize>,
}

pub(super) struct Clipboard {
    pub(super) manager: Option<(u32, u32)>,
    device: *mut c_void,
    manager_proxy: *mut c_void,
    /// Our data source while we own the selection.
    source: *mut c_void,
    content: String,
    /// Our data source while a drag of files from this window is going on, and what it offers.
    drag: *mut c_void,
    drag_content: String,
    offers: Vec<Offer>,
    selection: Option<Offer>,
    /// The serial of the latest key or button press, which `set_selection` needs.
    pub(super) serial: u32,
    device_listener: *const c_void,
    offer_listener: *const c_void,
    source_listener: *const c_void,
}

impl Default for Clipboard {
    fn default() -> Clipboard {
        Clipboard {
            manager: None,
            device: std::ptr::null_mut(),
            manager_proxy: std::ptr::null_mut(),
            source: std::ptr::null_mut(),
            content: String::new(),
            drag: std::ptr::null_mut(),
            drag_content: String::new(),
            offers: Vec::new(),
            selection: None,
            serial: 0,
            device_listener: std::ptr::null(),
            offer_listener: std::ptr::null(),
            source_listener: std::ptr::null(),
        }
    }
}

pub(super) fn listeners(
    clipboard: &mut Clipboard,
    keep: &mut impl FnMut(Vec<*const c_void>) -> *const c_void,
) {
    clipboard.device_listener = keep(vec![
        data_offer as *const c_void,
        enter as *const c_void,
        ignore as *const c_void,
        motion as *const c_void,
        ignore as *const c_void,
        selection as *const c_void,
    ]);
    clipboard.offer_listener = keep(vec![
        offer_type as *const c_void,
        offer_action as *const c_void,
        offer_action as *const c_void,
    ]);
    clipboard.source_listener = keep(vec![
        source_target as *const c_void,
        source_send as *const c_void,
        source_cancelled as *const c_void,
        ignore as *const c_void,
        source_finished as *const c_void,
        source_action as *const c_void,
    ]);
}

/// Binds the data device of `seat`; without the manager global the clipboard stays empty.
pub(super) fn attach(inner: &mut Inner, manager: *mut c_void, seat: *mut c_void) {
    // SAFETY: the lib outlives the connection.
    let lib = unsafe { &*inner.lib };
    let data: *mut Inner = inner;
    // SAFETY: `get_data_device` is request 1 of the manager: new id, seat.
    let device = unsafe {
        (lib.marshal_flags)(
            manager,
            1,
            lib.data_device,
            lib.version(manager),
            0,
            std::ptr::null::<c_void>(),
            seat,
        )
    };
    // SAFETY: `data` is valid, and nothing else borrows the clipboard here.
    let clipboard = unsafe { &mut (*data).clipboard };
    clipboard.manager_proxy = manager;
    clipboard.device = device;
    add_listener(lib, device, clipboard.device_listener, data);
}

/// # Safety
/// `proxy` is a live proxy that is not used again and `request` its destructor.
unsafe fn destroy(lib: &Lib, proxy: *mut c_void, request: u32) {
    // SAFETY: the caller vouches for the request.
    unsafe {
        (lib.marshal_flags)(proxy, request, std::ptr::null(), lib.version(proxy), 1);
    }
}

pub(super) fn set(inner: &mut Inner, text: &str) {
    // SAFETY: the lib outlives the connection.
    let lib = unsafe { &*inner.lib };
    let data: *mut Inner = inner;
    // SAFETY: `data` is valid, and no callback runs while this is borrowed.
    let clipboard = unsafe { &mut (*data).clipboard };
    clipboard.content = text.to_owned();
    if clipboard.device.is_null() {
        return;
    }
    let manager = clipboard.manager_proxy;
    // SAFETY: `create_data_source` is request 0 of the manager, `offer` request 0 of the source
    // and `set_selection` request 1 of the device (source, serial).
    unsafe {
        let source = marshal(lib, manager, 0, lib.data_source, lib.version(manager));
        add_listener(lib, source, clipboard.source_listener, data);
        for mime in TEXT_TYPES {
            (lib.marshal_flags)(
                source,
                0,
                std::ptr::null(),
                lib.version(source),
                0,
                mime.as_ptr(),
            );
        }
        (lib.marshal_flags)(
            clipboard.device,
            1,
            std::ptr::null(),
            lib.version(clipboard.device),
            0,
            source,
            clipboard.serial,
        );
        if !clipboard.source.is_null() {
            destroy(lib, clipboard.source, 1);
        }
        clipboard.source = source;
    }
}

/// Starts a drag of `uri_list` (a `text/uri-list`) from `surface`, which the compositor carries on
/// to whatever window the pointer is released over. Needs the button press that began it.
pub(super) fn start_drag(inner: &mut Inner, surface: *mut c_void, uri_list: &str) {
    // SAFETY: the lib outlives the connection.
    let lib = unsafe { &*inner.lib };
    let data: *mut Inner = inner;
    // SAFETY: `data` is valid, and no callback runs while this is borrowed.
    let clipboard = unsafe { &mut (*data).clipboard };
    if clipboard.device.is_null() || !clipboard.drag.is_null() {
        return;
    }
    clipboard.drag_content = uri_list.to_owned();
    let manager = clipboard.manager_proxy;
    // SAFETY: `create_data_source` is request 0 of the manager, `offer` request 0 and
    // `set_actions` request 2 (version 3) of the source, and `start_drag` request 0 of the device
    // (source, origin surface, icon, serial).
    unsafe {
        let source = marshal(lib, manager, 0, lib.data_source, lib.version(manager));
        add_listener(lib, source, clipboard.source_listener, data);
        (lib.marshal_flags)(
            source,
            0,
            std::ptr::null(),
            lib.version(source),
            0,
            URI_LIST.as_ptr(),
        );
        if lib.version(source) >= 3 {
            (lib.marshal_flags)(
                source,
                2,
                std::ptr::null(),
                lib.version(source),
                0,
                1u32 | 2,
            );
        }
        (lib.marshal_flags)(
            clipboard.device,
            0,
            std::ptr::null(),
            lib.version(clipboard.device),
            0,
            source,
            surface,
            std::ptr::null::<c_void>(),
            clipboard.serial,
        );
        clipboard.drag = source;
    }
}

pub(super) fn get(inner: &mut Inner, display: *mut c_void) -> Option<String> {
    let clipboard = &inner.clipboard;
    // Reading our own offer would wait for events this thread is not dispatching.
    if !clipboard.source.is_null() {
        return Some(clipboard.content.clone());
    }
    let offer = clipboard.selection.as_ref()?;
    let mime = TEXT_TYPES[offer.text?];
    // SAFETY: the lib outlives the connection.
    let lib = unsafe { &*inner.lib };
    let mut fds = [0; 2];
    // SAFETY: `fds` holds the two descriptors.
    if unsafe { pipe2(fds.as_mut_ptr(), O_CLOEXEC) } != 0 {
        return None;
    }
    // SAFETY: `pipe2` returned two fresh owned descriptors.
    let (read, write) = unsafe { (File::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    let proxy = offer.proxy as *mut c_void;
    // SAFETY: `receive` is request 1 of the offer: mime type, descriptor.
    unsafe {
        (lib.marshal_flags)(
            proxy,
            1,
            std::ptr::null(),
            lib.version(proxy),
            0,
            mime.as_ptr(),
            write.as_raw_fd(),
        );
        (lib.flush)(display);
    }
    drop(write);
    read_all(read)
}

fn read_all(mut pipe: File) -> Option<String> {
    let deadline = Instant::now() + READ_TIMEOUT;
    let mut bytes = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        if !wait_ready(
            pipe.as_raw_fd(),
            deadline.saturating_duration_since(Instant::now()),
        ) {
            return None;
        }
        match pipe.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => bytes.extend_from_slice(&chunk[..n]),
            Err(_) => return None,
        }
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

pub(super) fn drop_proxies(inner: &mut Inner) {
    // SAFETY: the lib outlives the connection.
    let lib = unsafe { &*inner.lib };
    let clipboard = &mut inner.clipboard;
    let offers = clipboard.offers.drain(..).chain(clipboard.selection.take());
    for proxy in offers.map(|o| o.proxy as *mut c_void).chain(
        [
            clipboard.source,
            clipboard.drag,
            clipboard.device,
            clipboard.manager_proxy,
        ]
        .into_iter()
        .filter(|p| !p.is_null()),
    ) {
        // SAFETY: each proxy is live and not used again.
        unsafe { (lib.proxy_destroy)(proxy) };
    }
}

unsafe extern "C" fn data_offer(data: *mut c_void, _: *mut c_void, offer: *mut c_void) {
    // SAFETY: `data` is our `Inner`; the lib outlives the connection.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    let lib = unsafe { &*inner.lib };
    inner.clipboard.offers.push(Offer {
        proxy: offer as usize,
        text: None,
    });
    let listener = inner.clipboard.offer_listener;
    add_listener(lib, offer, listener, data.cast::<Inner>());
}

unsafe extern "C" fn offer_type(data: *mut c_void, offer: *mut c_void, mime: *const c_char) {
    // SAFETY: `data` is our `Inner` and `mime` a C string.
    let (inner, mime) = unsafe { (&mut *data.cast::<Inner>(), CStr::from_ptr(mime)) };
    let Some(index) = TEXT_TYPES.iter().position(|&t| t == mime) else {
        return;
    };
    let offers = &mut inner.clipboard.offers;
    if let Some(found) = offers.iter_mut().find(|o| o.proxy == offer as usize) {
        found.text = Some(found.text.map_or(index, |old| old.min(index)));
    }
}

fn take(offers: &mut Vec<Offer>, offer: *mut c_void) -> Option<Offer> {
    let at = offers.iter().position(|o| o.proxy == offer as usize)?;
    Some(offers.swap_remove(at))
}

unsafe extern "C" fn selection(data: *mut c_void, _: *mut c_void, offer: *mut c_void) {
    // SAFETY: `data` is our `Inner`; the lib outlives the connection.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    let lib = unsafe { &*inner.lib };
    let next = take(&mut inner.clipboard.offers, offer);
    if let Some(old) = std::mem::replace(&mut inner.clipboard.selection, next) {
        // SAFETY: `destroy` is request 2 of wl_data_offer.
        unsafe { destroy(lib, old.proxy as *mut c_void, 2) };
    }
}

/// Drags are not accepted: their offers are released.
unsafe extern "C" fn enter(
    data: *mut c_void,
    _: *mut c_void,
    _serial: u32,
    _surface: *mut c_void,
    _x: i32,
    _y: i32,
    offer: *mut c_void,
) {
    // SAFETY: `data` is our `Inner`; the lib outlives the connection.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    let lib = unsafe { &*inner.lib };
    if let Some(old) = take(&mut inner.clipboard.offers, offer) {
        // SAFETY: `destroy` is request 2 of wl_data_offer.
        unsafe { destroy(lib, old.proxy as *mut c_void, 2) };
    }
}

unsafe extern "C" fn source_send(
    data: *mut c_void,
    source: *mut c_void,
    _mime: *const c_char,
    fd: i32,
) {
    // SAFETY: `data` is our `Inner`, and the compositor passed us ownership of `fd`.
    let (inner, mut pipe) = unsafe { (&*data.cast::<Inner>(), File::from_raw_fd(fd)) };
    let content = if inner.clipboard.drag == source {
        inner.clipboard.drag_content.clone()
    } else {
        inner.clipboard.content.clone()
    };
    // The reader sets the pace, so it must not hold up the event loop.
    let _ = std::thread::Builder::new().spawn(move || pipe.write_all(content.as_bytes()));
}

unsafe extern "C" fn source_cancelled(data: *mut c_void, source: *mut c_void) {
    // SAFETY: `data` is our `Inner`; the lib outlives the connection.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    let lib = unsafe { &*inner.lib };
    if inner.clipboard.source == source {
        inner.clipboard.source = std::ptr::null_mut();
        // SAFETY: `destroy` is request 1 of wl_data_source.
        unsafe { destroy(lib, source, 1) };
    }
    end_drag(inner, source);
}

/// The drop was taken by its target, which has what it wanted.
unsafe extern "C" fn source_finished(data: *mut c_void, source: *mut c_void) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    end_drag(inner, source);
}

fn end_drag(inner: &mut Inner, source: *mut c_void) {
    if inner.clipboard.drag != source || source.is_null() {
        return;
    }
    // SAFETY: the lib outlives the connection; `destroy` is request 1 of wl_data_source.
    unsafe { destroy(&*inner.lib, source, 1) };
    inner.clipboard.drag = std::ptr::null_mut();
    inner.clipboard.drag_content.clear();
}

unsafe extern "C" fn ignore(_: *mut c_void, _: *mut c_void) {}
unsafe extern "C" fn motion(_: *mut c_void, _: *mut c_void, _: u32, _: i32, _: i32) {}
unsafe extern "C" fn offer_action(_: *mut c_void, _: *mut c_void, _: u32) {}
unsafe extern "C" fn source_action(_: *mut c_void, _: *mut c_void, _: u32) {}
unsafe extern "C" fn source_target(_: *mut c_void, _: *mut c_void, _: *const c_char) {}
