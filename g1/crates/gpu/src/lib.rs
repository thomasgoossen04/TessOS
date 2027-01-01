//! Cross-platform GPU abstraction: compute, rasterization and ray tracing behind one API, with
//! shaders written in Rust syntax. See `docs/gpu/`.

mod backend;
mod commands;
mod device;
mod error;
mod null;
mod opengl;
mod pod;
mod resource;
mod shader;
mod sys;
mod types;
mod vulkan;
pub mod window;

pub use commands::{Bind, ColorAttachment, CommandList, DepthAttachment, LoadOp, RenderPass};
pub use device::{
    AdapterInfo, AdapterKind, BackendKind, Capabilities, Device, DeviceOptions, PowerPreference,
    Submission,
};
pub use error::{Error, Result};
pub use pod::{Pod, bytes_of, cast_slice, cast_slice_mut};
pub use resource::{
    Blas, Buffer, BufferOptions, Frame, Geometry, HitGroup, Instance, Pipeline, PipelineKind,
    RasterOptions, RayTracingOptions, Sampler, SamplerOptions, Surface, SurfaceOptions, Texture,
    TextureOptions, Tlas,
};
pub use shader::{BindingInfo, BindingKind, EntryPoint, ShaderModule, Stage, TextureUnit};
pub use types::*;
pub use window::{
    Anchor, Cursor, DragIcon, DropAction, DropActions, Event, FileDrag, FocusGrab, Key,
    KeyboardInteractivity, Layer, LayerOptions, LinuxOptions, LockEvent, LockId, Margin, Monitor,
    MonitorEvent, Monitors, MouseButton, SessionLock, Waker, Window, WindowOptions,
};

#[doc(hidden)]
pub use g1_gpu_macros as __macros;

/// Compiles shaders written in Rust syntax to SPIR-V and GLSL at build time. See `docs/gpu/shaders.md`.
///
/// ```
/// g1_gpu::shader! {
///     pub static DOUBLE;
///
///     #[storage(0)] static data: [f32];
///
///     #[compute(64, 1, 1)]
///     fn double() {
///         let i = global_invocation_id().x;
///         data[i] = data[i] * 2.0;
///     }
/// }
///
/// assert_eq!(DOUBLE.entries[0].name, "double");
/// assert_eq!(DOUBLE.entries[0].workgroup_size, [64, 1, 1]);
/// ```
///
/// Type errors are compile errors:
///
/// ```compile_fail
/// g1_gpu::shader! {
///     static BAD;
///     #[compute(1, 1, 1)]
///     fn bad() { let x: u32 = 1.0; }
/// }
/// ```
#[macro_export]
macro_rules! shader {
    ($($tokens:tt)*) => {
        $crate::__macros::shader! { $crate; $($tokens)* }
    };
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/gpu/index.md")]
struct DocsGpu;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/gpu/devices-and-resources.md")]
struct DocsDevicesAndResources;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/gpu/commands.md")]
struct DocsCommands;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/gpu/shaders.md")]
struct DocsShaders;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/gpu/vulkan.md")]
struct DocsVulkan;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/gpu/opengl.md")]
struct DocsOpenGl;

#[cfg(doctest)]
#[doc = include_str!("../../../docs/gpu/rendering.md")]
struct DocsRendering;
