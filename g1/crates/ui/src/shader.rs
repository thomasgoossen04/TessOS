//! Custom GPU shaders for `g1-ui` elements.
//!
//! `Shader` is a plain handle (like `Font`) so `Element` trees and `DrawList`s stay free of GPU
//! types. Register a `g1_gpu::ShaderModule` once with [`Shader::register`], then place it in a
//! view with [`crate::shader`].

use std::sync::{OnceLock, RwLock};

use g1_gpu::ShaderModule;

/// Push-constant block (80 bytes, 16-byte aligned) supplied to every custom UI shader.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct ShaderParams {
    /// Target viewport size `(width, height)` in physical pixels.
    pub viewport: [f32; 2],
    /// Element size `(width, height)` in logical pixels.
    pub size: [f32; 2],
    /// Element bounds `(x, y, width, height)` in physical pixels.
    pub rect: [f32; 4],
    /// Elapsed seconds since the UI started.
    pub time: f32,
    /// Element corner radius in logical pixels.
    pub corner_radius: f32,
    /// Effective element opacity in `[0, 1]`.
    pub opacity: f32,
    /// `1.0` when rendering to an sRGB surface, `0.0` otherwise.
    pub srgb: f32,
    /// Custom user parameters `[0..4]`.
    pub p0: [f32; 4],
    /// Custom user parameters `[4..8]`.
    pub p1: [f32; 4],
}

impl ShaderParams {
    pub(crate) fn as_bytes(&self) -> [u8; 80] {
        let mut out = [0u8; 80];
        let floats = [
            self.viewport[0],
            self.viewport[1],
            self.size[0],
            self.size[1],
            self.rect[0],
            self.rect[1],
            self.rect[2],
            self.rect[3],
            self.time,
            self.corner_radius,
            self.opacity,
            self.srgb,
            self.p0[0],
            self.p0[1],
            self.p0[2],
            self.p0[3],
            self.p1[0],
            self.p1[1],
            self.p1[2],
            self.p1[3],
        ];
        for (i, f) in floats.into_iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&f.to_ne_bytes());
        }
        out
    }
}

/// A shader's CPU form, for `SoftwareRenderer`: the straight-alpha color, encoded as sRGB, at `uv`
/// (`0..1` across the element). `ShaderParams::time` is 0 there.
pub type SoftwareShader = fn(&ShaderParams, [f32; 2]) -> [f32; 4];

/// Handle to a registered custom UI shader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shader(pub(crate) u32);

#[derive(Clone, Copy)]
pub(crate) struct ShaderEntry {
    pub(crate) module: &'static ShaderModule,
    pub(crate) vertex: &'static str,
    pub(crate) fragment: &'static str,
    pub(crate) software: Option<SoftwareShader>,
}

fn registry() -> &'static RwLock<Vec<ShaderEntry>> {
    static REG: OnceLock<RwLock<Vec<ShaderEntry>>> = OnceLock::new();
    REG.get_or_init(|| RwLock::new(Vec::new()))
}

impl Shader {
    /// Registers a `g1_gpu::ShaderModule` and its entry points, returning a reusable handle.
    ///
    /// Calling `register` again with the same `(module, vertex, fragment)` returns the existing
    /// handle instead of compiling a duplicate pipeline.
    pub fn register(
        module: &'static ShaderModule,
        vertex: &'static str,
        fragment: &'static str,
    ) -> Shader {
        let ptr = std::ptr::from_ref(module);
        let mut reg = registry().write().unwrap_or_else(|e| e.into_inner());
        if let Some(idx) = reg.iter().position(|e| {
            std::ptr::from_ref(e.module) == ptr && e.vertex == vertex && e.fragment == fragment
        }) {
            return Shader(idx as u32);
        }
        reg.push(ShaderEntry {
            module,
            vertex,
            fragment,
            software: None,
        });
        Shader(reg.len() as u32 - 1)
    }

    /// Gives the shader the CPU form `SoftwareRenderer` draws it with. Without one, the software
    /// renderer leaves the element out.
    pub fn with_software(self, software: SoftwareShader) -> Shader {
        let mut reg = registry().write().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = reg.get_mut(self.0 as usize) {
            entry.software = Some(software);
        }
        self
    }
}

pub(crate) fn lookup(shader: Shader) -> Option<ShaderEntry> {
    let reg = registry().read().unwrap_or_else(|e| e.into_inner());
    reg.get(shader.0 as usize).copied()
}
