//! What `tess-disks` shares with other apps: calls to udisks, and how full a drive is.

pub mod udisks;

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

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
    fn statvfs(path: *const std::ffi::c_char, out: *mut StatVfs) -> i32;
}

/// The bytes free for the owner and in all on the drive that holds `path`.
pub fn space(path: &Path) -> Option<(u64, u64)> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut out = StatVfs::default();
    // SAFETY: `path` ends in a NUL, and `out` is at least as large as the C struct.
    let failed = unsafe { statvfs(path.as_ptr(), &mut out) } != 0;
    (!failed && out.blocks > 0).then(|| (out.bavail * out.frsize, out.blocks * out.frsize))
}

/// A size as people read it, such as `1.5 GB`.
pub fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 999.5 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 || value >= 99.5 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_the_drive() {
        let (free, all) = space(Path::new("/")).expect("a drive");
        assert!(free <= all);
        assert!(space(Path::new("/no/such/folder")).is_none());
        assert_eq!(size_text(0), "0 B");
        assert_eq!(size_text(1500), "1.5 KB");
        assert_eq!(size_text(999_999), "1.0 MB");
        assert_eq!(size_text(132_000_000), "132 MB");
    }
}
