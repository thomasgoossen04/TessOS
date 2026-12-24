# Commands

`device.begin_commands()` returns a `CommandList`. Recording never fails and never touches the GPU.
`device.submit(&list)` checks the list and hands it to the backend, which returns a `Submission` to
wait on.

```rust
use g1_gpu::{BackendKind, BufferOptions, BufferUsage, Device, DeviceOptions, MemoryLocation};

let device = Device::open(DeviceOptions {
    backend: BackendKind::Null,
    ..Default::default()
})?;
let src = device.create_buffer_with(BufferUsage::COPY_SRC, MemoryLocation::Upload, &[7u32; 4])?;
let dst = device.create_buffer(BufferOptions {
    size: 16,
    usage: BufferUsage::COPY_DST,
    location: MemoryLocation::Readback,
})?;

let mut commands = device.begin_commands();
commands.copy_buffer(&src, 0, &dst, 0, 16);
device.submit(&commands)?.wait()?;

let mut out = [0u32; 4];
dst.read(0, &mut out)?;
assert_eq!(out, [7; 4]);
# Ok::<(), g1_gpu::Error>(())
```

## Rules checked at submit

Render passes are balanced and not nested; draws happen inside a pass with a raster pipeline set;
dispatches and ray traces happen outside a pass with a compute or ray tracing pipeline set; copies
and acceleration structure builds happen outside a pass. A list that breaks a rule fails with
`Error::InvalidArgument` before any backend sees it.
