//! Shared libraries through `dlopen`, which std already links.

use std::ffi::{CStr, CString, c_char, c_int, c_void};

unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}

const RTLD_NOW: c_int = 2;

pub(crate) struct Library(*mut c_void);

// SAFETY: a `dlopen` handle may be used from any thread.
unsafe impl Send for Library {}
// SAFETY: `dlsym` is thread-safe.
unsafe impl Sync for Library {}

impl Library {
    pub(crate) fn open(names: &[&str]) -> Option<Library> {
        for name in names {
            let Ok(name) = CString::new(*name) else {
                continue;
            };
            // SAFETY: `name` is a valid C string.
            let handle = unsafe { dlopen(name.as_ptr(), RTLD_NOW) };
            if !handle.is_null() {
                return Some(Library(handle));
            }
        }
        None
    }

    pub(crate) fn symbol(&self, name: &CStr) -> *const c_void {
        // SAFETY: the handle is a live library and `name` is a valid C string.
        unsafe { dlsym(self.0, name.as_ptr()) }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: the handle came from `dlopen` and is closed once.
        unsafe { dlclose(self.0) };
    }
}

pub(crate) fn vulkan_library_names() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        &["libvulkan.dylib", "libvulkan.1.dylib", "libMoltenVK.dylib"]
    } else {
        &["libvulkan.so.1", "libvulkan.so"]
    }
}
