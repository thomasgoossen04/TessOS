//! OpenGL core function pointers and constants, taken from `GL/glcorearb.h`. To use more of
//! the API, add the function or constant the same way.

use std::ffi::{CStr, c_char, c_void};

pub(crate) const NO_ERROR: u32 = 0;
/// What WebGL reports for a lost context.
pub(crate) const CONTEXT_LOST: u32 = 0x9242;
pub(crate) const OUT_OF_MEMORY: u32 = 0x0505;
pub(crate) const RENDERER: u32 = 0x1F01;
pub(crate) const MAJOR_VERSION: u32 = 0x821B;
pub(crate) const MINOR_VERSION: u32 = 0x821C;
pub(crate) const MAX_TEXTURE_SIZE: u32 = 0x0D33;
pub(crate) const MAX_COMPUTE_WORK_GROUP_SIZE: u32 = 0x91BF;
pub(crate) const MAX_COMPUTE_WORK_GROUP_INVOCATIONS: u32 = 0x90EB;
pub(crate) const DEBUG_OUTPUT: u32 = 0x92E0;
pub(crate) const DEBUG_OUTPUT_SYNCHRONOUS: u32 = 0x8242;
pub(crate) const DEBUG_TYPE_ERROR: u32 = 0x824C;
pub(crate) const DEBUG_TYPE_UNDEFINED_BEHAVIOR: u32 = 0x824E;
pub(crate) const DEBUG_SEVERITY_HIGH: u32 = 0x9146;
pub(crate) const SYNC_GPU_COMMANDS_COMPLETE: u32 = 0x9117;
pub(crate) const SYNC_FLUSH_COMMANDS_BIT: u32 = 0x0000_0001;
pub(crate) const TIMEOUT_EXPIRED: u32 = 0x911B;
pub(crate) const WAIT_FAILED: u32 = 0x911D;
pub(crate) const COPY_READ_BUFFER: u32 = 0x8F36;
pub(crate) const COPY_WRITE_BUFFER: u32 = 0x8F37;
pub(crate) const ARRAY_BUFFER: u32 = 0x8892;
pub(crate) const ELEMENT_ARRAY_BUFFER: u32 = 0x8893;
pub(crate) const TEXTURE0: u32 = 0x84C0;
pub(crate) const TEXTURE_MAX_LEVEL: u32 = 0x813D;
pub(crate) const READ_FRAMEBUFFER: u32 = 0x8CA8;
pub(crate) const DRAW_FRAMEBUFFER: u32 = 0x8CA9;
pub(crate) const UNIFORM_BUFFER: u32 = 0x8A11;
pub(crate) const DYNAMIC_DRAW: u32 = 0x88E8;
pub(crate) const STREAM_DRAW: u32 = 0x88E0;
pub(crate) const SHADER_STORAGE_BUFFER: u32 = 0x90D2;
pub(crate) const DRAW_INDIRECT_BUFFER: u32 = 0x8F3F;
pub(crate) const DISPATCH_INDIRECT_BUFFER: u32 = 0x90EE;
pub(crate) const PIXEL_PACK_BUFFER: u32 = 0x88EB;
pub(crate) const PIXEL_UNPACK_BUFFER: u32 = 0x88EC;
pub(crate) const UNPACK_ALIGNMENT: u32 = 0x0CF5;
pub(crate) const PACK_ALIGNMENT: u32 = 0x0D05;
pub(crate) const TEXTURE_2D: u32 = 0x0DE1;
pub(crate) const TEXTURE_MIN_FILTER: u32 = 0x2801;
pub(crate) const TEXTURE_MAG_FILTER: u32 = 0x2800;
pub(crate) const TEXTURE_WRAP_S: u32 = 0x2802;
pub(crate) const TEXTURE_WRAP_T: u32 = 0x2803;
pub(crate) const TEXTURE_WRAP_R: u32 = 0x8072;
pub(crate) const TEXTURE_MAX_ANISOTROPY: u32 = 0x84FE;
pub(crate) const READ_WRITE: u32 = 0x88BA;
pub(crate) const NEAREST: u32 = 0x2600;
pub(crate) const LINEAR: u32 = 0x2601;
pub(crate) const NEAREST_MIPMAP_NEAREST: u32 = 0x2700;
pub(crate) const NEAREST_MIPMAP_LINEAR: u32 = 0x2702;
pub(crate) const LINEAR_MIPMAP_NEAREST: u32 = 0x2701;
pub(crate) const LINEAR_MIPMAP_LINEAR: u32 = 0x2703;
pub(crate) const REPEAT: u32 = 0x2901;
pub(crate) const MIRRORED_REPEAT: u32 = 0x8370;
pub(crate) const CLAMP_TO_EDGE: u32 = 0x812F;
pub(crate) const RGBA8: u32 = 0x8058;
pub(crate) const SRGB8_ALPHA8: u32 = 0x8C43;
pub(crate) const RGBA16F: u32 = 0x881A;
pub(crate) const RGBA32F: u32 = 0x8814;
pub(crate) const R8: u32 = 0x8229;
pub(crate) const RG8: u32 = 0x822B;
pub(crate) const R16F: u32 = 0x822D;
pub(crate) const R32F: u32 = 0x822E;
pub(crate) const RG32F: u32 = 0x8230;
pub(crate) const R32UI: u32 = 0x8236;
pub(crate) const DEPTH_COMPONENT32F: u32 = 0x8CAC;
pub(crate) const RGBA: u32 = 0x1908;
pub(crate) const BGRA: u32 = 0x80E1;
pub(crate) const RED: u32 = 0x1903;
pub(crate) const RG: u32 = 0x8227;
pub(crate) const RED_INTEGER: u32 = 0x8D94;
pub(crate) const DEPTH_COMPONENT: u32 = 0x1902;
pub(crate) const UNSIGNED_BYTE: u32 = 0x1401;
pub(crate) const UNSIGNED_SHORT: u32 = 0x1403;
pub(crate) const UNSIGNED_INT: u32 = 0x1405;
pub(crate) const INT: u32 = 0x1404;
pub(crate) const FLOAT: u32 = 0x1406;
pub(crate) const HALF_FLOAT: u32 = 0x140B;
pub(crate) const VERTEX_SHADER: u32 = 0x8B31;
pub(crate) const FRAGMENT_SHADER: u32 = 0x8B30;
pub(crate) const COMPUTE_SHADER: u32 = 0x91B9;
pub(crate) const COMPILE_STATUS: u32 = 0x8B81;
pub(crate) const LINK_STATUS: u32 = 0x8B82;
pub(crate) const INFO_LOG_LENGTH: u32 = 0x8B84;
pub(crate) const FRAMEBUFFER: u32 = 0x8D40;
pub(crate) const COLOR_ATTACHMENT0: u32 = 0x8CE0;
pub(crate) const DEPTH_ATTACHMENT: u32 = 0x8D00;
pub(crate) const FRAMEBUFFER_SRGB: u32 = 0x8DB9;
pub(crate) const COLOR: u32 = 0x1800;
pub(crate) const DEPTH: u32 = 0x1801;
pub(crate) const COLOR_BUFFER_BIT: u32 = 0x0000_4000;
pub(crate) const DEPTH_BUFFER_BIT: u32 = 0x0000_0100;
pub(crate) const NONE: u32 = 0;
pub(crate) const LOWER_LEFT: u32 = 0x8CA1;
pub(crate) const ZERO_TO_ONE: u32 = 0x935F;
pub(crate) const SCISSOR_TEST: u32 = 0x0C11;
pub(crate) const CULL_FACE: u32 = 0x0B44;
pub(crate) const FRONT: u32 = 0x0404;
pub(crate) const BACK: u32 = 0x0405;
pub(crate) const CW: u32 = 0x0900;
pub(crate) const CCW: u32 = 0x0901;
pub(crate) const DEPTH_TEST: u32 = 0x0B71;
pub(crate) const BLEND: u32 = 0x0BE2;
pub(crate) const NEVER: u32 = 0x0200;
pub(crate) const LESS: u32 = 0x0201;
pub(crate) const EQUAL: u32 = 0x0202;
pub(crate) const LEQUAL: u32 = 0x0203;
pub(crate) const GREATER: u32 = 0x0204;
pub(crate) const NOTEQUAL: u32 = 0x0205;
pub(crate) const GEQUAL: u32 = 0x0206;
pub(crate) const ALWAYS: u32 = 0x0207;
pub(crate) const ZERO: u32 = 0;
pub(crate) const ONE: u32 = 1;
pub(crate) const SRC_ALPHA: u32 = 0x0302;
pub(crate) const ONE_MINUS_SRC_ALPHA: u32 = 0x0303;
pub(crate) const DST_ALPHA: u32 = 0x0304;
pub(crate) const ONE_MINUS_DST_ALPHA: u32 = 0x0305;
pub(crate) const TRIANGLES: u32 = 0x0004;
pub(crate) const TRIANGLE_STRIP: u32 = 0x0005;
pub(crate) const LINES: u32 = 0x0001;
pub(crate) const LINE_STRIP: u32 = 0x0003;
pub(crate) const POINTS: u32 = 0x0000;
pub(crate) const ALL_BARRIER_BITS: u32 = 0xFFFF_FFFF;

pub(crate) type DebugProc =
    unsafe extern "system" fn(u32, u32, u32, u32, i32, *const c_char, *mut c_void);

macro_rules! functions {
    ($table:ident; $($field:ident: $name:literal fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        pub(crate) struct $table {
            $(pub $field: unsafe extern "system" fn($($arg),*) $(-> $ret)?,)*
        }

        impl $table {
            /// Looks every function up with `load`; the error names the first one missing.
            pub(crate) fn load(load: &dyn Fn(&CStr) -> *const c_void) -> Result<Self, &'static str> {
                Ok(Self {
                    $($field: {
                        let name: &CStr = $name;
                        let pointer = load(name);
                        if pointer.is_null() {
                            return Err(name.to_str().unwrap_or("?"));
                        }
                        // SAFETY: the loader returned the function of this name, which has this
                        // signature.
                        unsafe {
                            std::mem::transmute::<*const c_void, unsafe extern "system" fn($($arg),*) $(-> $ret)?>(pointer)
                        }
                    },)*
                })
            }
        }
    };
}

functions! {
    Gl;
    get_error: c"glGetError" fn() -> u32;
    get_string: c"glGetString" fn(u32) -> *const u8;
    get_integerv: c"glGetIntegerv" fn(u32, *mut i32);
    get_integer_indexedv: c"glGetIntegeri_v" fn(u32, u32, *mut i32);
    enable: c"glEnable" fn(u32);
    disable: c"glDisable" fn(u32);
    enablei: c"glEnablei" fn(u32, u32);
    disablei: c"glDisablei" fn(u32, u32);
    pixel_storei: c"glPixelStorei" fn(u32, i32);
    flush: c"glFlush" fn();
    finish: c"glFinish" fn();
    fence_sync: c"glFenceSync" fn(u32, u32) -> *mut c_void;
    client_wait_sync: c"glClientWaitSync" fn(*mut c_void, u32, u64) -> u32;
    delete_sync: c"glDeleteSync" fn(*mut c_void);
    gen_buffers: c"glGenBuffers" fn(i32, *mut u32);
    delete_buffers: c"glDeleteBuffers" fn(i32, *const u32);
    buffer_data: c"glBufferData" fn(u32, isize, *const c_void, u32);
    buffer_sub_data: c"glBufferSubData" fn(u32, isize, isize, *const c_void);
    get_buffer_sub_data: c"glGetBufferSubData" fn(u32, isize, isize, *mut c_void);
    copy_buffer_sub_data: c"glCopyBufferSubData" fn(u32, u32, isize, isize, isize);
    bind_buffer: c"glBindBuffer" fn(u32, u32);
    bind_buffer_range: c"glBindBufferRange" fn(u32, u32, u32, isize, isize);
    gen_textures: c"glGenTextures" fn(i32, *mut u32);
    delete_textures: c"glDeleteTextures" fn(i32, *const u32);
    tex_parameteri: c"glTexParameteri" fn(u32, u32, i32);
    tex_sub_image_2d: c"glTexSubImage2D" fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    get_tex_image: c"glGetTexImage" fn(u32, i32, u32, u32, *mut c_void);
    bind_texture: c"glBindTexture" fn(u32, u32);
    gen_samplers: c"glGenSamplers" fn(i32, *mut u32);
    delete_samplers: c"glDeleteSamplers" fn(i32, *const u32);
    sampler_parameteri: c"glSamplerParameteri" fn(u32, u32, i32);
    sampler_parameterf: c"glSamplerParameterf" fn(u32, u32, f32);
    bind_sampler: c"glBindSampler" fn(u32, u32);
    create_shader: c"glCreateShader" fn(u32) -> u32;
    shader_source: c"glShaderSource" fn(u32, i32, *const *const c_char, *const i32);
    compile_shader: c"glCompileShader" fn(u32);
    get_shaderiv: c"glGetShaderiv" fn(u32, u32, *mut i32);
    get_shader_info_log: c"glGetShaderInfoLog" fn(u32, i32, *mut i32, *mut c_char);
    delete_shader: c"glDeleteShader" fn(u32);
    create_program: c"glCreateProgram" fn() -> u32;
    attach_shader: c"glAttachShader" fn(u32, u32);
    link_program: c"glLinkProgram" fn(u32);
    get_programiv: c"glGetProgramiv" fn(u32, u32, *mut i32);
    get_program_info_log: c"glGetProgramInfoLog" fn(u32, i32, *mut i32, *mut c_char);
    delete_program: c"glDeleteProgram" fn(u32);
    use_program: c"glUseProgram" fn(u32);
    gen_vertex_arrays: c"glGenVertexArrays" fn(i32, *mut u32);
    delete_vertex_arrays: c"glDeleteVertexArrays" fn(i32, *const u32);
    bind_vertex_array: c"glBindVertexArray" fn(u32);
    gen_framebuffers: c"glGenFramebuffers" fn(i32, *mut u32);
    delete_framebuffers: c"glDeleteFramebuffers" fn(i32, *const u32);
    bind_framebuffer: c"glBindFramebuffer" fn(u32, u32);
    framebuffer_texture: c"glFramebufferTexture" fn(u32, u32, u32, i32);
    draw_buffers: c"glDrawBuffers" fn(i32, *const u32);
    clear_bufferfv: c"glClearBufferfv" fn(u32, i32, *const f32);
    clear_bufferuiv: c"glClearBufferuiv" fn(u32, i32, *const u32);
    blit_framebuffer: c"glBlitFramebuffer" fn(i32, i32, i32, i32, i32, i32, i32, i32, u32, u32);
    depth_range: c"glDepthRange" fn(f64, f64);
    scissor: c"glScissor" fn(i32, i32, i32, i32);
    cull_face: c"glCullFace" fn(u32);
    front_face: c"glFrontFace" fn(u32);
    depth_mask: c"glDepthMask" fn(u8);
    depth_func: c"glDepthFunc" fn(u32);
    active_texture: c"glActiveTexture" fn(u32);
    tex_image_2d: c"glTexImage2D" fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    viewport: c"glViewport" fn(i32, i32, i32, i32);
    blend_func_separate: c"glBlendFuncSeparate" fn(u32, u32, u32, u32);
    read_buffer: c"glReadBuffer" fn(u32);
    enable_vertex_attrib_array: c"glEnableVertexAttribArray" fn(u32);
    vertex_attrib_pointer: c"glVertexAttribPointer" fn(u32, i32, u32, u8, i32, *const c_void);
    vertex_attrib_i_pointer: c"glVertexAttribIPointer" fn(u32, i32, u32, i32, *const c_void);
    vertex_attrib_divisor: c"glVertexAttribDivisor" fn(u32, u32);
    draw_arrays_instanced: c"glDrawArraysInstanced" fn(u32, i32, i32, i32);
    draw_elements_instanced_base_vertex: c"glDrawElementsInstancedBaseVertex" fn(u32, i32, u32, *const c_void, i32, i32);
    get_uniform_location: c"glGetUniformLocation" fn(u32, *const c_char) -> i32;
    uniform_1i: c"glUniform1i" fn(i32, i32);
    uniform_1ui: c"glUniform1ui" fn(i32, u32);
    get_uniform_block_index: c"glGetUniformBlockIndex" fn(u32, *const c_char) -> u32;
    uniform_block_binding: c"glUniformBlockBinding" fn(u32, u32, u32);
}

functions! {
    Compute;
    debug_message_callback: c"glDebugMessageCallback" fn(DebugProc, *const c_void);
    bind_image_texture: c"glBindImageTexture" fn(u32, u32, i32, u8, i32, u32, u32);
    viewport_indexedf: c"glViewportIndexedf" fn(u32, f32, f32, f32, f32);
    blend_func_separatei: c"glBlendFuncSeparatei" fn(u32, u32, u32, u32, u32);
    dispatch_compute: c"glDispatchCompute" fn(u32, u32, u32);
    dispatch_compute_indirect: c"glDispatchComputeIndirect" fn(isize);
    memory_barrier: c"glMemoryBarrier" fn(u32);
    tex_storage_2d: c"glTexStorage2D" fn(u32, i32, u32, i32, i32);
}

functions! {
    NativeDraw;
    multi_draw_arrays_indirect: c"glMultiDrawArraysIndirect" fn(u32, *const c_void, i32, i32);
    clip_control: c"glClipControl" fn(u32, u32);
    draw_arrays_instanced_base_instance: c"glDrawArraysInstancedBaseInstance" fn(u32, i32, i32, i32, u32);
    draw_elements_instanced_base_vertex_base_instance: c"glDrawElementsInstancedBaseVertexBaseInstance" fn(u32, i32, u32, *const c_void, i32, i32, u32);
}
