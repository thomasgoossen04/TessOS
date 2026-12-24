# g1-gpu

A cross-platform GPU abstraction for compute, rasterization and ray tracing. One API describes
devices, resources and recorded command lists; a backend per graphics API runs them. Shaders are
written in Rust syntax and compiled at build time.

## Why it is shaped this way

- **Commands are recorded, then submitted.** `CommandList` only collects commands. At `submit` the
  backend translates them and inserts every barrier and layout transition itself, so users never
  synchronize by hand and lists can be built on any thread.
- **Resources are reference-counted handles.** `Buffer`, `Texture`, `Pipeline` and the rest are cheap
  clones. A command list keeps its resources alive; the backend frees one only after the GPU has
  finished with it.
- **One error type.** `Error` names what failed in the caller's terms; `Capabilities` says up front
  what a device can do, and calls that need a missing feature return `Error::Unsupported`.
- **Backend selection.** `BackendKind::Auto` tries Vulkan, OpenGL 4.3 and [OpenGL 3.3](opengl.md) in order, going on
  to the next however one fails to start: a Vulkan loader can be installed and its drivers still
  fail, as in virtual machines. It fails with `Error::NoBackend`, naming both reasons, when none
  starts. A device that draws to windows stays on
  [the compositor's GPU](devices-and-resources.md#the-compositors-gpu). The Null backend is only used when asked for.

## Pages

- [devices-and-resources.md](devices-and-resources.md): opening a device, buffers, textures, samplers.
- [commands.md](commands.md): recording and submitting work.
- [vulkan.md](vulkan.md): the Vulkan backend, its requirements and how it synchronizes work.
- [opengl.md](opengl.md): the OpenGL backend and how it differs from Vulkan.
- [rendering.md](rendering.md): render passes, raster pipelines and drawing to textures and windows.
- [ray-tracing.md](ray-tracing.md): acceleration structures, ray tracing pipelines and ray queries.
- [windows.md](windows.md): opening windows and handling their events.
- [shaders.md](shaders.md): the `shader!` language, entry points, bindings and memory layout.
