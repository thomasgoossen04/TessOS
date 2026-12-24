//! The window suite on Vulkan.

const BACKEND: g1_gpu::BackendKind = g1_gpu::BackendKind::Vulkan;

#[path = "suites/window.rs"]
mod suite;
