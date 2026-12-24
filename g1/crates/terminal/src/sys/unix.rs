use std::ffi::{CStr, CString, OsStr, c_char, c_int, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

const RTLD_NOW: c_int = 2;

#[cfg(target_os = "macos")]
pub(crate) const NAMES: &[&str] = &["libghostty-vt.1.dylib", "libghostty-vt.dylib"];
#[cfg(not(target_os = "macos"))]
pub(crate) const NAMES: &[&str] = &["libghostty-vt.so.1", "libghostty-vt.so"];

pub(crate) fn font_directories() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let (system, user): (&[&str], &[&str]) = if cfg!(target_os = "macos") {
        (
            &["/System/Library/Fonts", "/Library/Fonts"],
            &["Library/Fonts"],
        )
    } else {
        (
            &["/usr/share/fonts", "/usr/local/share/fonts"],
            &[".local/share/fonts", ".fonts"],
        )
    };
    let user = home.iter().flat_map(|h| user.iter().map(|d| h.join(d)));
    system.iter().map(PathBuf::from).chain(user).collect()
}

/// A library that stays loaded for the rest of the program.
#[derive(Clone, Copy)]
pub(crate) struct Library(*mut c_void);

impl Library {
    pub(crate) fn open(name: &OsStr) -> Option<Library> {
        let name = CString::new(name.as_bytes()).ok()?;
        // SAFETY: `name` is a valid C string.
        let handle = unsafe { dlopen(name.as_ptr(), RTLD_NOW) };
        (!handle.is_null()).then_some(Library(handle))
    }

    pub(crate) fn symbol(self, name: &CStr) -> *const c_void {
        // SAFETY: the handle is never closed and `name` is a valid C string.
        unsafe { dlsym(self.0, name.as_ptr()) }
    }
}
