//! The clipboard of a Wayland window: its seat's `wl_data_device`. Setting text makes a data
//! source that answers each paste through a pipe; reading asks the selection's offer for one.
//!
//! A drag of files is another data source, started with the serial of the press that began it, with
//! a picture on a surface of its own that the compositor moves with the pointer. Files held over the
//! window are an offer of the data device too, also when they come from this window: `accept` answers
//! it, and a drop reads the list through a pipe on a thread, since the program it comes from may take
//! its time.

use std::ffi::{CStr, c_char, c_void};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use super::super::{Waker, wait_ready};
use super::{Inner, Lib, SCALE_UNIT, add_listener, fixed, marshal};
use crate::window::{DragIcon, DropAction, DropActions, Event, FileDrag};

const TEXT_TYPES: [&CStr; 3] = [c"text/plain;charset=utf-8", c"UTF8_STRING", c"text/plain"];
const URI_LIST: &CStr = c"text/uri-list";
const READ_TIMEOUT: Duration = Duration::from_secs(2);
const O_CLOEXEC: i32 = 0o2000000;
const MFD_CLOEXEC: u32 = 1;
/// The actions of `wl_data_device_manager.dnd_action`.
const COPY: u32 = 1;
const MOVE: u32 = 2;

unsafe extern "C" {
    fn pipe2(fds: *mut i32, flags: i32) -> i32;
    fn memfd_create(name: *const c_char, flags: u32) -> i32;
}

#[derive(Default)]
struct Offer {
    proxy: usize,
    /// The index in `TEXT_TYPES` of the best type offered.
    text: Option<usize>,
    /// Whether it has a `text/uri-list`.
    files: bool,
    /// What may be done with the files, and what the compositor made of both sides' wishes.
    actions: u32,
    action: u32,
}

impl Offer {
    /// The version of the protocol without actions only copies.
    fn actions(&self, lib: &Lib) -> DropActions {
        let knows = lib.version(self.proxy as *mut c_void) >= 3;
        DropActions {
            copy: !knows || self.actions & COPY != 0,
            moves: knows && self.actions & MOVE != 0,
        }
    }
}

/// Files held over the window.
struct Held {
    offer: Offer,
    serial: u32,
    at: (i32, i32),
    accepted: Option<DropAction>,
}

/// Files let go of over the window, whose list is on its way.
struct Dropped {
    offer: Offer,
    list: Receiver<Option<String>>,
    action: DropAction,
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
    /// The button is still held, as far as the compositor said.
    dragging: bool,
    /// The surface with the picture of that drag, and its buffer.
    icon: [*mut c_void; 2],
    pub(super) shm: Option<(u32, u32)>,
    held: Option<Held>,
    dropped: Option<Dropped>,
    /// Wakes the window once the list of dropped files arrived.
    pub(super) waker: Option<Waker>,
    offers: Vec<Offer>,
    selection: Option<Offer>,
    /// The serial of the latest key or button press, which `set_selection` needs.
    pub(super) serial: u32,
    /// The serial of the latest button press, which starts a drag.
    pub(super) press: u32,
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
            dragging: false,
            icon: [std::ptr::null_mut(); 2],
            shm: None,
            held: None,
            dropped: None,
            waker: None,
            offers: Vec::new(),
            selection: None,
            serial: 0,
            press: 0,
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
        leave as *const c_void,
        motion as *const c_void,
        drop_files as *const c_void,
        selection as *const c_void,
    ]);
    clipboard.offer_listener = keep(vec![
        offer_type as *const c_void,
        offer_source_actions as *const c_void,
        offer_action as *const c_void,
    ]);
    clipboard.source_listener = keep(vec![
        source_target as *const c_void,
        source_send as *const c_void,
        source_cancelled as *const c_void,
        source_dropped as *const c_void,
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

/// Starts a drag of files from `surface`, which the compositor carries on to whatever window the
/// pointer is released over. Needs the button press that began it. False without a data device.
pub(super) fn start_drag(
    inner: &mut Inner,
    compositor: *mut c_void,
    surface: *mut c_void,
    drag: &FileDrag,
) -> bool {
    // SAFETY: the lib outlives the connection.
    let lib = unsafe { &*inner.lib };
    let data: *mut Inner = inner;
    if inner.clipboard.device.is_null() {
        return false;
    }
    // One whose target never said that it was done.
    let old = inner.clipboard.drag;
    end_drag(inner, old);
    let icon = drag
        .icon
        .as_ref()
        .and_then(|icon| picture(inner, compositor, icon));
    let clipboard = &mut inner.clipboard;
    clipboard.drag_content.clone_from(&drag.uri_list);
    clipboard.icon = icon.unwrap_or([std::ptr::null_mut(); 2]);
    let manager = clipboard.manager_proxy;
    let actions =
        if drag.actions.copy { COPY } else { 0 } | if drag.actions.moves { MOVE } else { 0 };
    // SAFETY: `create_data_source` is request 0 of the manager, `offer` request 0 and
    // `set_actions` request 2 (version 3) of the source, and `start_drag` request 0 of the device
    // (source, origin surface, icon or null, serial). No callback runs meanwhile.
    unsafe {
        let source = marshal(lib, manager, 0, lib.data_source, lib.version(manager));
        add_listener(lib, source, clipboard.source_listener, data);
        let version = lib.version(source);
        let request = lib.marshal_flags;
        request(source, 0, std::ptr::null(), version, 0, URI_LIST.as_ptr());
        if version >= 3 {
            request(source, 2, std::ptr::null(), version, 0, actions);
        }
        request(
            clipboard.device,
            0,
            std::ptr::null(),
            lib.version(clipboard.device),
            0,
            source,
            surface,
            clipboard.icon[0],
            clipboard.press,
        );
        clipboard.drag = source;
        clipboard.dragging = true;
    }
    if let (Some([surface, buffer]), Some(icon)) = (icon, &drag.icon) {
        show_picture(lib, surface, buffer, icon);
    }
    true
}

/// A surface for the picture of a drag and a buffer that holds its pixels. `None` when the
/// compositor or the system can't, where the drag goes on without one.
fn picture(inner: &Inner, compositor: *mut c_void, icon: &DragIcon) -> Option<[*mut c_void; 2]> {
    // SAFETY: the lib outlives the connection.
    let lib = unsafe { &*inner.lib };
    let (width, height) = (
        i32::try_from(icon.size.0).ok()?,
        i32::try_from(icon.size.1).ok()?,
    );
    let bytes = width.checked_mul(height)?.checked_mul(4)?;
    // The size has to be a multiple of the scale, or the buffer is a protocol error.
    let scale = i32::try_from(icon.scale).ok().filter(|s| *s > 0)?;
    if bytes == 0
        || width % scale != 0
        || height % scale != 0
        || icon.pixels.len() != bytes as usize
    {
        return None;
    }
    let (name, version) = inner.clipboard.shm?;
    // SAFETY: a C string and a flag.
    let fd = unsafe { memfd_create(c"g1-drag".as_ptr(), MFD_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    // SAFETY: a fresh owned descriptor.
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.write_all(&premultiplied(&icon.pixels)).ok()?;
    // SAFETY: `bind` is request 0 of wl_registry (name, interface name, version, new id),
    // `create_pool` request 0 of wl_shm (new id, descriptor, size), `create_buffer` request 0 and
    // `destroy` request 1 of wl_shm_pool (new id, offset, width, height, stride, format, of which 0
    // is ARGB), and `create_surface` request 0 of wl_compositor. The pool's memory outlives it in
    // the buffer, and libwayland duplicates the descriptor.
    unsafe {
        let none = std::ptr::null::<c_void>();
        let request = lib.marshal_flags;
        let interface = lib.shm;
        let shm = request(
            inner.registry,
            0,
            interface,
            version,
            0,
            name,
            (*interface).name,
            version,
            none,
        );
        let pool = request(shm, 0, lib.shm_pool, 1, 0, none, file.as_raw_fd(), bytes);
        let stride = width * 4;
        let buffer = request(
            pool, 0, lib.buffer, 1, 0, none, 0i32, width, height, stride, 0u32,
        );
        destroy(lib, pool, 1);
        // Version 1 has no destructor request.
        (lib.proxy_destroy)(shm);
        let surface = marshal(lib, compositor, 0, lib.surface, lib.version(compositor));
        Some([surface, buffer])
    }
}

/// RGBA with straight alpha as the bytes of `wl_shm`'s ARGB.
fn premultiplied(pixels: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixels.len());
    for &[r, g, b, a] in pixels.as_chunks::<4>().0 {
        let by = |c: u8| ((u32::from(c) * u32::from(a) + 127) / 255) as u8;
        out.extend_from_slice(&u32::from_be_bytes([a, by(r), by(g), by(b)]).to_ne_bytes());
    }
    out
}

fn show_picture(lib: &Lib, surface: *mut c_void, buffer: *mut c_void, icon: &DragIcon) {
    let (x, y) = icon.hotspot;
    // SAFETY: requests of wl_surface below version 5: `attach` 1 (buffer, and how far the surface
    // moves, which for a drag's icon is from the pointer), `damage` 2, `set_buffer_scale` 8 (version 3) and `commit` 6.
    unsafe {
        let version = lib.version(surface);
        let request = lib.marshal_flags;
        if version >= 3 {
            request(surface, 8, std::ptr::null(), version, 0, icon.scale as i32);
        }
        request(surface, 1, std::ptr::null(), version, 0, buffer, -x, -y);
        request(
            surface,
            2,
            std::ptr::null(),
            version,
            0,
            0i32,
            0i32,
            i32::MAX,
            i32::MAX,
        );
        request(surface, 6, std::ptr::null(), version, 0);
    }
}

/// Says what letting go of the files held over the window would do; `None` is nothing.
pub(super) fn accept(inner: &mut Inner, action: Option<DropAction>) {
    // SAFETY: the lib outlives the connection.
    let lib = unsafe { &*inner.lib };
    let Some(held) = &mut inner.clipboard.held else {
        return;
    };
    if held.accepted == action {
        return;
    }
    held.accepted = action;
    let proxy = held.offer.proxy as *mut c_void;
    let version = lib.version(proxy);
    let mime = action.map_or(std::ptr::null(), |_| URI_LIST.as_ptr());
    let (all, first) = match action {
        None => (0, 0),
        Some(DropAction::Copy) => (COPY, COPY),
        // What can't be moved is copied.
        Some(DropAction::Move) => (COPY | MOVE, MOVE),
    };
    // SAFETY: `accept` is request 0 of wl_data_offer (serial, mime type or null) and `set_actions`
    // request 4 (version 3, all actions and the preferred one).
    unsafe {
        let request = lib.marshal_flags;
        request(proxy, 0, std::ptr::null(), version, 0, held.serial, mime);
        if version >= 3 {
            request(proxy, 4, std::ptr::null(), version, 0, all, first);
        }
    }
}

/// The dropped files whose list arrived.
pub(super) fn take_dropped(inner: &mut Inner) -> Option<Event> {
    let received = match inner.clipboard.dropped.as_ref()?.list.try_recv() {
        Ok(list) => list,
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => None,
    };
    let Dropped { offer, action, .. } = inner.clipboard.dropped.take()?;
    // SAFETY: the lib outlives the connection.
    let lib = unsafe { &*inner.lib };
    let proxy = offer.proxy as *mut c_void;
    // SAFETY: `finish` is request 3 of wl_data_offer since version 3, allowed after a drop that was
    // accepted with an action, and `destroy` request 2.
    unsafe {
        if received.is_some() && lib.version(proxy) >= 3 {
            (lib.marshal_flags)(proxy, 3, std::ptr::null(), lib.version(proxy), 0);
        }
        destroy(lib, proxy, 2);
    }
    Some(match received {
        Some(uri_list) => Event::FilesDropped { uri_list, action },
        None => Event::FilesLeft,
    })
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
    let pipe = receive(unsafe { &*inner.lib }, offer, mime)?;
    // SAFETY: the display is connected.
    unsafe { ((*inner.lib).flush)(display) };
    read_all(pipe)
}

/// Asks for the content of an offer, which arrives in the pipe once the request is flushed.
fn receive(lib: &Lib, offer: &Offer, mime: &CStr) -> Option<File> {
    let mut fds = [0; 2];
    // SAFETY: `fds` holds the two descriptors.
    if unsafe { pipe2(fds.as_mut_ptr(), O_CLOEXEC) } != 0 {
        return None;
    }
    // SAFETY: `pipe2` returned two fresh owned descriptors.
    let (read, write) = unsafe { (File::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    let proxy = offer.proxy as *mut c_void;
    // SAFETY: `receive` is request 1 of the offer: mime type, descriptor, which libwayland
    // duplicates.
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
    }
    Some(read)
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
    let offers = clipboard
        .offers
        .drain(..)
        .chain(clipboard.selection.take())
        .chain(clipboard.held.take().map(|h| h.offer))
        .chain(clipboard.dropped.take().map(|d| d.offer));
    for proxy in offers.map(|o| o.proxy as *mut c_void).chain(
        [
            clipboard.source,
            clipboard.drag,
            clipboard.icon[0],
            clipboard.icon[1],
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
        ..Offer::default()
    });
    let listener = inner.clipboard.offer_listener;
    add_listener(lib, offer, listener, data.cast::<Inner>());
}

unsafe extern "C" fn offer_type(data: *mut c_void, offer: *mut c_void, mime: *const c_char) {
    // SAFETY: `data` is our `Inner` and `mime` a C string.
    let (inner, mime) = unsafe { (&mut *data.cast::<Inner>(), CStr::from_ptr(mime)) };
    let Some(found) = find(&mut inner.clipboard, offer) else {
        return;
    };
    found.files |= mime == URI_LIST;
    if let Some(index) = TEXT_TYPES.iter().position(|&t| t == mime) {
        found.text = Some(found.text.map_or(index, |old| old.min(index)));
    }
}

/// An offer that was announced, or the one of the files held over the window.
fn find(clipboard: &mut Clipboard, offer: *mut c_void) -> Option<&mut Offer> {
    let held = clipboard.held.as_mut().map(|h| &mut h.offer);
    let mut all = clipboard.offers.iter_mut().chain(held);
    all.find(|o| o.proxy == offer as usize)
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

unsafe extern "C" fn enter(
    data: *mut c_void,
    _: *mut c_void,
    serial: u32,
    _surface: *mut c_void,
    x: i32,
    y: i32,
    offer: *mut c_void,
) {
    // SAFETY: `data` is our `Inner`; the lib outlives the connection.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    let lib = unsafe { &*inner.lib };
    let Some(offer) = take(&mut inner.clipboard.offers, offer) else {
        return;
    };
    if !offer.files {
        // SAFETY: `destroy` is request 2 of wl_data_offer.
        unsafe { destroy(lib, offer.proxy as *mut c_void, 2) };
        return;
    }
    inner.clipboard.held = Some(Held {
        offer,
        serial,
        at: (x, y),
        accepted: None,
    });
    files_over(inner);
}

unsafe extern "C" fn motion(data: *mut c_void, _: *mut c_void, _time: u32, x: i32, y: i32) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    if let Some(held) = &mut inner.clipboard.held {
        held.at = (x, y);
        files_over(inner);
    }
}

/// Reports where the held files are.
fn files_over(inner: &mut Inner) {
    let Some(held) = &inner.clipboard.held else {
        return;
    };
    let scale = f64::from(inner.scale) / f64::from(SCALE_UNIT);
    // SAFETY: the lib outlives the connection.
    let actions = held.offer.actions(unsafe { &*inner.lib });
    inner.events.push(Event::FilesOver {
        x: fixed(held.at.0) * scale,
        y: fixed(held.at.1) * scale,
        actions,
    });
}

/// Comes after a drop too, which has taken what was held by then.
unsafe extern "C" fn leave(data: *mut c_void, _: *mut c_void) {
    // SAFETY: `data` is our `Inner`; the lib outlives the connection.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    let lib = unsafe { &*inner.lib };
    if let Some(held) = inner.clipboard.held.take() {
        // SAFETY: `destroy` is request 2 of wl_data_offer.
        unsafe { destroy(lib, held.offer.proxy as *mut c_void, 2) };
        inner.events.push(Event::FilesLeft);
    }
}

unsafe extern "C" fn drop_files(data: *mut c_void, _: *mut c_void) {
    // SAFETY: `data` is our `Inner`; the lib outlives the connection.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    let lib = unsafe { &*inner.lib };
    let Some(Held {
        offer, accepted, ..
    }) = inner.clipboard.held.take()
    else {
        return;
    };
    let knows = lib.version(offer.proxy as *mut c_void) >= 3;
    let action = match (accepted, offer.action) {
        (None, _) => None,
        (Some(_), MOVE) if knows => Some(DropAction::Move),
        (Some(_), COPY) => Some(DropAction::Copy),
        (Some(_), _) => (!knows).then_some(DropAction::Copy),
    };
    let (send, list) = channel();
    let clipboard = &mut inner.clipboard;
    let started = action.is_some()
        && if clipboard.drag.is_null() {
            let waker = clipboard.waker.clone();
            receive(lib, &offer, URI_LIST).is_some_and(|pipe| {
                let read = move || {
                    let _ = send.send(read_all(pipe));
                    if let Some(waker) = waker {
                        waker.wake();
                    }
                };
                std::thread::Builder::new().spawn(read).is_ok()
            })
        } else {
            // Files of this window, whose list is here.
            send.send(Some(clipboard.drag_content.clone())).is_ok()
        };
    match action.filter(|_| started) {
        Some(action) => {
            let last = clipboard.dropped.replace(Dropped {
                offer,
                list,
                action,
            });
            if let Some(last) = last {
                // SAFETY: as in `leave`.
                unsafe { destroy(lib, last.offer.proxy as *mut c_void, 2) };
            }
        }
        None => {
            // SAFETY: as in `leave`.
            unsafe { destroy(lib, offer.proxy as *mut c_void, 2) };
            inner.events.push(Event::FilesLeft);
        }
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

/// The button came up over a window that takes the files. They are still being read.
unsafe extern "C" fn source_dropped(data: *mut c_void, source: *mut c_void) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    if inner.clipboard.drag == source {
        let_go(inner);
    }
}

/// The target has what it wanted.
unsafe extern "C" fn source_finished(data: *mut c_void, source: *mut c_void) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    end_drag(inner, source);
}

/// Takes the picture of a drag away and says that the drag is over, once for each drag.
fn let_go(inner: &mut Inner) {
    // SAFETY: the lib outlives the connection.
    let lib = unsafe { &*inner.lib };
    let [surface, buffer] = std::mem::replace(&mut inner.clipboard.icon, [std::ptr::null_mut(); 2]);
    if !surface.is_null() {
        // SAFETY: `destroy` is request 0 of wl_surface and of wl_buffer.
        unsafe {
            destroy(lib, surface, 0);
            destroy(lib, buffer, 0);
        }
    }
    if std::mem::take(&mut inner.clipboard.dragging) {
        inner.events.push(Event::DragEnded);
    }
}

fn end_drag(inner: &mut Inner, source: *mut c_void) {
    if inner.clipboard.drag != source || source.is_null() {
        return;
    }
    let_go(inner);
    // SAFETY: the lib outlives the connection; `destroy` is request 1 of wl_data_source.
    unsafe { destroy(&*inner.lib, source, 1) };
    inner.clipboard.drag = std::ptr::null_mut();
    inner.clipboard.drag_content.clear();
}

unsafe extern "C" fn offer_source_actions(data: *mut c_void, offer: *mut c_void, actions: u32) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    if let Some(found) = find(&mut inner.clipboard, offer) {
        found.actions = actions;
    }
    let held = inner.clipboard.held.as_ref();
    if held.is_some_and(|h| h.offer.proxy == offer as usize) {
        files_over(inner);
    }
}

unsafe extern "C" fn offer_action(data: *mut c_void, offer: *mut c_void, action: u32) {
    // SAFETY: `data` is our `Inner`.
    let inner = unsafe { &mut *data.cast::<Inner>() };
    if let Some(found) = find(&mut inner.clipboard, offer) {
        found.action = action;
    }
}

unsafe extern "C" fn source_action(_: *mut c_void, _: *mut c_void, _: u32) {}
unsafe extern "C" fn source_target(_: *mut c_void, _: *mut c_void, _: *const c_char) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drags_picture_has_its_alpha_multiplied_in() {
        let pixels = premultiplied(&[255, 0, 128, 255, 200, 100, 50, 0, 255, 255, 255, 128]);
        let pixels: Vec<u32> = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| u32::from_ne_bytes(*p))
            .collect();
        assert_eq!(pixels, [0xffff_0080, 0, 0x8080_8080]);
    }
}
