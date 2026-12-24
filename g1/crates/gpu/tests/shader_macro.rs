//! What `shader!` expands to: the module data and the generated, layout-checked Rust structs.

use g1_gpu::{BindingKind, Pod, Stage};

g1_gpu::shader! {
    pub static PARTICLES;

    pub struct Particle { pos: vec3, life: f32, vel: vec3, id: u32 }
    pub struct Params { gravity: vec3, count: u32, weights: [f32; 4], m: mat3, ids: [vec3; 2] }

    #[storage(0)] static particles: [Particle];
    #[uniform(1)] static params: Params;
    #[push] static push: Particle;

    #[compute(32, 2, 1)]
    fn advance() {
        let i = global_invocation_id().x;
        if i >= params.count { return; }
        particles[i].pos += particles[i].vel * params.weights[0];
    }

    #[compute(1, 1, 1)]
    fn clear() { particles[global_invocation_id().x] = push; }
}

#[test]
fn module_describes_entries_and_bindings() {
    assert_eq!(PARTICLES.entries.len(), 2);
    let advance = PARTICLES.entry("advance").expect("advance exists");
    assert_eq!(advance.stage, Stage::Compute);
    assert_eq!(advance.workgroup_size, [32, 2, 1]);
    assert!(PARTICLES.entry("missing").is_none());
    assert_eq!(PARTICLES.bindings.len(), 2);
    assert_eq!(PARTICLES.bindings[0].binding, 0);
    assert_eq!(
        PARTICLES.bindings[0].kind,
        BindingKind::StorageBuffer { read_only: false }
    );
    assert_eq!(PARTICLES.bindings[1].kind, BindingKind::UniformBuffer);
    assert_eq!(PARTICLES.push_constant_size, 32);
}

#[test]
fn spirv_words_start_with_the_magic_number() {
    let words = PARTICLES.words();
    assert_eq!(words[0], 0x0723_0203);
    assert_eq!(words.len() * 4, PARTICLES.spirv.len());
}

#[test]
fn generated_structs_have_the_shader_layout() {
    assert_eq!(std::mem::size_of::<Particle>(), 32);
    assert_eq!(std::mem::align_of::<Particle>(), 16);
    assert_eq!(std::mem::offset_of!(Particle, life), 12);
    assert_eq!(std::mem::offset_of!(Particle, vel), 16);
    assert_eq!(std::mem::offset_of!(Particle, id), 28);
    let particle = Particle {
        pos: [1.0, 2.0, 3.0],
        life: 4.0,
        ..Default::default()
    };
    let bytes = g1_gpu::bytes_of(&particle);
    assert_eq!(bytes.len(), 32);
    assert_eq!(&bytes[12..16], &4.0f32.to_ne_bytes());

    fn assert_pod<T: Pod>() {}
    assert_pod::<Particle>();
    assert_pod::<Params>();
    assert_eq!(std::mem::size_of::<Params>() % 16, 0);
}
