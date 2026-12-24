//! The window suite on OpenGL.

const BACKEND: g1_gpu::BackendKind = g1_gpu::BackendKind::OpenGl;

#[path = "suites/window.rs"]
mod suite;
