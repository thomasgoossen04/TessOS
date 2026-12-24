//! The OpenGL backend. One context per device, made current by whichever thread holds its
//! lock, so every method may be called from any thread. Objects dropped while the context isn't
//! current are queued and deleted the next time it is.

mod record;
mod surface;

#[allow(clippy::all, unreachable_pub)]
mod gl;

use std::collections::VecDeque;
use std::ffi::{CStr, c_char, c_void};
use std::ops::Deref;
use std::sync::Arc;
use std::time::{Duration, Instant};

use g1_core::{Mutex, MutexGuard};

use crate::backend::{Acquired, Backend, Native, cast};
use crate::commands::CommandList;
use crate::device::{
    AdapterInfo, AdapterKind, BackendKind, Capabilities, DeviceOptions, PowerPreference,
};
use crate::error::{Error, Result, invalid};
use crate::resource::{
    AccelDesc, BufferOptions, PipelineDesc, RasterOptions, SamplerOptions, SurfaceOptions,
    TextureOptions,
};
use crate::shader::{BindingKind, ShaderModule};
use crate::sys::GlContext;
use crate::types::{AddressMode, Filter, Format, VertexFormat};
use crate::window::NativeWindow;
use gl::Gl;

enum Garbage {
    Buffer(u32),
    Texture(u32),
    Sampler(u32),
    Program(u32),
    VertexArray(u32),
}

/// What the lock protects: the context and everything tied to its command stream.
struct State {
    context: GlContext,
    /// Fences of the submissions that may still be running, oldest first.
    fences: VecDeque<(u64, usize)>,
    submitted: u64,
    completed: u64,
}

struct Shared {
    gl: Gl,
    compute: Option<gl::Compute>,
    native: Option<gl::NativeDraw>,
    state: Mutex<State>,
    garbage: Mutex<Vec<Garbage>>,
    /// The debug callback writes here, so it is boxed to keep its address.
    messages: Box<Mutex<Vec<String>>>,
}

/// The context, current on this thread until dropped.
struct Current<'a> {
    state: MutexGuard<'a, State>,
    gl: &'a Gl,
    compute: Option<&'a gl::Compute>,
    native: Option<&'a gl::NativeDraw>,
}

impl Deref for Current<'_> {
    type Target = Gl;

    fn deref(&self) -> &Gl {
        self.gl
    }
}

impl Drop for Current<'_> {
    fn drop(&mut self) {
        self.state.context.release();
    }
}

impl Shared {
    fn current(&self) -> Result<Current<'_>> {
        let state = self.state.lock();
        if !state.context.make_current() {
            return Err(Error::DeviceLost);
        }
        let current = Current {
            state,
            gl: &self.gl,
            compute: self.compute.as_ref(),
            native: self.native.as_ref(),
        };
        current.collect(std::mem::take(&mut *self.garbage.lock()));
        Ok(current)
    }

    fn retire(&self, garbage: Garbage) {
        self.garbage.lock().push(garbage);
    }
}

impl Current<'_> {
    fn collect(&self, garbage: Vec<Garbage>) {
        for item in garbage {
            // SAFETY: the context is current and each name is deleted once.
            unsafe {
                match item {
                    Garbage::Buffer(name) => (self.delete_buffers)(1, &name),
                    Garbage::Texture(name) => (self.delete_textures)(1, &name),
                    Garbage::Sampler(name) => (self.delete_samplers)(1, &name),
                    Garbage::Program(name) => (self.delete_program)(name),
                    Garbage::VertexArray(name) => (self.delete_vertex_arrays)(1, &name),
                }
            }
        }
    }

    /// Reports the first error since the last check and clears the rest.
    fn check(&self, call: &'static str) -> Result<()> {
        // SAFETY: the context is current.
        let first = unsafe { (self.get_error)() };
        if first == gl::NO_ERROR {
            return Ok(());
        }
        // SAFETY: as above. The bound stops a lost context from looping forever.
        (0..16)
            .take_while(|_| unsafe { (self.get_error)() } != gl::NO_ERROR)
            .count();
        Err(match first {
            gl::OUT_OF_MEMORY => Error::OutOfMemory,
            gl::CONTEXT_LOST => Error::DeviceLost,
            code => Error::Backend {
                call,
                code: code as i32,
            },
        })
    }

    /// Whether the GPU has finished `ticket`, waiting up to `timeout_ns` for it.
    fn poll(&mut self, ticket: u64, timeout_ns: u64) -> Result<bool> {
        if ticket <= self.state.completed {
            return Ok(true);
        }
        let Some(&(_, fence)) = self.state.fences.iter().find(|f| f.0 >= ticket) else {
            return Err(invalid("waiting for work that was never submitted"));
        };
        // SAFETY: the context is current and the fence has not been deleted.
        let status = unsafe {
            (self.client_wait_sync)(
                fence as *mut c_void,
                gl::SYNC_FLUSH_COMMANDS_BIT,
                timeout_ns,
            )
        };
        match status {
            gl::WAIT_FAILED => return Err(Error::DeviceLost),
            gl::TIMEOUT_EXPIRED => return Ok(false),
            _ => {}
        }
        self.finished(ticket);
        Ok(true)
    }

    /// Notes that the GPU is done with `ticket` and what came before it.
    fn finished(&mut self, ticket: u64) {
        while let Some(&(done, fence)) = self.state.fences.front() {
            if done > ticket {
                break;
            }
            self.state.fences.pop_front();
            self.state.completed = done;
            // SAFETY: the context is current and the fence is deleted once.
            unsafe { (self.delete_sync)(fence as *mut c_void) };
        }
    }

    fn integer(&self, name: u32) -> u32 {
        let mut value = 0;
        // SAFETY: the context is current and `name` is a single integer state.
        unsafe { (self.get_integerv)(name, &mut value) };
        value.max(0) as u32
    }

    fn string(&self, name: u32) -> String {
        // SAFETY: the context is current.
        let text = unsafe { (self.get_string)(name) };
        if text.is_null() {
            return String::new();
        }
        // SAFETY: OpenGL returns a nul-terminated string.
        unsafe { CStr::from_ptr(text.cast()) }
            .to_string_lossy()
            .into_owned()
    }
}

struct Buffer {
    shared: Arc<Shared>,
    name: u32,
    size: u64,
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.shared.retire(Garbage::Buffer(self.name));
    }
}

/// A texture's name, shared by the handles to a surface's frame image.
struct TextureName {
    shared: Arc<Shared>,
    name: u32,
}

impl Drop for TextureName {
    fn drop(&mut self) {
        self.shared.retire(Garbage::Texture(self.name));
    }
}

#[derive(Clone)]
struct Texture {
    object: Arc<TextureName>,
    format: Format,
    width: u32,
    height: u32,
}

struct Sampler {
    shared: Arc<Shared>,
    name: u32,
}

impl Drop for Sampler {
    fn drop(&mut self) {
        self.shared.retire(Garbage::Sampler(self.name));
    }
}

struct Pipeline {
    shared: Arc<Shared>,
    shader: &'static ShaderModule,
    program: u32,
    raster: Option<Raster>,
}

struct Raster {
    base_instance: i32,
    vertex_array: u32,
    options: RasterOptions,
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        self.shared.retire(Garbage::Program(self.program));
        if let Some(raster) = &self.raster {
            self.shared
                .retire(Garbage::VertexArray(raster.vertex_array));
        }
    }
}

/// The internal format, and the format and type of the bytes a texture is copied from and to.
fn texel_format(format: Format) -> (u32, u32, u32) {
    match format {
        Format::Rgba8Unorm => (gl::RGBA8, gl::RGBA, gl::UNSIGNED_BYTE),
        Format::Rgba8Srgb => (gl::SRGB8_ALPHA8, gl::RGBA, gl::UNSIGNED_BYTE),
        Format::Bgra8Unorm => (gl::RGBA8, gl::BGRA, gl::UNSIGNED_BYTE),
        Format::Bgra8Srgb => (gl::SRGB8_ALPHA8, gl::BGRA, gl::UNSIGNED_BYTE),
        Format::Rgba16Float => (gl::RGBA16F, gl::RGBA, gl::HALF_FLOAT),
        Format::Rgba32Float => (gl::RGBA32F, gl::RGBA, gl::FLOAT),
        Format::R8Unorm => (gl::R8, gl::RED, gl::UNSIGNED_BYTE),
        Format::Rg8Unorm => (gl::RG8, gl::RG, gl::UNSIGNED_BYTE),
        Format::R16Float => (gl::R16F, gl::RED, gl::HALF_FLOAT),
        Format::R32Float => (gl::R32F, gl::RED, gl::FLOAT),
        Format::Rg32Float => (gl::RG32F, gl::RG, gl::FLOAT),
        Format::R32Uint => (gl::R32UI, gl::RED_INTEGER, gl::UNSIGNED_INT),
        Format::Depth32Float => (gl::DEPTH_COMPONENT32F, gl::DEPTH_COMPONENT, gl::FLOAT),
    }
}

/// Components, type, normalized and integer of a vertex attribute.
fn attribute_format(format: VertexFormat) -> (i32, u32, bool, bool) {
    match format {
        VertexFormat::Float32 => (1, gl::FLOAT, false, false),
        VertexFormat::Float32x2 => (2, gl::FLOAT, false, false),
        VertexFormat::Float32x3 => (3, gl::FLOAT, false, false),
        VertexFormat::Float32x4 => (4, gl::FLOAT, false, false),
        VertexFormat::Uint32 => (1, gl::UNSIGNED_INT, false, true),
        VertexFormat::Sint32 => (1, gl::INT, false, true),
        VertexFormat::Unorm8x4 => (4, gl::UNSIGNED_BYTE, true, false),
    }
}

fn wrap_mode(mode: AddressMode) -> u32 {
    match mode {
        AddressMode::Repeat => gl::REPEAT,
        AddressMode::MirrorRepeat => gl::MIRRORED_REPEAT,
        AddressMode::ClampToEdge => gl::CLAMP_TO_EDGE,
    }
}

impl Current<'_> {
    fn compile(&self, stage: u32, source: &str) -> Result<u32> {
        let version = if GlContext::WEB {
            "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;"
        } else if self.compute.is_none() {
            "#version 330 core"
        } else {
            "#version 430 core"
        };
        let adjusted;
        let source = if self.native.is_none() {
            adjusted = source.replacen("#version 460 core", version, 1);
            &adjusted
        } else {
            source
        };
        // SAFETY: the context is current; the source pointer and length describe `source`, and the
        // log buffer is as long as the size passed.
        unsafe {
            let shader = (self.create_shader)(stage);
            let pointer: *const c_char = source.as_ptr().cast();
            let length = source.len() as i32;
            (self.shader_source)(shader, 1, &pointer, &length);
            (self.compile_shader)(shader);
            let mut status = 0;
            (self.get_shaderiv)(shader, gl::COMPILE_STATUS, &mut status);
            if status == 0 {
                let mut size = 0;
                (self.get_shaderiv)(shader, gl::INFO_LOG_LENGTH, &mut size);
                let mut log = vec![0u8; size.max(0) as usize];
                (self.get_shader_info_log)(shader, size, &mut size, log.as_mut_ptr().cast());
                (self.delete_shader)(shader);
                return Err(Error::Shader {
                    message: String::from_utf8_lossy(&log[..size.max(0) as usize]).into_owned(),
                });
            }
            Ok(shader)
        }
    }

    fn link(&self, stages: &[(u32, &str)]) -> Result<u32> {
        let mut shaders = Vec::new();
        for &(stage, source) in stages {
            match self.compile(stage, source) {
                Ok(shader) => shaders.push(shader),
                Err(error) => {
                    // SAFETY: the shaders compiled so far are deleted once.
                    shaders
                        .iter()
                        .for_each(|&s| unsafe { (self.delete_shader)(s) });
                    return Err(error);
                }
            }
        }
        // SAFETY: the context is current and the shaders are compiled; the log buffer is as long
        // as the size passed.
        unsafe {
            let program = (self.create_program)();
            for &shader in &shaders {
                (self.attach_shader)(program, shader);
            }
            (self.link_program)(program);
            shaders.iter().for_each(|&s| (self.delete_shader)(s));
            let mut status = 0;
            (self.get_programiv)(program, gl::LINK_STATUS, &mut status);
            if status == 0 {
                let mut size = 0;
                (self.get_programiv)(program, gl::INFO_LOG_LENGTH, &mut size);
                let mut log = vec![0u8; size.max(0) as usize];
                (self.get_program_info_log)(program, size, &mut size, log.as_mut_ptr().cast());
                (self.delete_program)(program);
                return Err(Error::Shader {
                    message: String::from_utf8_lossy(&log[..size.max(0) as usize]).into_owned(),
                });
            }
            Ok(program)
        }
    }

    fn raster(&self, program: u32, shader: &ShaderModule, options: &RasterOptions) -> Raster {
        let mut vertex_array = 0;
        let mut base_instance = -1;
        // SAFETY: the program is linked and all names are nul-terminated.
        unsafe {
            (self.gen_vertex_arrays)(1, &mut vertex_array);
            if self.native.is_none() {
                base_instance = (self.get_uniform_location)(program, c"g1BaseInstance".as_ptr());
            }
            if self.compute.is_none() {
                (self.use_program)(program);
                for unit in 0..shader.texture_units.len() {
                    let name = format!("t{unit}\0");
                    let location = (self.get_uniform_location)(program, name.as_ptr().cast());
                    (self.uniform_1i)(location, unit as i32);
                }
                let buffers = shader.bindings.iter().filter(|b| is_buffer(b.kind)).count();
                for slot in 0..buffers + usize::from(shader.push_constant_size > 0) {
                    let name = format!("U{slot}\0");
                    let index = (self.get_uniform_block_index)(program, name.as_ptr().cast());
                    if index != u32::MAX {
                        (self.uniform_block_binding)(program, index, slot as u32);
                    }
                }
            }
        }
        Raster {
            vertex_array,
            base_instance,
            options: options.clone(),
        }
    }
}

/// The GLSL of an entry point; empty means OpenGL can't run it.
fn source(shader: &ShaderModule, entry: &str) -> Result<&'static str> {
    let glsl = shader.entry(entry).map_or("", |e| e.glsl);
    if glsl.is_empty() {
        return Err(Error::Unsupported {
            what: "ray queries and ray tracing on OpenGL",
        });
    }
    Ok(glsl)
}

unsafe extern "system" fn debug_message(
    _source: u32,
    kind: u32,
    _id: u32,
    severity: u32,
    length: i32,
    message: *const c_char,
    messages: *mut c_void,
) {
    let problem = matches!(
        kind,
        gl::DEBUG_TYPE_ERROR | gl::DEBUG_TYPE_UNDEFINED_BEHAVIOR
    ) || severity == gl::DEBUG_SEVERITY_HIGH;
    if !problem {
        return;
    }
    // SAFETY: OpenGL passes `length` bytes of message.
    let text = unsafe { std::slice::from_raw_parts(message.cast::<u8>(), length.max(0) as usize) };
    // SAFETY: the pointer is the boxed list given to the callback, alive as long as the context.
    let messages = unsafe { &*messages.cast::<Mutex<Vec<String>>>() };
    messages
        .lock()
        .push(String::from_utf8_lossy(text).into_owned());
}

/// How suitable a renderer is, from its name: OpenGL doesn't say what kind of device it is.
fn adapter_kind(renderer: &str) -> AdapterKind {
    let name = renderer.to_lowercase();
    if ["llvmpipe", "softpipe", "software", "swrast"]
        .iter()
        .any(|s| name.contains(s))
    {
        AdapterKind::Cpu
    } else if name.contains("nvidia") || name.contains("geforce") || name.contains("quadro") {
        AdapterKind::DiscreteGpu
    } else if name.contains("intel") && !name.contains("arc") {
        AdapterKind::IntegratedGpu
    } else {
        AdapterKind::Other
    }
}

fn rank(kind: AdapterKind, power: PowerPreference) -> u32 {
    let (first, last) = match power {
        PowerPreference::HighPerformance => (AdapterKind::DiscreteGpu, AdapterKind::IntegratedGpu),
        PowerPreference::LowPower => (AdapterKind::IntegratedGpu, AdapterKind::DiscreteGpu),
    };
    match kind {
        k if k == first => 0,
        AdapterKind::Cpu => 3,
        k if k == last => 2,
        _ => 1,
    }
}

pub(crate) struct OpenGl {
    shared: Arc<Shared>,
    capabilities: Capabilities,
}

fn open_adapter(
    index: usize,
    options: &DeviceOptions,
    backend: BackendKind,
) -> std::result::Result<OpenGl, String> {
    let compat = backend == BackendKind::OpenGlCompat;
    let version = if compat { (3, 3) } else { (4, 3) };
    let context = GlContext::headless(index, options, version)?;
    if !context.make_current() {
        return Err("the context can't be made current".into());
    }
    let gl = Gl::load(&|name| context.symbol(name));
    let gl = match gl {
        Ok(gl) => gl,
        Err(missing) => {
            context.release();
            return Err(format!("the driver lacks {missing}"));
        }
    };
    let mut major = 0;
    let mut minor = 0;
    // SAFETY: the current context exposes both version numbers as single integers.
    unsafe {
        (gl.get_integerv)(gl::MAJOR_VERSION, &mut major);
        (gl.get_integerv)(gl::MINOR_VERSION, &mut minor);
    }
    if (major, minor) < version {
        context.release();
        return Err(format!(
            "OpenGL {major}.{minor} is older than {}.{}",
            version.0, version.1
        ));
    }
    let load = |name: &CStr| context.symbol(name);
    let compute = (!compat).then(|| gl::Compute::load(&load)).transpose();
    let native = (!compat && (major, minor) >= (4, 6))
        .then(|| gl::NativeDraw::load(&load).ok())
        .flatten();
    context.release();
    let shared = Arc::new(Shared {
        compute: compute.map_err(|name| format!("the driver lacks {name}"))?,
        native,
        gl,
        state: Mutex::new(State {
            context,
            fences: VecDeque::new(),
            submitted: 0,
            completed: 0,
        }),
        garbage: Mutex::new(Vec::new()),
        messages: Box::new(Mutex::new(Vec::new())),
    });
    let current = shared.current().map_err(|e| e.to_string())?;
    let mut workgroup = [0u32; 3];
    // SAFETY: the context is current; the callback's data lives in `shared`, which outlives it.
    unsafe {
        if let Some(compute) = current.compute {
            for (axis, size) in workgroup.iter_mut().enumerate() {
                let mut value = 0;
                (current.get_integer_indexedv)(
                    gl::MAX_COMPUTE_WORK_GROUP_SIZE,
                    axis as u32,
                    &mut value,
                );
                *size = value.max(0) as u32;
            }
            if options.validation {
                (current.enable)(gl::DEBUG_OUTPUT);
                (current.enable)(gl::DEBUG_OUTPUT_SYNCHRONOUS);
                let messages: *const Mutex<Vec<String>> = &*shared.messages;
                (compute.debug_message_callback)(debug_message, messages.cast());
            }
        }
        (current.pixel_storei)(gl::UNPACK_ALIGNMENT, 1);
        (current.pixel_storei)(gl::PACK_ALIGNMENT, 1);
        if let Some(native) = current.native {
            (native.clip_control)(gl::LOWER_LEFT, gl::ZERO_TO_ONE);
        }
        (current.enable)(gl::FRAMEBUFFER_SRGB);
    }
    let renderer = current.string(gl::RENDERER);
    let capabilities = Capabilities {
        backend,
        adapter_kind: adapter_kind(&renderer),
        device_name: renderer,
        max_push_constant_size: 256,
        max_texture_size: current.integer(gl::MAX_TEXTURE_SIZE),
        max_workgroup_size: workgroup,
        max_workgroup_invocations: if compat {
            0
        } else {
            current.integer(gl::MAX_COMPUTE_WORK_GROUP_INVOCATIONS)
        },
        acceleration_structures: false,
        ray_query: false,
        ray_tracing_pipeline: false,
    };
    current.check("context setup").map_err(|e| e.to_string())?;
    drop(current);
    Ok(OpenGl {
        shared,
        capabilities,
    })
}

fn no_backend(reason: String) -> Error {
    Error::NoBackend { reason }
}

pub(crate) fn open(options: &DeviceOptions) -> Result<OpenGl> {
    if options.backend == BackendKind::Auto {
        return open(&DeviceOptions {
            backend: BackendKind::OpenGl,
            ..options.clone()
        })
        .or_else(|_| {
            open(&DeviceOptions {
                backend: BackendKind::OpenGlCompat,
                ..options.clone()
            })
        });
    }
    if let Some(index) = options.adapter {
        return open_adapter(index, options, options.backend).map_err(no_backend);
    }
    let count = GlContext::headless_count().map_err(no_backend)?;
    let mut best: Option<OpenGl> = None;
    let mut reason = "no OpenGL device".to_string();
    for index in 0..count {
        match open_adapter(index, options, options.backend) {
            Ok(found) => {
                let better = best.as_ref().is_none_or(|best| {
                    rank(found.capabilities.adapter_kind, options.power)
                        < rank(best.capabilities.adapter_kind, options.power)
                });
                let preferred = rank(found.capabilities.adapter_kind, options.power) == 0;
                if better {
                    best = Some(found);
                }
                // Trying further devices costs time and makes some drivers print warnings.
                if preferred {
                    break;
                }
            }
            Err(error) => reason = error,
        }
    }
    best.ok_or_else(|| no_backend(reason))
}

pub(crate) fn adapters(backend: BackendKind) -> Result<Vec<AdapterInfo>> {
    if backend == BackendKind::Auto {
        let devices = adapters(BackendKind::OpenGl)?;
        return if devices.is_empty() {
            adapters(BackendKind::OpenGlCompat)
        } else {
            Ok(devices)
        };
    }
    let count = GlContext::headless_count().map_err(no_backend)?;
    Ok((0..count)
        .filter_map(|index| {
            let found = open_adapter(index, &DeviceOptions::default(), backend).ok()?;
            Some(AdapterInfo {
                index,
                name: found.capabilities.device_name.clone(),
                kind: found.capabilities.adapter_kind,
                backend,
            })
        })
        .collect())
}

impl Backend for OpenGl {
    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn create_buffer(&self, desc: &BufferOptions) -> Result<Box<dyn Native>> {
        let bytes = if self.shared.compute.is_none() {
            desc.size
                .checked_next_multiple_of(16)
                .ok_or(Error::OutOfMemory)?
        } else {
            desc.size
        };
        let size = isize::try_from(bytes).map_err(|_| Error::OutOfMemory)?;
        let current = self.shared.current()?;
        let mut name = 0;
        // SAFETY: the context is current; no initial data is read.
        unsafe {
            (current.gen_buffers)(1, &mut name);
            (current.bind_buffer)(gl::COPY_WRITE_BUFFER, name);
            (current.buffer_data)(
                gl::COPY_WRITE_BUFFER,
                size,
                std::ptr::null(),
                gl::DYNAMIC_DRAW,
            );
        }
        let buffer = Buffer {
            shared: self.shared.clone(),
            name,
            size: desc.size,
        };
        current.check("glBufferData")?;
        Ok(Box::new(buffer))
    }

    fn write_buffer(&self, buffer: &dyn Native, offset: u64, data: &[u8]) -> Result<()> {
        let buffer = cast::<Buffer>(buffer);
        let current = self.shared.current()?;
        // SAFETY: the range was checked against the buffer and `data` is that long.
        unsafe {
            (current.bind_buffer)(gl::COPY_WRITE_BUFFER, buffer.name);
            (current.buffer_sub_data)(
                gl::COPY_WRITE_BUFFER,
                offset as isize,
                data.len() as isize,
                data.as_ptr().cast(),
            );
        }
        current.check("glBufferSubData")
    }

    fn read_buffer(&self, buffer: &dyn Native, offset: u64, out: &mut [u8]) -> Result<()> {
        let buffer = cast::<Buffer>(buffer);
        let current = self.shared.current()?;
        // SAFETY: the range was checked against the buffer and `out` is that long.
        unsafe {
            (current.bind_buffer)(gl::COPY_WRITE_BUFFER, buffer.name);
            (current.get_buffer_sub_data)(
                gl::COPY_WRITE_BUFFER,
                offset as isize,
                out.len() as isize,
                out.as_mut_ptr().cast(),
            );
        }
        current.check("glGetBufferSubData")
    }

    fn create_texture(&self, desc: &TextureOptions) -> Result<Box<dyn Native>> {
        if GlContext::WEB && matches!(desc.format, Format::Bgra8Unorm | Format::Bgra8Srgb) {
            return Err(Error::Unsupported {
                what: "BGRA textures in WebGL",
            });
        }
        let current = self.shared.current()?;
        let texture = surface::new_texture(&self.shared, &current, desc);
        current.check("texture allocation")?;
        Ok(Box::new(texture))
    }

    fn write_texture(&self, texture: &dyn Native, mip: u32, data: &[u8]) -> Result<()> {
        let texture = cast::<Texture>(texture);
        let (_, format, kind) = texel_format(texture.format);
        let (width, height) = texture.mip_size(mip);
        let current = self.shared.current()?;
        // SAFETY: `data` holds the whole mip level, tightly packed (checked by the caller).
        unsafe {
            (current.bind_texture)(gl::TEXTURE_2D, texture.object.name);
            (current.tex_sub_image_2d)(
                gl::TEXTURE_2D,
                mip as i32,
                0,
                0,
                width,
                height,
                format,
                kind,
                data.as_ptr().cast(),
            );
        }
        current.check("glTexSubImage2D")
    }

    fn read_texture(&self, texture: &dyn Native, mip: u32, out: &mut [u8]) -> Result<()> {
        let texture = cast::<Texture>(texture);
        let (_, format, kind) = texel_format(texture.format);
        let current = self.shared.current()?;
        // SAFETY: `out` holds the whole mip level with tightly packed rows.
        unsafe {
            (current.bind_texture)(gl::TEXTURE_2D, texture.object.name);
            (current.get_tex_image)(
                gl::TEXTURE_2D,
                mip as i32,
                format,
                kind,
                out.as_mut_ptr().cast(),
            );
        }
        current.check("glGetTexImage")
    }

    fn create_sampler(&self, desc: &SamplerOptions) -> Result<Box<dyn Native>> {
        let current = self.shared.current()?;
        if desc.max_anisotropy > 1.0 && current.native.is_none() {
            return Err(Error::Unsupported {
                what: "anisotropic filtering below OpenGL 4.6",
            });
        }
        let mut name = 0;
        let mag = match desc.mag {
            Filter::Nearest => gl::NEAREST,
            Filter::Linear => gl::LINEAR,
        };
        let min = match (desc.min, desc.mipmap) {
            (Filter::Nearest, Filter::Nearest) => gl::NEAREST_MIPMAP_NEAREST,
            (Filter::Nearest, Filter::Linear) => gl::NEAREST_MIPMAP_LINEAR,
            (Filter::Linear, Filter::Nearest) => gl::LINEAR_MIPMAP_NEAREST,
            (Filter::Linear, Filter::Linear) => gl::LINEAR_MIPMAP_LINEAR,
        };
        // SAFETY: the context is current and the sampler is the one just created.
        unsafe {
            (current.gen_samplers)(1, &mut name);
            for (parameter, value) in [
                (gl::TEXTURE_MAG_FILTER, mag),
                (gl::TEXTURE_MIN_FILTER, min),
                (gl::TEXTURE_WRAP_S, wrap_mode(desc.address_u)),
                (gl::TEXTURE_WRAP_T, wrap_mode(desc.address_v)),
                (gl::TEXTURE_WRAP_R, wrap_mode(desc.address_w)),
            ] {
                (current.sampler_parameteri)(name, parameter, value as i32);
            }
            if desc.max_anisotropy > 1.0 {
                (current.sampler_parameterf)(name, gl::TEXTURE_MAX_ANISOTROPY, desc.max_anisotropy);
            }
        }
        let sampler = Sampler {
            shared: self.shared.clone(),
            name,
        };
        current.check("glSamplerParameteri")?;
        Ok(Box::new(sampler))
    }

    fn create_pipeline(&self, desc: &PipelineDesc) -> Result<Box<dyn Native>> {
        let current = self.shared.current()?;
        let (shader, program, raster) = match desc {
            PipelineDesc::Compute { shader, entry } => {
                if current.compute.is_none() {
                    return Err(Error::Unsupported {
                        what: "compute on OpenGL 3.3",
                    });
                }
                let program = current.link(&[(gl::COMPUTE_SHADER, source(shader, entry)?)])?;
                (*shader, program, None)
            }
            PipelineDesc::Raster {
                shader,
                vertex,
                fragment,
                options,
            } => {
                let mut stages = vec![(gl::VERTEX_SHADER, source(shader, vertex)?)];
                if let Some(fragment) = fragment {
                    stages.push((gl::FRAGMENT_SHADER, source(shader, fragment)?));
                }
                if current.compute.is_none() {
                    if shader.bindings.iter().any(|b| {
                        matches!(
                            b.kind,
                            BindingKind::StorageBuffer { .. } | BindingKind::StorageTexture
                        )
                    }) || stages
                        .iter()
                        .any(|(_, s)| s.contains("#error G1_REQUIRES_430"))
                    {
                        return Err(Error::Unsupported {
                            what: "storage or incompatible uniform layout on OpenGL 3.3",
                        });
                    }
                    let mut blends = options
                        .color_targets
                        .iter()
                        .filter_map(|target| target.blend);
                    let blended = blends.clone().count();
                    if GlContext::WEB && blended > 0 && blended < options.color_targets.len() {
                        return Err(Error::Unsupported {
                            what: "blending only some targets in WebGL",
                        });
                    }
                    if let Some(first) = blends.next()
                        && blends.any(|blend| blend != first)
                    {
                        return Err(Error::Unsupported {
                            what: "independent blend factors on OpenGL 3.3",
                        });
                    }
                }
                let program = current.link(&stages)?;
                let raster = current.raster(program, shader, options);
                (*shader, program, Some(raster))
            }
            PipelineDesc::RayTracing { .. } => {
                return Err(Error::Unsupported {
                    what: "ray tracing pipelines",
                });
            }
        };
        let pipeline = Pipeline {
            shared: self.shared.clone(),
            shader,
            program,
            raster,
        };
        current.check("pipeline creation")?;
        Ok(Box::new(pipeline))
    }

    fn create_acceleration_structure(&self, _: &AccelDesc) -> Result<Box<dyn Native>> {
        Err(Error::Unsupported {
            what: "acceleration structures",
        })
    }

    fn create_surface(
        &self,
        window: &NativeWindow,
        desc: &SurfaceOptions,
    ) -> Result<Box<dyn Native>> {
        Ok(Box::new(surface::Surface::new(&self.shared, window, desc)?))
    }

    fn resize_surface(&self, surface: &dyn Native, width: u32, height: u32) -> Result<()> {
        cast::<surface::Surface>(surface).resize(width, height);
        Ok(())
    }

    fn surface_format(&self, _: &dyn Native) -> Result<Format> {
        Ok(surface::FORMAT)
    }

    fn acquire(&self, surface: &dyn Native) -> Result<Acquired> {
        cast::<surface::Surface>(surface).acquire()
    }

    fn present(&self, surface: &dyn Native, frame: &dyn Native) -> Result<()> {
        cast::<surface::Surface>(surface).present(cast::<Texture>(frame))
    }

    fn submit(&self, lists: &[&CommandList]) -> Result<u64> {
        // OpenGL runs commands as they are issued, so every list is checked before the first one.
        for list in lists {
            record::check(list, &self.shared)?;
        }
        let mut current = self.shared.current()?;
        for list in lists {
            record::run(&current, list)?;
        }
        // SAFETY: the context is current.
        let fence = unsafe { (current.fence_sync)(gl::SYNC_GPU_COMMANDS_COMPLETE, 0) };
        // SAFETY: as above.
        unsafe { (current.flush)() };
        current.state.submitted += 1;
        let ticket = current.state.submitted;
        current.state.fences.push_back((ticket, fence as usize));
        current.check("submit")?;
        Ok(ticket)
    }

    fn wait(&self, ticket: u64, timeout_ns: u64) -> Result<bool> {
        // A page can't block, and needn't: reads and writes wait for the work before them.
        if GlContext::WEB && timeout_ns > 0 {
            self.shared.current()?.finished(ticket);
            return Ok(true);
        }
        if timeout_ns == 0 {
            return self.shared.current()?.poll(ticket, 0);
        }
        let start = Instant::now();
        let timeout = Duration::from_nanos(timeout_ns);
        loop {
            // Short slices let other threads submit while one waits.
            let slice = timeout
                .saturating_sub(start.elapsed())
                .min(Duration::from_millis(1));
            let nanos = slice.as_nanos() as u64;
            if self.shared.current()?.poll(ticket, nanos)? {
                return Ok(true);
            }
            if start.elapsed() >= timeout {
                return Ok(false);
            }
        }
    }

    fn wait_idle(&self) -> Result<()> {
        let current = self.shared.current()?;
        // SAFETY: the context is current.
        unsafe { (current.finish)() };
        Ok(())
    }

    fn validation_messages(&self) -> Vec<String> {
        std::mem::take(&mut *self.shared.messages.lock())
    }
}

impl Texture {
    fn mip_size(&self, mip: u32) -> (i32, i32) {
        (
            (self.width >> mip).max(1) as i32,
            (self.height >> mip).max(1) as i32,
        )
    }
}

fn is_buffer(kind: BindingKind) -> bool {
    matches!(
        kind,
        BindingKind::StorageBuffer { .. } | BindingKind::UniformBuffer
    )
}
