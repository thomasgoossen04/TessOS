//! Compute on a real GPU. Each test skips itself when the machine has no GPU for the backend.

use g1_gpu::{Bind, BufferOptions, BufferUsage, Device, DeviceOptions, Error, MemoryLocation};

use super::BACKEND;

#[allow(clippy::print_stderr)]
fn device() -> Option<Device> {
    match Device::open(DeviceOptions {
        backend: BACKEND,
        validation: true,
        ..Default::default()
    }) {
        Ok(device) => Some(device),
        Err(Error::NoBackend { reason }) => {
            eprintln!("skipped: {reason}");
            None
        }
        Err(error) => panic!("{error}"),
    }
}

fn storage(device: &Device, data: &[f32]) -> g1_gpu::Buffer {
    device
        .create_buffer_with(
            BufferUsage::STORAGE | BufferUsage::COPY_SRC,
            MemoryLocation::Device,
            data,
        )
        .unwrap_or_else(|e| panic!("{e}"))
}

fn run(device: &Device, commands: &g1_gpu::CommandList) {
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
    static SCALE;

    struct Params { factor: f32, offset: f32 }

    #[storage(0)] static data: [f32];
    #[push] static params: Params;

    #[compute(64, 1, 1)]
    fn scale() {
        let i = global_invocation_id().x;
        if i < len(data) {
            data[i] = data[i] * params.factor + params.offset;
        }
    }
}

#[test]
fn scales_a_device_local_buffer() {
    let Some(device) = device() else { return };
    let input: Vec<f32> = (0..1000).map(|i| i as f32).collect();
    let buffer = storage(&device, &input);
    let pipeline = device
        .create_compute_pipeline(&SCALE, "scale")
        .unwrap_or_else(|e| panic!("{e}"));

    let mut commands = device.begin_commands();
    commands.set_pipeline(&pipeline);
    commands.bind(&[Bind::buffer(0, &buffer)]);
    commands.push_constants(&Params {
        factor: 2.0,
        offset: 1.0,
    });
    commands.dispatch([1000u32.div_ceil(64), 1, 1]);
    run(&device, &commands);

    let mut out = vec![0.0f32; 1000];
    buffer.read(0, &mut out).unwrap_or_else(|e| panic!("{e}"));
    for (i, value) in out.iter().enumerate() {
        assert_eq!(*value, i as f32 * 2.0 + 1.0, "element {i}");
    }
}

#[test]
fn dependent_dispatches_are_ordered_without_manual_barriers() {
    let Some(device) = device() else { return };
    let buffer = storage(&device, &vec![0.0f32; 4096]);
    let pipeline = device
        .create_compute_pipeline(&SCALE, "scale")
        .unwrap_or_else(|e| panic!("{e}"));
    let mut commands = device.begin_commands();
    commands.set_pipeline(&pipeline);
    commands.bind(&[Bind::buffer(0, &buffer)]);
    commands.push_constants(&Params {
        factor: 1.0,
        offset: 1.0,
    });
    for _ in 0..50 {
        commands.dispatch([64, 1, 1]);
    }
    run(&device, &commands);
    let mut out = vec![0.0f32; 4096];
    buffer.read(0, &mut out).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        out.iter().all(|v| *v == 50.0),
        "every element was incremented 50 times"
    );
}

g1_gpu::shader! {
    static MATH;

    #[storage(0)] static out: [f32];

    fn fib(n: u32) -> u32 {
        let mut a = 0u32;
        let mut b = 1u32;
        for _i in 0..n {
            let next = a + b;
            a = b;
            b = next;
        }
        a
    }

    #[compute(1, 1, 1)]
    fn run() {
        out[0] = sin(1.0) + cos(1.0) * 2.0;
        out[1] = sqrt(2.0) + pow(2.0, 10.0);
        out[2] = fib(10) as f32;
        out[3] = length(vec3(1.0, 2.0, 2.0));
        out[4] = dot(vec3(1.0, 2.0, 3.0), vec3(4.0, 5.0, 6.0));
        out[5] = cross(vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0)).z;
        out[6] = clamp(5.0, 0.0, 1.0) + mix(0.0, 10.0, 0.25) + floor(2.7) + ceil(2.2) + fract(1.25);
        let m = mat3(vec3(1.0, 0.0, 0.0), vec3(0.0, 2.0, 0.0), vec3(0.0, 0.0, 3.0));
        out[7] = (m * vec3(1.0, 1.0, 1.0)).z;
        let mut total = 0.0;
        let mut i = 0;
        while i < 10 { if i % 3 == 0 { i += 1; continue; } total += i as f32; i += 1; }
        out[8] = total;
        let n = -7;
        out[9] = (n % 3) as f32 + (n / 2) as f32;
        out[10] = min(3, 4) as f32 + max(3u32, 4u32) as f32 + abs(-5) as f32;
        out[11] = select(true, 1.0, 2.0) + select(false, 1.0, 2.0);
    }
}

#[test]
fn shader_math_matches_the_cpu() {
    let Some(device) = device() else { return };
    let buffer = storage(&device, &[0.0; 12]);
    let pipeline = device
        .create_compute_pipeline(&MATH, "run")
        .unwrap_or_else(|e| panic!("{e}"));
    let mut commands = device.begin_commands();
    commands.set_pipeline(&pipeline);
    commands.bind(&[Bind::buffer(0, &buffer)]);
    commands.dispatch([1, 1, 1]);
    run(&device, &commands);
    let mut out = [0.0f32; 12];
    buffer.read(0, &mut out).unwrap_or_else(|e| panic!("{e}"));
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4 * b.abs().max(1.0);
    assert!(
        near(out[0], 1.0f32.sin() + 1.0f32.cos() * 2.0),
        "{}",
        out[0]
    );
    assert!(near(out[1], 2.0f32.sqrt() + 1024.0), "{}", out[1]);
    assert_eq!(out[2], 55.0);
    assert!(near(out[3], 3.0));
    assert_eq!(out[4], 32.0);
    assert_eq!(out[5], 1.0);
    assert!(near(out[6], 1.0 + 2.5 + 2.0 + 3.0 + 0.25), "{}", out[6]);
    assert_eq!(out[7], 3.0);
    assert_eq!(out[8], (1..10).filter(|i| i % 3 != 0).sum::<i32>() as f32);
    assert_eq!(out[9], (-7 % 3 + -7 / 2) as f32);
    assert_eq!(out[10], 3.0 + 4.0 + 5.0);
    assert_eq!(out[11], 3.0);
}

g1_gpu::shader! {
    static HISTOGRAM;

    #[storage(0, read)] static input: [u32];
    #[storage(1)] static bins: [u32];
    #[storage(2)] static sums: [u32];
    #[workgroup] static tile: [u32; 64];

    #[compute(64, 1, 1)]
    fn count() {
        let i = global_invocation_id().x;
        atomic_add(bins[input[i] % 16], 1);
    }

    #[compute(64, 1, 1)]
    fn reduce() {
        let l = local_invocation_index();
        let g = workgroup_id().x;
        tile[l] = input[g * 64 + l];
        workgroup_barrier();
        let mut stride = 32u32;
        while stride > 0 {
            if l < stride { tile[l] += tile[l + stride]; }
            workgroup_barrier();
            stride = stride / 2;
        }
        if l == 0 { sums[g] = tile[0]; }
    }
}

#[test]
fn atomics_and_workgroup_reduction() {
    let Some(device) = device() else { return };
    let values: Vec<u32> = (0..4096u32)
        .map(|i| i.wrapping_mul(2654435761) >> 7)
        .collect();
    let make = |data: &[u32]| {
        device
            .create_buffer_with(
                BufferUsage::STORAGE | BufferUsage::COPY_SRC,
                MemoryLocation::Device,
                data,
            )
            .unwrap_or_else(|e| panic!("{e}"))
    };
    let input = make(&values);
    let bins = make(&[0u32; 16]);
    let sums = make(&[0u32; 64]);
    let count = device
        .create_compute_pipeline(&HISTOGRAM, "count")
        .unwrap_or_else(|e| panic!("{e}"));
    let reduce = device
        .create_compute_pipeline(&HISTOGRAM, "reduce")
        .unwrap_or_else(|e| panic!("{e}"));
    let mut commands = device.begin_commands();
    commands.set_pipeline(&count);
    commands.bind(&[
        Bind::buffer(0, &input),
        Bind::buffer(1, &bins),
        Bind::buffer(2, &sums),
    ]);
    commands.dispatch([64, 1, 1]);
    commands.set_pipeline(&reduce);
    commands.dispatch([64, 1, 1]);
    run(&device, &commands);

    let mut got_bins = [0u32; 16];
    bins.read(0, &mut got_bins)
        .unwrap_or_else(|e| panic!("{e}"));
    let mut want_bins = [0u32; 16];
    for v in &values {
        want_bins[(*v % 16) as usize] += 1;
    }
    assert_eq!(got_bins, want_bins);

    let mut got_sums = [0u32; 64];
    sums.read(0, &mut got_sums)
        .unwrap_or_else(|e| panic!("{e}"));
    for (group, sum) in got_sums.iter().enumerate() {
        let want: u32 = values[group * 64..group * 64 + 64]
            .iter()
            .fold(0u32, |a, b| a.wrapping_add(*b));
        assert_eq!(*sum, want, "group {group}");
    }
}

#[test]
fn host_visible_buffers_round_trip_and_copy() {
    let Some(device) = device() else { return };
    let upload = device
        .create_buffer_with(
            BufferUsage::COPY_SRC,
            MemoryLocation::Upload,
            &[1u32, 2, 3, 4],
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let device_local = device
        .create_buffer(BufferOptions {
            size: 16,
            usage: BufferUsage::COPY_DST | BufferUsage::COPY_SRC,
            location: MemoryLocation::Device,
        })
        .unwrap_or_else(|e| panic!("{e}"));
    let readback = device
        .create_buffer(BufferOptions {
            size: 16,
            usage: BufferUsage::COPY_DST,
            location: MemoryLocation::Readback,
        })
        .unwrap_or_else(|e| panic!("{e}"));
    let mut commands = device.begin_commands();
    commands.copy_buffer(&upload, 0, &device_local, 0, 16);
    commands.copy_buffer(&device_local, 0, &readback, 0, 16);
    run(&device, &commands);
    let mut out = [0u32; 4];
    readback.read(0, &mut out).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(out, [1, 2, 3, 4]);
}

#[test]
fn reports_capabilities_and_adapters() {
    let Some(device) = device() else { return };
    let caps = device.capabilities();
    assert!(!caps.device_name.is_empty());
    assert!(caps.max_push_constant_size >= 128);
    assert!(caps.max_workgroup_invocations >= 128);
    let adapters = Device::adapters(BACKEND).unwrap_or_else(|e| panic!("{e}"));
    assert!(adapters.iter().any(|a| a.name == caps.device_name));
}

#[test]
fn pipelines_reject_entries_of_the_wrong_stage_and_oversized_pushes() {
    let Some(device) = device() else { return };
    assert!(matches!(
        device.create_compute_pipeline(&SCALE, "missing"),
        Err(Error::Shader { .. })
    ));
    let pipeline = device
        .create_compute_pipeline(&SCALE, "scale")
        .unwrap_or_else(|e| panic!("{e}"));
    let buffer = storage(&device, &[0.0; 4]);
    let mut commands = device.begin_commands();
    commands.set_pipeline(&pipeline);
    commands.bind(&[Bind::buffer(0, &buffer)]);
    commands.push_constant_bytes(&[0u8; 64]);
    commands.dispatch([1, 1, 1]);
    assert!(matches!(
        device.submit(&commands),
        Err(Error::InvalidArgument { .. })
    ));
    let mut unbound = device.begin_commands();
    unbound.set_pipeline(&pipeline);
    unbound.dispatch([1, 1, 1]);
    assert!(matches!(
        device.submit(&unbound),
        Err(Error::InvalidArgument { .. })
    ));
}

#[test]
fn several_threads_record_and_submit_at_once() {
    let Some(device) = device() else { return };
    let pipeline = device
        .create_compute_pipeline(&SCALE, "scale")
        .unwrap_or_else(|e| panic!("{e}"));
    std::thread::scope(|scope| {
        for thread in 0..4u32 {
            let (device, pipeline) = (device.clone(), pipeline.clone());
            scope.spawn(move || {
                for round in 0..20u32 {
                    let input: Vec<f32> = (0..256)
                        .map(|i| (i + thread * 1000 + round) as f32)
                        .collect();
                    let buffer = storage(&device, &input);
                    let mut commands = device.begin_commands();
                    commands.set_pipeline(&pipeline);
                    commands.bind(&[Bind::buffer(0, &buffer)]);
                    commands.push_constants(&Params {
                        factor: 2.0,
                        offset: thread as f32,
                    });
                    commands.dispatch([4, 1, 1]);
                    device
                        .submit(&commands)
                        .and_then(|s| s.wait())
                        .unwrap_or_else(|e| panic!("{e}"));
                    let mut out = vec![0.0f32; 256];
                    buffer.read(0, &mut out).unwrap_or_else(|e| panic!("{e}"));
                    for (a, b) in out.iter().zip(&input) {
                        assert_eq!(*a, b * 2.0 + thread as f32);
                    }
                }
            });
        }
    });
    let messages = device.validation_messages();
    assert!(
        messages.is_empty(),
        "validation errors:\n{}",
        messages.join("\n")
    );
}
