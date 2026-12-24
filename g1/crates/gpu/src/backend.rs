//! The interface every graphics backend implements. The public types hold backend objects as
//! `Box<dyn Native>` and pass them back through this trait, so backends keep their own types and
//! release their own resources in `Drop`.

use std::any::Any;

use crate::commands::CommandList;
use crate::device::Capabilities;
use crate::error::Result;
use crate::resource::{
    AccelDesc, BufferOptions, PipelineDesc, SamplerOptions, SurfaceOptions, TextureOptions,
};
use crate::types::Format;
use crate::window::NativeWindow;

pub(crate) trait Native: Any + Send + Sync {
    fn as_any(&self) -> &dyn Any;
}

impl<T: Any + Send + Sync> Native for T {
    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub(crate) fn cast<T: 'static>(native: &dyn Native) -> &T {
    native
        .as_any()
        .downcast_ref::<T>()
        .expect("a resource was used with a device of another backend")
}

pub(crate) struct Acquired {
    pub texture: Box<dyn Native>,
    pub texture_desc: TextureOptions,
}

pub(crate) trait Backend: Send + Sync {
    fn capabilities(&self) -> &Capabilities;

    fn create_buffer(&self, desc: &BufferOptions) -> Result<Box<dyn Native>>;
    fn write_buffer(&self, buffer: &dyn Native, offset: u64, data: &[u8]) -> Result<()>;
    fn read_buffer(&self, buffer: &dyn Native, offset: u64, out: &mut [u8]) -> Result<()>;

    fn create_texture(&self, desc: &TextureOptions) -> Result<Box<dyn Native>>;
    fn write_texture(&self, texture: &dyn Native, mip: u32, data: &[u8]) -> Result<()>;
    fn read_texture(&self, texture: &dyn Native, mip: u32, out: &mut [u8]) -> Result<()>;

    fn create_sampler(&self, desc: &SamplerOptions) -> Result<Box<dyn Native>>;
    fn create_pipeline(&self, desc: &PipelineDesc) -> Result<Box<dyn Native>>;
    fn create_acceleration_structure(&self, desc: &AccelDesc) -> Result<Box<dyn Native>>;

    fn create_surface(
        &self,
        window: &NativeWindow,
        desc: &SurfaceOptions,
    ) -> Result<Box<dyn Native>>;
    fn resize_surface(&self, surface: &dyn Native, width: u32, height: u32) -> Result<()>;
    fn surface_format(&self, surface: &dyn Native) -> Result<Format>;
    fn acquire(&self, surface: &dyn Native) -> Result<Acquired>;
    fn present(&self, surface: &dyn Native, frame: &dyn Native) -> Result<()>;

    /// Runs the lists in order and returns a ticket to wait on.
    fn submit(&self, lists: &[&CommandList]) -> Result<u64>;
    fn wait(&self, ticket: u64, timeout_ns: u64) -> Result<bool>;
    fn wait_idle(&self) -> Result<()>;

    /// Warnings and errors the API's validation layer reported since the last call.
    fn validation_messages(&self) -> Vec<String> {
        Vec::new()
    }
}
