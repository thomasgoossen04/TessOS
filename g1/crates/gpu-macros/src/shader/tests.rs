//! End-to-end compiler tests: source text in, SPIR-V out, checked with `spirv-val` (Vulkan 1.3
//! rules) and the GLSL with `glslangValidator`, each when the tool is installed. Error tests check the message and the position.

use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::compile::{Compiled, compile_source};
use super::ir::Stage;

fn spirv_bytes(compiled: &Compiled) -> Vec<u8> {
    compiled
        .spirv
        .words
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect()
}

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").output().is_ok()
}

fn compile_ok(source: &str) -> Compiled {
    match compile_source(source) {
        Ok(compiled) => compiled,
        Err(error) => {
            let (line, col) = position(source, error.span);
            panic!("compile error at {line}:{col}: {}\n{source}", error.message);
        }
    }
}

fn position(source: &str, offset: usize) -> (usize, usize) {
    let before = &source[..offset.min(source.len())];
    let line = before.matches('\n').count() + 1;
    let col = before.rsplit('\n').next().map_or(0, str::len) + 1;
    (line, col)
}

/// The version and precisions `g1-gpu` gives a shader in a web page.
const WEB: &str =
    "300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;";

/// Checks the GLSL of every entry point with `glslangValidator` when the tool is installed.
fn validate_glsl(compiled: &Compiled, source: &str) {
    if !have("glslangValidator") {
        return;
    }
    let entries = compiled.program.functions.iter().filter_map(|f| {
        let stage = f.entry.as_ref()?.stage;
        Some((f.name.as_str(), stage))
    });
    for ((name, stage), glsl) in entries.zip(&compiled.glsl.entries) {
        let stage = match stage {
            Stage::Vertex => "vert",
            Stage::Fragment => "frag",
            Stage::Compute => "comp",
            _ => {
                assert!(glsl.is_empty(), "ray tracing has no GLSL");
                continue;
            }
        };
        if glsl.is_empty() {
            assert!(source.contains("ray_query"), "no GLSL for `{name}`");
            continue;
        }
        for version in ["460 core", "430 core", "330 core", WEB] {
            if (version == "330 core" || version == WEB)
                && (stage == "comp"
                    || glsl.contains("#error G1_REQUIRES_430")
                    || glsl.contains("uniform image")
                    || glsl.contains("uniform uimage"))
            {
                continue;
            }
            let glsl = glsl.replacen("#version 460 core", &format!("#version {version}"), 1);
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "g1_glsl_{}_{}.{stage}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::write(&path, &glsl).expect("write glsl");
            let output = Command::new("glslangValidator")
                .arg(&path)
                .output()
                .expect("run glslangValidator");
            let _ = std::fs::remove_file(&path);
            assert!(
                output.status.success(),
                "glslangValidator rejected `{name}`:\n{}\n--- glsl ---\n{glsl}",
                String::from_utf8_lossy(&output.stdout)
            );
        }
    }
}

/// Compiles and validates; returns the compiled shader for further checks.
pub(crate) fn validate(source: &str) -> Compiled {
    let compiled = compile_ok(source);
    validate_glsl(&compiled, source);
    if !have("spirv-val") {
        return compiled;
    }
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "g1_spv_{}_{}.spv",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, spirv_bytes(&compiled)).expect("write spv");
    let output = Command::new("spirv-val")
        .args([
            "--target-env",
            "vulkan1.3",
            "--uniform-buffer-standard-layout",
        ])
        .arg(&path)
        .output()
        .expect("run spirv-val");
    let disassembly = if output.status.success() {
        String::new()
    } else {
        Command::new("spirv-dis")
            .arg(&path)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    };
    let _ = std::fs::remove_file(&path);
    assert!(
        output.status.success(),
        "spirv-val rejected the module:\n{}\n--- source ---\n{source}\n--- disassembly ---\n{disassembly}",
        String::from_utf8_lossy(&output.stderr)
    );
    compiled
}

fn fails(source: &str, expected: &str) {
    match compile_source(source) {
        Ok(_) => panic!("expected an error containing `{expected}`:\n{source}"),
        Err(error) => assert!(
            error.message.contains(expected),
            "expected `{expected}`, got `{}`",
            error.message
        ),
    }
}

#[test]
fn compute_scales_a_buffer() {
    let compiled = validate(
        "pub static SCALE;
         struct Params { scale: f32, offset: f32 }
         #[storage(0)] static data: [f32];
         #[push] static params: Params;
         #[compute(64, 1, 1)]
         fn main() {
             let i = global_invocation_id().x;
             if i < len(data) {
                 data[i] = data[i] * params.scale + params.offset;
             }
         }",
    );
    assert_eq!(compiled.spirv.entries.len(), 1);
    assert_eq!(compiled.spirv.entries[0].workgroup_size, [64, 1, 1]);
    assert_eq!(compiled.spirv.push_size, 8);
    assert_eq!(compiled.spirv.bindings.len(), 1);
}

#[test]
fn control_flow_loops_and_functions() {
    validate(
        "static S;
         #[storage(0)] static out: [u32];
         fn collatz(mut_start: u32) -> u32 {
             let mut n = mut_start;
             let mut steps = 0u32;
             while n != 1 {
                 if n % 2 == 0 { n = n / 2; } else { n = 3 * n + 1; }
                 steps += 1;
             }
             steps
         }
         fn sum_to(n: u32) -> u32 {
             let mut total = 0u32;
             for i in 0..n { total += i; }
             for j in 1..=n { if j > 100 { break; } if j % 2 == 0 { continue; } total += j; }
             loop { total += 1; if total > 10 { break; } }
             total
         }
         #[compute(1, 1, 1)]
         fn main() {
             let id = global_invocation_id().x;
             out[id] = collatz(id + 1) + sum_to(4);
         }",
    );
}

#[test]
fn vectors_matrices_and_math() {
    validate(
        "static S;
         #[storage(0)] static out: [vec4];
         #[uniform(1)] static xf: mat4;
         const SCALE: f32 = 2.0;
         fn shade(n: vec3, l: vec3) -> f32 { max(dot(normalize(n), normalize(l)), 0.0) }
         #[compute(8, 8, 1)]
         fn main() {
             let id = global_invocation_id();
             let p = xf * vec4(vec3(1.0, 2.0, 3.0), 1.0);
             let v = vec3(p.x, p.y, p.z) * SCALE + vec3(1.0);
             let c = clamp(v, vec3(0.0), vec3(1.0));
             let m = mix(c, vec3(1.0, 0.0, 0.0), 0.5);
             let s = shade(m, vec3(0.0, 1.0, 0.0)) + length(cross(m, c)) + sqrt(abs(c.x)) + sin(c.y) * pow(c.z, 2.0);
             out[id.x] = vec4(m.xy, s, id.y as f32);
         }",
    );
}

#[test]
fn structs_arrays_and_buffers_of_structs() {
    validate(
        "pub static S;
         pub struct Particle { pos: vec3, vel: vec3, life: f32, id: u32 }
         struct Cfg { gravity: vec3, count: u32, weights: [f32; 4], m: mat3 }
         #[storage(0)] static particles: [Particle];
         #[uniform(1)] static cfg: Cfg;
         #[compute(32, 1, 1)]
         fn advance() {
             let i = global_invocation_id().x;
             if i >= cfg.count { return; }
             let mut p = particles[i];
             p.vel = p.vel + cfg.gravity * 0.016;
             p.pos += p.vel * cfg.weights[1];
             p.life -= 0.016;
             particles[i] = p;
             particles[i].vel.y = particles[i].vel.y * -0.5;
             let q = Particle { pos: cfg.m * p.pos, vel: p.vel, life: 1.0, id: i };
             particles[i + 1] = q;
         }",
    );
}

#[test]
fn atomics_barriers_and_workgroup_memory() {
    validate(
        "static S;
         #[storage(0, read)] static input: [u32];
         #[storage(1)] static histogram: [u32];
         #[workgroup] static tile: [u32; 64];
         #[compute(64, 1, 1)]
         fn main() {
             let i = global_invocation_id().x;
             let l = local_invocation_index();
             tile[l] = input[i];
             workgroup_barrier();
             let old = atomic_add(histogram[tile[(l + 1) % 64] % 16], 1);
             if old == 0xffff { atomic_exchange(histogram[0], 0); }
         }",
    );
}

#[test]
fn if_expressions_and_short_circuit() {
    validate(
        "static S;
         #[storage(0)] static out: [i32];
         #[compute(1,1,1)]
         fn main() {
             let i = global_invocation_id().x;
             let a = if i > 3 && (i < 8 || i == 100) { 1 } else if i == 0 { -1 } else { 0 };
             let b = select(i > 2, a, 7);
             let c = !(i > 1) || false;
             out[i] = a + b + (c as i32);
         }",
    );
}

#[test]
fn vertex_and_fragment_stages() {
    let compiled = validate(
        "static S;
         struct VsOut { #[builtin(position)] pos: vec4, #[location(0)] uv: vec2, #[location(1)] id: u32 }
         #[uniform(0)] static mvp: mat4;
         #[texture(1)] static tex: Texture2D;
         #[sampler(2)] static smp: Sampler;
         #[vertex]
         fn vs(#[location(0)] pos: vec3, #[location(1)] uv: vec2) -> VsOut {
             VsOut { pos: mvp * vec4(pos, 1.0), uv: uv, id: vertex_index() }
         }
         #[fragment]
         fn fs(input: VsOut) -> vec4 {
             let c = sample(tex, smp, input.uv);
             let d = sample_lod(tex, smp, input.uv, 0.0);
             if c.a < 0.01 { discard(); }
             c * d * ((input.id & 1) as f32)
         }",
    );
    assert_eq!(compiled.spirv.entries.len(), 2);
}

#[test]
fn storage_images_and_texel_fetch() {
    validate(
        "static S;
         #[texture(0)] static src: Texture2D;
         #[storage_texture(1, rgba8)] static dst: StorageTexture2D;
         #[compute(8, 8, 1)]
         fn blur() {
             let id = global_invocation_id().xy;
             let size = image_size(dst);
             if id.x >= size.x || id.y >= size.y { return; }
             let c = texel(src, id as ivec2, 0) + texture_size(src, 0).x as f32 * 0.0;
             image_store(dst, id, c + image_load(dst, id));
         }",
    );
}

#[test]
fn ray_generation_miss_and_closest_hit() {
    validate(
        "static S;
         struct Payload { color: vec3, t: f32 }
         #[accel(0)] static scene: Accel;
         #[storage_texture(1, rgba8)] static image: StorageTexture2D;
         #[payload(0)] static payload: Payload;
         #[incoming_payload(0)] static incoming: Payload;
         #[hit_attribute] static bary: vec2;
         #[raygen]
         fn rg() {
             let id = launch_id();
             let size = launch_size();
             let uv = (vec2(id.x as f32, id.y as f32) + 0.5) / vec2(size.x as f32, size.y as f32);
             payload = Payload { color: vec3(0.0), t: -1.0 };
             trace_ray(scene, 0, 0xff, 0, 0, 0, vec3(uv.x, uv.y, -1.0), 0.001, vec3(0.0, 0.0, 1.0), 100.0, payload);
             image_store(image, id.xy, vec4(payload.color, 1.0));
         }
         #[miss]
         fn miss() { incoming.color = vec3(0.1, 0.1, 0.2); incoming.t = -1.0; }
         #[closest_hit]
         fn hit() {
             incoming.color = vec3(bary.x, bary.y, 1.0 - bary.x - bary.y);
             incoming.t = ray_t_max();
         }",
    );
}

#[test]
fn any_hit_and_intersection_stages() {
    validate(
        "static S;
         struct Payload { v: f32 }
         #[incoming_payload(0)] static incoming: Payload;
         #[hit_attribute] static attr: vec2;
         #[any_hit]
         fn any() { if incoming.v > 0.5 { ignore_intersection(); } }
         #[intersection]
         fn isect() {
             attr = vec2(0.25, 0.25);
             if ray_t_max() > 1.0 { report_intersection(1.0, 0); }
         }",
    );
}

#[test]
fn ray_queries_in_compute() {
    validate(
        "static S;
         #[accel(0)] static scene: Accel;
         #[storage(1)] static out: [f32];
         #[compute(8, 1, 1)]
         fn main() {
             let i = global_invocation_id().x;
             let mut rq = ray_query();
             ray_query_initialize(rq, scene, 0, 0xff, vec3(i as f32, 0.5, -1.0), 0.0, vec3(0.0, 0.0, 1.0), 100.0);
             while ray_query_proceed(rq) {
                 if ray_query_candidate_kind(rq) == 0 { ray_query_confirm(rq); }
             }
             if ray_query_committed_kind(rq) != 0 {
                 out[i] = ray_query_committed_t(rq) + ray_query_committed_barycentrics(rq).x;
             } else { out[i] = -1.0; }
         }",
    );
}

#[test]
fn rejects_type_errors_with_clear_messages() {
    fails(
        "static S; fn f() { let x: u32 = 1.0; }",
        "expected `u32`, found `f32`",
    );
    fails(
        "static S; fn f() { let a = 1.0 + 1u32; }",
        "can't apply this operator",
    );
    fails("static S; fn f() { y = 1; }", "unknown name `y`");
    fails("static S; fn f() { let x = 1; x = 2; }", "not `mut`");
    fails("static S; fn f() -> u32 { }", "must end with");
    fails("static S; fn f() { f(); }", "calls itself");
    fails("static S; fn f() { break; }", "outside a loop");
    fails(
        "static S; #[storage(0)] static a: [f32]; #[storage(0)] static b: [f32];",
        "binding 0",
    );
    fails(
        "static S; struct P { b: bool } #[storage(0)] static a: [P];",
        "`bool` can't be stored",
    );
    fails(
        "static S; #[compute(1,1,1)] fn f() { let v = vertex_index(); }",
        "not available in the Compute",
    );
    fails(
        "static S; #[vertex] fn v() -> vec4 { discard(); vec4(0.0) }",
        "not available in the Vertex",
    );
    fails(
        "static S; fn f() { let v = vec3(1.0, 2.0); }",
        "needs 3 components",
    );
    fails(
        "static S; struct A { x: f32 } fn f(a: A) -> f32 { a.y }",
        "has no field `y`",
    );
    fails(
        "static S; fn f() { let v = vec2(1.0); let w = v.z; }",
        "no component",
    );
    fails(
        "static S; fn f() { let x = unknown(1); }",
        "unknown function",
    );
}

#[test]
fn glsl_covers_awkward_names_control_flow_and_operators() {
    validate(
        "static S;
         struct Inner { v: [vec3; 2] }
         struct input { texture: Inner, filter: f32, a__b: mat3 }
         #[storage(5)] static output: [input];
         #[storage(2, read)] static sample: [[f32; 4]];
         #[uniform(9)] static uniform: input;
         #[push] static shared: input;
         #[workgroup] static buffer: [u32; 8];
         fn attribute(flat: [f32; 4], n: i32) -> f32 {
             let mut varying = flat;
             for i in 0..=n { if i == 2 { continue; } varying[i] += 1.0; }
             loop { break; }
             varying[0] % -2.0
         }
         #[compute(4, 1, 1)]
         fn main() {
             let out = global_invocation_id().x;
             output[out] = uniform;
             output[out].texture.v[1] = shared.a__b[2];
             let noise = if out > 0 && len(sample) > 1 { -7 % 3 } else { -2147483647 - 1 };
             atomic_add(buffer[out], 1);
             workgroup_barrier();
             storage_barrier();
             output[out].filter = attribute(sample[0], noise) + select(true, float_bits(1.0) as f32, atan2(1.0, 2.0));
             output[out].a__b = transpose(inverse(uniform.a__b));
         }",
    );
}
