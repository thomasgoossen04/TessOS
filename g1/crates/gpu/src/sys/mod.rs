//! Platform code of the crate outside windowing: loading a graphics API's shared library and
//! making OpenGL contexts.

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) use unix::{Library, vulkan_library_names};

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub(crate) use windows::{Library, vulkan_library_names};

#[cfg(target_os = "linux")]
mod gl_egl;
#[cfg(target_os = "linux")]
pub(crate) use gl_egl::GlContext;

#[cfg(target_os = "linux")]
mod icd;
#[cfg(target_os = "linux")]
pub(crate) use icd::vulkan_icd_libraries;

#[cfg(not(target_os = "linux"))]
pub(crate) fn vulkan_icd_libraries(_node: crate::window::DrmNode) -> Vec<String> {
    Vec::new()
}

#[cfg(target_os = "windows")]
mod gl_wgl;
#[cfg(target_os = "windows")]
pub(crate) use gl_wgl::GlContext;

#[cfg(target_os = "macos")]
mod gl_cgl;
#[cfg(target_os = "macos")]
pub(crate) use gl_cgl::GlContext;

#[cfg(target_family = "wasm")]
mod web;
#[cfg(target_family = "wasm")]
pub(crate) use web::{GlContext, Library, canvas_height, canvas_width, vulkan_library_names};

impl Library {
    /// Looks up a function and returns it as the function pointer type `T`.
    ///
    /// # Safety
    /// `T` must be a function pointer type with the signature of the named function.
    pub(crate) unsafe fn function<T: Copy>(&self, name: &std::ffi::CStr) -> Option<T> {
        assert_eq!(
            std::mem::size_of::<T>(),
            std::mem::size_of::<*const std::ffi::c_void>(),
            "`function` returns function pointers"
        );
        let symbol = self.symbol(name);
        if symbol.is_null() {
            return None;
        }
        // SAFETY: sizes match (asserted), and the caller vouches for the signature.
        Some(unsafe { std::mem::transmute_copy::<*const std::ffi::c_void, T>(&symbol) })
    }
}
