//! The graphics suite on Vulkan.

const BACKEND: g1_gpu::BackendKind = g1_gpu::BackendKind::Vulkan;

#[path = "suites/graphics.rs"]
mod suite;
