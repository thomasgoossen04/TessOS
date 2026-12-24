//! FSEvents, which names the directories that changed, delivered on a dispatch queue.

use std::ffi::{CStr, CString, OsStr, c_char, c_void};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::null;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

pub(crate) use super::unix::{Stamp, stamp, sync_dir};
use crate::watch::Dirty;

type Ref = *mut c_void;

#[repr(C)]
struct Context {
    version: isize,
    info: *mut c_void,
    retain: *const c_void,
    release: *const c_void,
    description: *const c_void,
}

type Callback = unsafe extern "C" fn(
    stream: Ref,
    info: *mut c_void,
    count: usize,
    paths: *mut c_void,
    flags: *const u32,
    ids: *const u64,
);

const SINCE_NOW: u64 = u64::MAX;
const NO_DEFER: u32 = 0x2;
const WATCH_ROOT: u32 = 0x4;
const MUST_SCAN_SUBDIRS: u32 = 0x1;
const ROOT_CHANGED: u32 = 0x20;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeArrayCallBacks: c_void;
    fn CFStringCreateWithFileSystemRepresentation(allocator: Ref, path: *const c_char) -> Ref;
    fn CFArrayCreate(
        allocator: Ref,
        values: *const Ref,
        count: isize,
        callbacks: *const c_void,
    ) -> Ref;
    fn CFRelease(object: Ref);
}

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn FSEventStreamCreate(
        allocator: Ref,
        callback: Callback,
        context: *const Context,
        paths: Ref,
        since: u64,
        latency: f64,
        flags: u32,
    ) -> Ref;
    fn FSEventStreamSetDispatchQueue(stream: Ref, queue: Ref);
    fn FSEventStreamStart(stream: Ref) -> u8;
    fn FSEventStreamStop(stream: Ref);
    fn FSEventStreamInvalidate(stream: Ref);
    fn FSEventStreamRelease(stream: Ref);
}

unsafe extern "C" {
    fn dispatch_queue_create(label: *const c_char, attributes: *const c_void) -> Ref;
    fn dispatch_release(object: Ref);
    fn dispatch_sync_f(queue: Ref, context: *mut c_void, work: unsafe extern "C" fn(*mut c_void));
}

/// What the callback needs, alive until the stream is gone.
struct Info {
    /// The watched directory as FSEvents writes it, with links resolved.
    root: PathBuf,
    sender: Sender<Dirty>,
}

pub(crate) struct Backend {
    stream: Ref,
    queue: Ref,
    info: *mut Info,
    receiver: Receiver<Dirty>,
}

// SAFETY: the stream and queue may be used from any thread, and `info` is only read by the
// callback until `drop` has stopped it.
unsafe impl Send for Backend {}

unsafe extern "C" fn changed(
    _stream: Ref,
    info: *mut c_void,
    count: usize,
    paths: *mut c_void,
    flags: *const u32,
    _ids: *const u64,
) {
    // SAFETY: `info` is the `Info` the stream was made with. Without the CF types flag `paths` is
    // an array of `count` C strings, and `flags` has `count` entries.
    let (info, paths, flags) = unsafe {
        (
            &*info.cast::<Info>(),
            std::slice::from_raw_parts(paths.cast::<*const c_char>(), count),
            std::slice::from_raw_parts(flags, count),
        )
    };
    for (&path, &flag) in paths.iter().zip(flags) {
        // SAFETY: each entry is a C string that lives for the call.
        let path = unsafe { CStr::from_ptr(path) };
        let path = Path::new(OsStr::from_bytes(path.to_bytes()));
        let inside = path.strip_prefix(&info.root);
        let dirty = match inside {
            _ if flag & ROOT_CHANGED != 0 => Dirty::Tree(PathBuf::new()),
            Ok(inside) if flag & MUST_SCAN_SUBDIRS != 0 => Dirty::Tree(inside.to_owned()),
            Ok(inside) => Dirty::Dir(inside.to_owned()),
            Err(_) => Dirty::Tree(PathBuf::new()),
        };
        let _ = info.sender.send(dirty);
    }
}

unsafe extern "C" fn nothing(_: *mut c_void) {}

impl Backend {
    /// FSEvents is always recursive; the caller ignores what it did not ask for.
    pub(crate) fn new(root: &Path, _recursive: bool) -> io::Result<Backend> {
        let root = std::fs::canonicalize(root)?;
        let name = CString::new(root.as_os_str().as_bytes())?;
        let (sender, receiver) = channel();
        let info = Box::into_raw(Box::new(Info { root, sender }));
        let context = Context {
            version: 0,
            info: info.cast(),
            retain: null(),
            release: null(),
            description: null(),
        };
        // SAFETY: the strings are valid, every object made here is checked and released once, and
        // `context` is copied by `FSEventStreamCreate`.
        unsafe {
            let null_ref = std::ptr::null_mut();
            let text = CFStringCreateWithFileSystemRepresentation(null_ref, name.as_ptr());
            let mut stream = null_ref;
            if !text.is_null() {
                let paths = CFArrayCreate(null_ref, &text, 1, &raw const kCFTypeArrayCallBacks);
                if !paths.is_null() {
                    let flags = NO_DEFER | WATCH_ROOT;
                    stream = FSEventStreamCreate(
                        null_ref, changed, &context, paths, SINCE_NOW, 0.05, flags,
                    );
                    CFRelease(paths);
                }
                CFRelease(text);
            }
            if stream.is_null() {
                drop(Box::from_raw(info));
                return Err(io::Error::other("can't create an event stream"));
            }
            let queue = dispatch_queue_create(c"g1-fs".as_ptr(), null());
            FSEventStreamSetDispatchQueue(stream, queue);
            let backend = Backend {
                stream,
                queue,
                info,
                receiver,
            };
            if FSEventStreamStart(stream) == 0 {
                return Err(io::Error::other("can't start the event stream"));
            }
            Ok(backend)
        }
    }

    pub(crate) fn wait(&mut self, timeout: Option<Duration>) -> io::Result<Vec<Dirty>> {
        let first = match timeout {
            Some(timeout) => self.receiver.recv_timeout(timeout),
            None => self
                .receiver
                .recv()
                .map_err(|_| RecvTimeoutError::Disconnected),
        };
        match first {
            Ok(first) => Ok(std::iter::once(first)
                .chain(self.receiver.try_iter())
                .collect()),
            Err(RecvTimeoutError::Timeout) => Ok(Vec::new()),
            Err(RecvTimeoutError::Disconnected) => Err(io::Error::other("the event stream ended")),
        }
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        // SAFETY: the stream is stopped and invalidated before its release; the empty work item
        // waits out a callback already on the serial queue, after which `info` has no user.
        unsafe {
            FSEventStreamStop(self.stream);
            FSEventStreamInvalidate(self.stream);
            FSEventStreamRelease(self.stream);
            dispatch_sync_f(self.queue, std::ptr::null_mut(), nothing);
            dispatch_release(self.queue);
            drop(Box::from_raw(self.info));
        }
    }
}
