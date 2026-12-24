//! Windows: byte-mode named pipes opened for overlapped I/O, so the reader thread's pending
//! `ReadFile` doesn't block writers on the same handle (synchronous handles serialize all I/O).
//! Every read and write waits for its own completion before returning.
//!
//! Descriptor passing: the sender writes its own handle values into the frame and keeps the
//! handles open; the receiver duplicates them out of the sender's process (opened with
//! `PROCESS_DUP_HANDLE` when the connection starts) and answers with `RELEASE_FDS`, upon which the
//! sender closes its copies. Duplicating from the peer, never trusting values as local handles,
//! keeps a peer from making the receiver adopt one of its own handles.
//!
//! Shutdown: `closing` is set, then `CancelIoEx` aborts pending I/O. The reader checks `closing`
//! after starting each read and cancels it itself if set, so a read can't start just after the
//! shutdown's `CancelIoEx` and wait forever.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use g1_core::Mutex;

use crate::fd::Fd;
use crate::peer::Peer;

pub(crate) type OwnedRaw = OwnedHandle;

pub(crate) const RELEASES_FDS: bool = true;

type Handle = *mut c_void;

const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
const PIPE_ACCESS_DUPLEX: u32 = 0x3;
const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
const PIPE_REJECT_REMOTE_CLIENTS: u32 = 0x8;
const PIPE_UNLIMITED_INSTANCES: u32 = 255;
const PIPE_SERVER_END: u32 = 0x1;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const OPEN_EXISTING: u32 = 3;
const SECURITY_SQOS_PRESENT: u32 = 0x0010_0000;
const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;
const PROCESS_DUP_HANDLE: u32 = 0x40;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const TOKEN_QUERY: u32 = 0x8;
const TOKEN_USER: u32 = 1;
const DUPLICATE_SAME_ACCESS: u32 = 0x2;
const BUFFER_BYTES: u32 = 64 << 10;
const BUSY_WAIT_MS: u32 = 5000;

const ERROR_BROKEN_PIPE: i32 = 109;
const ERROR_PIPE_BUSY: i32 = 231;
const ERROR_NO_DATA: i32 = 232;
const ERROR_PIPE_NOT_CONNECTED: i32 = 233;
const ERROR_PIPE_CONNECTED: i32 = 535;
const ERROR_OPERATION_ABORTED: i32 = 995;
const ERROR_IO_PENDING: i32 = 997;

#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: Handle,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateNamedPipeW(
        name: *const u16,
        open_mode: u32,
        pipe_mode: u32,
        max_instances: u32,
        out_buffer: u32,
        in_buffer: u32,
        default_timeout: u32,
        security: *mut c_void,
    ) -> Handle;
    fn ConnectNamedPipe(pipe: Handle, overlapped: *mut Overlapped) -> i32;
    fn WaitNamedPipeW(name: *const u16, timeout: u32) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *mut c_void,
        disposition: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    fn ReadFile(file: Handle, buf: *mut u8, len: u32, read: *mut u32, ov: *mut Overlapped) -> i32;
    fn WriteFile(
        file: Handle,
        buf: *const u8,
        len: u32,
        written: *mut u32,
        ov: *mut Overlapped,
    ) -> i32;
    fn GetOverlappedResult(file: Handle, ov: *mut Overlapped, bytes: *mut u32, wait: i32) -> i32;
    fn CancelIoEx(file: Handle, ov: *mut Overlapped) -> i32;
    fn CreateEventW(security: *mut c_void, manual: i32, initial: i32, name: *const u16) -> Handle;
    fn GetNamedPipeInfo(
        pipe: Handle,
        flags: *mut u32,
        out_buffer: *mut u32,
        in_buffer: *mut u32,
        max_instances: *mut u32,
    ) -> i32;
    fn GetNamedPipeClientProcessId(pipe: Handle, pid: *mut u32) -> i32;
    fn GetNamedPipeServerProcessId(pipe: Handle, pid: *mut u32) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn GetCurrentProcess() -> Handle;
    fn GetCurrentThread() -> Handle;
    fn DuplicateHandle(
        source_process: Handle,
        source: Handle,
        target_process: Handle,
        target: *mut Handle,
        access: u32,
        inherit: i32,
        options: u32,
    ) -> i32;
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn OpenThreadToken(thread: Handle, access: u32, as_self: i32, token: *mut Handle) -> i32;
    fn ImpersonateNamedPipeClient(pipe: Handle) -> i32;
    fn RevertToSelf() -> i32;
    fn GetTokenInformation(
        token: Handle,
        class: u32,
        info: *mut c_void,
        len: u32,
        returned: *mut u32,
    ) -> i32;
    fn ConvertSidToStringSidW(sid: *mut c_void, string: *mut *mut u16) -> i32;
}

pub(crate) struct Socket {
    pipe: OwnedHandle,
    server_end: bool,
    read_event: Mutex<OwnedHandle>,
    write_event: Mutex<OwnedHandle>,
    peer_pid: u32,
    peer_process: Option<OwnedHandle>,
    pending: Mutex<VecDeque<Vec<OwnedHandle>>>,
    closing: AtomicBool,
}

impl Socket {
    pub(crate) fn connect(path: &Path) -> io::Result<Socket> {
        let name = pipe_name(path);
        loop {
            // SAFETY: `name` is a NUL-terminated UTF-16 string; the other arguments are plain
            // values or null.
            let handle = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    std::ptr::null_mut(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    std::ptr::null_mut(),
                )
            };
            if handle != INVALID_HANDLE_VALUE {
                // SAFETY: `handle` is a new, valid handle that nothing else owns.
                return Socket::new(unsafe { OwnedHandle::from_raw_handle(handle) }, false);
            }
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(ERROR_PIPE_BUSY) {
                return Err(err);
            }
            // SAFETY: `name` is a NUL-terminated UTF-16 string.
            if unsafe { WaitNamedPipeW(name.as_ptr(), BUSY_WAIT_MS) } == 0 {
                return Err(io::Error::last_os_error());
            }
        }
    }

    pub(crate) fn from_fd(pipe: OwnedHandle) -> io::Result<Socket> {
        let mut flags = 0u32;
        // SAFETY: `pipe` is a live handle; the out pointers are writable or null.
        let ok = unsafe {
            GetNamedPipeInfo(
                pipe.as_raw_handle(),
                &mut flags,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Socket::new(pipe, flags & PIPE_SERVER_END != 0)
    }

    fn new(pipe: OwnedHandle, server_end: bool) -> io::Result<Socket> {
        let peer_pid = peer_pid(&pipe, server_end)?;
        Ok(Socket {
            read_event: Mutex::new(event()?),
            write_event: Mutex::new(event()?),
            peer_process: open_process(PROCESS_DUP_HANDLE, peer_pid),
            peer_pid,
            pipe,
            server_end,
            pending: Mutex::new(VecDeque::new()),
            closing: AtomicBool::new(false),
        })
    }

    pub(crate) fn peer(&self) -> io::Result<Peer> {
        Ok(Peer {
            pid: self.peer_pid,
            uid: None,
            gid: None,
            sid: self
                .server_end
                .then(|| client_sid(&self.pipe))
                .flatten()
                .or_else(|| process_sid(self.peer_pid)),
        })
    }

    pub(crate) fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        if self.closing.load(Ordering::SeqCst) {
            return Ok(0);
        }
        let event = self.read_event.lock();
        let len = buf.len().min(u32::MAX as usize) as u32;
        let result = self.overlapped(&event, |ov| {
            // SAFETY: `buf` is writable for `len` bytes and, like `ov`, outlives the I/O, which
            // `overlapped` waits for.
            let started = unsafe {
                ReadFile(
                    self.pipe.as_raw_handle(),
                    buf.as_mut_ptr(),
                    len,
                    std::ptr::null_mut(),
                    ov,
                )
            };
            if self.closing.load(Ordering::SeqCst) {
                // SAFETY: cancels I/O on our own live handle.
                unsafe { CancelIoEx(self.pipe.as_raw_handle(), ov) };
            }
            started
        });
        match result {
            Ok(read) => Ok(read as usize),
            Err(err) if is_disconnect(&err) => Ok(0),
            Err(err) => Err(err),
        }
    }

    pub(crate) fn write_frame(
        &self,
        frame: &mut [u8],
        fd_offset: usize,
        fds: Vec<OwnedHandle>,
    ) -> io::Result<()> {
        if self.closing.load(Ordering::SeqCst) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        for (i, fd) in fds.iter().enumerate() {
            let at = fd_offset + i * 8;
            let value = fd.as_raw_handle() as usize as u64;
            frame[at..at + 8].copy_from_slice(&value.to_le_bytes());
        }
        if fds.is_empty() {
            return self.write_all(frame);
        }
        self.pending.lock().push_back(fds);
        let result = self.write_all(frame);
        if result.is_err() {
            self.pending.lock().pop_back();
        }
        result
    }

    fn write_all(&self, frame: &[u8]) -> io::Result<()> {
        let event = self.write_event.lock();
        let mut sent = 0;
        while sent < frame.len() {
            let part = &frame[sent..];
            let len = part.len().min(u32::MAX as usize) as u32;
            let written = self.overlapped(&event, |ov| {
                // SAFETY: `part` is readable for `len` bytes and, like `ov`, outlives the I/O,
                // which `overlapped` waits for.
                unsafe {
                    WriteFile(
                        self.pipe.as_raw_handle(),
                        part.as_ptr(),
                        len,
                        std::ptr::null_mut(),
                        ov,
                    )
                }
            });
            match written {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => sent += n as usize,
                Err(err) if is_disconnect(&err) => return Err(io::ErrorKind::BrokenPipe.into()),
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    fn overlapped(
        &self,
        event: &OwnedHandle,
        start: impl FnOnce(*mut Overlapped) -> i32,
    ) -> io::Result<u32> {
        let mut ov = Overlapped {
            internal: 0,
            internal_high: 0,
            offset: 0,
            offset_high: 0,
            event: event.as_raw_handle(),
        };
        if start(&mut ov) == 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(ERROR_IO_PENDING) {
                return Err(err);
            }
        }
        let mut bytes = 0u32;
        // SAFETY: `ov` describes I/O started on our pipe; waiting keeps it alive until done.
        if unsafe { GetOverlappedResult(self.pipe.as_raw_handle(), &mut ov, &mut bytes, 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(bytes)
    }

    pub(crate) fn import_fds(&self, values: &[u64]) -> io::Result<Vec<OwnedHandle>> {
        let Some(process) = &self.peer_process else {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "can't open the peer process to take its handles",
            ));
        };
        let mut fds = Vec::with_capacity(values.len());
        for &value in values {
            let mut target: Handle = std::ptr::null_mut();
            // SAFETY: duplicates a handle out of the peer's process into ours; a value that isn't
            // a handle there makes the call fail, never touches our own handles.
            let ok = unsafe {
                DuplicateHandle(
                    process.as_raw_handle(),
                    value as usize as Handle,
                    GetCurrentProcess(),
                    &mut target,
                    0,
                    0,
                    DUPLICATE_SAME_ACCESS,
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: `target` is a new handle in our process that nothing else owns.
            fds.push(unsafe { OwnedHandle::from_raw_handle(target) });
        }
        Ok(fds)
    }

    pub(crate) fn release_fds(&self) {
        self.pending.lock().pop_front();
    }

    pub(crate) fn shutdown(&self) {
        self.closing.store(true, Ordering::SeqCst);
        // SAFETY: cancels all I/O on our own live handle.
        unsafe { CancelIoEx(self.pipe.as_raw_handle(), std::ptr::null_mut()) };
    }
}

fn is_disconnect(err: &io::Error) -> bool {
    matches!(
        err.raw_os_error(),
        Some(
            ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED | ERROR_OPERATION_ABORTED
        )
    )
}

fn event() -> io::Result<OwnedHandle> {
    // SAFETY: creates an unnamed manual-reset event; all pointers are null.
    let handle = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, std::ptr::null()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `handle` is a new, valid handle that nothing else owns.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn peer_pid(pipe: &OwnedHandle, server_end: bool) -> io::Result<u32> {
    let mut pid = 0u32;
    // SAFETY: `pipe` is a live pipe handle and `pid` is writable.
    let ok = unsafe {
        if server_end {
            GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid)
        } else {
            GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid)
        }
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(pid)
}

fn open_process(access: u32, pid: u32) -> Option<OwnedHandle> {
    // SAFETY: plain values; a null result means failure.
    let handle = unsafe { OpenProcess(access, 0, pid) };
    if handle.is_null() {
        return None;
    }
    // SAFETY: `handle` is a new, valid handle that nothing else owns.
    Some(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// The user of the client of `pipe`, as the pipe knows it: a process without administrator rights
/// can't open one that has them, even of the same user.
fn client_sid(pipe: &OwnedHandle) -> Option<String> {
    // SAFETY: `pipe` is a live server end. This thread is the client only until `RevertToSelf`.
    if unsafe { ImpersonateNamedPipeClient(pipe.as_raw_handle()) } == 0 {
        return None;
    }
    let mut token: Handle = std::ptr::null_mut();
    // SAFETY: `token` is writable; the token is opened with the rights of the process itself.
    let opened = unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token) };
    // SAFETY: ends the impersonation started above.
    if unsafe { RevertToSelf() } == 0 {
        // Going on would run the rest of this thread as the client.
        std::process::abort();
    }
    if opened == 0 {
        return None;
    }
    // SAFETY: `token` is a new, valid handle that nothing else owns.
    token_sid(&unsafe { OwnedHandle::from_raw_handle(token) })
}

fn process_sid(pid: u32) -> Option<String> {
    let process = open_process(PROCESS_QUERY_LIMITED_INFORMATION, pid)?;
    let mut token: Handle = std::ptr::null_mut();
    // SAFETY: `process` is live and `token` is writable.
    if unsafe { OpenProcessToken(process.as_raw_handle(), TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    // SAFETY: `token` is a new, valid handle that nothing else owns.
    token_sid(&unsafe { OwnedHandle::from_raw_handle(token) })
}

fn token_sid(token: &OwnedHandle) -> Option<String> {
    let mut info = [0u64; 64];
    let mut returned = 0u32;
    // SAFETY: `info` is writable for the length passed and 8-byte aligned for `TOKEN_USER`.
    let ok = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TOKEN_USER,
            info.as_mut_ptr().cast(),
            size_of_val(&info) as u32,
            &mut returned,
        )
    };
    if ok == 0 {
        return None;
    }
    // SAFETY: `TOKEN_USER` starts with the SID pointer, and `info` is aligned for it.
    let sid = unsafe { info.as_ptr().cast::<*mut c_void>().read() };
    let mut text: *mut u16 = std::ptr::null_mut();
    // SAFETY: `sid` is the SID pointer `TOKEN_USER` starts with, pointing into `info`.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return None;
    }
    // SAFETY: `text` is a NUL-terminated UTF-16 string that we own until `LocalFree`.
    let string = unsafe {
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
    };
    // SAFETY: `text` was allocated by `ConvertSidToStringSidW` and is freed once.
    unsafe { LocalFree(text.cast()) };
    Some(string)
}

fn pipe_name(path: &Path) -> Vec<u16> {
    const PREFIX: &str = r"\\.\pipe\";
    let path = path.to_string_lossy();
    let name = if path.starts_with(PREFIX) {
        path.into_owned()
    } else {
        format!("{PREFIX}{}", path.replace(['\\', '/'], "-"))
    };
    name.encode_utf16().chain([0]).collect()
}

fn create_instance(name: &[u16], first: bool) -> io::Result<OwnedHandle> {
    let mut open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first {
        open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    // SAFETY: `name` is a NUL-terminated UTF-16 string; the other arguments are plain values or
    // null (default security).
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            open_mode,
            PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            BUFFER_BYTES,
            BUFFER_BYTES,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        let err = io::Error::last_os_error();
        if first && err.kind() == io::ErrorKind::PermissionDenied {
            return Err(io::ErrorKind::AddrInUse.into());
        }
        return Err(err);
    }
    // SAFETY: `handle` is a new, valid handle that nothing else owns.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// Waits until a client connects to `pipe`.
fn wait_for_client(pipe: &OwnedHandle) -> io::Result<()> {
    let event = event()?;
    let mut ov = Overlapped {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        event: event.as_raw_handle(),
    };
    // SAFETY: `pipe` is a live server instance; `ov` outlives the wait below.
    if unsafe { ConnectNamedPipe(pipe.as_raw_handle(), &mut ov) } != 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    match err.raw_os_error() {
        Some(ERROR_PIPE_CONNECTED) => Ok(()),
        Some(ERROR_IO_PENDING) => {
            let mut bytes = 0u32;
            // SAFETY: waits for the connect started above on the same `ov`.
            if unsafe { GetOverlappedResult(pipe.as_raw_handle(), &mut ov, &mut bytes, 1) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
        _ => Err(err),
    }
}

pub(crate) struct Listener {
    name: Vec<u16>,
    next: Mutex<Option<OwnedHandle>>,
}

impl Listener {
    pub(crate) fn bind(path: &Path) -> io::Result<Listener> {
        let name = pipe_name(path);
        let first = create_instance(&name, true)?;
        Ok(Listener {
            name,
            next: Mutex::new(Some(first)),
        })
    }

    pub(crate) fn accept(&self) -> io::Result<Socket> {
        let mut next = self.next.lock();
        let pipe = match next.take() {
            Some(pipe) => pipe,
            None => create_instance(&self.name, false)?,
        };
        wait_for_client(&pipe)?;
        *next = create_instance(&self.name, false).ok();
        drop(next);
        Socket::new(pipe, true)
    }
}

pub(crate) fn pair() -> io::Result<(OwnedHandle, OwnedHandle)> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let unique = format!(
        r"\\.\pipe\g1-ipc-pair-{}-{}-{:?}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed),
        std::time::SystemTime::now()
    );
    let name: Vec<u16> = unique.encode_utf16().chain([0]).collect();
    let server = create_instance(&name, true)?;
    // SAFETY: `name` is a NUL-terminated UTF-16 string; the other arguments are plain values or
    // null.
    let client = unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
            std::ptr::null_mut(),
        )
    };
    if client == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `client` is a new, valid handle that nothing else owns.
    let client = unsafe { OwnedHandle::from_raw_handle(client) };
    wait_for_client(&server)?;
    Ok((server, client))
}

impl From<OwnedHandle> for Fd {
    fn from(handle: OwnedHandle) -> Fd {
        Fd(handle)
    }
}

impl From<Fd> for OwnedHandle {
    fn from(fd: Fd) -> OwnedHandle {
        fd.0
    }
}

impl AsHandle for Fd {
    fn as_handle(&self) -> BorrowedHandle<'_> {
        self.0.as_handle()
    }
}
