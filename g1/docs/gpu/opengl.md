# The OpenGL backend

For older computers and virtual machines, choose `BackendKind::OpenGlCompat`. It uses OpenGL
3.3 core for drawing, even when the driver supports a newer version. A VM needs a guest driver
that supplies desktop OpenGL 3.3 or higher. On Linux this can be Mesa software rendering.

```rust,no_run
use g1_gpu::{BackendKind, Device, DeviceOptions};

let device = Device::open(DeviceOptions {
    backend: BackendKind::OpenGlCompat,
    ..Default::default()
})?;
# Ok::<(), g1_gpu::Error>(())
```

`BackendKind::Auto` tries Vulkan, then `OpenGl` (4.3 or newer), then `OpenGlCompat`, whatever error
Vulkan fails with.
Check `device.capabilities().backend` to see which opened. If your application needs compute,
select `OpenGl` explicitly or check that `max_workgroup_invocations` is nonzero before creating
a compute pipeline.

## Compatibility limits

- Drawing supports vertex and index buffers, instancing, sampled textures, depth testing,
  blending, uniforms and push constants. Use whole pixels for viewport positions and sizes.
- Compute, storage buffers, storage textures and different blend factors on different color
  targets return `Error::Unsupported`. The driver debug callback requires the 4.3 path.
- Use scalars, vectors, `mat3` and `mat4` in uniforms and push constants. The 3.3 path uses
  `std140` uniform blocks. Pipeline creation rejects `mat2`, arrays with elements aligned to
  less than 16 bytes and nested structs with alignment below 16 bytes to protect the
  [shader memory layout](shaders.md#memory-layout). Use `vec4` elements for portable arrays.
- The 3.3 shader implements `fma` with multiplication and addition, which can round twice.
- Below 4.6, indirect draws read their arguments back to the CPU and can stall the GPU.
  Anisotropic filtering requires the 4.6 path.

## Where it runs

| Platform | Context | Offscreen work | Window surfaces |
|----------|---------|----------------|-----------------|
| Linux | EGL (`libEGL.so.1`) | yes | Wayland and X11 |
| Windows | WGL (`opengl32.dll`) | yes | `Error::Window` |
| Web page | WebGL 2 | `OpenGlCompat` only | the canvas |
| macOS | CGL (OpenGL 4.1 core) | `OpenGlCompat` only | `Error::Window` |

Everything is loaded at runtime, so a program starts on a machine without OpenGL.

On Linux the context is made on an EGL device, so it needs no window system. EGL lists one device
per GPU; `power` and `adapter` choose among them. OpenGL does not say what kind of device a renderer
is, so the kind is judged from its name.

## In a web page

Compiled for `wasm32-unknown-unknown`, the compatibility path runs on WebGL 2, which is what `Auto`
opens. The page's script passes the imports made by `crates/gpu/web/g1-gpu.js` when it starts the
program; [g1-ui's script](../ui/web.md) does so. A device opened with `DeviceOptions::present` draws to
the page's canvas, and one at a time can; others draw offscreen. Beyond the limits above:

- `Error::Unsupported` answers BGRA textures, a vertex offset in an indexed draw, and pipelines that
  blend only some of their targets.
- Mistakes the driver would report, and running out of memory, go to the browser's console instead of
  coming back as errors: asking WebGL for errors waits for the GPU. A lost context is reported, as
  `Error::DeviceLost`; open another device then.
- Code in a page can't block, so waiting for a `Submission` returns at once. What is read afterwards
  is still the finished result.
- Textures of formats other than `Rgba8Unorm`, `R8Unorm` and `Rg8Unorm` can be read where the browser
  supports it.
- `Window` is the canvas: it has a size and takes a surface, and reports no events.
- `DeviceOptions::validation` does nothing.

## Differences from Vulkan

- Ray tracing and ray queries don't exist: the `Capabilities` flags for them are false, and creating
  a pipeline whose shader uses them returns `Error::Unsupported`.
- A viewport can't have a negative height.
- The number of storage buffers, images and texture units a shader may use is the driver's.

Clip space, texture rows, winding, depth range and `instance_index()` behave as on Vulkan.

## How it works

**One context.** A device owns one context behind a lock, and the thread that holds the lock makes
it current for the duration of a call. A dropped resource is queued and deleted the next time the
context is current. `Submission::wait` waits on a fence in slices, so other threads can submit
meanwhile.

**Submitting.** OpenGL runs a command as it is issued, so every list is validated before the first
command of any of them runs. On the compute path a memory barrier follows each dispatch and render
pass to order shader writes.

**Shaders.** `shader!` writes GLSL next to the SPIR-V. Pipeline creation selects GLSL 3.30,
4.30 or 4.60. Below 4.6 the vertex shader converts clip depth and adds the first instance
to the instance ID. On the compute path uniforms and push constants use read-only storage
blocks, which keep the `std430` layout of the generated Rust structs. Buffers, images and texture
units are numbered densely per kind, in binding order. A texture unit is one (texture, sampler)
pair the shader uses.
The driver compiles the source when the pipeline is created.

**Presenting.** In a web page the device's context is the canvas's, and `present` copies the frame
to it on the GPU. Elsewhere an EGL context belongs to one display, and the device's belongs to none. A surface
therefore has a second context on the window's display: `present` reads the frame back and draws it
into the window. That costs a copy through the CPU for every frame, which grows with the size of
the window.
