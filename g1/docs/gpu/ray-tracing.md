# Ray tracing

A device has ray tracing only when it is opened with `DeviceOptions::ray_tracing`. Drivers load more
for it (NVIDIA's take about 60 MB of memory in each program), so it is off by default.

`Capabilities::acceleration_structures`, `ray_query` and `ray_tracing_pipeline` say what the
device can do; creating a `Blas`, `Tlas` or ray tracing pipeline without the feature returns
`Error::Unsupported`.

## Acceleration structures

A `Blas` holds geometry: `Geometry::Triangles` (positions as `Float32x3` in a buffer with the
`ACCELERATION_INPUT` usage, optionally indexed) or `Geometry::Aabbs` (boxes for intersection
shaders). A `Tlas` holds instances of BLASes, each with a transform, a custom index shaders can
read, a ray mask and a hit group offset. Both are built by commands, and the backend orders every
build before the work that reads it:

```text
let blas = device.create_blas(vec![Geometry::Triangles { .. }])?;
let tlas = device.create_tlas(max_instances)?;
commands.build_blas(&blas);
commands.build_tlas(&tlas, vec![Instance::new(&blas)]);
```

The TLAS is rebuilt whenever its instances change; `max_instances` is fixed at creation.

## Ray tracing pipelines

`Device::create_ray_tracing_pipeline(shader, raygen, RayTracingOptions)` takes the miss shaders
and the hit groups by name. Each `HitGroup` pairs a closest-hit shader with an optional any-hit
shader, and an intersection shader for procedural geometry. The backend builds the shader binding
table: miss shaders are numbered in the order given (the `miss_index` of `trace_ray`) and hit
groups likewise, selected by `Instance::hit_group_offset`. `commands.trace_rays([width, height,
depth])` runs the ray generation shader for each ray.

## Ray queries

`ray_query_*` functions work in any shader stage, so a compute or fragment shader can trace rays
against a TLAS bound as `#[accel(n)]` without a pipeline or shader binding table. See
[shaders.md](shaders.md).
