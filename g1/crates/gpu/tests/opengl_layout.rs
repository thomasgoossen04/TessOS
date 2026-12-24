//! The layout suite on OpenGL.

const BACKEND: g1_gpu::BackendKind = g1_gpu::BackendKind::OpenGl;

#[path = "suites/layout.rs"]
mod suite;
