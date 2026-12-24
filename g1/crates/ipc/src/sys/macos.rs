//! macOS layouts and constants for `sendmsg`/`recvmsg`, and peer credentials via `getpeereid`
//! and `LOCAL_PEERPID`. macOS has no `MSG_NOSIGNAL` or `MSG_CMSG_CLOEXEC`: sockets get
//! `SO_NOSIGPIPE`, and received descriptors get `FD_CLOEXEC` one by one.

use std::ffi::{c_int, c_void};
use std::io;

use super::unix::IoVec;
use crate::peer::Peer;

pub(super) const RELEASES_FDS: bool = true;
pub(super) const SOL_SOCKET: c_int = 0xffff;
pub(super) const MSG_CTRUNC: c_int = 0x20;
pub(super) const SEND_FLAGS: c_int = 0;
pub(super) const RECV_FLAGS: c_int = 0;
pub(super) const CMSG_DATA_OFFSET: usize = cmsg_align(size_of::<CmsgHdr>());

const SO_NOSIGPIPE: c_int = 0x1022;
const SOL_LOCAL: c_int = 0;
const LOCAL_PEERPID: c_int = 2;
const F_SETFD: c_int = 2;
const FD_CLOEXEC: c_int = 1;

#[repr(C)]
pub(super) struct MsgHdr {
    name: *mut c_void,
    name_len: u32,
    iov: *mut IoVec,
    iov_len: c_int,
    control: *mut c_void,
    control_len: u32,
    flags: c_int,
}

#[repr(C)]
pub(super) struct CmsgHdr {
    len: u32,
    level: c_int,
    kind: c_int,
}

unsafe extern "C" {
    fn getsockopt(fd: c_int, level: c_int, name: c_int, value: *mut c_void, len: *mut u32)
    -> c_int;
    fn setsockopt(fd: c_int, level: c_int, name: c_int, value: *const c_void, len: u32) -> c_int;
    fn getpeereid(fd: c_int, uid: *mut u32, gid: *mut u32) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
}

pub(super) const fn cmsg_align(len: usize) -> usize {
    (len + 3) & !3
}

pub(super) fn cmsg_space(data_len: usize) -> usize {
    CMSG_DATA_OFFSET + cmsg_align(data_len)
}

pub(super) fn cmsg_len(data_len: usize) -> usize {
    CMSG_DATA_OFFSET + data_len
}

pub(super) fn cmsg_header(len: usize, level: c_int, kind: c_int) -> CmsgHdr {
    CmsgHdr {
        len: len as u32,
        level,
        kind,
    }
}

pub(super) fn cmsg_parts(header: &CmsgHdr) -> (usize, c_int, c_int) {
    (header.len as usize, header.level, header.kind)
}

pub(super) fn msghdr(iov: *mut IoVec, control: *mut c_void, control_len: usize) -> MsgHdr {
    MsgHdr {
        name: std::ptr::null_mut(),
        name_len: 0,
        iov,
        iov_len: 1,
        control,
        control_len: control_len as u32,
        flags: 0,
    }
}

pub(super) fn control_len(msg: &MsgHdr) -> usize {
    msg.control_len as usize
}

pub(super) fn msg_flags(msg: &MsgHdr) -> c_int {
    msg.flags
}

pub(super) fn configure(fd: c_int) -> io::Result<()> {
    let on: c_int = 1;
    // SAFETY: `on` is a readable `int` of the length passed.
    let result = unsafe {
        setsockopt(
            fd,
            SOL_SOCKET,
            SO_NOSIGPIPE,
            (&raw const on).cast(),
            size_of::<c_int>() as u32,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn set_cloexec(fd: c_int) {
    // SAFETY: `F_SETFD` only changes the descriptor flags of `fd`.
    unsafe { fcntl(fd, F_SETFD, FD_CLOEXEC) };
}

pub(super) fn peer(fd: c_int) -> io::Result<Peer> {
    let (mut uid, mut gid) = (0u32, 0u32);
    // SAFETY: `uid` and `gid` are writable `u32`s.
    if unsafe { getpeereid(fd, &mut uid, &mut gid) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut pid: c_int = 0;
    let mut len = size_of::<c_int>() as u32;
    // SAFETY: `pid` is a writable `int` and `len` holds its size.
    let result = unsafe {
        getsockopt(
            fd,
            SOL_LOCAL,
            LOCAL_PEERPID,
            (&raw mut pid).cast(),
            &mut len,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Peer {
        pid: pid as u32,
        uid: Some(uid),
        gid: Some(gid),
        sid: None,
    })
}
