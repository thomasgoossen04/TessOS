//! Linux and macOS: stream Unix domain sockets from std, with `sendmsg`/`recvmsg` for descriptor
//! passing (`SCM_RIGHTS`). The descriptors of a frame go out with its first byte; the receiver
//! queues every descriptor it gets in arrival order, and the frame parser takes as many as each
//! header names. That needs no assumption about how the kernel splits a stream into reads: a
//! descriptor always arrives no later than the byte it was sent with.
//!
//! macOS can break a socket that is on its way while no process has it open, so there the sender
//! keeps what it sent in `pending` until the receiver answers with `RELEASE_FDS`.

use std::collections::VecDeque;
use std::ffi::{c_int, c_void};
use std::io;
use std::net::Shutdown;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use g1_core::Mutex;

use super::os;
use crate::fd::Fd;
use crate::peer::Peer;

pub(crate) type OwnedRaw = OwnedFd;

pub(crate) const RELEASES_FDS: bool = os::RELEASES_FDS;

const SCM_RIGHTS: c_int = 1;
const MAX_RECEIVED_FDS: usize = 253;
const CONTROL_WORDS: usize = 160;

#[repr(C)]
pub(super) struct IoVec {
    pub(super) base: *mut c_void,
    pub(super) len: usize,
}

unsafe extern "C" {
    fn sendmsg(fd: c_int, msg: *const os::MsgHdr, flags: c_int) -> isize;
    fn recvmsg(fd: c_int, msg: *mut os::MsgHdr, flags: c_int) -> isize;
}

pub(crate) struct Socket {
    stream: UnixStream,
    received: Mutex<VecDeque<OwnedFd>>,
    pending: Mutex<VecDeque<Vec<OwnedFd>>>,
}

impl Socket {
    pub(crate) fn connect(path: &Path) -> io::Result<Socket> {
        Socket::new(UnixStream::connect(path)?)
    }

    pub(crate) fn from_fd(fd: OwnedFd) -> io::Result<Socket> {
        Socket::new(UnixStream::from(fd))
    }

    fn new(stream: UnixStream) -> io::Result<Socket> {
        os::configure(stream.as_raw_fd())?;
        Ok(Socket {
            stream,
            received: Mutex::new(VecDeque::new()),
            pending: Mutex::new(VecDeque::new()),
        })
    }

    pub(crate) fn peer(&self) -> io::Result<Peer> {
        os::peer(self.stream.as_raw_fd())
    }

    pub(crate) fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        let mut control = [0u64; CONTROL_WORDS];
        let mut iov = IoVec {
            base: buf.as_mut_ptr().cast(),
            len: buf.len(),
        };
        let mut msg = os::msghdr(&mut iov, control.as_mut_ptr().cast(), size_of_val(&control));
        // SAFETY: `msg` points at `iov` and `control`, which outlive the call and are as large as
        // the lengths it records.
        let read = unsafe { recvmsg(self.stream.as_raw_fd(), &mut msg, os::RECV_FLAGS) };
        if read < 0 {
            return Err(io::Error::last_os_error());
        }
        let control_len = os::control_len(&msg).min(size_of_val(&control));
        // SAFETY: the kernel wrote `control_len` bytes of control messages into `control`.
        let control_bytes =
            unsafe { std::slice::from_raw_parts(control.as_ptr().cast::<u8>(), control_len) };
        let fds = take_fds(control_bytes);
        let truncated = os::msg_flags(&msg) & os::MSG_CTRUNC != 0;
        self.received.lock().extend(fds);
        if truncated {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "received descriptors were cut off",
            ));
        }
        Ok(read as usize)
    }

    pub(crate) fn write_frame(
        &self,
        frame: &mut [u8],
        _fd_offset: usize,
        fds: Vec<OwnedFd>,
    ) -> io::Result<()> {
        let raw: Vec<RawFd> = fds.iter().map(AsRawFd::as_raw_fd).collect();
        if !RELEASES_FDS || fds.is_empty() {
            return self.write_with_fds(frame, &raw);
        }
        self.pending.lock().push_back(fds);
        let result = self.write_with_fds(frame, &raw);
        if result.is_err() {
            self.pending.lock().pop_back();
        }
        result
    }

    fn write_with_fds(&self, frame: &mut [u8], raw: &[RawFd]) -> io::Result<()> {
        let mut control = Vec::new();
        if !raw.is_empty() {
            control = vec![0u64; os::cmsg_space(size_of_val(raw)).div_ceil(8)];
            write_rights(&mut control, raw);
        }
        let control_len = os::cmsg_space(size_of_val(raw));
        let mut sent = 0;
        while sent < frame.len() {
            let control = if sent == 0 && !raw.is_empty() {
                (control.as_mut_ptr().cast(), control_len)
            } else {
                (std::ptr::null_mut(), 0)
            };
            match self.send_part(&mut frame[sent..], control) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => sent += n,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    fn send_part(&self, bytes: &mut [u8], control: (*mut c_void, usize)) -> io::Result<usize> {
        let mut iov = IoVec {
            base: bytes.as_mut_ptr().cast(),
            len: bytes.len(),
        };
        let msg = os::msghdr(&mut iov, control.0, control.1);
        // SAFETY: `msg` points at `iov` and at a control buffer of the recorded length (or none),
        // both of which outlive the call.
        let sent = unsafe { sendmsg(self.stream.as_raw_fd(), &msg, os::SEND_FLAGS) };
        if sent < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(sent as usize)
    }

    pub(crate) fn import_fds(&self, values: &[u64]) -> io::Result<Vec<OwnedFd>> {
        let mut received = self.received.lock();
        if received.len() < values.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "frame names more descriptors than arrived",
            ));
        }
        Ok(received.drain(..values.len()).collect())
    }

    pub(crate) fn release_fds(&self) {
        self.pending.lock().pop_front();
    }

    pub(crate) fn shutdown(&self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

fn write_rights(control: &mut [u64], fds: &[RawFd]) {
    let data_len = size_of_val(fds);
    let bytes = control.as_mut_ptr().cast::<u8>();
    let header = os::cmsg_header(os::cmsg_len(data_len), os::SOL_SOCKET, SCM_RIGHTS);
    // SAFETY: `control` holds `cmsg_space(data_len)` bytes and is 8-byte aligned, enough for the
    // header at its start and the descriptors at `CMSG_DATA_OFFSET` after it.
    unsafe {
        bytes.cast::<os::CmsgHdr>().write(header);
        std::ptr::copy_nonoverlapping(
            fds.as_ptr().cast::<u8>(),
            bytes.add(os::CMSG_DATA_OFFSET),
            data_len,
        );
    }
}

fn take_fds(control: &[u8]) -> Vec<OwnedFd> {
    let mut fds = Vec::new();
    let mut offset = 0;
    while offset + size_of::<os::CmsgHdr>() <= control.len() {
        // SAFETY: at least a header's worth of bytes is left at `offset`; it is read unaligned.
        let header = unsafe {
            control
                .as_ptr()
                .add(offset)
                .cast::<os::CmsgHdr>()
                .read_unaligned()
        };
        let (len, level, kind) = os::cmsg_parts(&header);
        if len < os::CMSG_DATA_OFFSET || offset + len > control.len() {
            break;
        }
        if level == os::SOL_SOCKET && kind == SCM_RIGHTS {
            let data = &control[offset + os::CMSG_DATA_OFFSET..offset + len];
            for chunk in data
                .as_chunks::<{ size_of::<RawFd>() }>()
                .0
                .iter()
                .take(MAX_RECEIVED_FDS)
            {
                let raw = RawFd::from_ne_bytes(*chunk);
                os::set_cloexec(raw);
                // SAFETY: the kernel installed `raw` in this process for us, and nothing else
                // owns it.
                fds.push(unsafe { OwnedFd::from_raw_fd(raw) });
            }
        }
        offset += os::cmsg_align(len);
    }
    fds
}

pub(crate) struct Listener {
    listener: UnixListener,
    path: PathBuf,
}

impl Listener {
    pub(crate) fn bind(path: &Path) -> io::Result<Listener> {
        let listener = match UnixListener::bind(path) {
            Err(err) if err.kind() == io::ErrorKind::AddrInUse && is_stale(path) => {
                std::fs::remove_file(path)?;
                UnixListener::bind(path)?
            }
            other => other?,
        };
        Ok(Listener {
            listener,
            path: path.to_path_buf(),
        })
    }

    pub(crate) fn accept(&self) -> io::Result<Socket> {
        Socket::new(self.listener.accept()?.0)
    }
}

fn is_stale(path: &Path) -> bool {
    matches!(UnixStream::connect(path), Err(err) if err.kind() == io::ErrorKind::ConnectionRefused)
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub(crate) fn pair() -> io::Result<(OwnedFd, OwnedFd)> {
    let (a, b) = UnixStream::pair()?;
    Ok((a.into(), b.into()))
}

impl From<OwnedFd> for Fd {
    fn from(fd: OwnedFd) -> Fd {
        Fd(fd)
    }
}

impl From<Fd> for OwnedFd {
    fn from(fd: Fd) -> OwnedFd {
        fd.0
    }
}

impl AsFd for Fd {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}
