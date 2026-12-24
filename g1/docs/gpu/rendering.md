# Rendering

Rasterization draws into textures with `RenderPass`es. There are no render pass or framebuffer
objects to build: a pass names its attachments and how they load, and pipelines name the formats
they render to.

```rust
use g1_gpu::{BackendKind, Device, DeviceOptions, Format, TextureOptions, TextureUsage};

let device = Device::open(DeviceOptions {
    backend: BackendKind::Null,
    ..Default::default()
})?;
let target = device.create_texture(TextureOptions {
    width: 64,
    height: 64,
    format: Format::Rgba8Unorm,
    usage: TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
    ..Default::default()
})?;
assert_eq!((target.width(), target.height()), (64, 64));
# Ok::<(), g1_gpu::Error>(())
```

## Pipelines

`Device::create_raster_pipeline(shader, vertex_entry, fragment_entry, RasterOptions)` takes the
vertex layouts (`VertexBuffer` with its `VertexAttribute`s, matching the shader's
`#[location(n)]` inputs), the topology, culling, one `ColorTarget` per color attachment (with
optional `Blend`) and an optional `DepthState`. Viewport and scissor are dynamic: a pass starts with
both covering its attachments, and `set_viewport` and `set_scissor` change them.

## Recording a pass

```text
commands.begin_render(RenderPass { colors: vec![ColorAttachment { texture, load: LoadOp::Clear([..]) }], depth: None });
commands.set_pipeline(&pipeline);
commands.bind(&[Bind::texture(0, &texture), Bind::sampler(1, &sampler)]);
commands.vertex_buffer(0, &vertices, 0);
commands.draw(3, 1);
commands.end_render();
```

Everything a pass reads (bound textures and buffers, vertex, index and indirect buffers) is
synchronized when the pass begins. Attachments are mip 0 of their textures.

## Windows

`Window::open` opens a window; `Device::create_surface(&window, SurfaceOptions)` makes a `Surface`
for it. Each frame: `surface.acquire()` gives a `Frame` whose `texture()` is rendered into like any
other texture (`RENDER_TARGET`, `COPY_DST`, `COPY_SRC`), and `frame.present()` shows it. Pipelines that
render to a frame target `surface.format()`. After a `Resized` event
call `surface.resize(width, height)`; the swapchain is rebuilt on the next `acquire`. See
[windows.md](windows.md).

## Blending and transparent windows

`Blend::ALPHA` mixes color and alpha by the same factors, which is right over an opaque target.
`Blend::OVER` keeps the target's alpha right as well: over a clear target it leaves premultiplied
colors, which is what a window opened with `WindowOptions::transparent` hands to the compositor.
Such a window's surface fails to build with `Error::Unsupported` where the driver can't pass alpha
on.
