//! Linux layouts and constants for `sendmsg`/`recvmsg`, and peer credentials via `SO_PEERCRED`.

use std::ffi::{c_int, c_void};
use std::io;

use super::unix::IoVec;
use crate::peer::Peer;

pub(super) const RELEASES_FDS: bool = false;
pub(super) const SOL_SOCKET: c_int = 1;
pub(super) const MSG_CTRUNC: c_int = 0x8;
pub(super) const SEND_FLAGS: c_int = 0x4000;
pub(super) const RECV_FLAGS: c_int = 0x4000_0000;
pub(super) const CMSG_DATA_OFFSET: usize = cmsg_align(size_of::<CmsgHdr>());

const SO_PEERCRED: c_int = 17;

#[repr(C)]
pub(super) struct MsgHdr {
    name: *mut c_void,
    name_len: u32,
    iov: *mut IoVec,
    iov_len: usize,
    control: *mut c_void,
    control_len: usize,
    flags: c_int,
}

#[repr(C)]
pub(super) struct CmsgHdr {
    len: usize,
    level: c_int,
    kind: c_int,
}

#[repr(C)]
struct UCred {
    pid: i32,
    uid: u32,
    gid: u32,
}

unsafe extern "C" {
    fn getsockopt(fd: c_int, level: c_int, name: c_int, value: *mut c_void, len: *mut u32)
    -> c_int;
}

pub(super) const fn cmsg_align(len: usize) -> usize {
    (len + size_of::<usize>() - 1) & !(size_of::<usize>() - 1)
}

pub(super) fn cmsg_space(data_len: usize) -> usize {
    CMSG_DATA_OFFSET + cmsg_align(data_len)
}

pub(super) fn cmsg_len(data_len: usize) -> usize {
    CMSG_DATA_OFFSET + data_len
}

pub(super) fn cmsg_header(len: usize, level: c_int, kind: c_int) -> CmsgHdr {
    CmsgHdr { len, level, kind }
}

pub(super) fn cmsg_parts(header: &CmsgHdr) -> (usize, c_int, c_int) {
    (header.len, header.level, header.kind)
}

pub(super) fn msghdr(iov: *mut IoVec, control: *mut c_void, control_len: usize) -> MsgHdr {
    MsgHdr {
        name: std::ptr::null_mut(),
        name_len: 0,
        iov,
        iov_len: 1,
        control,
        control_len,
        flags: 0,
    }
}

pub(super) fn control_len(msg: &MsgHdr) -> usize {
    msg.control_len
}

pub(super) fn msg_flags(msg: &MsgHdr) -> c_int {
    msg.flags
}

pub(super) fn configure(_fd: c_int) -> io::Result<()> {
    Ok(())
}

pub(super) fn set_cloexec(_fd: c_int) {}

pub(super) fn peer(fd: c_int) -> io::Result<Peer> {
    let mut cred = UCred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = size_of::<UCred>() as u32;
    // SAFETY: `cred` is a writable `ucred` and `len` holds its size.
    let result = unsafe {
        getsockopt(
            fd,
            SOL_SOCKET,
            SO_PEERCRED,
            (&raw mut cred).cast(),
            &mut len,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Peer {
        pid: cred.pid as u32,
        uid: Some(cred.uid),
        gid: Some(cred.gid),
        sid: None,
    })
}
