//! `ShaderModule`: the compiled form of one `shader!` block, as plain constant data. The macro
//! fills it in; backends read it: Vulkan the SPIR-V, OpenGL the GLSL of each entry point. SPIR-V is
//! stored as bytes because a byte string literal compiles much faster than a long array of
//! integers.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    Vertex,
    Fragment,
    Compute,
    RayGeneration,
    Miss,
    ClosestHit,
    AnyHit,
    Intersection,
}

impl Stage {
    pub fn is_ray_tracing(self) -> bool {
        matches!(
            self,
            Stage::RayGeneration
                | Stage::Miss
                | Stage::ClosestHit
                | Stage::AnyHit
                | Stage::Intersection
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryPoint {
    pub name: &'static str,
    pub stage: Stage,
    /// Threads per workgroup; `[0; 3]` for stages other than compute.
    pub workgroup_size: [u32; 3],
    /// GLSL source with version-dependent declarations. Empty for ray tracing.
    pub glsl: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingKind {
    StorageBuffer { read_only: bool },
    UniformBuffer,
    SampledTexture,
    Sampler,
    StorageTexture,
    AccelerationStructure,
}

/// One resource the shader reads or writes, in descriptor set 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindingInfo {
    pub binding: u32,
    pub name: &'static str,
    pub kind: BindingKind,
}

#[derive(Debug)]
pub struct ShaderModule {
    pub name: &'static str,
    /// SPIR-V words in little-endian byte order.
    pub spirv: &'static [u8],
    pub entries: &'static [EntryPoint],
    pub bindings: &'static [BindingInfo],
    /// Bytes of push constants the shader declares, 0 if none.
    pub push_constant_size: u32,
    /// The combined samplers the GLSL sources use, by texture unit.
    pub texture_units: &'static [TextureUnit],
}

/// One texture unit of the GLSL sources: a texture and the sampler it is read through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureUnit {
    pub texture: u32,
    /// `None` for reads without a sampler (`texel`, `texture_size`).
    pub sampler: Option<u32>,
}

impl ShaderModule {
    pub fn entry(&self, name: &str) -> Option<&EntryPoint> {
        self.entries.iter().find(|entry| entry.name == name)
    }

    pub fn words(&self) -> Vec<u32> {
        let (words, _) = self.spirv.as_chunks::<4>();
        words.iter().map(|word| u32::from_le_bytes(*word)).collect()
    }
}
