//! OpenGL contexts through EGL, loaded at runtime. A headless context runs on an EGL device (or
//! the surfaceless platform) without a window system; a window context belongs to the window's
//! display and draws into its surface. EGL objects of different displays can't share anything.

use std::ffi::{CStr, c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::Arc;

use g1_core::Mutex;

use super::Library;
use crate::device::DeviceOptions;
use crate::window::{NativeHandle, NativeWindow};

const NONE: isize = 0x3038;
const ALPHA_SIZE: i32 = 0x3021;
const BLUE_SIZE: i32 = 0x3022;
const GREEN_SIZE: i32 = 0x3023;
const RED_SIZE: i32 = 0x3024;
const SURFACE_TYPE: i32 = 0x3033;
const RENDERABLE_TYPE: i32 = 0x3040;
const EXTENSIONS: i32 = 0x3055;
const HEIGHT: i32 = 0x3056;
const WIDTH: i32 = 0x3057;
const WINDOW_BIT: i32 = 0x4;
const OPENGL_BIT: i32 = 0x8;
const OPENGL_API: u32 = 0x30A2;
const CONTEXT_MAJOR_VERSION: i32 = 0x3098;
const CONTEXT_MINOR_VERSION: i32 = 0x30FB;
const CONTEXT_PROFILE_MASK: i32 = 0x30FD;
const CONTEXT_CORE_PROFILE_BIT: i32 = 0x1;
const CONTEXT_DEBUG: i32 = 0x31B0;
const PLATFORM_DEVICE: u32 = 0x313F;
const PLATFORM_X11: u32 = 0x31D5;
const PLATFORM_WAYLAND: u32 = 0x31D8;
const PLATFORM_SURFACELESS: u32 = 0x31DD;

type Ptr = *mut c_void;

struct Egl {
    _library: Library,
    get_proc_address: unsafe extern "C" fn(*const c_char) -> *const c_void,
    get_platform_display: unsafe extern "C" fn(u32, Ptr, *const isize) -> Ptr,
    initialize: unsafe extern "C" fn(Ptr, *mut i32, *mut i32) -> u32,
    terminate: unsafe extern "C" fn(Ptr) -> u32,
    query_string: unsafe extern "C" fn(Ptr, i32) -> *const c_char,
    bind_api: unsafe extern "C" fn(u32) -> u32,
    choose_config: unsafe extern "C" fn(Ptr, *const i32, *mut Ptr, i32, *mut i32) -> u32,
    get_config_attrib: unsafe extern "C" fn(Ptr, Ptr, i32, *mut i32) -> u32,
    create_context: unsafe extern "C" fn(Ptr, Ptr, Ptr, *const i32) -> Ptr,
    destroy_context: unsafe extern "C" fn(Ptr, Ptr) -> u32,
    make_current: unsafe extern "C" fn(Ptr, Ptr, Ptr, Ptr) -> u32,
    create_window_surface: unsafe extern "C" fn(Ptr, Ptr, Ptr, *const isize) -> Ptr,
    destroy_surface: unsafe extern "C" fn(Ptr, Ptr) -> u32,
    swap_buffers: unsafe extern "C" fn(Ptr, Ptr) -> u32,
    swap_interval: unsafe extern "C" fn(Ptr, i32) -> u32,
    query_surface: unsafe extern "C" fn(Ptr, Ptr, i32, *mut i32) -> u32,
}

macro_rules! function {
    ($library:ident, $name:literal) => {
        // SAFETY: the field this initializes has the signature of the named function.
        unsafe { $library.function($name) }
            .ok_or_else(|| format!("the library lacks {}", $name.to_string_lossy()))?
    };
}

impl Egl {
    fn load() -> Result<Arc<Egl>, String> {
        let library =
            Library::open(&["libEGL.so.1", "libEGL.so"]).ok_or("libEGL is not installed")?;
        Ok(Arc::new(Egl {
            get_proc_address: function!(library, c"eglGetProcAddress"),
            get_platform_display: function!(library, c"eglGetPlatformDisplay"),
            initialize: function!(library, c"eglInitialize"),
            terminate: function!(library, c"eglTerminate"),
            query_string: function!(library, c"eglQueryString"),
            bind_api: function!(library, c"eglBindAPI"),
            choose_config: function!(library, c"eglChooseConfig"),
            get_config_attrib: function!(library, c"eglGetConfigAttrib"),
            create_context: function!(library, c"eglCreateContext"),
            destroy_context: function!(library, c"eglDestroyContext"),
            make_current: function!(library, c"eglMakeCurrent"),
            create_window_surface: function!(library, c"eglCreatePlatformWindowSurface"),
            destroy_surface: function!(library, c"eglDestroySurface"),
            swap_buffers: function!(library, c"eglSwapBuffers"),
            swap_interval: function!(library, c"eglSwapInterval"),
            query_surface: function!(library, c"eglQuerySurface"),
            _library: library,
        }))
    }

    fn client_extensions(&self) -> String {
        // SAFETY: querying client extensions takes no display; the result is a static string.
        let text = unsafe { (self.query_string)(null_mut(), EXTENSIONS) };
        if text.is_null() {
            return String::new();
        }
        // SAFETY: EGL returns a nul-terminated string.
        unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned()
    }

    /// The displays a headless context can be made on, one per GPU when EGL can list them.
    fn headless_displays(&self) -> Vec<(u32, Ptr)> {
        let extensions = self.client_extensions();
        if extensions.contains("EGL_EXT_platform_device") {
            type QueryDevices = unsafe extern "C" fn(i32, *mut Ptr, *mut i32) -> u32;
            // SAFETY: the name is a valid C string.
            let symbol = unsafe { (self.get_proc_address)(c"eglQueryDevicesEXT".as_ptr()) };
            if !symbol.is_null() {
                // SAFETY: the pointer is `eglQueryDevicesEXT`, which has this signature.
                let query: QueryDevices = unsafe { std::mem::transmute(symbol) };
                let mut devices = [null_mut(); 16];
                let mut count = 0;
                // SAFETY: `devices` has room for the 16 entries asked for.
                if unsafe { query(16, devices.as_mut_ptr(), &mut count) } != 0 && count > 0 {
                    return devices[..count as usize]
                        .iter()
                        .map(|device| (PLATFORM_DEVICE, *device))
                        .collect();
                }
            }
        }
        if extensions.contains("EGL_MESA_platform_surfaceless") {
            return vec![(PLATFORM_SURFACELESS, null_mut())];
        }
        Vec::new()
    }

    fn display(&self, platform: u32, native: Ptr) -> Result<Ptr, String> {
        // SAFETY: `native` is the native object the platform expects, alive for the call.
        let display = unsafe { (self.get_platform_display)(platform, native, null()) };
        // SAFETY: a display from EGL (or null, which `eglInitialize` rejects).
        if display.is_null() || unsafe { (self.initialize)(display, null_mut(), null_mut()) } == 0 {
            return Err("EGL can't open the display".into());
        }
        Ok(display)
    }

    fn configs(&self, display: Ptr, surface_type: i32) -> Vec<Ptr> {
        let attributes = [
            SURFACE_TYPE,
            surface_type,
            RENDERABLE_TYPE,
            OPENGL_BIT,
            RED_SIZE,
            8,
            GREEN_SIZE,
            8,
            BLUE_SIZE,
            8,
            NONE as i32,
        ];
        // Deeper color formats come first, so a short list can miss the 8-bit ones.
        let mut configs = [null_mut(); 256];
        let mut count = 0;
        // SAFETY: the attribute list is terminated and `configs` has room for 64 entries.
        let ok = unsafe {
            (self.choose_config)(
                display,
                attributes.as_ptr(),
                configs.as_mut_ptr(),
                configs.len() as i32,
                &mut count,
            )
        };
        if ok == 0 {
            return Vec::new();
        }
        configs[..count as usize].to_vec()
    }

    fn context(
        &self,
        display: Ptr,
        config: Ptr,
        debug: bool,
        version: (i32, i32),
    ) -> Result<Ptr, String> {
        let attributes = [
            CONTEXT_MAJOR_VERSION,
            version.0,
            CONTEXT_MINOR_VERSION,
            version.1,
            CONTEXT_PROFILE_MASK,
            CONTEXT_CORE_PROFILE_BIT,
            CONTEXT_DEBUG,
            i32::from(debug),
            NONE as i32,
        ];
        // SAFETY: binding an API affects only the calling thread.
        unsafe { (self.bind_api)(OPENGL_API) };
        // SAFETY: the display is initialized and the attribute list terminated.
        let context =
            unsafe { (self.create_context)(display, config, null_mut(), attributes.as_ptr()) };
        if context.is_null() {
            return Err(format!(
                "the driver doesn't offer OpenGL {}.{}",
                version.0, version.1
            ));
        }
        Ok(context)
    }
}

/// How many windows use each window display, so the last one terminates it.
static WINDOW_DISPLAYS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

/// The `wl_egl_window` that gives a Wayland surface a size.
struct WaylandWindow {
    _library: Library,
    window: Ptr,
    destroy: unsafe extern "C" fn(Ptr),
    resize: unsafe extern "C" fn(Ptr, i32, i32, i32, i32),
}

pub(crate) struct GlContext {
    egl: Arc<Egl>,
    display: Ptr,
    context: Ptr,
    surface: Ptr,
    /// Whether `display` belongs to a window.
    windowed: bool,
    wayland: Option<WaylandWindow>,
    size: (u32, u32),
}

// SAFETY: EGL objects may be used from any thread; the context is current on one thread at a time
// because its owner locks it.
unsafe impl Send for GlContext {}

impl GlContext {
    /// Whether this is WebGL 2: OpenGL ES 3.0 shaders, and one context for the device and the
    /// canvas it shows its frames in.
    pub(crate) const WEB: bool = false;

    /// How many headless contexts `headless` can make, one per index.
    pub(crate) fn headless_count() -> Result<usize, String> {
        Ok(Egl::load()?.headless_displays().len())
    }

    pub(crate) fn headless(
        index: usize,
        options: &DeviceOptions,
        version: (i32, i32),
    ) -> Result<GlContext, String> {
        let debug = options.validation && version >= (4, 3);
        let egl = Egl::load()?;
        let (platform, native) = *egl
            .headless_displays()
            .get(index)
            .ok_or("EGL has no such headless device")?;
        let display = egl.display(platform, native)?;
        let config = *egl
            .configs(display, 0)
            .first()
            .ok_or("EGL has no OpenGL configuration")?;
        let context = egl.context(display, config, debug, version)?;
        Ok(GlContext {
            egl,
            display,
            context,
            surface: null_mut(),
            windowed: false,
            wayland: None,
            size: (0, 0),
        })
    }

    /// A context that draws into the window.
    pub(crate) fn for_window(window: &NativeWindow) -> Result<GlContext, String> {
        let egl = Egl::load()?;
        let size = (window.size.0.max(1), window.size.1.max(1));
        let (platform, native_display) = match window.handle {
            NativeHandle::Wayland { display, .. } => (PLATFORM_WAYLAND, display),
            NativeHandle::Xlib { display, .. } => (PLATFORM_X11, display),
            _ => return Err("this window system has no EGL surfaces".into()),
        };
        let display = {
            let mut displays = WINDOW_DISPLAYS.lock();
            let display = egl.display(platform, native_display)?;
            match displays.iter_mut().find(|d| d.0 == display as usize) {
                Some(entry) => entry.1 += 1,
                None => displays.push((display as usize, 1)),
            }
            display
        };
        // From here on `drop` releases whatever was made.
        let mut context = GlContext {
            egl,
            display,
            context: null_mut(),
            surface: null_mut(),
            windowed: true,
            wayland: None,
            size,
        };
        // EGL takes a pointer to an X window id, which has to outlive the call.
        let mut xwindow: std::ffi::c_ulong = match window.handle {
            NativeHandle::Xlib { window, .. } => window as std::ffi::c_ulong,
            _ => 0,
        };
        let native_window: Ptr = match window.handle {
            NativeHandle::Wayland { surface, .. } => {
                let wayland = wayland_window(surface, size)?;
                let pointer = wayland.window;
                context.wayland = Some(wayland);
                pointer
            }
            NativeHandle::Xlib { .. } => (&raw mut xwindow).cast(),
            _ => return Err("this window system has no EGL surfaces".into()),
        };
        let egl = context.egl.clone();
        // An X window accepts only configurations of its visual, and an alpha channel makes the
        // compositor blend the frame with what is behind the window: only a transparent window
        // wants one, of 8 bits, as deeper color formats have as few as 2.
        let wanted_alpha = if window.transparent { 8 } else { 0 };
        for config in egl.configs(display, WINDOW_BIT) {
            let mut alpha = 0;
            // SAFETY: a config of this display.
            unsafe { (egl.get_config_attrib)(display, config, ALPHA_SIZE, &mut alpha) };
            if alpha != wanted_alpha {
                continue;
            }
            // SAFETY: the native window matches the display's platform and outlives the surface.
            let surface =
                unsafe { (egl.create_window_surface)(display, config, native_window, null()) };
            if !surface.is_null() {
                context.surface = surface;
                context.context = egl.context(display, config, false, (3, 3))?;
                return Ok(context);
            }
        }
        Err("no EGL configuration fits the window".into())
    }

    pub(crate) fn make_current(&self) -> bool {
        // SAFETY: binding an API affects only the calling thread.
        unsafe { (self.egl.bind_api)(OPENGL_API) };
        // SAFETY: the objects belong to `display`; headless contexts need no surface.
        unsafe {
            (self.egl.make_current)(self.display, self.surface, self.surface, self.context) != 0
        }
    }

    pub(crate) fn release(&self) {
        // SAFETY: the API is bound per thread, and releasing needs the one the context uses.
        unsafe {
            (self.egl.bind_api)(OPENGL_API);
            (self.egl.make_current)(self.display, null_mut(), null_mut(), null_mut());
        }
    }

    /// Looks up an OpenGL function; EGL's pointers work with every context.
    pub(crate) fn symbol(&self, name: &CStr) -> *const c_void {
        // SAFETY: `name` is a valid C string.
        unsafe { (self.egl.get_proc_address)(name.as_ptr()) }
    }

    /// Call with the context current.
    pub(crate) fn set_vsync(&self, vsync: bool) {
        // SAFETY: the display's current surface is this context's.
        unsafe { (self.egl.swap_interval)(self.display, i32::from(vsync)) };
    }

    pub(crate) fn swap(&self) -> bool {
        // SAFETY: the surface belongs to the display and is current.
        unsafe { (self.egl.swap_buffers)(self.display, self.surface) != 0 }
    }

    pub(crate) fn resize(&mut self, width: u32, height: u32) {
        self.size = (width.max(1), height.max(1));
        if let Some(wayland) = &self.wayland {
            // SAFETY: the window is alive; the size takes effect at the next swap.
            unsafe {
                (wayland.resize)(wayland.window, self.size.0 as i32, self.size.1 as i32, 0, 0)
            };
        }
    }

    /// The surface's size: X11 follows the window by itself, Wayland is told through `resize`.
    pub(crate) fn size(&self) -> (u32, u32) {
        if self.wayland.is_some() || self.surface.is_null() {
            return self.size;
        }
        let (mut width, mut height) = (0, 0);
        // SAFETY: the surface belongs to the display.
        unsafe {
            (self.egl.query_surface)(self.display, self.surface, WIDTH, &mut width);
            (self.egl.query_surface)(self.display, self.surface, HEIGHT, &mut height);
        }
        (width.max(1) as u32, height.max(1) as u32)
    }
}

fn wayland_window(surface: Ptr, size: (u32, u32)) -> Result<WaylandWindow, String> {
    let library = Library::open(&["libwayland-egl.so.1", "libwayland-egl.so"])
        .ok_or("libwayland-egl is not installed")?;
    type Create = unsafe extern "C" fn(Ptr, i32, i32) -> Ptr;
    let create: Create = function!(library, c"wl_egl_window_create");
    let destroy = function!(library, c"wl_egl_window_destroy");
    let resize = function!(library, c"wl_egl_window_resize");
    // SAFETY: `surface` is a live `wl_surface`.
    let window = unsafe { create(surface, size.0 as i32, size.1 as i32) };
    if window.is_null() {
        return Err("wl_egl_window_create failed".into());
    }
    Ok(WaylandWindow {
        _library: library,
        window,
        destroy,
        resize,
    })
}

impl Drop for GlContext {
    fn drop(&mut self) {
        // SAFETY: the objects were made on `display` and are destroyed once; the owner released
        // the context. Headless displays are shared by devices and stay initialized.
        unsafe {
            if !self.surface.is_null() {
                (self.egl.destroy_surface)(self.display, self.surface);
            }
            if !self.context.is_null() {
                (self.egl.destroy_context)(self.display, self.context);
            }
            if let Some(wayland) = &self.wayland {
                (wayland.destroy)(wayland.window);
            }
        }
        if !self.windowed {
            return;
        }
        let mut displays = WINDOW_DISPLAYS.lock();
        if let Some(index) = displays.iter().position(|d| d.0 == self.display as usize) {
            displays[index].1 -= 1;
            if displays[index].1 == 0 {
                displays.remove(index);
                // SAFETY: nothing of this display is in use; the window that owns the native
                // display outlives this context.
                unsafe { (self.egl.terminate)(self.display) };
            }
        }
    }
}
