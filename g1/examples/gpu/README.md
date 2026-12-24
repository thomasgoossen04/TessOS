# g1-gpu example

`g1-gpu` is a cross-platform GPU abstraction for compute, rasterization and ray tracing. Shaders
are written in Rust syntax inside the `shader!` macro and compiled to SPIR-V and GLSL while the program
builds, so there is no shader toolchain and no separate shader files.

This example demonstrates:

- **compute**: opening a `Device`, a compute shader with a storage buffer and push constants,
  recording a `CommandList`, submitting it and reading the result back.
- **triangle**: a window with a spinning triangle: a vertex and fragment shader, a vertex buffer, a
  raster pipeline and presenting to a window surface.
- **raytrace**: a ray traced scene (checkered floor and a spinning cube with shadows) using
  acceleration structures, a ray tracing pipeline with two miss shaders, and a storage image that is
  blitted to the window. Needs a GPU with hardware ray tracing.
- **monitors**: `Monitors`, listing the monitors and reporting them as they are plugged in and out
  (Wayland; runs until interrupted).

Run them with:

```sh
cargo run -p example-gpu                   # compute
cargo run -p example-gpu -- triangle       # close the window or press Escape
cargo run -p example-gpu -- raytrace
cargo run -p example-gpu -- monitors
```

Add `--frames N` to a window example to close it after `N` frames.

Use `--opengl-compat` to draw the spinning triangle on OpenGL 3.3 core, including Linux VMs
with a suitable guest driver. The default also tries this mode if Vulkan and OpenGL 4.3 fail
to start. Compute needs OpenGL 4.3 or Vulkan.

```sh
cargo run -p example-gpu -- triangle --opengl-compat
cargo run -p example-gpu -- compute --opengl
cargo run -p example-gpu -- triangle --opengl
```

See [docs/gpu/index.md](../../docs/gpu/index.md) for the full guide.
