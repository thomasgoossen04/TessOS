//! Linux windows: Wayland when a compositor is running, X11 otherwise (or when asked for).

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::sync::Arc;
use std::time::Duration;

use crate::error::{Error, Result};
use crate::window::{Cursor, DropAction, Event, FileDrag, NativeWindow, WindowOptions};

mod compose;
mod dmabuf;
mod keys;
mod monitors;
mod wayland;
mod x11;
mod xkb;

pub(crate) use dmabuf::compositor_device;
pub(crate) use monitors::Monitors;
pub(crate) use wayland::lock::{Lock, Surface as LockSurface};

/// An `eventfd` a waiting window also polls.
#[derive(Clone)]
pub(crate) struct Waker(Option<Arc<File>>);

impl Waker {
    fn new() -> Result<Waker> {
        const CLOEXEC_NONBLOCK: i32 = 0o2000000 | 0o4000;
        // SAFETY: `eventfd` takes no pointers.
        let fd = unsafe { eventfd(0, CLOEXEC_NONBLOCK) };
        if fd < 0 {
            return Err(Error::Window {
                message: "cannot create an eventfd".into(),
            });
        }
        // SAFETY: a fresh owned descriptor.
        Ok(Waker(Some(Arc::new(unsafe { File::from_raw_fd(fd) }))))
    }

    pub(crate) fn wake(&self) {
        if let Some(mut file) = self.0.as_deref() {
            let _ = file.write_all(&1u64.to_ne_bytes());
        }
    }

    fn clear(&self) {
        if let Some(mut file) = self.0.as_deref() {
            let _ = file.read(&mut [0; 8]);
        }
    }

    fn fd(&self) -> i32 {
        self.0.as_ref().map_or(-1, |file| file.as_raw_fd())
    }
}

pub(crate) enum Backend {
    Wayland(wayland::Window),
    X11(x11::Window),
    /// Owned by a `SessionLock`, which only lends it out.
    Lock(Arc<LockSurface>),
}

pub(crate) struct Window {
    pub(crate) backend: Backend,
    waker: Waker,
}

impl Window {
    pub(crate) fn open(options: &WindowOptions) -> Result<Window> {
        let mut backend = Backend::open(options)?;
        let waker = Waker::new()?;
        if let Backend::Wayland(w) = &mut backend {
            w.set_waker(waker.clone());
        }
        Ok(Window { backend, waker })
    }

    /// A window lent out by a `SessionLock`.
    pub(crate) fn lock(surface: Arc<LockSurface>) -> Window {
        Window {
            backend: Backend::Lock(surface),
            waker: Waker(None),
        }
    }

    pub(crate) fn poll_events(&mut self, out: &mut Vec<Event>) -> Result<()> {
        self.wait_events(out, Duration::ZERO)
    }

    pub(crate) fn wait_events(&mut self, out: &mut Vec<Event>, timeout: Duration) -> Result<()> {
        let wake = self.waker.fd();
        match &mut self.backend {
            Backend::Wayland(w) => w.poll_events(out, timeout, wake)?,
            Backend::X11(w) => w.poll_events(out, timeout, wake)?,
            Backend::Lock(_) => unreachable!("lock surfaces are only lent out shared"),
        }
        self.waker.clear();
        // After clearing, so a list that arrives now wakes the next wait.
        if let Backend::Wayland(w) = &mut self.backend {
            out.extend(w.take_dropped());
        }
        Ok(())
    }

    pub(crate) fn waker(&self) -> Waker {
        self.waker.clone()
    }

    pub(crate) fn set_clipboard(&mut self, text: &str) {
        match &mut self.backend {
            Backend::Wayland(w) => w.set_clipboard(text),
            Backend::X11(w) => w.set_clipboard(text),
            Backend::Lock(_) => {}
        }
    }

    pub(crate) fn start_drag(&mut self, drag: &FileDrag) -> bool {
        match &mut self.backend {
            Backend::Wayland(w) => w.start_drag(drag),
            Backend::X11(_) | Backend::Lock(_) => false,
        }
    }

    pub(crate) fn accept_files(&mut self, action: Option<DropAction>) {
        if let Backend::Wayland(w) = &mut self.backend {
            w.accept_files(action);
        }
    }

    pub(crate) fn clipboard(&mut self) -> Option<String> {
        match &mut self.backend {
            Backend::Wayland(w) => w.clipboard(),
            Backend::X11(w) => w.clipboard(),
            Backend::Lock(_) => None,
        }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        match &self.backend {
            Backend::Wayland(w) => w.size(),
            Backend::X11(w) => w.size(),
            Backend::Lock(w) => w.size(),
        }
    }

    pub(crate) fn scale(&self) -> f32 {
        match &self.backend {
            Backend::Wayland(w) => w.scale(),
            Backend::X11(w) => w.scale(),
            Backend::Lock(w) => w.scale(),
        }
    }

    pub(crate) fn set_title(&mut self, title: &str) {
        match &mut self.backend {
            Backend::Wayland(w) => w.set_title(title),
            Backend::X11(w) => w.set_title(title),
            Backend::Lock(_) => {}
        }
    }

    pub(crate) fn set_cursor(&mut self, cursor: Cursor) {
        match &mut self.backend {
            Backend::Wayland(w) => w.set_cursor(cursor),
            Backend::X11(w) => w.set_cursor(cursor),
            Backend::Lock(_) => {}
        }
    }

    pub(crate) fn set_blur_behind(&mut self, blur: bool) {
        if let Backend::Wayland(w) = &mut self.backend {
            w.set_blur_behind(blur);
        }
    }

    pub(crate) fn set_input_region(&mut self, region: Option<[i32; 4]>) {
        if let Backend::Wayland(w) = &mut self.backend {
            w.set_input_region(region);
        }
    }

    pub(crate) fn portal_handle(&mut self) -> Option<String> {
        match &mut self.backend {
            Backend::Wayland(w) => w.portal_handle(),
            Backend::X11(w) => Some(w.portal_handle()),
            Backend::Lock(_) => None,
        }
    }

    pub(crate) fn request_frame(&mut self) {
        if let Backend::Wayland(w) = &mut self.backend {
            w.request_frame();
        }
    }

    pub(crate) fn frame_ready(&self) -> bool {
        match &self.backend {
            Backend::Wayland(w) => w.frame_ready(),
            Backend::X11(_) | Backend::Lock(_) => true,
        }
    }

    pub(crate) fn native_window(&self) -> NativeWindow {
        match &self.backend {
            Backend::Wayland(w) => w.native_window(),
            Backend::X11(w) => w.native_window(),
            Backend::Lock(w) => w.native_window(),
        }
    }
}

impl Backend {
    fn open(options: &WindowOptions) -> Result<Backend> {
        if options.linux.layer.is_some() {
            if options.linux.x11 {
                return Err(Error::Window {
                    message: "layer-shell surfaces need Wayland, not X11".into(),
                });
            }
            return wayland::Window::open(options).map(Backend::Wayland);
        }
        if !options.linux.x11 {
            match wayland::Window::open(options) {
                Ok(window) => return Ok(Backend::Wayland(window)),
                Err(wayland_error) => {
                    return x11::Window::open(options)
                        .map(Backend::X11)
                        .map_err(|x11_error| Error::Window {
                            message: format!("Wayland: {wayland_error}; X11: {x11_error}"),
                        });
                }
            }
        }
        x11::Window::open(options).map(Backend::X11)
    }
}

unsafe extern "C" {
    pub(super) fn poll(fds: *mut PollFd, count: u64, timeout: i32) -> i32;
    pub(super) fn close(fd: i32) -> i32;
    fn eventfd(initial: u32, flags: i32) -> i32;
}

#[repr(C)]
pub(super) struct PollFd {
    pub fd: i32,
    pub events: i16,
    pub revents: i16,
}

pub(super) const POLLIN: i16 = 1;

/// Waits for `fd` to become readable; false on timeout or when only `wake` is. A `wake` of `-1`
/// is ignored.
pub(super) fn wait_readable(fd: i32, wake: i32, timeout: Duration) -> bool {
    let mut fds = [fd, wake].map(|fd| PollFd {
        fd,
        events: POLLIN,
        revents: 0,
    });
    let millis = i32::try_from(timeout.as_micros().div_ceil(1000)).unwrap_or(i32::MAX);
    // SAFETY: `fds` is a valid two-entry array for the call.
    let ready = unsafe { poll(fds.as_mut_ptr(), 2, millis) };
    ready > 0 && fds[0].revents & POLLIN != 0
}

/// Waits until a read of `fd` would not block, at its end too; false on timeout.
pub(super) fn wait_ready(fd: i32, timeout: Duration) -> bool {
    let mut pollfd = PollFd {
        fd,
        events: POLLIN,
        revents: 0,
    };
    let millis = i32::try_from(timeout.as_micros().div_ceil(1000)).unwrap_or(i32::MAX);
    // SAFETY: `pollfd` is a valid single-entry array for the call.
    unsafe { poll(&mut pollfd, 1, millis) > 0 }
}

/// The app id and X11 class of a window.
fn app_id(options: &WindowOptions) -> std::ffi::CString {
    let id = match options.linux.app_id.as_str() {
        "" => "g1",
        id => id,
    };
    std::ffi::CString::new(id.replace('\0', "")).unwrap_or_default()
}
