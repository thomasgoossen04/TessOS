---
name: g1-gpu
description: Working with g1-gpu (and g1-gpu-macros) - cross-platform GPU abstraction for compute, rasterization and ray tracing with recorded command lists, automatic barriers, reference-counted resources and shaders written in Rust syntax. Use when using g1::gpu or changing anything in crates/gpu or crates/gpu-macros.
---

# g1-gpu

User-facing docs live in `docs/gpu/index.md`; this skill is for changing the block.

## What's in it

| Item | For | File |
|---|---|---|
| `Device`, `DeviceOptions`, `Capabilities`, `Submission` | opening a GPU, limits and features, waiting on work | `gpu/src/device.rs` |
| `Buffer`, `Texture`, `Sampler`, `Pipeline`, `Blas`, `Tlas`, `Surface`, `Frame` | resources, created from `Device` | `gpu/src/resource.rs` |
| `CommandList`, `Bind`, `RenderPass` | recording work, validated at submit | `gpu/src/commands.rs` |
| `ShaderModule`, `EntryPoint`, `BindingInfo` | the constant data a `shader!` block produces | `gpu/src/shader.rs` |
| `Pod`, `bytes_of`, `cast_slice` | plain data copied to the GPU as bytes | `gpu/src/pod.rs` |
| `Window`, `Event`, `Cursor`, `NativeWindow`, `LayerOptions` | windows and layer-shell surfaces, input, the handles a surface needs | `gpu/src/window/` |
| `Monitors`, `Monitor`, `MonitorEvent` | the monitors and their hotplug, Wayland only | `gpu/src/window/monitor.rs` |
| `SessionLock`, `LockEvent`, `LockId` | `ext-session-lock-v1` with a `Window` per monitor | `gpu/src/window/lock.rs` |
| `Error` | the one error enum (`g1_core::error!`) | `gpu/src/error.rs` |
| `shader!` | compiles Rust-syntax shaders to SPIR-V and GLSL at build time, plus layout-checked `#[repr(C)]` structs | `gpu-macros/src/shader/`, `docs/gpu/shaders.md` |

## How it's built

- The public types are thin: each holds `Box<dyn Native>` made by the backend and passes it back
  through `trait Backend` (`backend.rs`). Backends downcast with `backend::cast`, and release their
  own objects in `Drop`.
- Commands are recorded as a `Vec<Command>` that owns clones of every resource it uses, so a resource
  can't be freed while a list still refers to it. Backends translate at submit and own barrier and
  layout tracking.
- `Device::open` never falls back to `BackendKind::Null`.
- `Auto` falls back to OpenGL on every Vulkan error, not only `NoBackend`. To reproduce drivers that
  fail late, point `VK_DRIVER_FILES` at a fake ICD whose `vkEnumeratePhysicalDevices` returns
  `VK_ERROR_INITIALIZATION_FAILED`.
- `DeviceOptions::ray_tracing` enables the ray tracing extensions. Without it the `Capabilities` flags
  are false, which saves programs that only draw the 60 MB that NVIDIA's driver takes for ray
  tracing.
- `DeviceOptions::present` (set it on anything that draws to a window) asks
  `window::compositor_device` for the compositor's `DrmNode`; `vulkan/select.rs` ranks devices by
  it and holds the tests of that policy. On Linux, `sys/icd.rs` resolves the DRM node's kernel
  driver to its Vulkan ICD manifests (unless `VK_DRIVER_FILES`, `VK_ICD_FILENAMES`,
  `VK_LOADER_DRIVERS_SELECT` or `VK_LOADER_DRIVERS_DISABLE` is set) and `vulkan::open` loads only
  those ICDs via `VK_LUNARG_direct_driver_loading` in exclusive mode before falling back to loader
  discovery, so other GPUs' drivers are never loaded or opened. `Auto` first asks Vulkan strictly,
  then OpenGL, then Vulkan on any GPU. To see the fallback on a machine with two GPUs, run the
  compositor on one (`WLR_RENDER_DRM_DEVICE`) and point `VK_DRIVER_FILES` at the other's driver
  alone.
- Platform code lives only in `window/sys/` and in the backends' loaders; everything else is plain Rust.

## Transparent windows

`WindowOptions::transparent` is carried to surfaces in `NativeWindow::transparent`: the Vulkan
swapchain takes a premultiplied (or inherited) composite alpha (`composite_alpha` in
`vulkan/surface.rs`, with `OPAQUE` accepted on X11, where NVIDIA offers nothing else), EGL a config
with 8 bits of alpha (the 10-bit
formats, listed first, have 2), and X11 a window with a 32-bit visual. Wayland needs nothing more. Frames are
premultiplied; `Blend::OVER` produces that from straight-alpha shader output. Lock surfaces are
never transparent.

## The Vulkan backend (`gpu/src/vulkan/`)

Synchronization invariants: a layout transition always waits for the image's last write and the reads since, even when the new access is a read with empty stage/access (the present transition). An acquired swapchain image starts with `ImageState::acquired()`, a pending write at ALL_COMMANDS, so its first barrier chains with the acquire semaphore, which is waited at ALL_COMMANDS.

| File | Does |
|---|---|
| `vk.rs` | Vulkan structs, constants and function tables, taken from the registry `vk.xml` (`/usr/share/vulkan/registry`) with their exact layout. Structs have `new()` (sets `sType`) or `zeroed()`; functions are methods of `GlobalFns`/`InstanceFns`/`DeviceFns`. To use more of the API, copy the definition the same way |
| `mod.rs` | loads the library, creates the instance and device (feature chain, optional extensions), the `Backend` impl, the validation messenger |
| `select.rs` | adapter choice: the compositor's GPU, then `PowerPreference` |
| `shared.rs` | `Shared`: functions, device, the one queue, the timeline semaphore, memory allocation, the garbage list |
| `instances.rs` | instance lifetimes: creation under one lock, and an instance that is done with is retired and destroyed only once no instance is in use |
| `sync.rs` | `Hazard`/`ImageState`/`Barriers`: per-resource last use and the barriers a change of use needs |
| `resources.rs`, `pipelines.rs`, `accel.rs`, `surface.rs` | buffers/textures/samplers, pipelines and the shader binding table, acceleration structures, swapchains |
| `record.rs` | translates a `CommandList` into a command buffer and submits it |

Invariants:

- Every instance, a short-lived one like `adapters`' too, is made inside `instances::create`, and so
  is every call of the loader's global functions (`vkCreateInstance`, `vkEnumerateInstance*`, all in
  `create_instance`). NVIDIA's driver initializes itself in them and crashes (a null call in
  `vkCreateInstance`) when two threads are in them at once. The lock is not reentrant: nothing under
  it calls `create` or `retire`.
- Never call `vkDestroyInstance` directly: go through `instances::retire`. NVIDIA's driver keeps
  window-system state per process and crashes (a null call in `vkCreateSwapchainKHR` on another
  thread) when an instance is destroyed while another one is in use, which the window tests hit when
  they run in parallel.
- `Shared` outlives every native object (each holds an `Arc<Shared>`); objects free themselves in
  `Drop` by `retire`ing handles to the garbage list, destroyed once the timeline passes the
  submission counter recorded at drop time. Never call `vkDestroy*` on a resource directly.
- Take command buffers from `Shared::begin_commands` and `retire` them as `Garbage::Commands`, which
  resets the pool for reuse. NVIDIA's driver keeps about 6 KB for each destroyed pool whose buffer
  had push descriptors, so a pool per frame leaks.
- `submit` holds `queue_lock` for translation and submission, so resource state changes and queue
  order agree. Anything that submits (`one-shot` copies, `present`) takes the same lock.
- A command that uses a resource goes through `Barriers` first, in `record.rs`. A new command or
  resource use needs its stage and access mask there; barriers inside a render pass are not possible,
  so pass resources are gathered up front by `barrier_pass_resources`.
- A copy-only texture has no image views (the handles are 0): anything that puts a view in a
  descriptor or attachment goes through `required_view`.
- Tests run with the validation layer and assert `validation_messages()` is empty; removing a
  barrier must make `dependent_dispatches_are_ordered_without_manual_barriers` fail.

## The OpenGL backend (`gpu/src/opengl/`)

User-facing behaviour is in `docs/gpu/opengl.md`.

| File | Does |
|---|---|
| `gl.rs` | function pointers and constants, with the signatures of `GL/glcorearb.h`. To use more of the API, add it the same way |
| `mod.rs` | context choice, resources, pipelines, submission fences, the debug callback |
| `record.rs` | validates command lists, then issues them |
| `surface.rs` | presents through a second context on the window's display |
| `../sys/gl_egl.rs`, `gl_wgl.rs`, `gl_cgl.rs`, `web.rs` | the `GlContext` of each platform, one interface |
| `gpu/web/g1-gpu.js` | the OpenGL functions on WebGL 2 |

Invariants:

- Call OpenGL only through `Shared::current()`, which locks, makes the context current and releases
  it on drop. Never hold two, and never take `state` from a `Drop`: `retire` the name instead.
- Every render pass starts, under an empty viewport and scissor, with a clear that writes nothing.
  Without it virgl places the pass's viewport by the previous framebuffer's height, shifting what is
  drawn when the height changes. It has to work for `LoadOp::Load` passes too.
- virgl shows bugs that NVIDIA and llvmpipe don't. To test on it, start
  `virgl_test_server --use-egl-surfaceless --multi-clients --socket-path=<sock>` with
  `LIBGL_ALWAYS_SOFTWARE=1`, then run the tests with `LIBGL_ALWAYS_SOFTWARE=1
  GALLIUM_DRIVER=virpipe VTEST_SOCKET_NAME=<sock> VK_DRIVER_FILES=/dev/null`, both with
  `__EGL_VENDOR_LIBRARY_FILENAMES` naming Mesa's ICD.
- **WebGL** (`sys/web.rs`, `web/g1-gpu.js`): a function added to `Gl` in `gl.rs` is also added to
  `calls!` with the same signature, which nothing but a trap at the call checks, and to the script.
  `GlContext::WEB` marks what can't be hidden behind a function: `#version 300 es`, `present` without
  a second context, waits that don't block, and what `Unsupported` answers. Nothing on this path may
  call `Instant::now`. `glGetError` there only tells a lost context, so check the browser's console.
- `record::check` must reject everything `record::run` would reject by itself, or a submission is
  half executed.
- Slots are computed twice and have to agree: `glsl.rs` when writing the source and
  `apply_bindings` when binding (dense per kind, in binding order, push constants after buffers).
  Each push-constant upload creates a fresh buffer and deletes it when `record::run` finishes,
  instead of re-uploading into one shared buffer via `glBufferData` (which can leave stale SSBO
  bindings on drivers like virgl).
- `BackendKind::OpenGlCompat` forces the 3.3 core path even on newer drivers. Keep `Gl` and the
  presenter within 3.3. Only the 4.3 path loads `Compute`, and only 4.6 loads `NativeDraw`.
  Never infer version support from a non-null function pointer.
- Keep the GLSL version in sync with those tables. Below 4.6 the vertex shader remaps clip depth
  and adds the first instance from a uniform. The recorder offsets instance attributes and reads
  indirect records on the CPU. All paths mirror `glFrontFace` and flip rows in `present`.
- GLSL 330 uses `U{slot}` blocks and `t{unit}` samplers assigned after linking. Check `uniform_layout`
  before using std140. The emitter marks incompatible blocks with `#error G1_REQUIRES_430` so
  pipeline creation can report `Unsupported` before compiling.
- Test with `MESA_GL_VERSION_OVERRIDE=3.3 MESA_GLSL_VERSION_OVERRIDE=330 cargo test -p g1-gpu --test opengl_compat -- --nocapture`.
  Check for skipped devices. Exercise 4.3 with overrides 4.3 and 430 on the regular OpenGL suites.

## Windows (`gpu/src/window/`)

`window/mod.rs` holds the public types; `window/sys/` has a backend for Linux,
`web.rs` for the canvas of a page, and `unsupported.rs`, whose windows fail to open, for the rest;
`no_monitors.rs` stands in for `Monitors` and `Lock` outside Linux. Linux (`sys/linux/`) tries Wayland (`wayland.rs`), then X11 (`x11.rs`), both through `dlopen`:

- `wayland.rs` binds `wl_compositor`, `xdg_wm_base`, `wl_seat` and (optionally)
  `zxdg_decoration_manager_v1`, and `wp_viewporter` with `wp_fractional_scale_manager_v1` (both or
  neither: a buffer in monitor pixels needs the viewport). `Inner.size` is logical; `size()`,
  `Resized` and pointer positions are pixels. The xdg-shell interfaces are described by hand (`describe`); libwayland
  only reads names, versions and argument counts from them, so their argument type tables are null.
  Listeners are arrays of function pointers with exactly one entry per event of the bound version
  (pointer 9, keyboard 6): an event without an entry would crash. Callbacks write to `Inner`, which
  `poll_events` drains; `Connection` outlives the `Window` while a Vulkan surface holds it.
  Keyboard text comes from `xkb.rs`: the `keymap` event's fd is compiled with `libxkbcommon`
  (dlopen, optional), `modifiers` updates its state, and each key press asks it for UTF-8. Wayland
  leaves key repeat to the client: `Inner.held` tracks the held key, `poll_events` shortens its wait
  to the next repeat and emits `KeyDown { repeat: true }` plus its text.
- Dead keys: `compose.rs` feeds the keysym of each press to `libxkbcommon`'s compose state, on
  Wayland and X11 alike. It loads the locale's table (about 4 ms) at the first dead key or Compose
  key. Keys pressed with Ctrl, Alt or Meta skip it, and losing focus drops the sequence. A
  key without a sequence gives `Composed::Before`: the dead key's own character, then the key's.
- `Window::request_frame` sends `wl_surface.frame`, which the commit inside the driver's present
  carries; `Inner.frame_callback` is non-null until `frame_done`, and that is what `frame_ready`
  reads. A request while one is open does nothing. X11 and lock surfaces are always ready.
- `wait_readable` rounds its timeout up to whole milliseconds; rounding down makes callers spin.
- Clipboard: `wayland/clipboard.rs` uses the seat's `wl_data_device`; setting needs the serial of
  the latest key or button press, and reading our own selection returns the stored string because
  its `send` event would need this same thread. `x11.rs` owns `CLIPBOARD`, answers
  `SelectionRequest` and waits for `SelectionNotify` when reading (no `INCR`).
- `Window::start_drag` (Wayland only) makes a second data source with `text/uri-list` and calls
  `wl_data_device.start_drag` with the serial of the latest button press (`press`, not `serial`, which
  a key changes too); `Inner.clipboard.drag` is non-null until `cancelled` or `dnd_finished`. The
  picture is a `wl_shm` buffer on a surface of its own, placed by the offset of `attach`, which is why
  `wl_compositor` is bound below version 5. `DragEnded` is sent once, at `dnd_drop_performed` or
  `cancelled`; the compositor sends no release of the button. `g1-ui` has it as `Cx::start_drag_out`.
- Files over the window are `Inner.clipboard.held` from `enter` to `leave`, and `dropped` while their
  list is read on a thread. `leave` also follows a drop. A drop of the window's own files takes the
  list from `drag_content`, as the `send` event would need this same thread. `take_dropped` runs
  after the waker is cleared, or a list that arrives in between would wake nobody.
- To try drags for real, run two windows in a headless compositor that has
  `zwlr_virtual_pointer_manager_v1` and send it a press, motions and a release. `WAYLAND_DEBUG=client`
  shows both sides.
- `Waker` is an `eventfd` that `wait_readable` polls next to the display; lock surfaces have none.
- `dmabuf.rs`: `compositor_device`, the `main_device` of `zwp_linux_dmabuf_v1`'s default feedback,
  on a short connection of its own. It is skipped when `WAYLAND_SOCKET` is set, which connecting
  would use up.
- `monitors.rs`: `Outputs` binds every `wl_output` (and `xdg_output`) of a display through a
  registry of its own, so it works both inside `Window::open` (to pick `LayerOptions::monitor`) and
  as `Monitors` on a separate connection. Listeners hold pointers into the boxed `Output`s and the
  `State`; drop destroys the proxies first. A monitor is listed once `wl_output.done` and, with an
  output manager, its logical size arrived.
- `wayland/lock.rs`: a lock's surfaces share one connection. One `Inner` takes the seat's input and
  records `focus_changes`, by which `route_input` hands each event to a surface; each surface has
  its own `Inner` for size, scale and `Resized`. A lock surface is never committed before its first
  buffer (no initial commit, unlike a toplevel). Nothing but `Lock::unlock` may send
  `unlock_and_destroy`, and it waits for `locked` or `finished` first, since unlocking earlier is a
  protocol error. `tests/session_lock.rs` runs only with `G1_GPU_LOCK_TESTS=1`: set it only on a
  throwaway compositor, as a failure leaves the session locked.
- A seat drops capabilities when a device is unplugged: `seat_capabilities` releases the proxy, so
  that a device plugged back in gets a new one. Keeping the old one means no more input.
- `x11.rs` reads Xlib events by offset from `XEvent`; X keycodes are evdev codes plus 8
  (`keys.rs`). Text comes from `XLookupString` (Latin-1). X11 auto-repeat arrives as a release and
  a press with the same time; `is_autorepeat` drops the release and marks the press as a repeat.
- `LinuxOptions::app_id` is `set_app_id` on Wayland and `XSetClassHint` on X11 (`app_id` in
  `sys/linux/mod.rs` has the default). Layer surfaces have `namespace` instead.
- With `LinuxOptions::layer` the surface takes the `zwlr_layer_surface_v1` role instead of
  `xdg_toplevel`: `toplevel`, `xdg_surface` and `decoration` are null then, so anything that sends a
  toplevel request checks for that. Layer-shell answers an invalid state with a protocol error that
  breaks the connection, so `open` rejects it first (`check_layer_size`). A dimension is `0` until the
  first configure; nothing sends it to the viewport. Such a window never falls back to X11.
- `Window::set_cursor` sends `wp_cursor_shape_device_v1.set_shape` with the serial of the pointer's
  latest `enter`, and `pointer_enter` sends it again, as compositors forget it. Lock surfaces don't bind
  the protocol. X11 makes each font cursor once and frees them with the connection.
- `Window::set_blur_behind` creates an `org_kde_kwin_blur` without a region (the whole surface) and
  commits it, or sends the manager's `unset` and releases it; `Inner::blur` is null while it is off,
  so repeating a value sends nothing. It is state of the surface's next commit, which presenting
  makes: nothing here commits the surface, as a driver thread may be presenting. The manager is bound
  only at open and has no destructor request. X11 and lock surfaces ignore the setting.
- `LayerOptions::grab` makes a `hyprland_focus_grab_v1` with the surface at open and commits it in the
  first `frame_done`, since a surface that isn't mapped can't be focused; it needs a driver that calls
  `request_frame`. `cleared` comes once, after which the grab is spent. Hyprland gives the press that
  ends it to the window below, except to the one that was focused before the grab, which only gets
  the focus.
- `Window::set_input_region` is state of the next commit, like the blur. It does nothing for a
  `CloseOnClick` surface without the protocol (`whole_input`).
- `Window::portal_handle` exports the toplevel once through `zxdg_exporter_v2` and waits a roundtrip
  for its name. `Inner::exported` lives until the connection drops, so callers hold only a string.
  Exporting a surface without `xdg_toplevel` is a protocol error, hence the check for a layer.
- `Window::scale` on X11 is `Xft.dpi / 96`, read once at open, where the requested size is scaled.
- Windows and macOS windows are stubs returning `Error::Window`.

Window tests open real windows, so they run only with `G1_GPU_WINDOW_TESTS=1`. Run them away from
the desktop on a headless wlroots compositor with a private `XDG_RUNTIME_DIR` and no D-Bus address,
such as `env -i PATH=/usr/bin HOME=$dir XDG_RUNTIME_DIR=$dir WLR_BACKENDS=headless
WLR_LIBINPUT_NO_DEVICES=1 umbriel -c <empty config>`; `umbriel output-create` and `output-destroy`
(in the same environment) exercise hotplug. Input comes from a client of
`zwp_virtual_keyboard_manager_v1` and `zwlr_virtual_pointer_manager_v1`; no input devices exist.

## The shader compiler (`g1-gpu-macros`)

`shader!` is a `macro_rules!` front-end in `g1-gpu` (passes `$crate;`) over the proc macro. The
compiler in `gpu-macros/src/shader/` is a pipeline of small files, each testable without `proc_macro`:

| File | Does |
|---|---|
| `lex.rs` | `Token`/`Tok`; text lexer (tests only) and the shared number and operator splitting |
| `parse.rs`, `ast.rs` | hand-written recursive-descent parser into the syntax tree |
| `check.rs`, `intrinsics.rs` | name and type resolution into typed IR (`ir.rs`); literal retyping, stage IO flattening, per-stage use checks, recursion check; every built-in function is resolved in `intrinsics.rs` |
| `layout.rs` | std430 sizes, alignments, offsets, shared by the emitter and the Rust struct generator |
| `spirv.rs` | the SPIR-V 1.5 emitter over the IR; `spv.rs` holds the numbers |
| `glsl.rs` | the versioned GLSL emitter over the IR, one source per entry point; every value goes through a temporary to keep evaluation order |
| `rustgen.rs` | the Rust items the macro expands to (the `ShaderModule` static, padded structs, layout assertions) |
| `glue.rs` | the only `proc_macro` code: tokens in, error spans, generated source back to tokens |

A new target (MSL, HLSL) is a new emitter over `ir::Program`; the front half is shared. A new
construct or intrinsic needs both emitters.

Invariants the emitter relies on:

- Errors carry a token index; `glue.rs` maps it to a span, tests map it to a byte offset.
- Locals are `Function` variables with explicit loads and stores. Buffer data has explicit layouts,
  so loading or storing a struct or array crosses types with `OpCopyLogical`; scalars, vectors and
  matrices never need it. `Place.laid` tracks which side a pointer is on.
- After a terminator, `live()` opens a fresh unreachable block, so statements after `return`,
  `break` or an `if` whose branches both return still emit valid SPIR-V.
- The entry point interface lists every global variable the entry's call tree touches
  (`closure_refs`), as SPIR-V 1.4+ requires.
- The `RayTmaxKHR` built-in is decorated `Volatile`, which Vulkan requires in intersection shaders.
- Uniform buffers use std430; Vulkan needs `uniformBufferStandardLayout` for that.
- `spv.rs` is generated from the SPIR-V grammar JSON (`/usr/include/spirv/unified1`): to use another
  opcode, add its constant with the value from the grammar.

## Changing it

- A new `Command` or `Backend` method must be handled by every backend (`null.rs` and the hardware
  ones) and by `CommandList::validate`.
- Shader compiler tests (`gpu-macros/src/shader/tests.rs`) run `spirv-val --target-env vulkan1.3
  --uniform-buffer-standard-layout` and `glslangValidator` on the GLSL, each when installed; add a test for every new construct and
  every new error message. When validation fails the test prints the disassembly.
- Hardware tests live in `crates/gpu/tests/suites/` and run once per backend through
  `vulkan_*.rs` and `opengl_*.rs`, so both give the same results; ray tracing is Vulkan only. They
  skip themselves without a GPU; keep them that way so CI machines without one pass.
- Public behaviour is tested on the Null backend in `crates/gpu/tests/null.rs`; update the docs pages
  and the example with any API change.
