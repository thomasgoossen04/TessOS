//! The graphics suite on OpenGL 3.3 core.

const BACKEND: g1_gpu::BackendKind = g1_gpu::BackendKind::OpenGlCompat;

#[path = "suites/graphics.rs"]
mod suite;

#[path = "suites/window.rs"]
mod window;

g1_gpu::shader! {
    static PACKED;

    #[push] static values: [f32; 4];

    #[vertex]
    fn vs() -> vec4 { vec4(values[1],0.0,0.0,1.0) }

    #[fragment]
    fn fs() -> vec4 { vec4(1.0) }
}

#[test]
fn rejects_uniform_arrays_with_incompatible_stride() {
    use g1_gpu::{Device, DeviceOptions, Error};
    let device = match Device::open(DeviceOptions {
        backend: BACKEND,
        ..Default::default()
    }) {
        Ok(device) => device,
        Err(Error::NoBackend { .. }) => return,
        Err(error) => panic!("{error}"),
    };
    assert_eq!(device.capabilities().backend, BACKEND);
    assert_eq!(device.capabilities().max_workgroup_size, [0; 3]);
    assert!(matches!(
        device.create_raster_pipeline(&PACKED, "vs", "fs", Default::default()),
        Err(Error::Unsupported { .. })
    ));
}
