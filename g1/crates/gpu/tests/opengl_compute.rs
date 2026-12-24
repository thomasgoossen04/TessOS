//! The compute suite on OpenGL.

const BACKEND: g1_gpu::BackendKind = g1_gpu::BackendKind::OpenGl;

#[path = "suites/compute.rs"]
mod suite;
