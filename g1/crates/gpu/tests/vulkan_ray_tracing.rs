//! Hardware ray tracing on a real Vulkan device: acceleration structures, ray tracing pipelines
//! with a shader binding table, and ray queries. Each test skips itself when the device lacks
//! the feature.

use g1_gpu::{
    Bind, BufferUsage, Device, DeviceOptions, Error, Geometry, HitGroup, IndexType, Instance,
    MemoryLocation, RayTracingOptions, VertexFormat,
};

#[allow(clippy::print_stderr)]
fn device(need: fn(&g1_gpu::Capabilities) -> bool) -> Option<Device> {
    match Device::open(DeviceOptions {
        ray_tracing: true,
        validation: true,
        ..Default::default()
    }) {
        Ok(device) if need(device.capabilities()) => Some(device),
        Ok(_) => {
            eprintln!("skipped: the device lacks the ray tracing feature");
            None
        }
        Err(Error::NoBackend { reason }) => {
            eprintln!("skipped: {reason}");
            None
        }
        Err(error) => panic!("{error}"),
    }
}

fn finish(device: &Device, commands: &g1_gpu::CommandList) {
    device
        .submit(commands)
        .and_then(|s| s.wait())
        .unwrap_or_else(|e| panic!("{e}"));
    let messages = device.validation_messages();
    assert!(
        messages.is_empty(),
        "validation errors:\n{}",
        messages.join("\n")
    );
}

g1_gpu::shader! {
    static TRACE;

    struct Hit { t: f32, barycentrics: vec2, custom: f32 }

    #[accel(0)] static scene: Accel;
    #[storage(1)] static results: [vec4];
    #[payload(0)] static payload: Hit;
    #[incoming_payload(0)] static incoming: Hit;
    #[hit_attribute] static attributes: vec2;

    #[raygen]
    fn rg() {
        let i = launch_id().x;
        let origin = vec3(0.1 + 0.3 * (i as f32), 0.2, 0.0);
        payload = Hit { t: 0.0, barycentrics: vec2(0.0), custom: 0.0 };
        trace_ray(scene, 0, 0xff, 0, 0, 0, origin, 0.001, vec3(0.0, 0.0, 1.0), 100.0, payload);
        results[i] = vec4(payload.t, payload.barycentrics.x, payload.barycentrics.y, payload.custom);
    }

    #[miss]
    fn miss() { incoming.t = -1.0; }

    #[closest_hit]
    fn hit() {
        incoming.t = ray_t_max();
        incoming.barycentrics = attributes;
        incoming.custom = instance_custom_index() as f32;
    }
}

struct Scene {
    blas: g1_gpu::Blas,
    tlas: g1_gpu::Tlas,
    _buffers: Vec<g1_gpu::Buffer>,
}

fn build_triangle_scene(device: &Device, commands: &mut g1_gpu::CommandList) -> Scene {
    let positions: [[f32; 3]; 3] = [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 1.0, 1.0]];
    let indices: [u32; 3] = [0, 1, 2];
    let usage = BufferUsage::ACCELERATION_INPUT;
    let vertices = device
        .create_buffer_with(usage, MemoryLocation::Device, &positions)
        .unwrap_or_else(|e| panic!("{e}"));
    let index_buffer = device
        .create_buffer_with(usage, MemoryLocation::Device, &indices)
        .unwrap_or_else(|e| panic!("{e}"));
    let blas = device
        .create_blas(vec![Geometry::Triangles {
            vertices: vertices.clone(),
            vertex_offset: 0,
            vertex_count: 3,
            vertex_stride: 12,
            vertex_format: VertexFormat::Float32x3,
            indices: Some((index_buffer.clone(), IndexType::U32)),
            index_offset: 0,
            index_count: 3,
            opaque: true,
        }])
        .unwrap_or_else(|e| panic!("{e}"));
    let tlas = device.create_tlas(4).unwrap_or_else(|e| panic!("{e}"));
    let mut instance = Instance::new(&blas);
    instance.transform = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 2.0],
    ];
    instance.custom_index = 7;
    commands.build_blas(&blas);
    commands.build_tlas(&tlas, vec![instance]);
    Scene {
        blas,
        tlas,
        _buffers: vec![vertices, index_buffer],
    }
}

#[test]
fn traces_rays_through_a_ray_tracing_pipeline() {
    let Some(device) = device(|c| c.ray_tracing_pipeline) else {
        return;
    };
    let mut commands = device.begin_commands();
    let scene = build_triangle_scene(&device, &mut commands);
    let results = device
        .create_buffer_with(
            BufferUsage::STORAGE | BufferUsage::COPY_SRC,
            MemoryLocation::Device,
            &[[0.0f32; 4]; 4],
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let pipeline = device
        .create_ray_tracing_pipeline(
            &TRACE,
            "rg",
            RayTracingOptions {
                miss: vec!["miss"],
                hit_groups: vec![HitGroup {
                    closest_hit: Some("hit"),
                    ..Default::default()
                }],
                max_recursion_depth: 1,
            },
        )
        .unwrap_or_else(|e| panic!("{e}"));
    commands.set_pipeline(&pipeline);
    commands.bind(&[Bind::accel(0, &scene.tlas), Bind::buffer(1, &results)]);
    commands.trace_rays([4, 1, 1]);
    finish(&device, &commands);

    let mut out = [[0.0f32; 4]; 4];
    results.read(0, &mut out).unwrap_or_else(|e| panic!("{e}"));
    for (i, hit) in out.iter().enumerate().take(3) {
        assert!(
            (hit[0] - 3.0).abs() < 1e-3,
            "ray {i} hits the triangle 3 units away: {hit:?}"
        );
        assert_eq!(hit[3], 7.0, "the instance's custom index");
        let (x, y) = (0.1 + 0.3 * i as f32, 0.2);
        assert!(
            (hit[1] - x).abs() < 1e-3 && (hit[2] - y).abs() < 1e-3,
            "barycentrics of {i}: {hit:?}"
        );
    }
    assert_eq!(out[3][0], -1.0, "the fourth ray misses");
    let _ = scene.blas;
}

g1_gpu::shader! {
    static QUERY;

    #[accel(0)] static scene: Accel;
    #[storage(1)] static results: [vec4];

    #[compute(4, 1, 1)]
    fn trace() {
        let i = global_invocation_id().x;
        let mut q = ray_query();
        ray_query_initialize(q, scene, 0, 0xff, vec3(0.1 + 0.3 * (i as f32), 0.2, 0.0), 0.001, vec3(0.0, 0.0, 1.0), 100.0);
        while ray_query_proceed(q) { }
        if ray_query_committed_kind(q) == 1 {
            let b = ray_query_committed_barycentrics(q);
            results[i] = vec4(ray_query_committed_t(q), b.x, b.y, ray_query_committed_instance_custom_index(q) as f32);
        } else {
            results[i] = vec4(-1.0, 0.0, 0.0, 0.0);
        }
    }
}

#[test]
fn ray_queries_run_in_compute_shaders() {
    let Some(device) = device(|c| c.ray_query) else {
        return;
    };
    let mut commands = device.begin_commands();
    let scene = build_triangle_scene(&device, &mut commands);
    let results = device
        .create_buffer_with(
            BufferUsage::STORAGE | BufferUsage::COPY_SRC,
            MemoryLocation::Device,
            &[[0.0f32; 4]; 4],
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let pipeline = device
        .create_compute_pipeline(&QUERY, "trace")
        .unwrap_or_else(|e| panic!("{e}"));
    commands.set_pipeline(&pipeline);
    commands.bind(&[Bind::accel(0, &scene.tlas), Bind::buffer(1, &results)]);
    commands.dispatch([1, 1, 1]);
    finish(&device, &commands);
    let mut out = [[0.0f32; 4]; 4];
    results.read(0, &mut out).unwrap_or_else(|e| panic!("{e}"));
    for hit in out.iter().take(3) {
        assert!((hit[0] - 3.0).abs() < 1e-3 && hit[3] == 7.0, "{hit:?}");
    }
    assert_eq!(out[3][0], -1.0);
}

g1_gpu::shader! {
    static SPHERES;

    struct Hit { t: f32 }

    #[accel(0)] static scene: Accel;
    #[storage(1)] static results: [f32];
    #[payload(0)] static payload: Hit;
    #[incoming_payload(0)] static incoming: Hit;

    #[raygen]
    fn rg() {
        let i = launch_id().x;
        let offset = 0.9 * (i as f32);
        payload = Hit { t: 0.0 };
        trace_ray(scene, 0, 0xff, 0, 0, 0, vec3(offset, offset, -5.0), 0.001, vec3(0.0, 0.0, 1.0), 100.0, payload);
        results[i] = payload.t;
    }

    #[miss]
    fn miss() { incoming.t = -1.0; }

    #[closest_hit]
    fn hit() { incoming.t = ray_t_max(); }

    #[intersection]
    fn sphere() {
        let o = object_ray_origin();
        let d = object_ray_direction();
        let a = dot(d, d);
        let b = dot(o, d);
        let c = dot(o, o) - 1.0;
        let discriminant = b * b - a * c;
        if discriminant >= 0.0 {
            let t = (-b - sqrt(discriminant)) / a;
            if t >= ray_t_min() && t <= ray_t_max() {
                report_intersection(t, 0);
            }
        }
    }
}

#[test]
fn intersection_shaders_trace_procedural_geometry() {
    let Some(device) = device(|c| c.ray_tracing_pipeline) else {
        return;
    };
    let bounds: [f32; 6] = [-1.0, -1.0, -1.0, 1.0, 1.0, 1.0];
    let boxes = device
        .create_buffer_with(
            BufferUsage::ACCELERATION_INPUT,
            MemoryLocation::Device,
            &bounds,
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let blas = device
        .create_blas(vec![Geometry::Aabbs {
            boxes: boxes.clone(),
            offset: 0,
            count: 1,
            stride: 24,
            opaque: true,
        }])
        .unwrap_or_else(|e| panic!("{e}"));
    let tlas = device.create_tlas(1).unwrap_or_else(|e| panic!("{e}"));
    let results = device
        .create_buffer_with(
            BufferUsage::STORAGE | BufferUsage::COPY_SRC,
            MemoryLocation::Device,
            &[0.0f32; 2],
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let pipeline = device
        .create_ray_tracing_pipeline(
            &SPHERES,
            "rg",
            RayTracingOptions {
                miss: vec!["miss"],
                hit_groups: vec![HitGroup {
                    closest_hit: Some("hit"),
                    any_hit: None,
                    intersection: Some("sphere"),
                }],
                max_recursion_depth: 1,
            },
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let mut commands = device.begin_commands();
    commands.build_blas(&blas);
    commands.build_tlas(&tlas, vec![Instance::new(&blas)]);
    commands.set_pipeline(&pipeline);
    commands.bind(&[Bind::accel(0, &tlas), Bind::buffer(1, &results)]);
    commands.trace_rays([2, 1, 1]);
    finish(&device, &commands);
    let mut out = [0.0f32; 2];
    results.read(0, &mut out).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        (out[0] - 4.0).abs() < 1e-3,
        "the ray down the axis hits the sphere at z = -1: {out:?}"
    );
    assert_eq!(
        out[1], -1.0,
        "a ray through the box corner misses the sphere"
    );
}

#[test]
fn ray_tracing_features_are_reported_consistently() {
    let Some(device) = device(|_| true) else {
        return;
    };
    let caps = device.capabilities();
    assert!(!caps.ray_tracing_pipeline || caps.acceleration_structures);
    assert!(!caps.ray_query || caps.acceleration_structures);
    if !caps.acceleration_structures {
        assert!(matches!(
            device.create_tlas(1),
            Err(Error::Unsupported { .. })
        ));
    }
}

g1_gpu::shader! {
    static FILTER;

    struct Hit { t: f32 }

    #[accel(0)] static scene: Accel;
    #[storage(1)] static results: [f32];
    #[storage(2, read)] static reject: [u32];
    #[payload(0)] static payload: Hit;
    #[incoming_payload(0)] static incoming: Hit;

    #[raygen]
    fn rg() {
        payload = Hit { t: 0.0 };
        trace_ray(scene, 0, 0xff, 0, 0, 0, vec3(0.2, 0.2, 0.0), 0.001, vec3(0.0, 0.0, 1.0), 100.0, payload);
        results[0] = payload.t;
    }

    #[miss]
    fn miss() { incoming.t = -1.0; }

    #[closest_hit]
    fn hit() { incoming.t = ray_t_max(); }

    #[any_hit]
    fn filter() { if reject[0] == 1 { ignore_intersection(); } }
}

#[test]
fn any_hit_shaders_can_ignore_intersections() {
    let Some(device) = device(|c| c.ray_tracing_pipeline) else {
        return;
    };
    let positions: [[f32; 3]; 3] = [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 1.0, 1.0]];
    let vertices = device
        .create_buffer_with(
            BufferUsage::ACCELERATION_INPUT,
            MemoryLocation::Device,
            &positions,
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let blas = device
        .create_blas(vec![Geometry::Triangles {
            vertices: vertices.clone(),
            vertex_offset: 0,
            vertex_count: 3,
            vertex_stride: 12,
            vertex_format: VertexFormat::Float32x3,
            indices: None,
            index_offset: 0,
            index_count: 0,
            opaque: false,
        }])
        .unwrap_or_else(|e| panic!("{e}"));
    let tlas = device.create_tlas(1).unwrap_or_else(|e| panic!("{e}"));
    let pipeline = device
        .create_ray_tracing_pipeline(
            &FILTER,
            "rg",
            RayTracingOptions {
                miss: vec!["miss"],
                hit_groups: vec![HitGroup {
                    closest_hit: Some("hit"),
                    any_hit: Some("filter"),
                    intersection: None,
                }],
                max_recursion_depth: 1,
            },
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let mut setup = device.begin_commands();
    setup.build_blas(&blas);
    setup.build_tlas(&tlas, vec![Instance::new(&blas)]);
    finish(&device, &setup);

    for (reject, expected) in [(0u32, 1.0f32), (1, -1.0)] {
        let results = device
            .create_buffer_with(
                BufferUsage::STORAGE | BufferUsage::COPY_SRC,
                MemoryLocation::Device,
                &[0.0f32],
            )
            .unwrap_or_else(|e| panic!("{e}"));
        let flag = device
            .create_buffer_with(BufferUsage::STORAGE, MemoryLocation::Upload, &[reject])
            .unwrap_or_else(|e| panic!("{e}"));
        let mut commands = device.begin_commands();
        commands.set_pipeline(&pipeline);
        commands.bind(&[
            Bind::accel(0, &tlas),
            Bind::buffer(1, &results),
            Bind::buffer(2, &flag),
        ]);
        commands.trace_rays([1, 1, 1]);
        finish(&device, &commands);
        let mut out = [0.0f32];
        results.read(0, &mut out).unwrap_or_else(|e| panic!("{e}"));
        assert!((out[0] - expected).abs() < 1e-3, "reject={reject}: {out:?}");
    }
}
