//! Assign the suspended child to a private job before its first instruction.

use crate::{Linux, User};
use std::{
    io,
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
        process::{ChildExt, CommandExt},
    },
    process::{Child, Command},
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(attributes: RawHandle, name: *const u16) -> RawHandle;
    fn AssignProcessToJobObject(job: RawHandle, process: RawHandle) -> i32;
    fn TerminateJobObject(job: RawHandle, code: u32) -> i32;
    fn ResumeThread(thread: RawHandle) -> u32;
}

pub(crate) struct Tree(OwnedHandle);

impl Tree {
    pub(crate) fn kill(&self, _id: u32) -> io::Result<()> {
        // SAFETY: The job handle remains owned throughout the call.
        if unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

pub(crate) fn start(
    command: &mut Command,
    user: Option<User>,
    linux: Option<Linux>,
) -> io::Result<(Child, Tree)> {
    if user.is_some() || linux.is_some() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    // SAFETY: Null arguments request an unnamed job with default security.
    let job = unsafe { CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) };
    if job.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreateJobObjectW returns a fresh owned handle.
    let tree = Tree(unsafe { OwnedHandle::from_raw_handle(job) });
    const CREATE_SUSPENDED: u32 = 4;
    let mut child = command.creation_flags(CREATE_SUSPENDED).spawn()?;
    // SAFETY: All three handles are live and owned by tree or child.
    if unsafe {
        AssignProcessToJobObject(job, child.as_raw_handle()) == 0
            || ResumeThread(child.main_thread_handle().as_raw_handle()) == u32::MAX
    } {
        let error = io::Error::last_os_error();
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    Ok((child, tree))
}
