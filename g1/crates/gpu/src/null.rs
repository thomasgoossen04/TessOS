//! The Null backend: buffers and textures live in host memory and the copy commands run, so the
//! resource and command APIs can be tested on machines without a GPU. Pipelines are accepted and
//! dispatches, draws and ray traces do nothing.

use g1_core::Mutex;

use crate::backend::{Acquired, Backend, Native, cast};
use crate::commands::{Command, CommandList};
use crate::device::{AdapterKind, BackendKind, Capabilities};
use crate::error::{Error, Result};
use crate::resource::{
    AccelDesc, BufferOptions, PipelineDesc, SamplerOptions, SurfaceOptions, TextureOptions,
};
use crate::window::NativeWindow;

struct Memory(Mutex<Vec<u8>>);

struct NullTexture {
    memory: Vec<Memory>,
    options: TextureOptions,
}

struct Nothing;

pub(crate) struct NullBackend {
    capabilities: Capabilities,
}

impl NullBackend {
    pub(crate) fn new() -> NullBackend {
        NullBackend {
            capabilities: Capabilities {
                backend: BackendKind::Null,
                device_name: "null".into(),
                adapter_kind: AdapterKind::Cpu,
                max_push_constant_size: 128,
                max_texture_size: 8192,
                max_workgroup_size: [1024, 1024, 64],
                max_workgroup_invocations: 1024,
                ..Capabilities::default()
            },
        }
    }
}

fn unsupported(what: &'static str) -> Error {
    Error::Unsupported { what }
}

impl Backend for NullBackend {
    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn create_buffer(&self, desc: &BufferOptions) -> Result<Box<dyn Native>> {
        Ok(Box::new(Memory(Mutex::new(vec![0; desc.size as usize]))))
    }

    fn write_buffer(&self, buffer: &dyn Native, offset: u64, data: &[u8]) -> Result<()> {
        let mut bytes = cast::<Memory>(buffer).0.lock();
        let offset = offset as usize;
        bytes[offset..offset + data.len()].copy_from_slice(data);
        Ok(())
    }

    fn read_buffer(&self, buffer: &dyn Native, offset: u64, out: &mut [u8]) -> Result<()> {
        let bytes = cast::<Memory>(buffer).0.lock();
        let offset = offset as usize;
        out.copy_from_slice(&bytes[offset..offset + out.len()]);
        Ok(())
    }

    fn create_texture(&self, desc: &TextureOptions) -> Result<Box<dyn Native>> {
        let memory = (0..desc.mip_levels)
            .map(|mip| Memory(Mutex::new(vec![0; desc.mip_bytes(mip)])))
            .collect();
        Ok(Box::new(NullTexture {
            memory,
            options: desc.clone(),
        }))
    }

    fn write_texture(&self, texture: &dyn Native, mip: u32, data: &[u8]) -> Result<()> {
        cast::<NullTexture>(texture).memory[mip as usize]
            .0
            .lock()
            .copy_from_slice(data);
        Ok(())
    }

    fn read_texture(&self, texture: &dyn Native, mip: u32, out: &mut [u8]) -> Result<()> {
        out.copy_from_slice(&cast::<NullTexture>(texture).memory[mip as usize].0.lock());
        Ok(())
    }

    fn create_sampler(&self, _: &SamplerOptions) -> Result<Box<dyn Native>> {
        Ok(Box::new(Nothing))
    }

    fn create_pipeline(&self, desc: &PipelineDesc) -> Result<Box<dyn Native>> {
        match desc {
            PipelineDesc::Compute { .. } | PipelineDesc::Raster { .. } => Ok(Box::new(Nothing)),
            PipelineDesc::RayTracing { .. } => Err(unsupported("ray tracing pipelines")),
        }
    }

    fn create_acceleration_structure(&self, _: &AccelDesc) -> Result<Box<dyn Native>> {
        Err(unsupported("acceleration structures"))
    }

    fn create_surface(&self, _: &NativeWindow, _: &SurfaceOptions) -> Result<Box<dyn Native>> {
        Err(unsupported("window surfaces"))
    }

    fn resize_surface(&self, _: &dyn Native, _: u32, _: u32) -> Result<()> {
        Err(unsupported("window surfaces"))
    }

    fn surface_format(&self, _: &dyn Native) -> Result<crate::types::Format> {
        Err(unsupported("window surfaces"))
    }

    fn acquire(&self, _: &dyn Native) -> Result<Acquired> {
        Err(unsupported("window surfaces"))
    }

    fn present(&self, _: &dyn Native, _: &dyn Native) -> Result<()> {
        Err(unsupported("window surfaces"))
    }

    fn submit(&self, lists: &[&CommandList]) -> Result<u64> {
        for list in lists {
            for command in &list.commands {
                self.run(command);
            }
        }
        Ok(1)
    }

    fn wait(&self, _: u64, _: u64) -> Result<bool> {
        Ok(true)
    }

    fn wait_idle(&self) -> Result<()> {
        Ok(())
    }
}

impl NullBackend {
    fn run(&self, command: &Command) {
        match command {
            Command::CopyBuffer {
                src,
                src_offset,
                dst,
                dst_offset,
                size,
            } => {
                let (src_offset, dst_offset, size) =
                    (*src_offset as usize, *dst_offset as usize, *size as usize);
                let data =
                    cast::<Memory>(&*src.0.native).0.lock()[src_offset..src_offset + size].to_vec();
                cast::<Memory>(&*dst.0.native).0.lock()[dst_offset..dst_offset + size]
                    .copy_from_slice(&data);
            }
            Command::CopyBufferToTexture {
                buffer,
                offset,
                texture,
                mip,
            } => {
                let bytes = texture.0.options.mip_bytes(*mip);
                let offset = *offset as usize;
                let data =
                    cast::<Memory>(&*buffer.0.native).0.lock()[offset..offset + bytes].to_vec();
                cast::<NullTexture>(&*texture.0.native).memory[*mip as usize]
                    .0
                    .lock()
                    .copy_from_slice(&data);
            }
            Command::CopyTextureToBuffer {
                texture,
                mip,
                buffer,
                offset,
            } => {
                let data = cast::<NullTexture>(&*texture.0.native).memory[*mip as usize]
                    .0
                    .lock()
                    .clone();
                let offset = *offset as usize;
                cast::<Memory>(&*buffer.0.native).0.lock()[offset..offset + data.len()]
                    .copy_from_slice(&data);
            }
            _ => {}
        }
    }
}

#[allow(dead_code)]
fn _options_of(texture: &NullTexture) -> &TextureOptions {
    &texture.options
}
