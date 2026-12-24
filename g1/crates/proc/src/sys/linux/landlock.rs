//! Landlock ABI 3 filesystem rights through TRUNCATE.

use super::{check, syscall};
use crate::Access;
use std::{
    fs::File,
    io,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::OpenOptionsExt,
    },
};

const ALL: u64 = (1 << 15) - 1;
const READ_EXECUTE: u64 = 1 | 4 | 8;

#[repr(C, packed)]
struct PathBeneath {
    rights: u64,
    directory: i32,
}

pub(super) fn prepare(grants: Vec<Access>) -> io::Result<File> {
    if !cfg!(any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        target_arch = "riscv64"
    )) {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let rights = ALL;
    // SAFETY: The first ruleset attribute is a single aligned u64.
    let fd = unsafe { syscall(444, &rights as *const u64, 8usize, 0u32) } as i32;
    check(fd)?;
    // SAFETY: A successful create_ruleset transfers a fresh descriptor.
    let rules = unsafe { File::from_raw_fd(fd) };
    for grant in grants {
        let (path, rights) = match grant {
            Access::ReadExecute(path) => (path, READ_EXECUTE),
            Access::ReadWriteExecute(path) => (path, ALL),
        };
        const O_PATH: i32 = 0x200000;
        let dir = File::options().read(true).custom_flags(O_PATH).open(path)?;
        if !dir.metadata()?.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        let attr = PathBeneath {
            rights,
            directory: dir.as_raw_fd(),
        };
        // SAFETY: Both descriptors and the packed path_beneath attribute live through add_rule.
        check(unsafe { syscall(445, fd, 1u32, &attr as *const PathBeneath, 0u32) } as i32)?;
    }
    Ok(rules)
}

pub(super) fn apply(rules: &File) -> io::Result<()> {
    // SAFETY: restrict_self takes the live ruleset descriptor and zero flags.
    check(unsafe { syscall(446, rules.as_raw_fd(), 0u32) } as i32)
}
