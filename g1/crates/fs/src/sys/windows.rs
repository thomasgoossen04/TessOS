//! `ReadDirectoryChangesW` with one overlapped read always pending.

use std::ffi::{OsString, c_void};
use std::fs::Metadata;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::Duration;

use crate::watch::Dirty;

/// Changes when the file is written or replaced.
pub(crate) type Stamp = (u64, u64, u64);

pub(crate) fn stamp(file: &Metadata) -> Stamp {
    (
        file.last_write_time(),
        file.file_size(),
        file.creation_time(),
    )
}

pub(crate) fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

type Handle = *mut c_void;

#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: Handle,
}

const LIST_DIRECTORY: u32 = 0x1;
const SHARE_ALL: u32 = 0x7;
const OPEN_EXISTING: u32 = 3;
const BACKUP_SEMANTICS: u32 = 0x0200_0000;
const OVERLAPPED: u32 = 0x4000_0000;
/// File and directory names, size, last write and creation.
const FILTER: u32 = 0x1 | 0x2 | 0x8 | 0x10 | 0x40;
const WAIT_OBJECT_0: u32 = 0;
const WAIT_TIMEOUT: u32 = 0x102;
const INFINITE: u32 = u32::MAX;
const NOTIFY_ENUM_DIR: i32 = 1022;
/// In `u32`s, as the records must be aligned to them; 64 KiB, the most a network share allows.
const BUFFER: usize = 16 * 1024;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    fn CreateEventW(
        security: *const c_void,
        manual_reset: i32,
        signaled: i32,
        name: *const u16,
    ) -> Handle;
    fn ReadDirectoryChangesW(
        directory: Handle,
        buffer: *mut c_void,
        length: u32,
        subtree: i32,
        filter: u32,
        returned: *mut u32,
        overlapped: *mut Overlapped,
        routine: *const c_void,
    ) -> i32;
    fn WaitForSingleObject(handle: Handle, millis: u32) -> u32;
    fn GetOverlappedResult(
        file: Handle,
        overlapped: *mut Overlapped,
        transferred: *mut u32,
        wait: i32,
    ) -> i32;
    fn CancelIoEx(file: Handle, overlapped: *mut Overlapped) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
}

/// The memory the system writes to while a read is pending, so it must not move.
struct Read {
    overlapped: Overlapped,
    buffer: [u32; BUFFER],
}

pub(crate) struct Backend {
    directory: Handle,
    event: Handle,
    read: *mut Read,
    recursive: bool,
    pending: bool,
}

// SAFETY: the handles may be used from any thread, and `read` is owned by this value alone.
unsafe impl Send for Backend {}

impl Backend {
    pub(crate) fn new(root: &Path, recursive: bool) -> io::Result<Backend> {
        let name: Vec<u16> = root.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `name` is a nul-terminated string that outlives the call.
        let directory = unsafe {
            CreateFileW(
                name.as_ptr(),
                LIST_DIRECTORY,
                SHARE_ALL,
                null(),
                OPEN_EXISTING,
                BACKUP_SEMANTICS | OVERLAPPED,
                null_mut(),
            )
        };
        if directory as isize == -1 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a new unnamed event with default security.
        let event = unsafe { CreateEventW(null(), 1, 0, null()) };
        let read = Box::into_raw(Box::new(Read {
            overlapped: Overlapped {
                internal: 0,
                internal_high: 0,
                offset: 0,
                offset_high: 0,
                event,
            },
            buffer: [0; BUFFER],
        }));
        let mut backend = Backend {
            directory,
            event,
            read,
            recursive,
            pending: false,
        };
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        backend.start()?;
        Ok(backend)
    }

    fn start(&mut self) -> io::Result<()> {
        // SAFETY: `read` stays allocated until the read completes or `drop` has cancelled it, and
        // nothing reads the buffer while it is pending.
        let started = unsafe {
            ReadDirectoryChangesW(
                self.directory,
                (&raw mut (*self.read).buffer).cast(),
                (BUFFER * 4) as u32,
                i32::from(self.recursive),
                FILTER,
                null_mut(),
                &raw mut (*self.read).overlapped,
                null(),
            )
        };
        if started == 0 {
            return Err(io::Error::last_os_error());
        }
        self.pending = true;
        Ok(())
    }

    pub(crate) fn wait(&mut self, timeout: Option<Duration>) -> io::Result<Vec<Dirty>> {
        if !self.pending {
            // The directory is gone; there is nothing left to report.
            std::thread::sleep(timeout.unwrap_or(Duration::MAX));
            return Ok(Vec::new());
        }
        let millis = timeout.map_or(INFINITE, |t| {
            u32::try_from(t.as_nanos().div_ceil(1_000_000))
                .map_or(INFINITE - 1, |m| m.min(INFINITE - 1))
        });
        // SAFETY: the event is open.
        match unsafe { WaitForSingleObject(self.event, millis) } {
            WAIT_OBJECT_0 => {}
            WAIT_TIMEOUT => return Ok(Vec::new()),
            _ => return Err(io::Error::last_os_error()),
        }
        let mut length = 0;
        // SAFETY: the read of `overlapped` has completed, as its event is signaled.
        let done = unsafe {
            GetOverlappedResult(
                self.directory,
                &raw mut (*self.read).overlapped,
                &mut length,
                0,
            )
        };
        self.pending = false;
        let everything = vec![Dirty::Tree(PathBuf::new())];
        if done == 0 && io::Error::last_os_error().raw_os_error() != Some(NOTIFY_ENUM_DIR) {
            return Ok(everything);
        }
        // No records means there were too many to hold.
        let dirty = match done != 0 && length > 0 {
            // SAFETY: no read is pending, and the system filled `length` bytes of the buffer.
            true => records(unsafe {
                std::slice::from_raw_parts(
                    (&raw const (*self.read).buffer).cast::<u8>(),
                    length as usize,
                )
            }),
            false => everything,
        };
        if self.start().is_err() {
            return Ok(vec![Dirty::Tree(PathBuf::new())]);
        }
        Ok(dirty)
    }
}

/// Each record is the offset of the next, an action, the length of the name in bytes and the name.
fn records(mut bytes: &[u8]) -> Vec<Dirty> {
    let mut dirty = Vec::new();
    while bytes.len() >= 12 {
        let field = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let (next, length) = (field(0) as usize, field(8) as usize);
        let wide: Vec<u16> = bytes[12..12 + length]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .collect();
        let path = PathBuf::from(OsString::from_wide(&wide));
        let parent = path.parent().map(Path::to_owned).unwrap_or_default();
        dirty.push(Dirty::Dir(parent));
        if next == 0 {
            break;
        }
        bytes = &bytes[next..];
    }
    dirty
}

impl Drop for Backend {
    fn drop(&mut self) {
        // SAFETY: a pending read is cancelled and waited for before its memory is freed; each
        // handle and the box are released once.
        unsafe {
            if self.pending {
                let mut length = 0;
                CancelIoEx(self.directory, &raw mut (*self.read).overlapped);
                GetOverlappedResult(
                    self.directory,
                    &raw mut (*self.read).overlapped,
                    &mut length,
                    1,
                );
            }
            CloseHandle(self.directory);
            if !self.event.is_null() {
                CloseHandle(self.event);
            }
            drop(Box::from_raw(self.read));
        }
    }
}
