//! What std leaves out of the C library: local time and the free space of a drive. The C library is
//! linked into every program anyway, so this needs no crate.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// glibc's `struct tm`.
#[repr(C)]
struct Tm {
    sec: i32,
    min: i32,
    hour: i32,
    mday: i32,
    mon: i32,
    year: i32,
    wday: i32,
    yday: i32,
    isdst: i32,
    gmtoff: i64,
    zone: *const u8,
}

/// glibc's `struct statvfs` on x86_64, with room to spare at its end.
#[repr(C)]
#[derive(Default)]
struct StatVfs {
    bsize: u64,
    frsize: u64,
    blocks: u64,
    bfree: u64,
    bavail: u64,
    rest: [u64; 16],
}

unsafe extern "C" {
    fn localtime_r(time: *const i64, out: *mut Tm) -> *mut Tm;
    fn statvfs(path: *const std::ffi::c_char, out: *mut StatVfs) -> i32;
}

/// A moment on the owner's clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Local {
    pub(crate) year: i32,
    pub(crate) month: i32,
    pub(crate) day: i32,
    pub(crate) hour: i32,
    pub(crate) minute: i32,
    pub(crate) second: i32,
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub(crate) fn local(seconds: i64) -> Local {
    let mut tm = Tm {
        sec: 0,
        min: 0,
        hour: 0,
        mday: 1,
        mon: 0,
        year: 70,
        wday: 0,
        yday: 0,
        isdst: 0,
        gmtoff: 0,
        zone: std::ptr::null(),
    };
    // SAFETY: both pointers are to live values of the types the function expects, and it keeps
    // neither of them.
    unsafe { localtime_r(&seconds, &mut tm) };
    Local {
        year: tm.year + 1900,
        month: tm.mon + 1,
        day: tm.mday,
        hour: tm.hour,
        minute: tm.min,
        second: tm.sec,
    }
}

/// The bytes free for the owner and in all on the drive that holds `path`.
pub(crate) fn space(path: &Path) -> Option<(u64, u64)> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut out = StatVfs::default();
    // SAFETY: `path` ends in a NUL, and `out` is at least as large as the C struct.
    let failed = unsafe { statvfs(path.as_ptr(), &mut out) } != 0;
    (!failed && out.blocks > 0).then(|| (out.bavail * out.frsize, out.blocks * out.frsize))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_clock_and_the_drive() {
        let then = local(1_700_000_000);
        assert_eq!((then.year, then.month), (2023, 11));
        assert!((14..=15).contains(&then.day));
        let (free, all) = space(Path::new("/")).expect("a drive");
        assert!(free <= all);
        assert!(space(Path::new("/no/such/folder")).is_none());
    }
}
