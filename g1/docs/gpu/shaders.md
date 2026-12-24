# Shaders

`shader!` compiles shaders written in Rust syntax to SPIR-V (for Vulkan) and GLSL (for OpenGL)
while the program builds. There is no
shader language to learn, no separate toolchain, and a mistake in a shader is a compile error that
points at the line.

```rust
g1_gpu::shader! {
    pub static SCALE;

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

assert_eq!(SCALE.push_constant_size, 8);
let params = Params { factor: 2.0, offset: 1.0 };
assert_eq!(g1_gpu::bytes_of(&params).len(), 8);
```

The block declares a `static` named by its first line (`[pub] static NAME;`). It expands to:

- `NAME: ShaderModule`, holding the SPIR-V, the entry points with their GLSL, and the bindings the
  shader declares.
- A `#[repr(C)]` Rust struct for every shader struct that is stored in a buffer, uniform or push
  constant, padded to the exact offsets the shader uses and checked by compile-time assertions. Use
  `..Default::default()` to fill the padding fields.

A module is used by passing `&NAME` and an entry point name to `Device::create_*_pipeline`.

## Why a subset of Rust

The macro parses the tokens itself, so the shader code is Rust-shaped (`let`, `if`, `while`,
`for`, `as`, structs, attributes) without being compiled by rustc. That keeps the language small
and predictable: everything is a number, a vector, a matrix, a struct or an array, and every
operation maps to one GPU instruction.

## Declarations

| Item | Meaning |
|------|---------|
| `struct S { a: f32, #[location(0)] b: vec2 }` | a plain struct; fields may carry `#[location(n)]` or `#[builtin(position)]` when the struct is a stage input or output |
| `#[storage(n)] static x: [T];` | read-write storage buffer at binding `n`, a runtime array of `T` (or a single `T`); `#[storage(n, read)]` makes it read-only |
| `#[uniform(n)] static x: T;` | uniform buffer |
| `#[push] static x: T;` | push constants, one per shader |
| `#[workgroup] static x: [T; N];` | memory shared by a compute workgroup |
| `#[texture(n)] static t: Texture2D;` and `#[sampler(n)] static s: Sampler;` | sampled texture and sampler |
| `#[storage_texture(n, rgba8)] static i: StorageTexture2D;` | texture read and written without a sampler; formats `rgba8`, `rgba16f`, `rgba32f`, `r32f`, `r32u`, `rg32f` |
| `#[accel(n)] static scene: Accel;` | acceleration structure for ray tracing |
| `#[payload(n)] static p: T;` / `#[incoming_payload(n)] static p: T;` / `#[hit_attribute] static a: vec2;` | ray payload sent, ray payload received, triangle barycentrics |
| `const N: u32 = 4;` | constant, inlined at each use |
| `fn name(a: T) -> R { ... }` | helper function; no recursion |

All bindings live in descriptor set 0, and every binding number is used once.

## Entry points

An attribute makes a function an entry point: `#[compute(x, y, z)]`, `#[vertex]`, `#[fragment]`,
`#[raygen]`, `#[miss]`, `#[closest_hit]`, `#[any_hit]`, `#[intersection]`. Compute and ray tracing
entry points take no parameters and return nothing; read the invocation through functions such as
`global_invocation_id()`, `launch_id()` or `world_ray_direction()`.

Vertex and fragment entry points take their inputs as parameters, each `#[location(n)] name: T` or
a struct whose fields carry `#[location(n)]`. A vertex shader returns a struct with a
`#[builtin(position)] vec4` field (or a bare `vec4` position); a fragment shader returns a `vec4`
for location 0 or a struct of locations. In a fragment input struct a `position` field is the
fragment coordinate. Integer values passed between stages are `flat`.

```rust
g1_gpu::shader! {
    static TRIANGLE;

    struct Vertex { #[builtin(position)] pos: vec4, #[location(0)] color: vec3 }

    #[vertex]
    fn vs(#[location(0)] pos: vec2, #[location(1)] color: vec3) -> Vertex {
        Vertex { pos: vec4(pos, 0.0, 1.0), color: color }
    }

    #[fragment]
    fn fs(v: Vertex) -> vec4 { vec4(v.color, 1.0) }
}

assert_eq!(TRIANGLE.entries.len(), 2);
```

## Types and operators

Scalars `bool`, `i32`, `u32`, `f32`; vectors `vec2..4`, `ivec2..4`, `uvec2..4`; square matrices
`mat2..4` (column-major); arrays `[T; N]`; structs. `bool` can't be stored in buffers.

- Arithmetic works on two values of one type; a scalar combines with a vector of its kind.
  `mat * vec`, `vec * mat`, `mat * mat` and `mat * f32` are matrix products.
- An unsuffixed integer literal takes the type its context needs (`i32`, `u32` or `f32`), and is
  `i32` when nothing says otherwise: `let mut n = 0u32;`.
- Comparisons work on scalars; `&&` and `||` short-circuit; `!` negates a `bool` or flips integer
  bits.
- `x as T` converts between `i32`, `u32`, `f32` and between vectors of one size.
- Swizzles read and write components (`v.xyz`, `v.x = 1.0`; multi-component swizzles are read-only).
- Functions are called by name; constructors are `vec3(1.0, v2)`, `vec3(0.5)` (splat),
  `mat4(c0, c1, c2, c3)` and `Struct { field: value }`.

## Built-in functions

| Group | Functions |
|-------|-----------|
| math | `abs sign floor ceil round trunc fract sqrt inversesqrt sin cos tan asin acos atan atan2 exp exp2 log log2 pow min max clamp saturate mix step smoothstep fma` |
| vectors | `length distance dot cross normalize reflect` |
| matrices | `transpose determinant inverse` |
| other | `select(cond, a, b)`, `float_bits`, `bits_float`, `len(array)` |
| textures | `sample(tex, smp, uv)`, `sample_lod(tex, smp, uv, lod)`, `texel(tex, coord, lod)`, `texture_size(tex, lod)`, `image_load`, `image_store`, `image_size` |
| compute | `global_invocation_id local_invocation_id workgroup_id num_workgroups local_invocation_index`, `workgroup_barrier()`, `storage_barrier()`, `atomic_add/min/max/and/or/xor/exchange(place, value)` |
| vertex and fragment | `vertex_index() instance_index() front_facing()`, `discard()` |

## Ray tracing

`trace_ray(scene, flags, cull_mask, sbt_offset, sbt_stride, miss_index, origin, t_min, direction,
t_max, payload)` launches a ray from a ray generation or hit shader. Hit shaders read the
`#[incoming_payload]`, `#[hit_attribute]` and functions such as `ray_t_max()`, `primitive_id()`,
`instance_custom_index()`; an any-hit shader calls `ignore_intersection()` to skip a hit, and an
intersection shader calls `report_intersection(t, kind)` after setting its hit attribute.

Ray queries run inside any stage: `let mut q = ray_query();`, `ray_query_initialize(q, scene, ...)`,
`while ray_query_proceed(q) { ... }`, then `ray_query_committed_t(q)` and friends.

## Memory layout

Buffers, uniforms and push constants use the layout GLSL calls `std430`: scalars 4 bytes, `vec2`
8, `vec3` and `vec4` 16 (a `vec3` takes 12 bytes, so a scalar can follow it), arrays of a type have
a stride of its size rounded up to its alignment, and structs align to their largest member.
Uniform buffers use the same rules (the device must support `uniformBufferStandardLayout`, which
every desktop Vulkan driver does). The generated Rust structs have this layout, so a `Pod` struct
can be written straight into a buffer.
