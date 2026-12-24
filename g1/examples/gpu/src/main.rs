//! Showcases g1-gpu: `cargo run -p example-gpu` runs a compute shader, `-- triangle` opens a window
//! with a spinning triangle and `-- raytrace` renders a ray traced scene in one, and `-- monitors` lists the monitors and follows hotplug. A window example
//! closes by itself after `--frames N` frames, and `--opengl` runs `compute` or `triangle` on the
//! OpenGL backend. Use `triangle --opengl-compat` to exercise OpenGL 3.3.
#![allow(clippy::print_stdout)]

use g1::gpu::{BackendKind, DeviceOptions};

mod compute;
mod monitors;
mod raytrace;
mod triangle;

fn frame_limit() -> Option<u64> {
    let mut args = std::env::args();
    while let Some(arg) = args.next() {
        if arg == "--frames" {
            return args.next().and_then(|n| n.parse().ok());
        }
    }
    None
}

/// Device selection for the compute and triangle examples.
fn device_options() -> DeviceOptions {
    DeviceOptions {
        backend: if std::env::args().any(|arg| arg == "--opengl-compat") {
            BackendKind::OpenGlCompat
        } else if std::env::args().any(|arg| arg == "--opengl") {
            BackendKind::OpenGl
        } else {
            BackendKind::Auto
        },
        // The window examples have to open the GPU the compositor accepts.
        present: std::env::args().any(|arg| arg == "triangle"),
        ..Default::default()
    }
}

fn main() -> Result<(), g1::gpu::Error> {
    let limit = frame_limit();
    match std::env::args()
        .nth(1)
        .filter(|a| a != "--opengl" && a != "--opengl-compat")
        .as_deref()
    {
        None | Some("compute") => compute::run(),
        Some("triangle") => triangle::run(limit),
        Some("raytrace") => raytrace::run(limit),
        Some("monitors") => monitors::run(),
        Some(other) => {
            println!("unknown example `{other}`; use compute, triangle, raytrace or monitors");
            Ok(())
        }
    }
}
