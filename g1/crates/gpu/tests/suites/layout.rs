//! The memory layout of shader structs, checked on a real device: structs with `vec3`s, arrays,
//! matrices and integers are written by Rust, transformed by a shader and read back, through both
//! a storage buffer and a uniform buffer.

use g1_gpu::{Bind, BufferUsage, Device, DeviceOptions, Error, MemoryLocation};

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

g1_gpu::shader! {
    static LAYOUT;

    pub struct Inner { a: vec3, b: f32 }
    pub struct Item {
        position: vec3,
        mass: f32,
        velocity: vec3,
        id: u32,
        tint: [vec3; 2],
        weights: [f32; 3],
        basis: mat3,
        flags: ivec2,
        inner: Inner,
        inners: [Inner; 2],
    }

    #[storage(0, read)] static input: [Item];
    #[storage(1)] static output: [Item];
    #[uniform(2)] static config: Item;

    #[compute(1, 1, 1)]
    fn transform() {
        let i = global_invocation_id().x;
        let mut item = input[i];
        item.position = item.position + config.position;
        item.mass = item.mass * config.mass;
        item.id = item.id + config.id;
        item.tint[1] = item.tint[0] + item.tint[1];
        item.weights[2] = item.weights[0] + item.weights[1];
        item.basis[1] = item.basis[0] + item.basis[2];
        item.flags = item.flags * 2;
        item.inner.b = item.inner.a.x + item.inner.a.y + item.inner.a.z;
        item.inners[1] = item.inners[0];
        item.velocity.y = -item.velocity.y;
        output[i] = item;
        output[i].mass = output[i].mass + 0.5;
    }
}

fn sample(seed: f32) -> Item {
    Item {
        position: [seed, seed + 1.0, seed + 2.0],
        mass: seed * 3.0,
        velocity: [1.0, seed, -1.0],
        id: seed as u32,
        tint: [[1.0, 2.0, 3.0, 0.0], [10.0, 20.0, 30.0, 0.0]],
        weights: [seed, 2.0 * seed, 0.0],
        basis: [
            [1.0, 2.0, 3.0, 0.0],
            [0.0, 0.0, 0.0, 0.0],
            [4.0, 5.0, 6.0, 0.0],
        ],
        flags: [seed as i32, -(seed as i32)],
        inner: Inner {
            a: [1.0, 2.0, 4.0],
            b: 0.0,
        },
        inners: [
            Inner {
                a: [seed, 0.0, 1.0],
                b: 7.0,
            },
            Inner::default(),
        ],
        ..Default::default()
    }
}

#[test]
fn structs_have_the_same_layout_in_rust_and_in_the_shader() {
    let Some(device) = device() else { return };
    let inputs: Vec<Item> = (1..=5).map(|i| sample(i as f32)).collect();
    let config = Item {
        position: [100.0, 200.0, 300.0],
        mass: 2.0,
        id: 1000,
        ..Default::default()
    };
    let input = device
        .create_buffer_with(BufferUsage::STORAGE, MemoryLocation::Device, &inputs)
        .unwrap_or_else(|e| panic!("{e}"));
    let output = device
        .create_buffer_with(
            BufferUsage::STORAGE | BufferUsage::COPY_SRC,
            MemoryLocation::Device,
            &vec![Item::default(); inputs.len()],
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let uniform = device
        .create_buffer_with(BufferUsage::UNIFORM, MemoryLocation::Upload, &[config])
        .unwrap_or_else(|e| panic!("{e}"));
    let pipeline = device
        .create_compute_pipeline(&LAYOUT, "transform")
        .unwrap_or_else(|e| panic!("{e}"));
    let mut commands = device.begin_commands();
    commands.set_pipeline(&pipeline);
    commands.bind(&[
        Bind::buffer(0, &input),
        Bind::buffer(1, &output),
        Bind::buffer(2, &uniform),
    ]);
    commands.dispatch([inputs.len() as u32, 1, 1]);
    device
        .submit(&commands)
        .and_then(|s| s.wait())
        .unwrap_or_else(|e| panic!("{e}"));
    let messages = device.validation_messages();
    assert!(
        messages.is_empty(),
        "validation errors:\n{}",
        messages.join("\n")
    );

    let mut out = vec![Item::default(); inputs.len()];
    output.read(0, &mut out).unwrap_or_else(|e| panic!("{e}"));
    for (i, (got, want)) in out.iter().zip(&inputs).enumerate() {
        let seed = (i + 1) as f32;
        assert_eq!(
            got.position,
            [
                want.position[0] + 100.0,
                want.position[1] + 200.0,
                want.position[2] + 300.0
            ],
            "item {i}"
        );
        assert_eq!(got.mass, want.mass * 2.0 + 0.5);
        assert_eq!(got.velocity, [1.0, -seed, -1.0]);
        assert_eq!(got.id, want.id + 1000);
        assert_eq!(got.tint[0], [1.0, 2.0, 3.0, 0.0]);
        assert_eq!(&got.tint[1][..3], &[11.0, 22.0, 33.0]);
        assert_eq!(got.weights, [seed, 2.0 * seed, 3.0 * seed]);
        assert_eq!(&got.basis[1][..3], &[5.0, 7.0, 9.0]);
        assert_eq!(got.basis[0], want.basis[0]);
        assert_eq!(got.flags, [2 * seed as i32, -2 * seed as i32]);
        assert_eq!(got.inner.a, [1.0, 2.0, 4.0]);
        assert_eq!(got.inner.b, 7.0);
        assert_eq!(got.inners[1].a, want.inners[0].a);
        assert_eq!(got.inners[1].b, 7.0);
    }
}

#[test]
fn generated_structs_are_free_of_padding_surprises() {
    assert_eq!(std::mem::align_of::<Item>(), 16);
    assert_eq!(std::mem::size_of::<Item>() % 16, 0);
    assert_eq!(std::mem::size_of::<Inner>(), 16);
    assert_eq!(std::mem::offset_of!(Item, mass), 12);
    assert_eq!(std::mem::offset_of!(Item, id), 28);
    assert_eq!(std::mem::offset_of!(Item, tint), 32);
}
