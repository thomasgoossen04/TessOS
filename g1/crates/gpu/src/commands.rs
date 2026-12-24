//! `CommandList`: GPU work recorded on the CPU and handed to the device with `Device::submit`.
//! Recording only collects commands; it never fails and never touches the GPU, so lists can be
//! built on any thread. Each backend turns the commands into native calls at submit time and
//! inserts the barriers between them, so there is nothing to synchronize by hand.

use crate::device::Device;
use crate::error::{Error, Result, invalid};
use crate::pod::{Pod, cast_slice};
use crate::resource::{Blas, Buffer, Instance, Pipeline, PipelineKind, Sampler, Texture, Tlas};
use crate::types::{IndexType, Rect, Viewport};

#[derive(Clone)]
pub enum Bind {
    Buffer {
        binding: u32,
        buffer: Buffer,
        offset: u64,
        /// 0 binds from `offset` to the end of the buffer.
        size: u64,
    },
    Texture {
        binding: u32,
        texture: Texture,
    },
    Sampler {
        binding: u32,
        sampler: Sampler,
    },
    StorageTexture {
        binding: u32,
        texture: Texture,
    },
    Accel {
        binding: u32,
        tlas: Tlas,
    },
}

impl Bind {
    pub fn buffer(binding: u32, buffer: &Buffer) -> Bind {
        Bind::Buffer {
            binding,
            buffer: buffer.clone(),
            offset: 0,
            size: 0,
        }
    }

    pub fn texture(binding: u32, texture: &Texture) -> Bind {
        Bind::Texture {
            binding,
            texture: texture.clone(),
        }
    }

    pub fn sampler(binding: u32, sampler: &Sampler) -> Bind {
        Bind::Sampler {
            binding,
            sampler: sampler.clone(),
        }
    }

    pub fn storage_texture(binding: u32, texture: &Texture) -> Bind {
        Bind::StorageTexture {
            binding,
            texture: texture.clone(),
        }
    }

    pub fn accel(binding: u32, tlas: &Tlas) -> Bind {
        Bind::Accel {
            binding,
            tlas: tlas.clone(),
        }
    }

    pub fn binding(&self) -> u32 {
        match self {
            Bind::Buffer { binding, .. }
            | Bind::Texture { binding, .. }
            | Bind::Sampler { binding, .. }
            | Bind::StorageTexture { binding, .. }
            | Bind::Accel { binding, .. } => *binding,
        }
    }
}

#[derive(Clone)]
pub enum LoadOp {
    Clear([f32; 4]),
    Load,
}

#[derive(Clone)]
pub struct ColorAttachment {
    pub texture: Texture,
    pub load: LoadOp,
}

#[derive(Clone)]
pub struct DepthAttachment {
    pub texture: Texture,
    /// The depth the pass starts from; `None` keeps what the texture holds.
    pub clear: Option<f32>,
}

#[derive(Clone, Default)]
pub struct RenderPass {
    pub colors: Vec<ColorAttachment>,
    pub depth: Option<DepthAttachment>,
}

#[derive(Clone)]
pub(crate) enum Command {
    BeginRender(RenderPass),
    EndRender,
    SetPipeline(Pipeline),
    Bind(Vec<Bind>),
    PushConstants(Vec<u8>),
    SetViewport(Viewport),
    SetScissor(Rect),
    VertexBuffer {
        slot: u32,
        buffer: Buffer,
        offset: u64,
    },
    IndexBuffer {
        buffer: Buffer,
        offset: u64,
        index_type: IndexType,
    },
    Draw {
        vertices: u32,
        instances: u32,
        first_vertex: u32,
        first_instance: u32,
    },
    DrawIndexed {
        indices: u32,
        instances: u32,
        first_index: u32,
        vertex_offset: i32,
        first_instance: u32,
    },
    DrawIndirect {
        buffer: Buffer,
        offset: u64,
        count: u32,
    },
    Dispatch([u32; 3]),
    DispatchIndirect {
        buffer: Buffer,
        offset: u64,
    },
    CopyBuffer {
        src: Buffer,
        src_offset: u64,
        dst: Buffer,
        dst_offset: u64,
        size: u64,
    },
    CopyBufferToTexture {
        buffer: Buffer,
        offset: u64,
        texture: Texture,
        mip: u32,
    },
    CopyTextureToBuffer {
        texture: Texture,
        mip: u32,
        buffer: Buffer,
        offset: u64,
    },
    BlitTexture {
        src: Texture,
        dst: Texture,
    },
    BuildBlas(Blas),
    BuildTlas {
        tlas: Tlas,
        instances: Vec<Instance>,
    },
    TraceRays([u32; 3]),
}

pub struct CommandList {
    pub(crate) commands: Vec<Command>,
}

impl Device {
    pub fn begin_commands(&self) -> CommandList {
        CommandList {
            commands: Vec::new(),
        }
    }
}

impl CommandList {
    pub fn begin_render(&mut self, pass: RenderPass) {
        self.commands.push(Command::BeginRender(pass));
    }

    pub fn end_render(&mut self) {
        self.commands.push(Command::EndRender);
    }

    pub fn set_pipeline(&mut self, pipeline: &Pipeline) {
        self.commands.push(Command::SetPipeline(pipeline.clone()));
    }

    /// Binds resources of the current pipeline's shader. Bindings stay until replaced; every binding
    /// the shader declares must be bound before a draw, dispatch or trace.
    pub fn bind(&mut self, binds: &[Bind]) {
        self.commands.push(Command::Bind(binds.to_vec()));
    }

    pub fn push_constants<T: Pod>(&mut self, value: &T) {
        self.push_constant_bytes(cast_slice(std::slice::from_ref(value)));
    }

    pub fn push_constant_bytes(&mut self, data: &[u8]) {
        self.commands.push(Command::PushConstants(data.to_vec()));
    }

    pub fn set_viewport(&mut self, viewport: Viewport) {
        self.commands.push(Command::SetViewport(viewport));
    }

    pub fn set_scissor(&mut self, rect: Rect) {
        self.commands.push(Command::SetScissor(rect));
    }

    pub fn vertex_buffer(&mut self, slot: u32, buffer: &Buffer, offset: u64) {
        self.commands.push(Command::VertexBuffer {
            slot,
            buffer: buffer.clone(),
            offset,
        });
    }

    pub fn index_buffer(&mut self, buffer: &Buffer, offset: u64, index_type: IndexType) {
        self.commands.push(Command::IndexBuffer {
            buffer: buffer.clone(),
            offset,
            index_type,
        });
    }

    pub fn draw(&mut self, vertices: u32, instances: u32) {
        self.commands.push(Command::Draw {
            vertices,
            instances,
            first_vertex: 0,
            first_instance: 0,
        });
    }

    pub fn draw_indexed(&mut self, indices: u32, instances: u32) {
        self.commands.push(Command::DrawIndexed {
            indices,
            instances,
            first_index: 0,
            vertex_offset: 0,
            first_instance: 0,
        });
    }

    /// Reads `count` draws of `{ vertices, instances, first_vertex, first_instance }` (four `u32`s
    /// each) from the buffer.
    pub fn draw_indirect(&mut self, buffer: &Buffer, offset: u64, count: u32) {
        self.commands.push(Command::DrawIndirect {
            buffer: buffer.clone(),
            offset,
            count,
        });
    }

    /// Runs the compute pipeline on `groups` workgroups.
    pub fn dispatch(&mut self, groups: [u32; 3]) {
        self.commands.push(Command::Dispatch(groups));
    }

    pub fn dispatch_indirect(&mut self, buffer: &Buffer, offset: u64) {
        self.commands.push(Command::DispatchIndirect {
            buffer: buffer.clone(),
            offset,
        });
    }

    pub fn copy_buffer(
        &mut self,
        src: &Buffer,
        src_offset: u64,
        dst: &Buffer,
        dst_offset: u64,
        size: u64,
    ) {
        self.commands.push(Command::CopyBuffer {
            src: src.clone(),
            src_offset,
            dst: dst.clone(),
            dst_offset,
            size,
        });
    }

    /// Copies tightly packed rows of one mip level.
    pub fn copy_buffer_to_texture(
        &mut self,
        buffer: &Buffer,
        offset: u64,
        texture: &Texture,
        mip: u32,
    ) {
        self.commands.push(Command::CopyBufferToTexture {
            buffer: buffer.clone(),
            offset,
            texture: texture.clone(),
            mip,
        });
    }

    pub fn copy_texture_to_buffer(
        &mut self,
        texture: &Texture,
        mip: u32,
        buffer: &Buffer,
        offset: u64,
    ) {
        self.commands.push(Command::CopyTextureToBuffer {
            texture: texture.clone(),
            mip,
            buffer: buffer.clone(),
            offset,
        });
    }

    /// Copies the top mip of `src` over `dst`, scaling when the sizes differ and converting
    /// between formats. `src` needs `COPY_SRC` and `dst` `COPY_DST`.
    pub fn blit_texture(&mut self, src: &Texture, dst: &Texture) {
        self.commands.push(Command::BlitTexture {
            src: src.clone(),
            dst: dst.clone(),
        });
    }

    pub fn build_blas(&mut self, blas: &Blas) {
        self.commands.push(Command::BuildBlas(blas.clone()));
    }

    pub fn build_tlas(&mut self, tlas: &Tlas, instances: Vec<Instance>) {
        self.commands.push(Command::BuildTlas {
            tlas: tlas.clone(),
            instances,
        });
    }

    /// Launches the current ray tracing pipeline's ray generation shader on a `width` x `height`
    /// x `depth` grid of rays.
    pub fn trace_rays(&mut self, size: [u32; 3]) {
        self.commands.push(Command::TraceRays(size));
    }

    pub fn len(&self) -> usize {
        self.commands.len()
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    /// Checks the rules every backend relies on; run by `Device::submit`.
    pub(crate) fn validate(&self) -> Result<()> {
        let mut in_pass = false;
        let mut pipeline: Option<PipelineKind> = None;
        for command in &self.commands {
            match command {
                Command::BeginRender(pass) => {
                    if in_pass {
                        return Err(invalid("begin_render inside a render pass"));
                    }
                    if pass.colors.is_empty() && pass.depth.is_none() {
                        return Err(invalid("a render pass needs an attachment"));
                    }
                    in_pass = true;
                    pipeline = None;
                }
                Command::EndRender => {
                    if !in_pass {
                        return Err(invalid("end_render outside a render pass"));
                    }
                    in_pass = false;
                    pipeline = None;
                }
                Command::SetPipeline(p) => pipeline = Some(p.kind()),
                Command::Draw { .. }
                | Command::DrawIndexed { .. }
                | Command::DrawIndirect { .. } => {
                    if !in_pass || pipeline != Some(PipelineKind::Raster) {
                        return Err(invalid(
                            "draws need a raster pipeline set inside a render pass",
                        ));
                    }
                }
                Command::Dispatch(_) | Command::DispatchIndirect { .. } => {
                    if in_pass || pipeline != Some(PipelineKind::Compute) {
                        return Err(invalid(
                            "dispatches need a compute pipeline set outside a render pass",
                        ));
                    }
                }
                Command::TraceRays(_) => {
                    if in_pass || pipeline != Some(PipelineKind::RayTracing) {
                        return Err(invalid(
                            "trace_rays needs a ray tracing pipeline set outside a render pass",
                        ));
                    }
                }
                Command::CopyBuffer { .. }
                | Command::CopyBufferToTexture { .. }
                | Command::CopyTextureToBuffer { .. }
                | Command::BlitTexture { .. }
                | Command::BuildBlas(_)
                | Command::BuildTlas { .. } => {
                    if in_pass {
                        return Err(invalid("copies and builds can't run inside a render pass"));
                    }
                }
                Command::Bind(_)
                | Command::PushConstants(_)
                | Command::SetViewport(_)
                | Command::SetScissor(_)
                | Command::VertexBuffer { .. }
                | Command::IndexBuffer { .. } => {}
            }
        }
        if in_pass {
            return Err(Error::InvalidArgument {
                message: "a render pass was not ended".into(),
            });
        }
        Ok(())
    }
}
