//! Offscreen OpenGL through the macOS OpenGL framework.

use std::ffi::{CStr, c_void};
use std::ptr::null_mut;

use super::Library;
use crate::device::DeviceOptions;
use crate::window::NativeWindow;

type Ptr = *mut c_void;
type Choose = unsafe extern "C" fn(*const i32, *mut Ptr, *mut i32) -> i32;
type Create = unsafe extern "C" fn(Ptr, Ptr, *mut Ptr) -> i32;
type Release = unsafe extern "C" fn(Ptr);
type SetCurrent = unsafe extern "C" fn(Ptr) -> i32;

const OPENGL_PROFILE: i32 = 99;
const CORE_4_1: i32 = 0x4100;

pub(crate) struct GlContext {
    library: Library,
    context: Ptr,
    set_current: SetCurrent,
    release_context: Release,
}

// SAFETY: the owner serializes access and unbinds before moving between threads.
unsafe impl Send for GlContext {}

impl GlContext {
    /// Whether this is WebGL 2: OpenGL ES 3.0 shaders, and one context for the device and the
    /// canvas it shows its frames in.
    pub(crate) const WEB: bool = false;

    pub(crate) fn headless_count() -> Result<usize, String> {
        Ok(1)
    }

    pub(crate) fn headless(
        index: usize,
        _: &DeviceOptions,
        version: (i32, i32),
    ) -> Result<GlContext, String> {
        if index != 0 || version > (4, 1) {
            return Err("CGL offers one OpenGL 4.1 core device".into());
        }
        let library = Library::open(&["/System/Library/Frameworks/OpenGL.framework/OpenGL"])
            .ok_or("can't load the OpenGL framework")?;
        let missing = "missing CGL function";
        // SAFETY: each function has its signature from OpenGL/OpenGL.h.
        let (choose, create, release_format, set_current, release_context) = unsafe {
            (
                library
                    .function::<Choose>(c"CGLChoosePixelFormat")
                    .ok_or(missing)?,
                library
                    .function::<Create>(c"CGLCreateContext")
                    .ok_or(missing)?,
                library
                    .function::<Release>(c"CGLReleasePixelFormat")
                    .ok_or(missing)?,
                library
                    .function::<SetCurrent>(c"CGLSetCurrentContext")
                    .ok_or(missing)?,
                library
                    .function::<Release>(c"CGLReleaseContext")
                    .ok_or(missing)?,
            )
        };
        let attributes = [OPENGL_PROFILE, CORE_4_1, 0];
        let mut format = null_mut();
        let mut count = 0;
        // SAFETY: the list is terminated and both output pointers are writable.
        if unsafe { choose(attributes.as_ptr(), &mut format, &mut count) } != 0 || format.is_null()
        {
            return Err("no OpenGL 4.1 pixel format".into());
        }
        let mut context = null_mut();
        // SAFETY: the format is live for creation and released once afterwards.
        let error = unsafe {
            let code = create(format, null_mut(), &mut context);
            release_format(format);
            code
        };
        if error != 0 || context.is_null() {
            return Err(format!("CGLCreateContext failed with code {error}"));
        }
        Ok(Self {
            library,
            context,
            set_current,
            release_context,
        })
    }

    pub(crate) fn for_window(_: &NativeWindow) -> Result<GlContext, String> {
        Err("presenting to windows through CGL is not supported".into())
    }

    pub(crate) fn make_current(&self) -> bool {
        // SAFETY: the owner holds exclusive access to this live context.
        unsafe { (self.set_current)(self.context) == 0 }
    }

    pub(crate) fn release(&self) {
        // SAFETY: null clears the calling thread's current context.
        unsafe {
            (self.set_current)(null_mut());
        }
    }

    pub(crate) fn symbol(&self, name: &CStr) -> *const c_void {
        self.library.symbol(name)
    }

    pub(crate) fn set_vsync(&self, _: bool) {}
    pub(crate) fn swap(&self) -> bool {
        false
    }
    pub(crate) fn resize(&mut self, _: u32, _: u32) {}
    pub(crate) fn size(&self) -> (u32, u32) {
        (0, 0)
    }
}

impl Drop for GlContext {
    fn drop(&mut self) {
        // SAFETY: the owner unbound the context and this is its only release.
        unsafe {
            (self.release_context)(self.context);
        }
    }
}
