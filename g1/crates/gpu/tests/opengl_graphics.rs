//! The graphics suite on OpenGL.

const BACKEND: g1_gpu::BackendKind = g1_gpu::BackendKind::OpenGl;

#[path = "suites/graphics.rs"]
mod suite;
