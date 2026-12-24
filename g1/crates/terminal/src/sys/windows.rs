use std::ffi::{CStr, OsStr, c_char, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *const c_void;
}

pub(crate) const NAMES: &[&str] = &["ghostty-vt.dll"];

pub(crate) fn font_directories() -> Vec<PathBuf> {
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into());
    let user =
        std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join(r"Microsoft\Windows\Fonts"));
    [PathBuf::from(windows).join("Fonts")]
        .into_iter()
        .chain(user)
        .collect()
}

/// A library that stays loaded for the rest of the program.
#[derive(Clone, Copy)]
pub(crate) struct Library(*mut c_void);

impl Library {
    pub(crate) fn open(name: &OsStr) -> Option<Library> {
        let name: Vec<u16> = name.encode_wide().chain([0]).collect();
        // SAFETY: `name` is terminated.
        let handle = unsafe { LoadLibraryW(name.as_ptr()) };
        (!handle.is_null()).then_some(Library(handle))
    }

    pub(crate) fn symbol(self, name: &CStr) -> *const c_void {
        // SAFETY: the module is never freed and `name` is a valid C string.
        unsafe { GetProcAddress(self.0, name.as_ptr()) }
    }
}
