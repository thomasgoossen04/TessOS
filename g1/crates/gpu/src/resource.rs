//! GPU resources: buffers, textures, samplers, pipelines, acceleration structures and surfaces.
//! Each is a cheap `Clone` handle to shared state. A resource lives until the last handle is
//! dropped, including the handles inside recorded command lists, and the backend releases it only
//! after the GPU is done with it.

use std::sync::Arc;

use crate::backend::{Acquired, Native};
use crate::device::Device;
use crate::error::{Error, Result, invalid};
use crate::pod::{Pod, cast_slice, cast_slice_mut};
use crate::shader::{ShaderModule, Stage};
use crate::types::*;

#[derive(Clone, Debug, Default)]
pub struct BufferOptions {
    pub size: u64,
    pub usage: BufferUsage,
    pub location: MemoryLocation,
}

pub(crate) struct BufferInner {
    pub(crate) device: Device,
    pub(crate) native: Box<dyn Native>,
    pub(crate) options: BufferOptions,
}

#[derive(Clone)]
pub struct Buffer(pub(crate) Arc<BufferInner>);

impl Buffer {
    pub fn size(&self) -> u64 {
        self.0.options.size
    }

    pub fn usage(&self) -> BufferUsage {
        self.0.options.usage
    }

    pub fn write<T: Pod>(&self, offset: u64, data: &[T]) -> Result<()> {
        self.write_bytes(offset, cast_slice(data))
    }

    pub fn read<T: Pod>(&self, offset: u64, out: &mut [T]) -> Result<()> {
        self.read_bytes(offset, cast_slice_mut(out))
    }

    pub fn write_bytes(&self, offset: u64, data: &[u8]) -> Result<()> {
        self.check_range(offset, data.len())?;
        if data.is_empty() {
            return Ok(());
        }
        self.0
            .device
            .backend()
            .write_buffer(&*self.0.native, offset, data)
    }

    pub fn read_bytes(&self, offset: u64, out: &mut [u8]) -> Result<()> {
        self.check_range(offset, out.len())?;
        if out.is_empty() {
            return Ok(());
        }
        self.0
            .device
            .backend()
            .read_buffer(&*self.0.native, offset, out)
    }

    fn check_range(&self, offset: u64, len: usize) -> Result<()> {
        let end = offset.checked_add(len as u64);
        if end.is_none_or(|end| end > self.size()) {
            return Err(invalid(format!(
                "range {offset}+{len} is outside the {} byte buffer",
                self.size()
            )));
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct TextureOptions {
    pub width: u32,
    pub height: u32,
    pub mip_levels: u32,
    pub format: Format,
    pub usage: TextureUsage,
}

impl Default for TextureOptions {
    fn default() -> Self {
        TextureOptions {
            width: 1,
            height: 1,
            mip_levels: 1,
            format: Format::Rgba8Unorm,
            usage: TextureUsage::SAMPLED | TextureUsage::COPY_DST,
        }
    }
}

impl TextureOptions {
    pub fn mip_size(&self, mip: u32) -> (u32, u32) {
        ((self.width >> mip).max(1), (self.height >> mip).max(1))
    }

    pub fn mip_bytes(&self, mip: u32) -> usize {
        let (width, height) = self.mip_size(mip);
        width as usize * height as usize * self.format.bytes_per_pixel() as usize
    }
}

pub(crate) struct TextureInner {
    pub(crate) device: Device,
    pub(crate) native: Box<dyn Native>,
    pub(crate) options: TextureOptions,
}

#[derive(Clone)]
pub struct Texture(pub(crate) Arc<TextureInner>);

impl Texture {
    pub fn width(&self) -> u32 {
        self.0.options.width
    }

    pub fn height(&self) -> u32 {
        self.0.options.height
    }

    pub fn format(&self) -> Format {
        self.0.options.format
    }

    pub fn options(&self) -> &TextureOptions {
        &self.0.options
    }

    /// Replaces a whole mip level with tightly packed rows.
    pub fn write(&self, mip: u32, data: &[u8]) -> Result<()> {
        self.check_mip(mip, data.len())?;
        self.0
            .device
            .backend()
            .write_texture(&*self.0.native, mip, data)
    }

    pub fn read(&self, mip: u32, out: &mut [u8]) -> Result<()> {
        self.check_mip(mip, out.len())?;
        self.0
            .device
            .backend()
            .read_texture(&*self.0.native, mip, out)
    }

    fn check_mip(&self, mip: u32, len: usize) -> Result<()> {
        if mip >= self.0.options.mip_levels {
            return Err(invalid(format!("mip level {mip} does not exist")));
        }
        let expected = self.0.options.mip_bytes(mip);
        if len != expected {
            return Err(invalid(format!(
                "mip level {mip} holds {expected} bytes, got {len}"
            )));
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct SamplerOptions {
    pub mag: Filter,
    pub min: Filter,
    pub mipmap: Filter,
    pub address_u: AddressMode,
    pub address_v: AddressMode,
    pub address_w: AddressMode,
    /// 1.0 turns anisotropic filtering off.
    pub max_anisotropy: f32,
}

impl Default for SamplerOptions {
    fn default() -> Self {
        SamplerOptions {
            mag: Filter::Linear,
            min: Filter::Linear,
            mipmap: Filter::Linear,
            address_u: AddressMode::Repeat,
            address_v: AddressMode::Repeat,
            address_w: AddressMode::Repeat,
            max_anisotropy: 1.0,
        }
    }
}

pub(crate) struct SamplerInner {
    pub(crate) native: Box<dyn Native>,
}

#[derive(Clone)]
pub struct Sampler(pub(crate) Arc<SamplerInner>);

#[derive(Clone, Debug, Default)]
pub struct RasterOptions {
    pub vertex_buffers: Vec<VertexBuffer>,
    pub topology: Topology,
    pub cull_mode: CullMode,
    pub front_face: FrontFace,
    /// One entry per color attachment of the render passes the pipeline is used in.
    pub color_targets: Vec<ColorTarget>,
    pub depth: Option<DepthState>,
}

/// One hit group of a ray tracing pipeline: the shaders that run when a ray hits a surface.
/// Triangle geometry uses `closest_hit` and `any_hit`; AABB geometry also needs `intersection`.
#[derive(Clone, Debug, Default)]
pub struct HitGroup {
    pub closest_hit: Option<&'static str>,
    pub any_hit: Option<&'static str>,
    pub intersection: Option<&'static str>,
}

#[derive(Clone, Debug)]
pub struct RayTracingOptions {
    pub miss: Vec<&'static str>,
    pub hit_groups: Vec<HitGroup>,
    pub max_recursion_depth: u32,
}

impl Default for RayTracingOptions {
    fn default() -> Self {
        RayTracingOptions {
            miss: Vec::new(),
            hit_groups: Vec::new(),
            max_recursion_depth: 1,
        }
    }
}

pub(crate) enum PipelineDesc {
    Compute {
        shader: &'static ShaderModule,
        entry: String,
    },
    Raster {
        shader: &'static ShaderModule,
        vertex: String,
        fragment: Option<String>,
        options: RasterOptions,
    },
    RayTracing {
        shader: &'static ShaderModule,
        raygen: String,
        options: RayTracingOptions,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PipelineKind {
    Compute,
    Raster,
    RayTracing,
}

pub(crate) struct PipelineInner {
    pub(crate) native: Box<dyn Native>,
    pub(crate) kind: PipelineKind,
}

#[derive(Clone)]
pub struct Pipeline(pub(crate) Arc<PipelineInner>);

impl Pipeline {
    pub fn kind(&self) -> PipelineKind {
        self.0.kind
    }
}

fn find_entry(shader: &ShaderModule, name: &str, stage: Stage) -> Result<()> {
    match shader.entry(name) {
        Some(entry) if entry.stage == stage => Ok(()),
        Some(entry) => Err(Error::Shader {
            message: format!("`{name}` is a {:?} entry point, not {stage:?}", entry.stage),
        }),
        None => Err(Error::Shader {
            message: format!("shader `{}` has no entry point `{name}`", shader.name),
        }),
    }
}

#[derive(Clone)]
pub enum Geometry {
    Triangles {
        vertices: Buffer,
        vertex_offset: u64,
        vertex_count: u32,
        vertex_stride: u32,
        /// `Float32x3` positions are the only supported format.
        vertex_format: VertexFormat,
        indices: Option<(Buffer, IndexType)>,
        index_offset: u64,
        index_count: u32,
        /// Opaque geometry skips any-hit shaders.
        opaque: bool,
    },
    /// Axis-aligned boxes, each `min.xyz, max.xyz` as six `f32`s, hit by intersection shaders.
    Aabbs {
        boxes: Buffer,
        offset: u64,
        count: u32,
        stride: u32,
        opaque: bool,
    },
}

pub(crate) enum AccelDesc {
    Blas { geometries: Vec<Geometry> },
    Tlas { max_instances: u32 },
}

pub(crate) struct BlasInner {
    pub(crate) native: Box<dyn Native>,
    pub(crate) geometries: Vec<Geometry>,
}

/// Bottom-level acceleration structure: the geometry of one object.
#[derive(Clone)]
pub struct Blas(pub(crate) Arc<BlasInner>);

pub(crate) struct TlasInner {
    pub(crate) native: Box<dyn Native>,
    pub(crate) max_instances: u32,
}

/// Top-level acceleration structure: the instances rays are traced against.
#[derive(Clone)]
pub struct Tlas(pub(crate) Arc<TlasInner>);

impl Tlas {
    pub fn max_instances(&self) -> u32 {
        self.0.max_instances
    }
}

#[derive(Clone)]
pub struct Instance {
    pub blas: Blas,
    /// Row-major 3x4 object-to-world matrix.
    pub transform: [[f32; 4]; 3],
    /// Readable in shaders as `instance_custom_index()`; the low 24 bits are used.
    pub custom_index: u32,
    /// Ray masks are tested against `cull_mask` of `trace_ray`.
    pub mask: u8,
    /// Added to the hit group index of every geometry in the instance.
    pub hit_group_offset: u32,
    /// Skips any-hit shaders for the whole instance.
    pub opaque: bool,
}

impl Instance {
    pub fn new(blas: &Blas) -> Instance {
        Instance {
            blas: blas.clone(),
            transform: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
            ],
            custom_index: 0,
            mask: 0xff,
            hit_group_offset: 0,
            opaque: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SurfaceOptions {
    /// Wait for the display's refresh before presenting.
    pub vsync: bool,
}

impl Default for SurfaceOptions {
    fn default() -> Self {
        SurfaceOptions { vsync: true }
    }
}

pub(crate) struct SurfaceInner {
    pub(crate) device: Device,
    pub(crate) native: Box<dyn Native>,
}

/// Where a window's frames are presented.
#[derive(Clone)]
pub struct Surface(pub(crate) Arc<SurfaceInner>);

/// One image of a surface, to render into and then `present`.
pub struct Frame {
    surface: Surface,
    texture: Texture,
}

impl Surface {
    pub fn resize(&self, width: u32, height: u32) -> Result<()> {
        self.0
            .device
            .backend()
            .resize_surface(&*self.0.native, width, height)
    }

    /// The format of the frames' textures, which render pipelines must target.
    pub fn format(&self) -> Result<Format> {
        self.0.device.backend().surface_format(&*self.0.native)
    }

    /// Waits for the next image. Rebuilds the swapchain when the window changed size.
    pub fn acquire(&self) -> Result<Frame> {
        let Acquired {
            texture,
            texture_desc,
        } = self.0.device.backend().acquire(&*self.0.native)?;
        Ok(Frame {
            surface: self.clone(),
            texture: Texture(Arc::new(TextureInner {
                device: self.0.device.clone(),
                native: texture,
                options: texture_desc,
            })),
        })
    }
}

impl Frame {
    pub fn texture(&self) -> &Texture {
        &self.texture
    }

    /// Shows the frame once the commands that rendered into it have run.
    pub fn present(self) -> Result<()> {
        self.surface
            .0
            .device
            .backend()
            .present(&*self.surface.0.native, &*self.texture.0.native)
    }
}

impl Device {
    pub fn create_buffer(&self, options: BufferOptions) -> Result<Buffer> {
        if options.size == 0 {
            return Err(invalid("a buffer needs a size above 0"));
        }
        if options.usage == BufferUsage::empty() {
            return Err(invalid("a buffer needs at least one usage flag"));
        }
        let native = self.backend().create_buffer(&options)?;
        Ok(Buffer(Arc::new(BufferInner {
            device: self.clone(),
            native,
            options,
        })))
    }

    /// Creates a buffer holding `data`. `COPY_DST` is added to `usage`.
    pub fn create_buffer_with<T: Pod>(
        &self,
        usage: BufferUsage,
        location: MemoryLocation,
        data: &[T],
    ) -> Result<Buffer> {
        let buffer = self.create_buffer(BufferOptions {
            size: std::mem::size_of_val(data) as u64,
            usage: usage | BufferUsage::COPY_DST,
            location,
        })?;
        buffer.write(0, data)?;
        Ok(buffer)
    }

    pub fn create_texture(&self, options: TextureOptions) -> Result<Texture> {
        if options.width == 0 || options.height == 0 {
            return Err(invalid("a texture needs a size above 0"));
        }
        let max_mips = 32 - options.width.max(options.height).leading_zeros();
        if options.mip_levels == 0 || options.mip_levels > max_mips {
            return Err(invalid(format!(
                "a {}x{} texture has 1 to {max_mips} mip levels",
                options.width, options.height
            )));
        }
        if options.usage == TextureUsage::empty() {
            return Err(invalid("a texture needs at least one usage flag"));
        }
        let native = self.backend().create_texture(&options)?;
        Ok(Texture(Arc::new(TextureInner {
            device: self.clone(),
            native,
            options,
        })))
    }

    pub fn create_sampler(&self, options: SamplerOptions) -> Result<Sampler> {
        let native = self.backend().create_sampler(&options)?;
        Ok(Sampler(Arc::new(SamplerInner { native })))
    }

    pub fn create_compute_pipeline(
        &self,
        shader: &'static ShaderModule,
        entry: &str,
    ) -> Result<Pipeline> {
        find_entry(shader, entry, Stage::Compute)?;
        let desc = PipelineDesc::Compute {
            shader,
            entry: entry.to_string(),
        };
        self.make_pipeline(&desc, PipelineKind::Compute)
    }

    pub fn create_raster_pipeline(
        &self,
        shader: &'static ShaderModule,
        vertex: &str,
        fragment: &str,
        options: RasterOptions,
    ) -> Result<Pipeline> {
        find_entry(shader, vertex, Stage::Vertex)?;
        find_entry(shader, fragment, Stage::Fragment)?;
        let desc = PipelineDesc::Raster {
            shader,
            vertex: vertex.to_string(),
            fragment: Some(fragment.to_string()),
            options,
        };
        self.make_pipeline(&desc, PipelineKind::Raster)
    }

    pub fn create_ray_tracing_pipeline(
        &self,
        shader: &'static ShaderModule,
        raygen: &str,
        options: RayTracingOptions,
    ) -> Result<Pipeline> {
        if !self.capabilities().ray_tracing_pipeline {
            return Err(Error::Unsupported {
                what: "ray tracing pipelines",
            });
        }
        find_entry(shader, raygen, Stage::RayGeneration)?;
        for miss in &options.miss {
            find_entry(shader, miss, Stage::Miss)?;
        }
        for group in &options.hit_groups {
            if let Some(name) = group.closest_hit {
                find_entry(shader, name, Stage::ClosestHit)?;
            }
            if let Some(name) = group.any_hit {
                find_entry(shader, name, Stage::AnyHit)?;
            }
            if let Some(name) = group.intersection {
                find_entry(shader, name, Stage::Intersection)?;
            }
        }
        let desc = PipelineDesc::RayTracing {
            shader,
            raygen: raygen.to_string(),
            options,
        };
        self.make_pipeline(&desc, PipelineKind::RayTracing)
    }

    fn make_pipeline(&self, desc: &PipelineDesc, kind: PipelineKind) -> Result<Pipeline> {
        let native = self.backend().create_pipeline(desc)?;
        Ok(Pipeline(Arc::new(PipelineInner { native, kind })))
    }

    pub fn create_blas(&self, geometries: Vec<Geometry>) -> Result<Blas> {
        if !self.capabilities().acceleration_structures {
            return Err(Error::Unsupported {
                what: "acceleration structures",
            });
        }
        if geometries.is_empty() {
            return Err(invalid("a BLAS needs at least one geometry"));
        }
        let desc = AccelDesc::Blas { geometries };
        let native = self.backend().create_acceleration_structure(&desc)?;
        let AccelDesc::Blas { geometries } = desc else {
            unreachable!("the description was built as a BLAS above");
        };
        Ok(Blas(Arc::new(BlasInner { native, geometries })))
    }

    pub fn create_tlas(&self, max_instances: u32) -> Result<Tlas> {
        if !self.capabilities().acceleration_structures {
            return Err(Error::Unsupported {
                what: "acceleration structures",
            });
        }
        if max_instances == 0 {
            return Err(invalid("a TLAS needs room for at least one instance"));
        }
        let native = self
            .backend()
            .create_acceleration_structure(&AccelDesc::Tlas { max_instances })?;
        Ok(Tlas(Arc::new(TlasInner {
            native,
            max_instances,
        })))
    }

    pub fn create_surface(
        &self,
        window: &crate::window::Window,
        options: SurfaceOptions,
    ) -> Result<Surface> {
        let native = self
            .backend()
            .create_surface(&window.native_window(), &options)?;
        Ok(Surface(Arc::new(SurfaceInner {
            device: self.clone(),
            native,
        })))
    }
}
