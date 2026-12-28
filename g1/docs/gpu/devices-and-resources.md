# Devices and resources

`Device::open(DeviceOptions)` connects to a GPU. `DeviceOptions::default()` asks for the best
hardware backend on the best adapter: `power` prefers a discrete or an integrated GPU, and
`adapter` picks one by the index `Device::adapters` lists. A device that draws to windows sets
`present`, so it opens on [the compositor's GPU](#the-compositors-gpu). When no hardware backend starts, `open`
fails with `Error::NoBackend`. `BackendKind::Null` opens a backend that keeps buffers and
textures in host memory and executes copies, which is what tests on machines without a GPU use.

```rust
use g1_gpu::{BackendKind, BufferUsage, Device, DeviceOptions, MemoryLocation};

let device = Device::open(DeviceOptions {
    backend: BackendKind::Null,
    ..Default::default()
})?;
let buffer = device.create_buffer_with(
    BufferUsage::STORAGE,
    MemoryLocation::Upload,
    &[1.0f32, 2.0, 3.0],
)?;
let mut out = [0.0f32; 3];
buffer.read(0, &mut out)?;
assert_eq!(out, [1.0, 2.0, 3.0]);
# Ok::<(), g1_gpu::Error>(())
```

## The compositor's GPU

On a machine with several GPUs a Wayland compositor draws on one of them, and may be unable to
import what another draws: the program then ends with a protocol error such as
`invalid arguments for wl_surface#7.attach`. A virtual machine with a virtual display and a
passed-through card is one such machine. With `present: true` the device follows the compositor,
which names its GPU in `zwp_linux_dmabuf_v1` feedback:

- A Vulkan device on that GPU (matched by `VK_EXT_physical_device_drm`) comes before what `power`
  prefers, so on a laptop with two GPUs an interface draws on the one that shows it. On Linux, the
  backend loads only that GPU's Vulkan ICD through `VK_LUNARG_direct_driver_loading` when the
  loader supports it and no driver environment variable overrides it, leaving other GPUs' device
  nodes unopened so they can sleep or be passed through to a virtual machine.
- When there is none, `Auto` opens [OpenGL](opengl.md), which reads each frame back and hands it to
  the compositor's own GPU, so it shows whichever GPU drew it. Only if OpenGL fails too does `Auto`
  take a Vulkan device elsewhere.
- `adapter` overrides all of this, and an explicit `BackendKind::Vulkan` still opens a device on
  another GPU when it is the only one.

Without `present`, as for compute, or where nothing names the GPU (X11 alone, other platforms,
compositors without version 4 of the protocol), only `power` and `adapter` choose.

## Buffers

A buffer has a size, the usages it is created for (`BufferUsage`) and a `MemoryLocation`:
`Device` memory is fastest for the GPU, `Upload` memory is written by the CPU, `Readback` memory is
read by the CPU. `write` and `read` work on every location; on `Device` memory the backend stages the
copy. Typed access takes any `Pod` type; `Pod` types have no padding bytes, which is why structs
made by `shader!` carry explicit padding fields.

## Textures

Textures are 2D, with `mip_levels` levels and one `Format`. `write` and `read` move one whole mip
level as tightly packed rows. A texture whose usage is only `COPY_SRC` and `COPY_DST` is for copies
and blits: binding it in a shader or attaching it to a render pass is an error.

## Capabilities

`Device::capabilities()` reports limits (push constant size, texture size, workgroup size) and
features (`acceleration_structures`, `ray_query`, `ray_tracing_pipeline`). The ray tracing features
are only there when the device was opened with `DeviceOptions::ray_tracing`.
