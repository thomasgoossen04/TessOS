//! Shared libraries through `LoadLibraryA`.

use std::ffi::{CStr, CString, c_char, c_void};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryA(name: *const c_char) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    fn FreeLibrary(module: *mut c_void) -> i32;
}

pub(crate) struct Library(*mut c_void);

// SAFETY: a module handle may be used from any thread.
unsafe impl Send for Library {}
// SAFETY: `GetProcAddress` is thread-safe.
unsafe impl Sync for Library {}

impl Library {
    pub(crate) fn open(names: &[&str]) -> Option<Library> {
        for name in names {
            let Ok(name) = CString::new(*name) else {
                continue;
            };
            // SAFETY: `name` is a valid C string.
            let handle = unsafe { LoadLibraryA(name.as_ptr()) };
            if !handle.is_null() {
                return Some(Library(handle));
            }
        }
        None
    }

    pub(crate) fn symbol(&self, name: &CStr) -> *const c_void {
        // SAFETY: the handle is a live module and `name` is a valid C string.
        unsafe { GetProcAddress(self.0, name.as_ptr()) }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: the handle came from `LoadLibraryA` and is freed once.
        unsafe { FreeLibrary(self.0) };
    }
}

pub(crate) fn vulkan_library_names() -> &'static [&'static str] {
    &["vulkan-1.dll"]
}
