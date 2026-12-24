//! A compute shader written in Rust, run on the GPU.
#![allow(clippy::print_stdout)]

use g1::gpu::{Bind, BufferUsage, Device, MemoryLocation};

g1::gpu::shader! {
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

pub(crate) fn run() -> Result<(), g1::gpu::Error> {
    let device = match Device::open(crate::device_options()) {
        Ok(device) => device,
        Err(g1::gpu::Error::NoBackend { reason }) => {
            println!("no GPU available: {reason}");
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    println!("running on {}", device.capabilities().device_name);

    let input: Vec<f32> = (0..16).map(|i| i as f32).collect();
    let buffer = device.create_buffer_with(
        BufferUsage::STORAGE | BufferUsage::COPY_SRC,
        MemoryLocation::Device,
        &input,
    )?;
    let pipeline = device.create_compute_pipeline(&SCALE, "scale")?;

    let mut commands = device.begin_commands();
    commands.set_pipeline(&pipeline);
    commands.bind(&[Bind::buffer(0, &buffer)]);
    commands.push_constants(&Params {
        factor: 2.0,
        offset: 1.0,
    });
    commands.dispatch([1, 1, 1]);
    device.submit(&commands)?.wait()?;

    let mut output = vec![0.0f32; input.len()];
    buffer.read(0, &mut output)?;
    println!("{output:?}");
    Ok(())
}
