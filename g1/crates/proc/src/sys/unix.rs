//! Apply credentials and isolation between fork and exec.

use crate::{Linux, User};
use std::{
    io,
    os::unix::process::CommandExt,
    process::{Child, Command},
};

unsafe extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
    #[cfg(target_os = "linux")]
    fn setgroups(count: usize, groups: *const u32) -> i32;
    #[cfg(not(target_os = "linux"))]
    fn setgroups(count: i32, groups: *const u32) -> i32;
    fn setgid(id: u32) -> i32;
    fn setuid(id: u32) -> i32;
}

pub(crate) struct Tree {
    #[cfg(target_os = "linux")]
    group: Option<super::linux::Group>,
}

impl Tree {
    pub(crate) fn kill(&self, id: u32) -> io::Result<()> {
        #[cfg(target_os = "linux")]
        let group_result = self
            .group
            .as_ref()
            .map(super::linux::Group::kill)
            .transpose();
        // SAFETY: The unreaped leader reserves the positive group ID.
        if unsafe { kill(-(id as i32), 9) } < 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(3) {
                return Err(error);
            }
        }
        #[cfg(target_os = "linux")]
        group_result?;
        Ok(())
    }
}

pub(crate) fn start(
    command: &mut Command,
    user: Option<User>,
    linux: Option<Linux>,
) -> io::Result<(Child, Tree)> {
    #[cfg(not(target_os = "linux"))]
    if linux.is_some() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    #[cfg(target_os = "linux")]
    let (group, policy) = super::linux::prepare(linux.unwrap_or_default())?;
    command.process_group(0);
    // SAFETY: Child setup uses only raw OS calls and allocation-free error paths.
    unsafe {
        command.pre_exec(move || {
            #[cfg(target_os = "linux")]
            policy.enter()?;
            if let Some(user) = &user
                && (setgroups(0, std::ptr::null()) < 0
                    || setgid(user.gid) < 0
                    || setuid(user.uid) < 0)
            {
                return Err(io::Error::last_os_error());
            }
            #[cfg(target_os = "linux")]
            policy.restrict()?;
            Ok(())
        });
    }
    Ok((
        command.spawn()?,
        Tree {
            #[cfg(target_os = "linux")]
            group,
        },
    ))
}
