//! Rasterization on a real GPU, rendered offscreen and read back. Each test skips
//! itself when the machine has no GPU for the backend.

use g1_gpu::{
    AddressMode, Bind, Blend, BufferOptions, BufferUsage, ColorAttachment, ColorTarget,
    CommandList, CompareOp, CullMode, DepthAttachment, DepthState, Device, DeviceOptions, Error,
    Filter, Format, FrontFace, IndexType, LoadOp, MemoryLocation, Pipeline, RasterOptions, Rect,
    RenderPass, SamplerOptions, Texture, TextureOptions, TextureUsage, VertexAttribute,
    VertexBuffer, VertexFormat,
};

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

fn target(device: &Device, size: u32) -> Texture {
    device
        .create_texture(TextureOptions {
            width: size,
            height: size,
            format: Format::Rgba8Unorm,
            usage: TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC | TextureUsage::SAMPLED,
            ..Default::default()
        })
        .unwrap_or_else(|e| panic!("{e}"))
}

fn finish(device: &Device, commands: &CommandList) {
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

fn pixels(texture: &Texture) -> Vec<[u8; 4]> {
    let mut bytes = vec![0u8; texture.width() as usize * texture.height() as usize * 4];
    texture
        .read(0, &mut bytes)
        .unwrap_or_else(|e| panic!("{e}"));
    bytes.chunks(4).map(|p| [p[0], p[1], p[2], p[3]]).collect()
}

fn clear_pass(texture: &Texture, color: [f32; 4]) -> RenderPass {
    RenderPass {
        colors: vec![ColorAttachment {
            texture: texture.clone(),
            load: LoadOp::Clear(color),
        }],
        depth: None,
    }
}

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

fn colored_vertices() -> VertexBuffer {
    VertexBuffer {
        stride: 20,
        attributes: vec![
            VertexAttribute {
                location: 0,
                format: VertexFormat::Float32x2,
                offset: 0,
            },
            VertexAttribute {
                location: 1,
                format: VertexFormat::Float32x3,
                offset: 8,
            },
        ],
        ..Default::default()
    }
}

#[test]
fn draws_a_triangle_with_vertex_buffers() {
    let Some(device) = device() else { return };
    let vertices: [[f32; 5]; 3] = [
        [-0.8, -0.8, 1.0, 0.0, 0.0],
        [0.8, -0.8, 1.0, 0.0, 0.0],
        [0.0, 0.8, 1.0, 0.0, 0.0],
    ];
    let buffer = device
        .create_buffer_with(BufferUsage::VERTEX, MemoryLocation::Device, &vertices)
        .unwrap_or_else(|e| panic!("{e}"));
    let pipeline = device
        .create_raster_pipeline(
            &TRIANGLE,
            "vs",
            "fs",
            RasterOptions {
                vertex_buffers: vec![colored_vertices()],
                color_targets: vec![ColorTarget::new(Format::Rgba8Unorm)],
                ..Default::default()
            },
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let image = target(&device, 64);
    let mut commands = device.begin_commands();
    commands.begin_render(clear_pass(&image, [0.0, 0.0, 1.0, 1.0]));
    commands.set_pipeline(&pipeline);
    commands.vertex_buffer(0, &buffer, 0);
    commands.draw(3, 1);
    commands.end_render();
    finish(&device, &commands);

    let out = pixels(&image);
    assert_eq!(out[32 * 64 + 32], [255, 0, 0, 255], "inside the triangle");
    assert_eq!(out[0], [0, 0, 255, 255], "the clear color outside it");
    assert_eq!(out[63], [0, 0, 255, 255]);
}

#[test]
fn indexed_draws_use_the_index_buffer() {
    let Some(device) = device() else { return };
    let vertices: [[f32; 5]; 4] = [
        [-1.0, -1.0, 0.0, 1.0, 0.0],
        [1.0, -1.0, 0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0, 1.0, 0.0],
        [-1.0, 1.0, 0.0, 1.0, 0.0],
    ];
    let indices: [u16; 6] = [0, 1, 2, 0, 2, 3];
    let vertex_buffer = device
        .create_buffer_with(BufferUsage::VERTEX, MemoryLocation::Upload, &vertices)
        .unwrap_or_else(|e| panic!("{e}"));
    let index_buffer = device
        .create_buffer_with(BufferUsage::INDEX, MemoryLocation::Device, &indices)
        .unwrap_or_else(|e| panic!("{e}"));
    let pipeline = device
        .create_raster_pipeline(
            &TRIANGLE,
            "vs",
            "fs",
            RasterOptions {
                vertex_buffers: vec![colored_vertices()],
                color_targets: vec![ColorTarget::new(Format::Rgba8Unorm)],
                ..Default::default()
            },
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let image = target(&device, 16);
    let mut commands = device.begin_commands();
    commands.begin_render(clear_pass(&image, [0.0; 4]));
    commands.set_pipeline(&pipeline);
    commands.vertex_buffer(0, &vertex_buffer, 0);
    commands.index_buffer(&index_buffer, 0, IndexType::U16);
    commands.draw_indexed(6, 1);
    commands.end_render();
    finish(&device, &commands);
    assert!(
        pixels(&image).iter().all(|p| *p == [0, 255, 0, 255]),
        "the quad covers the target"
    );
}

g1_gpu::shader! {
    static TEXTURED;

    struct Quad { #[builtin(position)] pos: vec4, #[location(0)] uv: vec2 }

    #[texture(0)] static tex: Texture2D;
    #[sampler(1)] static smp: Sampler;

    #[vertex]
    fn vs() -> Quad {
        let u = vec2(((vertex_index() << 1u32) & 2u32) as f32, (vertex_index() & 2u32) as f32);
        Quad { pos: vec4(u * 2.0 - 1.0, 0.0, 1.0), uv: u }
    }

    #[fragment]
    fn fs(q: Quad) -> vec4 { sample(tex, smp, q.uv) }
}

#[test]
fn samples_a_texture_through_a_sampler() {
    let Some(device) = device() else { return };
    let texture = device
        .create_texture(TextureOptions {
            width: 2,
            height: 2,
            ..Default::default()
        })
        .unwrap_or_else(|e| panic!("{e}"));
    texture
        .write(
            0,
            &[
                255, 0, 0, 255, 0, 255, 0, 255, //
                0, 0, 255, 255, 255, 255, 255, 255,
            ],
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let sampler = device
        .create_sampler(SamplerOptions {
            mag: Filter::Nearest,
            min: Filter::Nearest,
            address_u: AddressMode::ClampToEdge,
            address_v: AddressMode::ClampToEdge,
            ..Default::default()
        })
        .unwrap_or_else(|e| panic!("{e}"));
    let pipeline = device
        .create_raster_pipeline(
            &TEXTURED,
            "vs",
            "fs",
            RasterOptions {
                color_targets: vec![ColorTarget::new(Format::Rgba8Unorm)],
                ..Default::default()
            },
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let image = target(&device, 4);
    let mut commands = device.begin_commands();
    commands.begin_render(clear_pass(&image, [0.0; 4]));
    commands.set_pipeline(&pipeline);
    commands.bind(&[Bind::texture(0, &texture), Bind::sampler(1, &sampler)]);
    commands.draw(3, 1);
    commands.end_render();
    finish(&device, &commands);
    let out = pixels(&image);
    assert_eq!(out[0], [255, 0, 0, 255]);
    assert_eq!(out[3], [0, 255, 0, 255]);
    assert_eq!(out[12], [0, 0, 255, 255]);
    assert_eq!(out[15], [255, 255, 255, 255]);
}

g1_gpu::shader! {
    static LAYERS;

    struct Layer { color: vec4, depth: f32 }
    struct Fragment { #[builtin(position)] pos: vec4, #[location(0)] color: vec4 }

    #[push] static layer: Layer;

    #[vertex]
    fn vs() -> Fragment {
        let u = vec2(((vertex_index() << 1u32) & 2u32) as f32, (vertex_index() & 2u32) as f32);
        Fragment { pos: vec4(u * 2.0 - 1.0, layer.depth, 1.0), color: layer.color }
    }

    #[fragment]
    fn fs(f: Fragment) -> vec4 { f.color }
}

fn draw_layers(device: &Device, layers: &[Layer], blend: bool, depth: bool) -> Vec<[u8; 4]> {
    let pipeline = device
        .create_raster_pipeline(
            &LAYERS,
            "vs",
            "fs",
            RasterOptions {
                color_targets: vec![ColorTarget {
                    format: Format::Rgba8Unorm,
                    blend: blend.then_some(Blend::ALPHA),
                }],
                depth: depth.then_some(DepthState {
                    compare: CompareOp::Less,
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let image = target(device, 8);
    let depth_target = depth.then(|| {
        device
            .create_texture(TextureOptions {
                width: 8,
                height: 8,
                format: Format::Depth32Float,
                usage: TextureUsage::RENDER_TARGET,
                ..Default::default()
            })
            .unwrap_or_else(|e| panic!("{e}"))
    });
    let mut pass = clear_pass(&image, [0.0, 0.0, 0.0, 1.0]);
    pass.depth = depth_target.map(|texture| DepthAttachment {
        texture,
        clear: Some(1.0),
    });
    let mut commands = device.begin_commands();
    commands.begin_render(pass);
    commands.set_pipeline(&pipeline);
    for layer in layers {
        commands.push_constants(layer);
        commands.draw(3, 1);
    }
    commands.end_render();
    finish(device, &commands);
    pixels(&image)
}

#[test]
fn depth_testing_keeps_the_nearest_surface_in_either_draw_order() {
    let Some(device) = device() else { return };
    let near = Layer {
        color: [1.0, 0.0, 0.0, 1.0],
        depth: 0.25,
        ..Default::default()
    };
    let far = Layer {
        color: [0.0, 1.0, 0.0, 1.0],
        depth: 0.75,
        ..Default::default()
    };
    let near_first = draw_layers(&device, &[near, far], false, true);
    let far_first = draw_layers(&device, &[far, near], false, true);
    assert_eq!(near_first[0], [255, 0, 0, 255]);
    assert_eq!(far_first[0], [255, 0, 0, 255]);
    let no_depth = draw_layers(&device, &[near, far], false, false);
    assert_eq!(
        no_depth[0],
        [0, 255, 0, 255],
        "without a depth test the last draw wins"
    );
}

#[test]
fn alpha_blending_mixes_with_the_target() {
    let Some(device) = device() else { return };
    let half_white = Layer {
        color: [1.0, 1.0, 1.0, 0.5],
        depth: 0.0,
        ..Default::default()
    };
    let out = draw_layers(&device, &[half_white], true, false);
    for channel in &out[10][..3] {
        assert!((i32::from(*channel) - 128).abs() <= 1, "{channel}");
    }
}

g1_gpu::shader! {
    static SIDES;

    struct Out { #[builtin(position)] pos: vec4, #[location(0)] instance: u32 }

    #[vertex]
    fn vs() -> Out {
        // A triangle over the top half of the image: the rows where clip space y is negative.
        let mut p = vec2(-1.0, -1.0);
        if vertex_index() % 3 == 1 { p = vec2(3.0, -1.0); }
        if vertex_index() % 3 == 2 { p = vec2(-1.0, 0.0); }
        Out { pos: vec4(p, 0.0, 1.0), instance: instance_index() }
    }

    #[fragment]
    fn fs(o: Out) -> vec4 {
        let side = select(front_facing(), 1.0, 0.0);
        vec4(side, o.instance as f32 / 255.0, 0.0, 1.0)
    }
}

fn sides_pipeline(device: &Device, cull_mode: CullMode, front_face: FrontFace) -> Pipeline {
    device
        .create_raster_pipeline(
            &SIDES,
            "vs",
            "fs",
            RasterOptions {
                color_targets: vec![ColorTarget::new(Format::Rgba8Unorm)],
                cull_mode,
                front_face,
                ..Default::default()
            },
        )
        .unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn clip_space_scissor_and_winding_have_one_orientation() {
    let Some(device) = device() else { return };
    let draw = |cull, front, scissor: Option<Rect>| {
        let pipeline = sides_pipeline(&device, cull, front);
        let image = target(&device, 8);
        let mut commands = device.begin_commands();
        commands.begin_render(clear_pass(&image, [0.0, 0.0, 1.0, 1.0]));
        commands.set_pipeline(&pipeline);
        if let Some(rect) = scissor {
            commands.set_scissor(rect);
        }
        commands.draw(3, 1);
        commands.end_render();
        finish(&device, &commands);
        pixels(&image)
    };
    let out = draw(CullMode::None, FrontFace::CounterClockwise, None);
    assert_eq!(out[0][2], 0, "negative y is the first row");
    assert_eq!(out[63], [0, 0, 255, 255], "positive y is the last row");
    let front = out[0][0];
    let other = draw(CullMode::None, FrontFace::Clockwise, None)[0][0];
    assert_eq!(
        front + other,
        255,
        "the winding decides which side faces front"
    );
    // The vertices run clockwise as seen on screen.
    assert_eq!(front, 0);
    let culled = draw(CullMode::Back, FrontFace::CounterClockwise, None);
    assert_eq!(culled[0], [0, 0, 255, 255]);
    let kept = draw(CullMode::Back, FrontFace::Clockwise, None);
    assert_eq!(kept[0][2], 0);
    let scissor = Rect {
        x: 0,
        y: 0,
        width: 2,
        height: 1,
    };
    let clipped = draw(CullMode::None, FrontFace::CounterClockwise, Some(scissor));
    assert_eq!(clipped[1][2], 0, "inside the scissor");
    assert_eq!(clipped[2], [0, 0, 255, 255], "right of it");
    assert_eq!(clipped[8], [0, 0, 255, 255], "below it");
}

#[test]
fn indirect_draws_count_instances_from_the_first_instance() {
    let Some(device) = device() else { return };
    let pipeline = sides_pipeline(&device, CullMode::None, FrontFace::CounterClockwise);
    let records = device
        .create_buffer_with(
            BufferUsage::INDIRECT,
            MemoryLocation::Device,
            &[3u32, 1, 0, 7],
        )
        .unwrap_or_else(|e| panic!("{e}"));
    let image = target(&device, 8);
    let mut commands = device.begin_commands();
    commands.begin_render(clear_pass(&image, [0.0; 4]));
    commands.set_pipeline(&pipeline);
    commands.draw_indirect(&records, 0, 1);
    commands.end_render();
    finish(&device, &commands);
    assert_eq!(pixels(&image)[0][1], 7);
}

g1_gpu::shader! {
    static IMAGES;

    #[texture(0)] static source: Texture2D;
    #[storage_texture(1, rgba8)] static output: StorageTexture2D;
    #[storage(2)] static info: [u32];

    #[compute(1, 1, 1)]
    fn invert() {
        let size = texture_size(source, 0);
        for y in 0..size.y {
            for x in 0..size.x {
                let color = texel(source, uvec2(x, y), 0);
                image_store(output, uvec2(x, y), vec4(1.0 - color.xyz, 1.0));
            }
        }
        info[0] = size.x * 100 + image_size(output).y;
    }
}

#[test]
fn compute_reads_textures_and_writes_images_that_copy_and_blit() {
    let Some(device) = device() else { return };
    if BACKEND == g1_gpu::BackendKind::OpenGlCompat {
        assert_eq!(device.capabilities().max_workgroup_invocations, 0);
        assert!(matches!(
            device.create_compute_pipeline(&IMAGES, "invert"),
            Err(Error::Unsupported { .. })
        ));
        return;
    }
    let make = |format, usage| {
        device
            .create_texture(TextureOptions {
                width: 2,
                height: 2,
                format,
                usage,
                ..Default::default()
            })
            .unwrap_or_else(|e| panic!("{e}"))
    };
    let source = make(
        Format::Rgba8Unorm,
        TextureUsage::SAMPLED | TextureUsage::COPY_DST,
    );
    let output = make(
        Format::Rgba8Unorm,
        TextureUsage::STORAGE | TextureUsage::COPY_SRC,
    );
    let swizzled = make(
        Format::Bgra8Unorm,
        TextureUsage::SAMPLED | TextureUsage::COPY_SRC | TextureUsage::COPY_DST,
    );
    let data: [u8; 16] = [
        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 10, 20, 30, 255,
    ];
    let upload = device
        .create_buffer_with(BufferUsage::COPY_SRC, MemoryLocation::Upload, &data)
        .unwrap_or_else(|e| panic!("{e}"));
    let storage = |size| {
        device
            .create_buffer(BufferOptions {
                size,
                usage: BufferUsage::STORAGE | BufferUsage::COPY_SRC | BufferUsage::COPY_DST,
                location: MemoryLocation::Device,
            })
            .unwrap_or_else(|e| panic!("{e}"))
    };
    let (info, inverted, blitted) = (storage(4), storage(16), storage(16));
    let pipeline = device
        .create_compute_pipeline(&IMAGES, "invert")
        .unwrap_or_else(|e| panic!("{e}"));
    let mut commands = device.begin_commands();
    commands.copy_buffer_to_texture(&upload, 0, &source, 0);
    commands.set_pipeline(&pipeline);
    commands.bind(&[
        Bind::texture(0, &source),
        Bind::storage_texture(1, &output),
        Bind::buffer(2, &info),
    ]);
    commands.dispatch([1, 1, 1]);
    commands.copy_texture_to_buffer(&output, 0, &inverted, 0);
    commands.blit_texture(&output, &swizzled);
    commands.copy_texture_to_buffer(&swizzled, 0, &blitted, 0);
    finish(&device, &commands);
    let mut size = [0u32];
    info.read(0, &mut size).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(size, [202]);
    let mut rgba = [0u8; 16];
    inverted
        .read(0, &mut rgba)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(rgba[..4], [0, 255, 255, 255]);
    assert_eq!(rgba[12..], [245, 235, 225, 255]);
    let mut bgra = [0u8; 16];
    blitted.read(0, &mut bgra).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(bgra[..4], [255, 255, 0, 255], "BGRA stores blue first");
}

#[test]
fn copy_only_textures_copy_and_blit_without_views() {
    let Some(device) = device() else { return };
    let texture = || {
        device
            .create_texture(TextureOptions {
                width: 4,
                height: 4,
                format: Format::Rgba8Unorm,
                usage: TextureUsage::COPY_SRC | TextureUsage::COPY_DST,
                ..Default::default()
            })
            .unwrap_or_else(|e| panic!("{e}"))
    };
    let (src, dst) = (texture(), texture());
    src.write(0, &[200; 64]).unwrap_or_else(|e| panic!("{e}"));
    let mut commands = device.begin_commands();
    commands.blit_texture(&src, &dst);
    finish(&device, &commands);
    assert_eq!(pixels(&dst), vec![[200; 4]; 16]);
}

g1_gpu::shader! {
    static TINT;

    #[uniform(5)] static red: f32;
    #[uniform(2)] static green: f32;
    #[push] static blue: f32;

    #[vertex]
    fn vs() -> vec4 {
        let u = vec2(((vertex_index() << 1u32) & 2u32) as f32, (vertex_index() & 2u32) as f32);
        vec4(u * 2.0 - 1.0, 0.0, 1.0)
    }

    #[fragment]
    fn fs() -> vec4 { vec4(red,green,blue,1.0) }
}

#[test]
fn sparse_uniform_bindings_and_push_constants_keep_distinct_slots() -> g1_gpu::Result<()> {
    let Some(device) = device() else {
        return Ok(());
    };
    let pipeline = device.create_raster_pipeline(
        &TINT,
        "vs",
        "fs",
        RasterOptions {
            color_targets: vec![ColorTarget::new(Format::Rgba8Unorm)],
            ..Default::default()
        },
    )?;
    let uniform = |value: f32| {
        device.create_buffer_with(BufferUsage::UNIFORM, MemoryLocation::Upload, &[value])
    };
    let image = target(&device, 2);
    let mut commands = device.begin_commands();
    commands.begin_render(clear_pass(&image, [0.0; 4]));
    commands.set_pipeline(&pipeline);
    commands.bind(&[
        Bind::buffer(5, &uniform(1.0)?),
        Bind::buffer(2, &uniform(0.0)?),
    ]);
    commands.push_constants(&0.25f32);
    commands.draw(3, 1);
    commands.end_render();
    finish(&device, &commands);
    assert_eq!(pixels(&image)[0], [255, 0, 64, 255]);
    Ok(())
}

g1_gpu::shader! {
    static VIEWPORT_QUAD;

    struct ViewportParams { viewport: vec2, color: vec4 }

    #[push] static vp: ViewportParams;

    #[vertex]
    fn vs(#[location(0)] rect: vec4) -> vec4 {
        let i = vertex_index() % 6;
        let corner = vec2(
            select(i == 1 || i == 4 || i == 5, 1.0, 0.0),
            select(i == 2 || i == 3 || i == 5, 1.0, 0.0),
        );
        let p = rect.xy + rect.zw * corner;
        vec4(p / vp.viewport * 2.0 - vec2(1.0), 0.0, 1.0)
    }

    #[fragment]
    fn fs() -> vec4 { vp.color }
}

#[test]
fn push_constants_update_across_different_target_sizes() -> g1_gpu::Result<()> {
    let Some(device) = device() else {
        return Ok(());
    };
    let pipeline = device.create_raster_pipeline(
        &VIEWPORT_QUAD,
        "vs",
        "fs",
        RasterOptions {
            vertex_buffers: vec![VertexBuffer {
                stride: 16,
                step: g1_gpu::VertexStep::Instance,
                attributes: vec![VertexAttribute {
                    location: 0,
                    format: VertexFormat::Float32x4,
                    offset: 0,
                }],
            }],
            color_targets: vec![ColorTarget::new(Format::Rgba8Unorm)],
            ..Default::default()
        },
    )?;
    for (width, height, color, expected) in [
        (16u32, 16u32, [1.0, 0.0, 0.0, 1.0], [255, 0, 0, 255]),
        (64, 32, [0.0, 1.0, 0.0, 1.0], [0, 255, 0, 255]),
        (24, 24, [0.0, 0.0, 1.0, 1.0], [0, 0, 255, 255]),
    ] {
        let rect = [0.0f32, 0.0, width as f32, height as f32];
        let instances =
            device.create_buffer_with(BufferUsage::VERTEX, MemoryLocation::Upload, &rect)?;
        let image = device.create_texture(TextureOptions {
            width,
            height,
            format: Format::Rgba8Unorm,
            usage: TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
            ..Default::default()
        })?;
        let mut commands = device.begin_commands();
        commands.begin_render(clear_pass(&image, [0.0; 4]));
        commands.set_pipeline(&pipeline);
        commands.push_constants(&ViewportParams {
            viewport: [width as f32, height as f32],
            color,
            ..Default::default()
        });
        commands.vertex_buffer(0, &instances, 0);
        commands.draw(6, 1);
        commands.end_render();
        finish(&device, &commands);
        let out = pixels(&image);
        assert_eq!(out[0], expected, "{width}x{height} top-left");
        assert_eq!(
            out[(height as usize - 1) * width as usize + (width as usize - 1)],
            expected,
            "{width}x{height} bottom-right"
        );
    }
    Ok(())
}
