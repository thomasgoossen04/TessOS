//! The resource and command APIs, run on the Null backend so no GPU is needed.

use g1_gpu::{
    BackendKind, BufferOptions, BufferUsage, Device, DeviceOptions, Error, Format, MemoryLocation,
    RenderPass, TextureOptions, TextureUsage,
};

fn device() -> Device {
    Device::open(DeviceOptions {
        backend: BackendKind::Null,
        ..Default::default()
    })
    .expect("the null backend always opens")
}

#[test]
fn buffer_round_trips_typed_data() {
    let device = device();
    let buffer = device
        .create_buffer_with(
            BufferUsage::STORAGE,
            MemoryLocation::Upload,
            &[1.0f32, 2.0, 3.0],
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let mut out = [0.0f32; 3];
    buffer.read(0, &mut out).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(out, [1.0, 2.0, 3.0]);
    assert_eq!(buffer.size(), 12);
}

#[test]
fn buffer_access_outside_its_size_is_an_error() {
    let device = device();
    let buffer = device
        .create_buffer(BufferOptions {
            size: 8,
            usage: BufferUsage::COPY_DST,
            location: MemoryLocation::Upload,
        })
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(
        buffer.write_bytes(4, &[0; 8]),
        Err(Error::InvalidArgument { .. })
    ));
    assert!(matches!(
        buffer.write_bytes(u64::MAX, &[0; 8]),
        Err(Error::InvalidArgument { .. })
    ));
}

#[test]
fn empty_buffers_and_usages_are_rejected() {
    let device = device();
    for options in [
        BufferOptions {
            size: 0,
            usage: BufferUsage::STORAGE,
            location: MemoryLocation::Device,
        },
        BufferOptions {
            size: 4,
            usage: BufferUsage::empty(),
            location: MemoryLocation::Device,
        },
    ] {
        assert!(matches!(
            device.create_buffer(options),
            Err(Error::InvalidArgument { .. })
        ));
    }
}

#[test]
fn copy_commands_move_data_between_buffers_and_textures() {
    let device = device();
    let upload = device
        .create_buffer_with(
            BufferUsage::COPY_SRC,
            MemoryLocation::Upload,
            &[1u8, 2, 3, 4, 5, 6, 7, 8],
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let texture = device
        .create_texture(TextureOptions {
            width: 2,
            height: 1,
            format: Format::Rgba8Unorm,
            usage: TextureUsage::SAMPLED | TextureUsage::COPY_DST | TextureUsage::COPY_SRC,
            ..Default::default()
        })
        .unwrap_or_else(|e| panic!("{e}"));
    let readback = device
        .create_buffer(BufferOptions {
            size: 8,
            usage: BufferUsage::COPY_DST,
            location: MemoryLocation::Readback,
        })
        .unwrap_or_else(|e| panic!("{e}"));

    let mut commands = device.begin_commands();
    commands.copy_buffer_to_texture(&upload, 0, &texture, 0);
    commands.copy_texture_to_buffer(&texture, 0, &readback, 0);
    device
        .submit(&commands)
        .and_then(|submission| submission.wait())
        .unwrap_or_else(|e| panic!("{e}"));

    let mut out = [0u8; 8];
    readback.read(0, &mut out).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(out, [1, 2, 3, 4, 5, 6, 7, 8]);
}

#[test]
fn texture_writes_must_match_the_mip_size() {
    let device = device();
    let texture = device
        .create_texture(TextureOptions {
            width: 4,
            height: 4,
            mip_levels: 3,
            ..Default::default()
        })
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(texture.write(0, &[0; 64]).is_ok());
    assert!(texture.write(1, &[0; 16]).is_ok());
    assert!(texture.write(1, &[0; 64]).is_err());
    assert!(texture.write(3, &[0; 4]).is_err());
    assert!(
        device
            .create_texture(TextureOptions {
                width: 4,
                height: 4,
                mip_levels: 4,
                ..Default::default()
            })
            .is_err()
    );
}

#[test]
fn unbalanced_render_passes_fail_validation() {
    let device = device();
    let target = device
        .create_texture(TextureOptions {
            usage: TextureUsage::RENDER_TARGET,
            ..Default::default()
        })
        .unwrap_or_else(|e| panic!("{e}"));
    let pass = RenderPass {
        colors: vec![g1_gpu::ColorAttachment {
            texture: target,
            load: g1_gpu::LoadOp::Clear([0.0; 4]),
        }],
        depth: None,
    };

    let mut open = device.begin_commands();
    open.begin_render(pass.clone());
    assert!(device.submit(&open).is_err());

    let mut stray = device.begin_commands();
    stray.end_render();
    assert!(device.submit(&stray).is_err());

    let mut draw_outside = device.begin_commands();
    draw_outside.draw(3, 1);
    assert!(device.submit(&draw_outside).is_err());

    let mut balanced = device.begin_commands();
    balanced.begin_render(pass);
    balanced.end_render();
    assert!(device.submit(&balanced).is_ok());
}

#[test]
fn auto_never_falls_back_to_null() {
    match Device::open(DeviceOptions::default()) {
        Ok(device) => assert_ne!(device.capabilities().backend, BackendKind::Null),
        Err(error) => assert!(matches!(error, g1_gpu::Error::NoBackend { .. }), "{error}"),
    }
}

#[test]
fn null_device_reports_no_ray_tracing() {
    let device = device();
    let caps = device.capabilities();
    assert!(!caps.ray_tracing_pipeline && !caps.acceleration_structures && !caps.ray_query);
    assert!(device.create_tlas(1).is_err());
}
