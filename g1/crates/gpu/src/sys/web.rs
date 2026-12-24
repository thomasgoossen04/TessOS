//! OpenGL through WebGL 2. `web/g1-gpu.js` implements the functions under their OpenGL names, with
//! integer names for its objects, so the OpenGL backend calls them like any driver's. There are no
//! shared libraries to load, so Vulkan never opens.

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_void};

use crate::device::DeviceOptions;
use crate::window::NativeWindow;

pub(crate) struct Library;

impl Library {
    pub(crate) fn open(_: &[&str]) -> Option<Library> {
        None
    }

    pub(crate) fn symbol(&self, _: &CStr) -> *const c_void {
        std::ptr::null()
    }
}

pub(crate) fn vulkan_library_names() -> &'static [&'static str] {
    &[]
}

#[link(wasm_import_module = "g1_gpu")]
unsafe extern "C" {
    /// Makes a context and returns its id, or 0. With `page` it is the one of the page's canvas,
    /// which one device at a time can have.
    safe fn open_context(page: bool) -> u32;
    safe fn close_context(id: u32);
    /// False when the context is lost.
    safe fn make_current(id: u32) -> bool;
    /// The id of the context of the page's canvas, or 0.
    safe fn page_context() -> u32;
    pub(crate) safe fn resize_canvas(width: u32, height: u32);
    pub(crate) safe fn canvas_width() -> u32;
    pub(crate) safe fn canvas_height() -> u32;
    /// Writes a string of the current context, up to `capacity` bytes, and returns its length.
    fn get_string(name: u32, out: *mut u8, capacity: usize) -> usize;
}

/// Declares the OpenGL functions the page provides, and `address`, which finds one by name.
macro_rules! calls {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        #[link(wasm_import_module = "g1_gpu")]
        #[allow(non_snake_case)]
        unsafe extern "C" {
            $(fn $name($(_: $arg),*) $(-> $ret)?;)*
        }

        fn address(name: &str) -> *const c_void {
            match name {
                $(stringify!($name) => {
                    $name as unsafe extern "C" fn($($arg),*) $(-> $ret)? as *const c_void
                })*
                _ => std::ptr::null(),
            }
        }
    };
}

calls! {
    glGetError: fn() -> u32;
    glGetIntegerv: fn(u32, *mut i32);
    glGetIntegeri_v: fn(u32, u32, *mut i32);
    glEnable: fn(u32);
    glDisable: fn(u32);
    glEnablei: fn(u32, u32);
    glDisablei: fn(u32, u32);
    glPixelStorei: fn(u32, i32);
    glFlush: fn();
    glFinish: fn();
    glFenceSync: fn(u32, u32) -> *mut c_void;
    glClientWaitSync: fn(*mut c_void, u32, u64) -> u32;
    glDeleteSync: fn(*mut c_void);
    glGenBuffers: fn(i32, *mut u32);
    glDeleteBuffers: fn(i32, *const u32);
    glBufferData: fn(u32, isize, *const c_void, u32);
    glBufferSubData: fn(u32, isize, isize, *const c_void);
    glGetBufferSubData: fn(u32, isize, isize, *mut c_void);
    glCopyBufferSubData: fn(u32, u32, isize, isize, isize);
    glBindBuffer: fn(u32, u32);
    glBindBufferRange: fn(u32, u32, u32, isize, isize);
    glGenTextures: fn(i32, *mut u32);
    glDeleteTextures: fn(i32, *const u32);
    glTexParameteri: fn(u32, u32, i32);
    glTexSubImage2D: fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    glGetTexImage: fn(u32, i32, u32, u32, *mut c_void);
    glBindTexture: fn(u32, u32);
    glGenSamplers: fn(i32, *mut u32);
    glDeleteSamplers: fn(i32, *const u32);
    glSamplerParameteri: fn(u32, u32, i32);
    glSamplerParameterf: fn(u32, u32, f32);
    glBindSampler: fn(u32, u32);
    glCreateShader: fn(u32) -> u32;
    glShaderSource: fn(u32, i32, *const *const c_char, *const i32);
    glCompileShader: fn(u32);
    glGetShaderiv: fn(u32, u32, *mut i32);
    glGetShaderInfoLog: fn(u32, i32, *mut i32, *mut c_char);
    glDeleteShader: fn(u32);
    glCreateProgram: fn() -> u32;
    glAttachShader: fn(u32, u32);
    glLinkProgram: fn(u32);
    glGetProgramiv: fn(u32, u32, *mut i32);
    glGetProgramInfoLog: fn(u32, i32, *mut i32, *mut c_char);
    glDeleteProgram: fn(u32);
    glUseProgram: fn(u32);
    glGenVertexArrays: fn(i32, *mut u32);
    glDeleteVertexArrays: fn(i32, *const u32);
    glBindVertexArray: fn(u32);
    glGenFramebuffers: fn(i32, *mut u32);
    glDeleteFramebuffers: fn(i32, *const u32);
    glBindFramebuffer: fn(u32, u32);
    glFramebufferTexture: fn(u32, u32, u32, i32);
    glDrawBuffers: fn(i32, *const u32);
    glClearBufferfv: fn(u32, i32, *const f32);
    glClearBufferuiv: fn(u32, i32, *const u32);
    glBlitFramebuffer: fn(i32, i32, i32, i32, i32, i32, i32, i32, u32, u32);
    glDepthRange: fn(f64, f64);
    glScissor: fn(i32, i32, i32, i32);
    glCullFace: fn(u32);
    glFrontFace: fn(u32);
    glDepthMask: fn(u8);
    glDepthFunc: fn(u32);
    glActiveTexture: fn(u32);
    glTexImage2D: fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    glViewport: fn(i32, i32, i32, i32);
    glBlendFuncSeparate: fn(u32, u32, u32, u32);
    glReadBuffer: fn(u32);
    glEnableVertexAttribArray: fn(u32);
    glVertexAttribPointer: fn(u32, i32, u32, u8, i32, *const c_void);
    glVertexAttribIPointer: fn(u32, i32, u32, i32, *const c_void);
    glVertexAttribDivisor: fn(u32, u32);
    glDrawArraysInstanced: fn(u32, i32, i32, i32);
    glDrawElementsInstancedBaseVertex: fn(u32, i32, u32, *const c_void, i32, i32);
    glGetUniformLocation: fn(u32, *const c_char) -> i32;
    glUniform1i: fn(i32, i32);
    glUniform1ui: fn(i32, u32);
    glGetUniformBlockIndex: fn(u32, *const c_char) -> u32;
    glUniformBlockBinding: fn(u32, u32, u32);
}

/// `glGetString`: the text is valid until the next call.
unsafe extern "C" fn string(name: u32) -> *const u8 {
    thread_local! {
        static LATEST: RefCell<CString> = RefCell::default();
    }
    let mut text = vec![0; 256];
    // SAFETY: the page writes at most as many bytes as `text` has.
    let length = unsafe { get_string(name, text.as_mut_ptr(), text.len()) };
    text.truncate(length);
    text.retain(|&byte| byte != 0);
    LATEST.with_borrow_mut(|latest| {
        *latest = CString::new(text).unwrap_or_default();
        latest.as_ptr().cast()
    })
}

pub(crate) struct GlContext {
    id: u32,
    /// The context a surface sees belongs to the device.
    borrowed: bool,
}

impl GlContext {
    pub(crate) const WEB: bool = true;

    pub(crate) fn headless_count() -> Result<usize, String> {
        Ok(1)
    }

    pub(crate) fn headless(
        index: usize,
        options: &DeviceOptions,
        version: (i32, i32),
    ) -> Result<GlContext, String> {
        if index != 0 || version > (3, 3) {
            return Err("WebGL offers one device, without compute".into());
        }
        match open_context(options.present) {
            0 => Err("the browser gives no WebGL 2 context".into()),
            id => Ok(GlContext {
                id,
                borrowed: false,
            }),
        }
    }

    pub(crate) fn for_window(_: &NativeWindow) -> Result<GlContext, String> {
        match page_context() {
            0 => Err("only a device opened with `present` draws to the page".into()),
            id => Ok(GlContext { id, borrowed: true }),
        }
    }

    pub(crate) fn make_current(&self) -> bool {
        make_current(self.id)
    }

    pub(crate) fn release(&self) {}

    pub(crate) fn symbol(&self, name: &CStr) -> *const c_void {
        if name == c"glGetString" {
            return string as unsafe extern "C" fn(u32) -> *const u8 as *const c_void;
        }
        name.to_str().map_or(std::ptr::null(), address)
    }

    pub(crate) fn set_vsync(&self, _: bool) {}

    /// The browser shows the canvas after the page's code has run.
    pub(crate) fn swap(&self) -> bool {
        true
    }

    pub(crate) fn resize(&mut self, width: u32, height: u32) {
        resize_canvas(width, height);
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        (canvas_width(), canvas_height())
    }
}

impl Drop for GlContext {
    fn drop(&mut self) {
        if !self.borrowed {
            close_context(self.id);
        }
    }
}
