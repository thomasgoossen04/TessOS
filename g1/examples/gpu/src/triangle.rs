//! A window with a spinning triangle: vertex buffers, a raster pipeline and presentation.

use std::time::Instant;

use g1::gpu::{
    BufferUsage, ColorAttachment, ColorTarget, Device, Error, Event, Key, LoadOp, MemoryLocation,
    RasterOptions, RenderPass, SurfaceOptions, VertexAttribute, VertexBuffer, VertexFormat, Window,
    WindowOptions,
};

g1::gpu::shader! {
    static TRIANGLE;

    struct Params { angle: f32, aspect: f32 }
    struct Vertex { #[builtin(position)] pos: vec4, #[location(0)] color: vec3 }

    #[push] static params: Params;

    #[vertex]
    fn vs(#[location(0)] pos: vec2, #[location(1)] color: vec3) -> Vertex {
        let c = cos(params.angle);
        let s = sin(params.angle);
        let p = vec2(pos.x * c - pos.y * s, pos.x * s + pos.y * c);
        Vertex { pos: vec4(p.x / params.aspect, p.y, 0.0, 1.0), color: color }
    }

    #[fragment]
    fn fs(v: Vertex) -> vec4 { vec4(v.color, 1.0) }
}

pub(crate) fn run(frame_limit: Option<u64>) -> Result<(), Error> {
    let device = Device::open(crate::device_options())?;
    let mut window = Window::open(WindowOptions {
        title: "g1-gpu triangle".into(),
        ..Default::default()
    })?;
    let surface = device.create_surface(&window, SurfaceOptions::default())?;

    let vertices: [[f32; 5]; 3] = [
        [0.0, 0.7, 1.0, 0.2, 0.2],
        [-0.7, -0.5, 0.2, 1.0, 0.2],
        [0.7, -0.5, 0.2, 0.3, 1.0],
    ];
    let vertex_buffer =
        device.create_buffer_with(BufferUsage::VERTEX, MemoryLocation::Device, &vertices)?;
    let pipeline = device.create_raster_pipeline(
        &TRIANGLE,
        "vs",
        "fs",
        RasterOptions {
            vertex_buffers: vec![VertexBuffer {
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
            }],
            color_targets: vec![ColorTarget::new(surface.format()?)],
            ..Default::default()
        },
    )?;

    let start = Instant::now();
    let mut events = Vec::new();
    let mut frames = 0u64;
    'frames: loop {
        if frame_limit.is_some_and(|limit| frames >= limit) {
            break;
        }
        frames += 1;
        window.poll_events(&mut events)?;
        for event in events.drain(..) {
            match event {
                Event::CloseRequested
                | Event::KeyDown {
                    key: Key::Escape, ..
                } => break 'frames,
                Event::Resized { width, height } => surface.resize(width, height)?,
                _ => {}
            }
        }
        let (width, height) = window.size();
        let frame = surface.acquire()?;
        let mut commands = device.begin_commands();
        commands.begin_render(RenderPass {
            colors: vec![ColorAttachment {
                texture: frame.texture().clone(),
                load: LoadOp::Clear([0.02, 0.02, 0.05, 1.0]),
            }],
            depth: None,
        });
        commands.set_pipeline(&pipeline);
        commands.push_constants(&Params {
            angle: start.elapsed().as_secs_f32(),
            aspect: width as f32 / height.max(1) as f32,
        });
        commands.vertex_buffer(0, &vertex_buffer, 0);
        commands.draw(3, 1);
        commands.end_render();
        device.submit(&commands)?;
        frame.present()?;
    }
    device.wait_idle()
}
