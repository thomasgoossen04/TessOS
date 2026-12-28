//! A ray traced scene: a checkered floor and a spinning cube with shadows, drawn by a ray tracing
//! pipeline into a storage image that is blitted to the window.

use std::time::Instant;

use g1::gpu::{
    Bind, Blas, Buffer, BufferUsage, CommandList, Device, DeviceOptions, Error, Event, Format,
    Geometry, HitGroup, IndexType, Instance, Key, MemoryLocation, Pipeline, RayTracingOptions,
    SurfaceOptions, Texture, TextureOptions, TextureUsage, Tlas, VertexFormat, Window,
    WindowOptions,
};

g1::gpu::shader! {
    static SCENE;

    struct Frame { angle: f32, width: f32, height: f32 }
    struct Radiance { color: vec3 }
    struct Shadow { lit: u32 }

    #[accel(0)] static scene: Accel;
    #[storage_texture(1, rgba8)] static output: StorageTexture2D;
    #[storage(2, read)] static vertices: [vec4];
    #[storage(3, read)] static indices: [u32];
    #[push] static frame: Frame;
    #[payload(0)] static radiance: Radiance;
    #[payload(1)] static shadow: Shadow;
    #[incoming_payload(0)] static incoming: Radiance;
    #[incoming_payload(1)] static incoming_shadow: Shadow;
    #[hit_attribute] static barycentrics: vec2;

    fn rotate_y(v: vec3, angle: f32) -> vec3 {
        let c = cos(angle);
        let s = sin(angle);
        vec3(v.x * c + v.z * s, v.y, -v.x * s + v.z * c)
    }

    #[raygen]
    fn camera() {
        let id = launch_id();
        let size = launch_size();
        let uv = (vec2(id.x as f32 + 0.5, id.y as f32 + 0.5) / vec2(size.x as f32, size.y as f32)) * 2.0 - 1.0;
        let aspect = frame.width / frame.height;
        let origin = vec3(0.0, 2.5, -6.0);
        let direction = normalize(vec3(uv.x * aspect * 0.6, -uv.y * 0.6 - 0.25, 1.0));
        radiance = Radiance { color: vec3(0.0) };
        trace_ray(scene, 0, 0xff, 0, 0, 0, origin, 0.001, direction, 100.0, radiance);
        image_store(output, id.xy, vec4(radiance.color, 1.0));
    }

    #[miss]
    fn sky() {
        let up = normalize(world_ray_direction()).y;
        incoming.color = vec3(0.35, 0.55, 0.9) * (0.6 + 0.4 * up);
    }

    #[miss]
    fn unshadowed() { incoming_shadow.lit = 1; }

    #[closest_hit]
    fn surface() {
        let point = world_ray_origin() + world_ray_direction() * ray_t_max();
        let mut normal = vec3(0.0, 1.0, 0.0);
        let mut albedo = vec3(0.9);
        if instance_custom_index() == 0 {
            if ((floor(point.x) as i32 + floor(point.z) as i32) & 1) == 0 {
                albedo = vec3(0.9, 0.9, 0.9);
            } else {
                albedo = vec3(0.15, 0.15, 0.2);
            }
        } else {
            let base = primitive_id() * 3;
            let a = vertices[indices[base]].xyz;
            let b = vertices[indices[base + 1]].xyz;
            let c = vertices[indices[base + 2]].xyz;
            normal = rotate_y(normalize(cross(b - a, c - a)), frame.angle);
            albedo = vec3(0.9, 0.35, 0.2);
        }
        let light = normalize(vec3(-0.5, 1.0, -0.4));
        shadow = Shadow { lit: 0 };
        trace_ray(scene, 12, 0xff, 0, 0, 1, point + normal * 0.01, 0.001, light, 50.0, shadow);
        let diffuse = max(dot(normal, light), 0.0) * (shadow.lit as f32);
        incoming.color = albedo * (0.15 + 0.85 * diffuse);
    }
}

fn output_image(device: &Device, width: u32, height: u32) -> Result<Texture, Error> {
    device.create_texture(TextureOptions {
        width,
        height,
        format: Format::Rgba8Unorm,
        usage: TextureUsage::STORAGE | TextureUsage::COPY_SRC,
        ..Default::default()
    })
}

struct Scene {
    pipeline: Pipeline,
    tlas: Tlas,
    floor: Blas,
    cube: Blas,
    cube_vertices: Buffer,
    cube_indices: Buffer,
    _geometry: Vec<Buffer>,
}

fn triangles(vertices: &Buffer, count: u32, indices: &Buffer, index_count: u32) -> Geometry {
    Geometry::Triangles {
        vertices: vertices.clone(),
        vertex_offset: 0,
        vertex_count: count,
        vertex_stride: 16,
        vertex_format: VertexFormat::Float32x3,
        indices: Some((indices.clone(), IndexType::U32)),
        index_offset: 0,
        index_count,
        opaque: true,
    }
}

impl Scene {
    fn new(device: &Device) -> Result<Scene, Error> {
        let usage = BufferUsage::ACCELERATION_INPUT;
        let floor_vertices: [[f32; 4]; 4] = [
            [-20.0, 0.0, -20.0, 0.0],
            [20.0, 0.0, -20.0, 0.0],
            [20.0, 0.0, 20.0, 0.0],
            [-20.0, 0.0, 20.0, 0.0],
        ];
        let floor_indices: [u32; 6] = [0, 2, 1, 0, 3, 2];
        let cube_vertices: [[f32; 4]; 8] = [
            [-1.0, -1.0, -1.0, 0.0],
            [1.0, -1.0, -1.0, 0.0],
            [1.0, 1.0, -1.0, 0.0],
            [-1.0, 1.0, -1.0, 0.0],
            [-1.0, -1.0, 1.0, 0.0],
            [1.0, -1.0, 1.0, 0.0],
            [1.0, 1.0, 1.0, 0.0],
            [-1.0, 1.0, 1.0, 0.0],
        ];
        let cube_indices: [u32; 36] = [
            0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 3, 6, 2, 3, 7, 6, 0, 4, 7, 0, 7,
            3, 1, 2, 6, 1, 6, 5,
        ];
        let floor_vertex_buffer =
            device.create_buffer_with(usage, MemoryLocation::Device, &floor_vertices)?;
        let floor_index_buffer =
            device.create_buffer_with(usage, MemoryLocation::Device, &floor_indices)?;
        let cube_vertex_buffer =
            device.create_buffer_with(usage, MemoryLocation::Device, &cube_vertices)?;
        let cube_index_buffer =
            device.create_buffer_with(usage, MemoryLocation::Device, &cube_indices)?;
        let floor = device.create_blas(vec![triangles(
            &floor_vertex_buffer,
            4,
            &floor_index_buffer,
            6,
        )])?;
        let cube = device.create_blas(vec![triangles(
            &cube_vertex_buffer,
            8,
            &cube_index_buffer,
            36,
        )])?;
        let mut setup = device.begin_commands();
        setup.build_blas(&floor);
        setup.build_blas(&cube);
        device.submit(&setup)?.wait()?;
        let pipeline = device.create_ray_tracing_pipeline(
            &SCENE,
            "camera",
            RayTracingOptions {
                miss: vec!["sky", "unshadowed"],
                hit_groups: vec![HitGroup {
                    closest_hit: Some("surface"),
                    ..Default::default()
                }],
                max_recursion_depth: 2,
            },
        )?;
        Ok(Scene {
            pipeline,
            tlas: device.create_tlas(2)?,
            floor,
            cube,
            cube_vertices: cube_vertex_buffer.clone(),
            cube_indices: cube_index_buffer.clone(),
            _geometry: vec![floor_vertex_buffer, floor_index_buffer],
        })
    }

    /// Records one frame: rebuilds the TLAS with the cube turned by `angle`, then traces into `image`.
    fn record(&self, commands: &mut CommandList, image: &Texture, angle: f32) {
        let (sin, cos) = angle.sin_cos();
        let mut cube_instance = Instance::new(&self.cube);
        cube_instance.transform = [
            [cos, 0.0, sin, 0.0],
            [0.0, 1.0, 0.0, 1.0],
            [-sin, 0.0, cos, 0.0],
        ];
        cube_instance.custom_index = 1;
        commands.build_tlas(&self.tlas, vec![Instance::new(&self.floor), cube_instance]);
        commands.set_pipeline(&self.pipeline);
        commands.bind(&[
            Bind::accel(0, &self.tlas),
            Bind::storage_texture(1, image),
            Bind::buffer(2, &self.cube_vertices),
            Bind::buffer(3, &self.cube_indices),
        ]);
        commands.push_constants(&Frame {
            angle,
            width: image.width() as f32,
            height: image.height() as f32,
        });
        commands.trace_rays([image.width(), image.height(), 1]);
    }
}

pub(crate) fn run(frame_limit: Option<u64>) -> Result<(), Error> {
    let device = Device::open(DeviceOptions {
        present: true,
        ray_tracing: true,
        ..Default::default()
    })?;
    if !device.capabilities().ray_tracing_pipeline {
        return Err(Error::Unsupported {
            what: "ray tracing pipelines on this GPU",
        });
    }
    let mut window = Window::open(WindowOptions {
        title: "g1-gpu ray tracing".into(),
        size: (960, 540),
        ..Default::default()
    })?;
    let surface = device.create_surface(&window, SurfaceOptions::default())?;
    let scene = Scene::new(&device)?;

    let (mut width, mut height) = window.size();
    let mut image = output_image(&device, width, height)?;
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
        let frame = surface.acquire()?;
        let (frame_width, frame_height) = (frame.texture().width(), frame.texture().height());
        if (frame_width, frame_height) != (width, height) {
            (width, height) = (frame_width, frame_height);
            image = output_image(&device, width, height)?;
        }
        let mut commands = device.begin_commands();
        scene.record(&mut commands, &image, start.elapsed().as_secs_f32() * 0.7);
        commands.blit_texture(&image, frame.texture());
        device.submit(&commands)?;
        frame.present()?;
    }
    device.wait_idle()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_sky_floor_cube_and_shadows() {
        let Ok(device) = Device::open(DeviceOptions::default()) else {
            return;
        };
        if !device.capabilities().ray_tracing_pipeline {
            return;
        }
        let scene = Scene::new(&device).expect("the scene builds");
        let (width, height) = (96u32, 54u32);
        let image = output_image(&device, width, height).expect("the image exists");
        let mut commands = device.begin_commands();
        scene.record(&mut commands, &image, 0.4);
        device
            .submit(&commands)
            .and_then(|s| s.wait())
            .expect("the frame renders");
        let mut bytes = vec![0u8; (width * height * 4) as usize];
        image.read(0, &mut bytes).expect("the image reads back");
        let pixel = |x: u32, y: u32| {
            let i = ((y * width + x) * 4) as usize;
            [bytes[i], bytes[i + 1], bytes[i + 2]]
        };

        let sky = pixel(width / 2, 2);
        assert!(sky[2] > sky[0] && sky[2] > 100, "the sky is blue: {sky:?}");
        let cube = pixel(width / 2, height / 2);
        assert!(cube[0] > cube[2] + 30, "the cube is orange: {cube:?}");

        let mut greys = Vec::new();
        for y in (height / 2)..height {
            for x in 0..width {
                let [r, g, b] = pixel(x, y);
                if r == g && g.abs_diff(b) < 12 {
                    greys.push(r);
                }
            }
        }
        assert!(greys.iter().any(|r| *r > 160), "a lit white check exists");
        assert!(
            greys.iter().any(|r| (20..60).contains(r)),
            "a white check in the cube's shadow exists: {greys:?}"
        );
    }
}
