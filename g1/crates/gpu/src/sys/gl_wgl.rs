//! OpenGL contexts through WGL, loaded at runtime. A context needs a device context, which comes
//! from a window that is never shown. Presenting to windows is not available through WGL here.

use std::ffi::{CStr, c_char, c_void};
use std::ptr::null_mut;

use super::Library;
use crate::device::DeviceOptions;
use crate::window::NativeWindow;

type Ptr = *mut c_void;

const DRAW_TO_WINDOW: u32 = 0x4;
const SUPPORT_OPENGL: u32 = 0x20;
const DOUBLEBUFFER: u32 = 0x1;
const CONTEXT_MAJOR_VERSION: i32 = 0x2091;
const CONTEXT_MINOR_VERSION: i32 = 0x2092;
const CONTEXT_FLAGS: i32 = 0x2094;
const CONTEXT_DEBUG_BIT: i32 = 0x1;
const CONTEXT_PROFILE_MASK: i32 = 0x9126;
const CONTEXT_CORE_PROFILE_BIT: i32 = 0x1;

#[repr(C)]
#[derive(Default)]
struct PixelFormatDescriptor {
    size: u16,
    version: u16,
    flags: u32,
    pixel_type: u8,
    color_bits: u8,
    /// Channel bits and shifts, accumulation, depth, stencil and auxiliary buffers.
    other: [u8; 18],
    masks: [u32; 3],
}

struct Wgl {
    opengl: Library,
    _user: Library,
    _gdi: Library,
    create_window: unsafe extern "system" fn(
        u32,
        *const c_char,
        *const c_char,
        u32,
        i32,
        i32,
        i32,
        i32,
        Ptr,
        Ptr,
        Ptr,
        Ptr,
    ) -> Ptr,
    get_dc: unsafe extern "system" fn(Ptr) -> Ptr,
    choose_pixel_format: unsafe extern "system" fn(Ptr, *const PixelFormatDescriptor) -> i32,
    set_pixel_format: unsafe extern "system" fn(Ptr, i32, *const PixelFormatDescriptor) -> i32,
    create_context: unsafe extern "system" fn(Ptr) -> Ptr,
    delete_context: unsafe extern "system" fn(Ptr) -> i32,
    make_current: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    get_proc_address: unsafe extern "system" fn(*const c_char) -> *const c_void,
}

macro_rules! function {
    ($library:ident, $name:literal) => {
        // SAFETY: the field this initializes has the signature of the named function.
        unsafe { $library.function($name) }
            .ok_or_else(|| format!("the library lacks {}", $name.to_string_lossy()))?
    };
}

impl Wgl {
    fn load() -> Result<Wgl, String> {
        let open = |name| Library::open(&[name]).ok_or_else(|| format!("{name} is not available"));
        let (opengl, user, gdi) = (
            open("opengl32.dll")?,
            open("user32.dll")?,
            open("gdi32.dll")?,
        );
        Ok(Wgl {
            create_window: function!(user, c"CreateWindowExA"),
            get_dc: function!(user, c"GetDC"),
            choose_pixel_format: function!(gdi, c"ChoosePixelFormat"),
            set_pixel_format: function!(gdi, c"SetPixelFormat"),
            create_context: function!(opengl, c"wglCreateContext"),
            delete_context: function!(opengl, c"wglDeleteContext"),
            make_current: function!(opengl, c"wglMakeCurrent"),
            get_proc_address: function!(opengl, c"wglGetProcAddress"),
            opengl,
            _user: user,
            _gdi: gdi,
        })
    }

    /// The device context of a new hidden window.
    fn device_context(&self) -> Result<Ptr, String> {
        // SAFETY: "STATIC" is a system window class; every other argument may be zero.
        let window = unsafe {
            (self.create_window)(
                0,
                c"STATIC".as_ptr(),
                c"g1-gpu".as_ptr(),
                0,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if window.is_null() {
            return Err("can't create the hidden window".into());
        }
        // SAFETY: a live window.
        let dc = unsafe { (self.get_dc)(window) };
        let format = PixelFormatDescriptor {
            size: size_of::<PixelFormatDescriptor>() as u16,
            version: 1,
            flags: DRAW_TO_WINDOW | SUPPORT_OPENGL | DOUBLEBUFFER,
            color_bits: 32,
            ..Default::default()
        };
        // SAFETY: a device context and a complete descriptor.
        let chosen = unsafe { (self.choose_pixel_format)(dc, &format) };
        // SAFETY: as above.
        if chosen == 0 || unsafe { (self.set_pixel_format)(dc, chosen, &format) } == 0 {
            return Err("no pixel format supports OpenGL".into());
        }
        Ok(dc)
    }
}

pub(crate) struct GlContext {
    wgl: Wgl,
    dc: Ptr,
    context: Ptr,
}

// SAFETY: a context and its device context may be used from any thread; the context is current on
// one thread at a time because its owner locks it.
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
        options: &DeviceOptions,
        version: (i32, i32),
    ) -> Result<GlContext, String> {
        if index != 0 {
            return Err("WGL has only adapter 0".into());
        }
        let debug = options.validation && version >= (4, 3);
        let wgl = Wgl::load()?;
        let dc = wgl.device_context()?;
        // A plain context is needed to look up the function that makes a versioned one.
        // SAFETY: the device context has a pixel format.
        let old = unsafe { (wgl.create_context)(dc) };
        // SAFETY: a context made for this device context.
        if old.is_null() || unsafe { (wgl.make_current)(dc, old) } == 0 {
            return Err("OpenGL can't be started".into());
        }
        type CreateContext = unsafe extern "system" fn(Ptr, Ptr, *const i32) -> Ptr;
        // SAFETY: a context is current.
        let symbol = unsafe { (wgl.get_proc_address)(c"wglCreateContextAttribsARB".as_ptr()) };
        let attributes = [
            CONTEXT_MAJOR_VERSION,
            version.0,
            CONTEXT_MINOR_VERSION,
            version.1,
            CONTEXT_PROFILE_MASK,
            CONTEXT_CORE_PROFILE_BIT,
            CONTEXT_FLAGS,
            if debug { CONTEXT_DEBUG_BIT } else { 0 },
            0,
        ];
        let context = if matches!(symbol as isize, -1..=3) {
            null_mut()
        } else {
            // SAFETY: the pointer is `wglCreateContextAttribsARB`, which has this signature.
            let create: CreateContext = unsafe { std::mem::transmute(symbol) };
            // SAFETY: a device context with a pixel format and a terminated list.
            unsafe { create(dc, null_mut(), attributes.as_ptr()) }
        };
        // SAFETY: the plain context is released and deleted once.
        unsafe {
            (wgl.make_current)(null_mut(), null_mut());
            (wgl.delete_context)(old);
        }
        if context.is_null() {
            return Err(format!(
                "the driver doesn't offer OpenGL {}.{}",
                version.0, version.1
            ));
        }
        Ok(GlContext { wgl, dc, context })
    }

    pub(crate) fn for_window(_: &NativeWindow) -> Result<GlContext, String> {
        Err("presenting to windows through WGL is not supported".into())
    }

    pub(crate) fn make_current(&self) -> bool {
        // SAFETY: the context was made for this device context.
        unsafe { (self.wgl.make_current)(self.dc, self.context) != 0 }
    }

    pub(crate) fn release(&self) {
        // SAFETY: releasing is always valid.
        unsafe { (self.wgl.make_current)(null_mut(), null_mut()) };
    }

    /// Looks up an OpenGL function: `wglGetProcAddress` covers everything after OpenGL 1.1,
    /// `opengl32.dll` the rest.
    pub(crate) fn symbol(&self, name: &CStr) -> *const c_void {
        // SAFETY: `name` is a valid C string.
        let pointer = unsafe { (self.wgl.get_proc_address)(name.as_ptr()) };
        if matches!(pointer as isize, -1..=3) {
            return self.wgl.opengl.symbol(name);
        }
        pointer
    }

    pub(crate) fn set_vsync(&self, _: bool) {}

    pub(crate) fn swap(&self) -> bool {
        false
    }

    pub(crate) fn resize(&mut self, _: u32, _: u32) {}

    pub(crate) fn size(&self) -> (u32, u32) {
        (1, 1)
    }
}

impl Drop for GlContext {
    fn drop(&mut self) {
        // SAFETY: the owner released the context. The hidden window stays: only the thread that
        // made it may destroy it.
        unsafe { (self.wgl.delete_context)(self.context) };
    }
}
