//! Plain data shared by the API: formats, usage flags and the descriptions of resources.

g1_core::bitflags! {
    /// What a buffer is used for. Every use a buffer sees must be declared when it is created.
    pub struct BufferUsage: u32 {
        const VERTEX = 1 << 0;
        const INDEX = 1 << 1;
        const UNIFORM = 1 << 2;
        const STORAGE = 1 << 3;
        const INDIRECT = 1 << 4;
        const COPY_SRC = 1 << 5;
        const COPY_DST = 1 << 6;
        /// Vertex, index, AABB or instance data read by acceleration structure builds.
        const ACCELERATION_INPUT = 1 << 7;
    }
}

g1_core::bitflags! {
    /// What a texture is used for.
    pub struct TextureUsage: u32 {
        /// Read in shaders through a sampler.
        const SAMPLED = 1 << 0;
        /// Read and written in shaders without a sampler.
        const STORAGE = 1 << 1;
        const RENDER_TARGET = 1 << 2;
        const COPY_SRC = 1 << 3;
        const COPY_DST = 1 << 4;
    }
}

/// Where a buffer lives. `Device` memory is fastest for the GPU; `write` and `read` still work on
/// it, through a staging copy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemoryLocation {
    #[default]
    Device,
    /// The CPU writes, the GPU reads.
    Upload,
    /// The GPU writes, the CPU reads.
    Readback,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Rgba8Unorm,
    Rgba8Srgb,
    Bgra8Unorm,
    Bgra8Srgb,
    Rgba16Float,
    Rgba32Float,
    R8Unorm,
    Rg8Unorm,
    R16Float,
    R32Float,
    Rg32Float,
    R32Uint,
    Depth32Float,
}

impl Format {
    pub fn bytes_per_pixel(self) -> u32 {
        match self {
            Format::R8Unorm => 1,
            Format::Rg8Unorm | Format::R16Float => 2,
            Format::Rgba8Unorm
            | Format::Rgba8Srgb
            | Format::Bgra8Unorm
            | Format::Bgra8Srgb
            | Format::R32Float
            | Format::R32Uint
            | Format::Depth32Float => 4,
            Format::Rgba16Float | Format::Rg32Float => 8,
            Format::Rgba32Float => 16,
        }
    }

    pub fn is_depth(self) -> bool {
        self == Format::Depth32Float
    }
}

/// The type of one vertex attribute as the vertex shader receives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VertexFormat {
    Float32,
    Float32x2,
    Float32x3,
    Float32x4,
    Uint32,
    Sint32,
    /// Four bytes read as `0.0..=1.0` floats.
    Unorm8x4,
}

impl VertexFormat {
    pub fn size(self) -> u32 {
        match self {
            VertexFormat::Float32 | VertexFormat::Uint32 | VertexFormat::Sint32 => 4,
            VertexFormat::Unorm8x4 => 4,
            VertexFormat::Float32x2 => 8,
            VertexFormat::Float32x3 => 12,
            VertexFormat::Float32x4 => 16,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IndexType {
    U16,
    #[default]
    U32,
}

impl IndexType {
    pub fn size(self) -> u32 {
        match self {
            IndexType::U16 => 2,
            IndexType::U32 => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    Nearest,
    #[default]
    Linear,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AddressMode {
    #[default]
    Repeat,
    MirrorRepeat,
    ClampToEdge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareOp {
    Never,
    Less,
    Equal,
    LessEqual,
    Greater,
    NotEqual,
    GreaterEqual,
    Always,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Topology {
    #[default]
    TriangleList,
    TriangleStrip,
    LineList,
    LineStrip,
    PointList,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CullMode {
    #[default]
    None,
    Front,
    Back,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrontFace {
    #[default]
    CounterClockwise,
    Clockwise,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlendFactor {
    Zero,
    One,
    SrcAlpha,
    OneMinusSrcAlpha,
    DstAlpha,
    OneMinusDstAlpha,
    /// `SrcAlpha` for color and `One` for alpha.
    SrcAlphaOver,
}

/// Blending of a color target: `src * src_factor + dst * dst_factor`, for color and alpha alike
/// except with [`BlendFactor::SrcAlphaOver`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blend {
    pub src: BlendFactor,
    pub dst: BlendFactor,
}

impl Blend {
    pub const ALPHA: Blend = Blend {
        src: BlendFactor::SrcAlpha,
        dst: BlendFactor::OneMinusSrcAlpha,
    };
    /// Draws straight-alpha colors over the target so that its alpha stays right: a target that
    /// starts transparent ends with premultiplied colors, as transparent windows take.
    pub const OVER: Blend = Blend {
        src: BlendFactor::SrcAlphaOver,
        dst: BlendFactor::OneMinusSrcAlpha,
    };
    pub const ADD: Blend = Blend {
        src: BlendFactor::One,
        dst: BlendFactor::One,
    };
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VertexAttribute {
    pub location: u32,
    pub format: VertexFormat,
    pub offset: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VertexStep {
    #[default]
    Vertex,
    Instance,
}

/// How one vertex buffer slot is read: `stride` bytes per vertex (or instance) and the attributes
/// inside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VertexBuffer {
    pub stride: u32,
    pub step: VertexStep,
    pub attributes: Vec<VertexAttribute>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorTarget {
    pub format: Format,
    pub blend: Option<Blend>,
}

impl ColorTarget {
    pub fn new(format: Format) -> ColorTarget {
        ColorTarget {
            format,
            blend: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DepthState {
    pub format: Format,
    pub write: bool,
    pub compare: CompareOp,
}

impl Default for DepthState {
    fn default() -> Self {
        DepthState {
            format: Format::Depth32Float,
            write: true,
            compare: CompareOp::Less,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub min_depth: f32,
    pub max_depth: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}
