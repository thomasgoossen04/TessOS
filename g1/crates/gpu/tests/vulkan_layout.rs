//! The layout suite on Vulkan.

const BACKEND: g1_gpu::BackendKind = g1_gpu::BackendKind::Vulkan;

#[path = "suites/layout.rs"]
mod suite;
