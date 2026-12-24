//! Runs recorded command lists. OpenGL orders its own work except for writes by shaders, so a full
//! memory barrier follows every dispatch and render pass.

use std::ffi::c_void;

use super::{Buffer, Current, Pipeline, Sampler, Texture, gl, is_buffer, texel_format};
use crate::backend::cast;
use crate::commands::{Bind, Command, CommandList, LoadOp, RenderPass};
use crate::error::{Error, Result, invalid};
use crate::resource;
use crate::shader::BindingKind;
use crate::sys::GlContext;
use crate::types::*;

fn buffer(buffer: &resource::Buffer) -> &Buffer {
    cast::<Buffer>(&*buffer.0.native)
}

fn texture(texture: &resource::Texture) -> &Texture {
    cast::<Texture>(&*texture.0.native)
}

fn pipeline(pipeline: &resource::Pipeline) -> &Pipeline {
    cast::<Pipeline>(&*pipeline.0.native)
}

fn merge(binds: &mut Vec<Bind>, new: &[Bind]) {
    for bind in new {
        match binds.iter_mut().find(|b| b.binding() == bind.binding()) {
            Some(slot) => *slot = bind.clone(),
            None => binds.push(bind.clone()),
        }
    }
}

/// What a draw or dispatch needs from the commands before it.
#[derive(Default)]
struct State<'a> {
    pipeline: Option<&'a Pipeline>,
    binds: Vec<Bind>,
    push: Vec<u8>,
    push_dirty: bool,
}

impl State<'_> {
    /// Every binding the shader declares is bound to a resource of its kind.
    fn check(&self) -> Result<()> {
        let shader = self
            .pipeline
            .ok_or_else(|| invalid("no pipeline is set"))?
            .shader;
        for info in shader.bindings {
            let bind = self
                .binds
                .iter()
                .find(|b| b.binding() == info.binding)
                .ok_or_else(|| {
                    invalid(format!(
                        "binding {} (`{}`) of the shader is not bound",
                        info.binding, info.name
                    ))
                })?;
            let fits = match bind {
                Bind::Buffer { .. } => is_buffer(info.kind),
                Bind::Texture { .. } => info.kind == BindingKind::SampledTexture,
                Bind::Sampler { .. } => info.kind == BindingKind::Sampler,
                Bind::StorageTexture { .. } => info.kind == BindingKind::StorageTexture,
                Bind::Accel { .. } => info.kind == BindingKind::AccelerationStructure,
            };
            if !fits {
                return Err(invalid(format!(
                    "binding {} (`{}`) is bound to the wrong kind of resource",
                    info.binding, info.name
                )));
            }
        }
        if self.push_dirty && self.push.len() as u32 > shader.push_constant_size {
            return Err(invalid(format!(
                "{} bytes of push constants, the shader declares {}",
                self.push.len(),
                shader.push_constant_size
            )));
        }
        Ok(())
    }
}

fn check_pass(pass: &RenderPass) -> Result<()> {
    let mut sizes = pass
        .colors
        .iter()
        .map(|c| &c.texture)
        .chain(pass.depth.iter().map(|d| &d.texture))
        .map(|t| (t.width(), t.height()));
    let first = sizes.next();
    if sizes.any(|size| Some(size) != first) {
        return Err(invalid("all attachments of a pass have the same size"));
    }
    Ok(())
}

/// Finds what would make `run` fail, without touching the GPU.
pub(super) fn check(list: &CommandList, shared: &super::Shared) -> Result<()> {
    let mut state = State::default();
    for command in &list.commands {
        match command {
            Command::BeginRender(pass) => check_pass(pass)?,
            Command::CopyBufferToTexture {
                buffer: b,
                texture: t,
                mip,
                offset,
            }
            | Command::CopyTextureToBuffer {
                buffer: b,
                texture: t,
                mip,
                offset,
            } => {
                let buffer = buffer(b);
                if !std::ptr::eq(&*buffer.shared, shared)
                    || !std::ptr::eq(&*texture(t).object.shared, shared)
                {
                    return Err(invalid("texture copy resources belong to another device"));
                }
                let desc = &t.0.options;
                if *mip >= desc.mip_levels
                    || *offset > buffer.size
                    || desc.mip_bytes(*mip) as u64 > buffer.size - *offset
                {
                    return Err(invalid("texture copy exceeds the mip or buffer range"));
                }
            }
            Command::SetPipeline(p) => {
                let next = pipeline(p);
                if !std::ptr::eq(&*next.shared, shared) {
                    return Err(invalid("pipeline belongs to another device"));
                }
                state.pipeline = Some(next);
                state.push_dirty = true;
            }
            Command::Bind(binds) => merge(&mut state.binds, binds),
            Command::PushConstants(bytes) => {
                state.push = bytes.clone();
                state.push_dirty = true;
            }
            Command::SetViewport(viewport) if viewport.height < 0.0 => {
                return Err(invalid("OpenGL viewports can't have a negative height"));
            }
            Command::DrawIndexed { vertex_offset, .. } if GlContext::WEB && *vertex_offset != 0 => {
                return Err(Error::Unsupported {
                    what: "a vertex offset in WebGL",
                });
            }
            Command::DrawIndirect {
                buffer: b,
                offset,
                count,
            } if *offset > buffer(b).size || u64::from(*count) * 16 > buffer(b).size - *offset => {
                return Err(invalid("indirect draw records exceed the buffer"));
            }
            Command::Draw { .. }
            | Command::DrawIndexed { .. }
            | Command::DrawIndirect { .. }
            | Command::Dispatch(_)
            | Command::DispatchIndirect { .. } => {
                state.check()?;
                state.push_dirty = false;
            }
            _ => {}
        }
    }
    Ok(())
}

fn topology(topology: Topology) -> u32 {
    match topology {
        Topology::TriangleList => gl::TRIANGLES,
        Topology::TriangleStrip => gl::TRIANGLE_STRIP,
        Topology::LineList => gl::LINES,
        Topology::LineStrip => gl::LINE_STRIP,
        Topology::PointList => gl::POINTS,
    }
}

fn compare(op: CompareOp) -> u32 {
    match op {
        CompareOp::Never => gl::NEVER,
        CompareOp::Less => gl::LESS,
        CompareOp::Equal => gl::EQUAL,
        CompareOp::LessEqual => gl::LEQUAL,
        CompareOp::Greater => gl::GREATER,
        CompareOp::NotEqual => gl::NOTEQUAL,
        CompareOp::GreaterEqual => gl::GEQUAL,
        CompareOp::Always => gl::ALWAYS,
    }
}

fn alpha_blend_factor(factor: BlendFactor) -> u32 {
    match factor {
        BlendFactor::SrcAlphaOver => gl::ONE,
        other => blend_factor(other),
    }
}

fn blend_factor(factor: BlendFactor) -> u32 {
    match factor {
        BlendFactor::Zero => gl::ZERO,
        BlendFactor::One => gl::ONE,
        BlendFactor::SrcAlpha | BlendFactor::SrcAlphaOver => gl::SRC_ALPHA,
        BlendFactor::OneMinusSrcAlpha => gl::ONE_MINUS_SRC_ALPHA,
        BlendFactor::DstAlpha => gl::DST_ALPHA,
        BlendFactor::OneMinusDstAlpha => gl::ONE_MINUS_DST_ALPHA,
    }
}

struct Recorder<'a, 'c> {
    gl: &'a Current<'c>,
    state: State<'a>,
    vertex_buffers: Vec<Option<(&'a Buffer, u64)>>,
    index_buffer: Option<(&'a Buffer, u64, IndexType)>,
    framebuffer: u32,
    push_buffers: Vec<u32>,
}

impl Drop for Recorder<'_, '_> {
    fn drop(&mut self) {
        if !self.push_buffers.is_empty() {
            // SAFETY: the context is current; OpenGL keeps each buffer's storage alive for draws
            // already issued and unbinds it from the context so the next submission binds fresh.
            unsafe {
                (self.gl.delete_buffers)(
                    self.push_buffers.len() as i32,
                    self.push_buffers.as_ptr(),
                );
            }
        }
    }
}

pub(super) fn run(gl: &Current<'_>, list: &CommandList) -> Result<()> {
    let mut recorder = Recorder {
        gl,
        state: State::default(),
        vertex_buffers: Vec::new(),
        index_buffer: None,
        framebuffer: 0,
        push_buffers: Vec::new(),
    };
    for command in &list.commands {
        recorder.command(command)?;
    }
    Ok(())
}

impl<'a> Recorder<'a, '_> {
    fn command(&mut self, command: &'a Command) -> Result<()> {
        let gl = self.gl;
        match command {
            Command::BeginRender(pass) => self.begin_render(pass),
            // SAFETY: the context is current and the framebuffer is the pass's own.
            Command::EndRender => unsafe {
                (gl.bind_framebuffer)(gl::FRAMEBUFFER, 0);
                (gl.delete_framebuffers)(1, &self.framebuffer);
                if let Some(compute) = gl.compute {
                    (compute.memory_barrier)(gl::ALL_BARRIER_BITS);
                }
            },
            Command::SetPipeline(p) => self.set_pipeline(pipeline(p)),
            Command::Bind(binds) => merge(&mut self.state.binds, binds),
            Command::PushConstants(bytes) => {
                self.state.push = bytes.clone();
                self.state.push_dirty = true;
            }
            // SAFETY: the context is current.
            Command::SetViewport(v) => unsafe {
                if let Some(compute) = gl.compute {
                    (compute.viewport_indexedf)(0, v.x, v.y, v.width, v.height);
                } else {
                    (gl.viewport)(v.x as i32, v.y as i32, v.width as i32, v.height as i32);
                }
                (gl.depth_range)(v.min_depth.into(), v.max_depth.into());
            },
            // SAFETY: as above.
            Command::SetScissor(rect) => unsafe {
                (gl.scissor)(rect.x, rect.y, rect.width as i32, rect.height as i32);
            },
            Command::VertexBuffer {
                slot,
                buffer: b,
                offset,
            } => {
                let slot = *slot as usize;
                if self.vertex_buffers.len() <= slot {
                    self.vertex_buffers.resize(slot + 1, None);
                }
                self.vertex_buffers[slot] = Some((buffer(b), *offset));
            }
            Command::IndexBuffer {
                buffer: b,
                offset,
                index_type,
            } => self.index_buffer = Some((buffer(b), *offset, *index_type)),
            Command::Draw {
                vertices,
                instances,
                first_vertex,
                first_instance,
            } => {
                self.draw(*vertices, *instances, *first_vertex, *first_instance)?;
            }
            Command::DrawIndexed {
                indices,
                instances,
                first_index,
                vertex_offset,
                first_instance,
            } => {
                let mode = self.prepare_draw(*first_instance)?;
                let (_, offset, index_type) = self
                    .index_buffer
                    .ok_or_else(|| invalid("an indexed draw needs an index buffer"))?;
                let kind = match index_type {
                    IndexType::U16 => gl::UNSIGNED_SHORT,
                    IndexType::U32 => gl::UNSIGNED_INT,
                };
                let start = offset + u64::from(*first_index) * u64::from(index_type.size());
                // SAFETY: as above, with the index buffer attached to the vertex array.
                unsafe {
                    if let Some(native) = gl.native {
                        (native.draw_elements_instanced_base_vertex_base_instance)(
                            mode,
                            *indices as i32,
                            kind,
                            start as usize as *const c_void,
                            *instances as i32,
                            *vertex_offset,
                            *first_instance,
                        );
                    } else {
                        (gl.draw_elements_instanced_base_vertex)(
                            mode,
                            *indices as i32,
                            kind,
                            start as usize as *const c_void,
                            *instances as i32,
                            *vertex_offset,
                        );
                    }
                }
            }
            Command::DrawIndirect {
                buffer: b,
                offset,
                count,
            } => {
                if let Some(native) = gl.native {
                    let mode = self.prepare_draw(0)?;
                    // SAFETY: the bound indirect buffer holds `count` records at `offset`.
                    unsafe {
                        (gl.bind_buffer)(gl::DRAW_INDIRECT_BUFFER, buffer(b).name);
                        (native.multi_draw_arrays_indirect)(
                            mode,
                            *offset as usize as *const c_void,
                            *count as i32,
                            16,
                        );
                    }
                } else {
                    for i in 0..*count {
                        let mut record = [0u32; 4];
                        // SAFETY: the destination holds one indirect record.
                        unsafe {
                            (gl.bind_buffer)(gl::COPY_READ_BUFFER, buffer(b).name);
                            (gl.get_buffer_sub_data)(
                                gl::COPY_READ_BUFFER,
                                (*offset + u64::from(i) * 16) as isize,
                                16,
                                record.as_mut_ptr().cast(),
                            );
                        }
                        gl.check("read indirect draw")?;
                        self.draw(record[0], record[1], record[2], record[3])?;
                    }
                }
            }
            Command::Dispatch(groups) => {
                self.apply_bindings()?;
                let compute = gl.compute.expect("compute pipeline");
                // SAFETY: a compute program is in use.
                unsafe {
                    (compute.dispatch_compute)(groups[0], groups[1], groups[2]);
                    (compute.memory_barrier)(gl::ALL_BARRIER_BITS);
                }
            }
            Command::DispatchIndirect { buffer: b, offset } => {
                self.apply_bindings()?;
                let compute = gl.compute.expect("compute pipeline");
                // SAFETY: a compute program is in use and the buffer holds the group counts.
                unsafe {
                    (gl.bind_buffer)(gl::DISPATCH_INDIRECT_BUFFER, buffer(b).name);
                    (compute.dispatch_compute_indirect)(*offset as isize);
                    (compute.memory_barrier)(gl::ALL_BARRIER_BITS);
                }
            }
            Command::CopyBuffer {
                src,
                src_offset,
                dst,
                dst_offset,
                size,
            } => {
                // SAFETY: both buffers are alive; OpenGL rejects ranges outside them.
                unsafe {
                    (gl.bind_buffer)(gl::COPY_READ_BUFFER, buffer(src).name);
                    (gl.bind_buffer)(gl::COPY_WRITE_BUFFER, buffer(dst).name);
                    (gl.copy_buffer_sub_data)(
                        gl::COPY_READ_BUFFER,
                        gl::COPY_WRITE_BUFFER,
                        *src_offset as isize,
                        *dst_offset as isize,
                        *size as isize,
                    );
                }
                gl.check("glCopyBufferSubData")?;
            }
            Command::CopyBufferToTexture {
                buffer: b,
                offset,
                texture: t,
                mip,
            } => {
                let texture = texture(t);
                let (_, format, kind) = texel_format(texture.format);
                let (width, height) = texture.mip_size(*mip);
                // SAFETY: the pixels come from the bound unpack buffer at `offset`.
                unsafe {
                    (gl.bind_buffer)(gl::PIXEL_UNPACK_BUFFER, buffer(b).name);
                    (gl.bind_texture)(gl::TEXTURE_2D, texture.object.name);
                    (gl.tex_sub_image_2d)(
                        gl::TEXTURE_2D,
                        *mip as i32,
                        0,
                        0,
                        width,
                        height,
                        format,
                        kind,
                        *offset as usize as *const c_void,
                    );
                    (gl.bind_buffer)(gl::PIXEL_UNPACK_BUFFER, 0);
                }
                gl.check("glTexSubImage2D")?;
            }
            Command::CopyTextureToBuffer {
                texture: t,
                mip,
                buffer: b,
                offset,
            } => {
                let (texture, buffer) = (texture(t), buffer(b));
                let (_, format, kind) = texel_format(texture.format);
                // SAFETY: the pixels go to the bound pack buffer at `offset`.
                unsafe {
                    (gl.bind_buffer)(gl::PIXEL_PACK_BUFFER, buffer.name);
                    (gl.bind_texture)(gl::TEXTURE_2D, texture.object.name);
                    (gl.get_tex_image)(
                        gl::TEXTURE_2D,
                        *mip as i32,
                        format,
                        kind,
                        *offset as usize as *mut c_void,
                    );
                    (gl.bind_buffer)(gl::PIXEL_PACK_BUFFER, 0);
                }
                gl.check("glGetTexImage")?;
            }
            Command::BlitTexture { src, dst } => self.blit(texture(src), texture(dst)),
            Command::BuildBlas(_) | Command::BuildTlas { .. } | Command::TraceRays(_) => {
                return Err(invalid("OpenGL has no ray tracing"));
            }
        }
        Ok(())
    }

    fn blit(&self, src: &Texture, dst: &Texture) {
        let gl = self.gl;
        let depth = src.format.is_depth();
        let (attachment, mask) = if depth {
            (gl::DEPTH_ATTACHMENT, gl::DEPTH_BUFFER_BIT)
        } else {
            (gl::COLOR_ATTACHMENT0, gl::COLOR_BUFFER_BIT)
        };
        let filter = if depth || src.format == Format::R32Uint {
            gl::NEAREST
        } else {
            gl::LINEAR
        };
        let mut framebuffers = [0; 2];
        // SAFETY: the context is current; the framebuffers are created and deleted here.
        unsafe {
            (gl.gen_framebuffers)(2, framebuffers.as_mut_ptr());
            for (framebuffer, texture) in framebuffers.iter().zip([src, dst]) {
                (gl.bind_framebuffer)(gl::FRAMEBUFFER, *framebuffer);
                (gl.framebuffer_texture)(gl::FRAMEBUFFER, attachment, texture.object.name, 0);
                if attachment == gl::DEPTH_ATTACHMENT {
                    (gl.read_buffer)(gl::NONE);
                    (gl.draw_buffers)(1, &gl::NONE);
                }
            }
            (gl.disable)(gl::SCISSOR_TEST);
            (gl.bind_framebuffer)(gl::READ_FRAMEBUFFER, framebuffers[0]);
            (gl.bind_framebuffer)(gl::DRAW_FRAMEBUFFER, framebuffers[1]);
            (gl.blit_framebuffer)(
                0,
                0,
                src.width as i32,
                src.height as i32,
                0,
                0,
                dst.width as i32,
                dst.height as i32,
                mask,
                filter,
            );
            (gl.delete_framebuffers)(2, framebuffers.as_ptr());
        }
    }

    fn begin_render(&mut self, pass: &RenderPass) {
        let gl = self.gl;
        let size = pass
            .colors
            .first()
            .map(|c| &c.texture)
            .or(pass.depth.as_ref().map(|d| &d.texture))
            .map_or((0, 0), |t| (t.width() as i32, t.height() as i32));
        // SAFETY: the context is current, the framebuffer is the one just created, and every
        // array is as long as the count passed with it.
        unsafe {
            (gl.gen_framebuffers)(1, &mut self.framebuffer);
            (gl.bind_framebuffer)(gl::FRAMEBUFFER, self.framebuffer);
            let mut draw_buffers = Vec::new();
            for (index, color) in pass.colors.iter().enumerate() {
                let attachment = gl::COLOR_ATTACHMENT0 + index as u32;
                let name = texture(&color.texture).object.name;
                (gl.framebuffer_texture)(gl::FRAMEBUFFER, attachment, name, 0);
                draw_buffers.push(attachment);
            }
            if draw_buffers.is_empty() {
                draw_buffers.push(gl::NONE);
                (gl.read_buffer)(gl::NONE);
            }
            (gl.draw_buffers)(draw_buffers.len() as i32, draw_buffers.as_ptr());
            if let Some(depth) = &pass.depth {
                let name = texture(&depth.texture).object.name;
                (gl.framebuffer_texture)(gl::FRAMEBUFFER, gl::DEPTH_ATTACHMENT, name, 0);
            }
            (gl.depth_mask)(1);
            // virgl places the next viewport by the height of the previous framebuffer unless a
            // clear under another viewport comes first. The empty scissor makes it write nothing.
            (gl.viewport)(0, 0, 0, 0);
            (gl.enable)(gl::SCISSOR_TEST);
            (gl.scissor)(0, 0, 0, 0);
            match pass.colors.first().map(|c| c.texture.format()) {
                Some(Format::R32Uint) => (gl.clear_bufferuiv)(gl::COLOR, 0, [0; 4].as_ptr()),
                Some(_) => (gl.clear_bufferfv)(gl::COLOR, 0, [0.0; 4].as_ptr()),
                None => (gl.clear_bufferfv)(gl::DEPTH, 0, &0.0),
            }
            // Clears obey the scissor test and the depth mask.
            (gl.disable)(gl::SCISSOR_TEST);
            for (index, color) in pass.colors.iter().enumerate() {
                let LoadOp::Clear(value) = color.load else {
                    continue;
                };
                if color.texture.format() == Format::R32Uint {
                    let bits = value.map(f32::to_bits);
                    (gl.clear_bufferuiv)(gl::COLOR, index as i32, bits.as_ptr());
                } else {
                    (gl.clear_bufferfv)(gl::COLOR, index as i32, value.as_ptr());
                }
            }
            if let Some(value) = pass.depth.as_ref().and_then(|d| d.clear) {
                (gl.clear_bufferfv)(gl::DEPTH, 0, &value);
            }
            (gl.viewport)(0, 0, size.0, size.1);
            (gl.depth_range)(0.0, 1.0);
            (gl.enable)(gl::SCISSOR_TEST);
            (gl.scissor)(0, 0, size.0, size.1);
        }
    }

    fn set_pipeline(&mut self, next: &'a Pipeline) {
        let gl = self.gl;
        self.state.pipeline = Some(next);
        self.state.push_dirty = true;
        // SAFETY: the context is current and the pipeline's objects are alive.
        unsafe {
            (gl.use_program)(next.program);
            let Some(raster) = &next.raster else {
                return;
            };
            let options = &raster.options;
            (gl.bind_vertex_array)(raster.vertex_array);
            // Window coordinates grow upwards in OpenGL, which mirrors the winding.
            (gl.front_face)(match options.front_face {
                FrontFace::CounterClockwise => gl::CW,
                FrontFace::Clockwise => gl::CCW,
            });
            match options.cull_mode {
                CullMode::None => (gl.disable)(gl::CULL_FACE),
                mode => {
                    (gl.enable)(gl::CULL_FACE);
                    (gl.cull_face)(if mode == CullMode::Front {
                        gl::FRONT
                    } else {
                        gl::BACK
                    });
                }
            }
            match &options.depth {
                Some(depth) => {
                    (gl.enable)(gl::DEPTH_TEST);
                    (gl.depth_mask)(u8::from(depth.write));
                    (gl.depth_func)(compare(depth.compare));
                }
                None => (gl.disable)(gl::DEPTH_TEST),
            }
            for (index, target) in options.color_targets.iter().enumerate() {
                let index = index as u32;
                match target.blend {
                    Some(blend) => {
                        let (src, dst) = (blend_factor(blend.src), blend_factor(blend.dst));
                        let alpha = (alpha_blend_factor(blend.src), alpha_blend_factor(blend.dst));
                        (gl.enablei)(gl::BLEND, index);
                        if let Some(compute) = gl.compute {
                            (compute.blend_func_separatei)(index, src, dst, alpha.0, alpha.1);
                        } else {
                            (gl.blend_func_separate)(src, dst, alpha.0, alpha.1);
                        }
                    }
                    None => (gl.disablei)(gl::BLEND, index),
                }
            }
        }
    }

    /// Attaches the vertex and index buffers and returns the primitive type.
    fn draw(
        &mut self,
        vertices: u32,
        instances: u32,
        first_vertex: u32,
        first_instance: u32,
    ) -> Result<()> {
        let mode = self.prepare_draw(first_instance)?;
        let gl = self.gl;
        // SAFETY: a program, vertex array and framebuffer are set.
        unsafe {
            if let Some(native) = gl.native {
                (native.draw_arrays_instanced_base_instance)(
                    mode,
                    first_vertex as i32,
                    vertices as i32,
                    instances as i32,
                    first_instance,
                );
            } else {
                (gl.draw_arrays_instanced)(
                    mode,
                    first_vertex as i32,
                    vertices as i32,
                    instances as i32,
                );
            }
        }
        Ok(())
    }

    fn prepare_draw(&mut self, first_instance: u32) -> Result<u32> {
        self.apply_bindings()?;
        let gl = self.gl;
        let raster = self
            .state
            .pipeline
            .and_then(|p| p.raster.as_ref())
            .ok_or_else(|| invalid("draws need a raster pipeline"))?;
        if raster.base_instance >= 0 {
            // SAFETY: the location belongs to the current program.
            unsafe {
                (gl.uniform_1ui)(raster.base_instance, first_instance);
            }
        }
        for (slot, layout) in raster.options.vertex_buffers.iter().enumerate() {
            let (buffer, offset) = self
                .vertex_buffers
                .get(slot)
                .copied()
                .flatten()
                .ok_or_else(|| invalid(format!("vertex buffer {slot} is not set")))?;
            // SAFETY: the vertex array is the pipeline's and the buffer is alive.
            unsafe {
                (gl.bind_buffer)(gl::ARRAY_BUFFER, buffer.name);
                let instance = layout.step == VertexStep::Instance;
                let stride = layout.stride as i32;
                let base = if instance && gl.native.is_none() {
                    u64::from(first_instance) * u64::from(layout.stride)
                } else {
                    0
                };
                for attr in &layout.attributes {
                    let location = attr.location;
                    let (size, kind, normalized, integer) = super::attribute_format(attr.format);
                    let pointer = offset
                        .wrapping_add(base)
                        .wrapping_add(u64::from(attr.offset))
                        as usize as *const c_void;
                    (gl.enable_vertex_attrib_array)(location);
                    (gl.vertex_attrib_divisor)(location, u32::from(instance));
                    if integer {
                        (gl.vertex_attrib_i_pointer)(location, size, kind, stride, pointer);
                    } else {
                        (gl.vertex_attrib_pointer)(
                            location,
                            size,
                            kind,
                            u8::from(normalized),
                            stride,
                            pointer,
                        );
                    }
                }
            }
        }
        if let Some((buffer, ..)) = self.index_buffer {
            // SAFETY: as above.
            unsafe { (gl.bind_buffer)(gl::ELEMENT_ARRAY_BUFFER, buffer.name) };
        }
        Ok(topology(raster.options.topology))
    }

    /// Binds the resources and push constants of the current shader.
    fn apply_bindings(&mut self) -> Result<()> {
        let gl = self.gl;
        let pipeline = self
            .state
            .pipeline
            .ok_or_else(|| invalid("no pipeline is set"))?;
        let shader = pipeline.shader;
        let binds = &self.state.binds;
        let target = if gl.compute.is_some() {
            gl::SHADER_STORAGE_BUFFER
        } else {
            gl::UNIFORM_BUFFER
        };
        let bound = |binding: u32| binds.iter().find(|b| b.binding() == binding);
        // The slots are the ones the GLSL emitter gave: dense, in binding order.
        let (mut buffers, mut images) = (0, 0);
        for info in shader.bindings {
            if is_buffer(info.kind) {
                if let Some(Bind::Buffer {
                    buffer: b,
                    offset,
                    size,
                    ..
                }) = bound(info.binding)
                {
                    let buffer = buffer(b);
                    let size = if *size == 0 {
                        buffer.size.saturating_sub(*offset)
                    } else {
                        *size
                    };
                    let size = if gl.compute.is_none() {
                        size.checked_next_multiple_of(16)
                            .ok_or_else(|| invalid("uniform buffer range is too large"))?
                    } else {
                        size
                    };
                    // SAFETY: the buffer is alive; OpenGL rejects ranges outside it.
                    unsafe {
                        (gl.bind_buffer_range)(
                            target,
                            buffers,
                            buffer.name,
                            *offset as isize,
                            size as isize,
                        );
                    }
                }
                buffers += 1;
            } else if info.kind == BindingKind::StorageTexture {
                if let Some(Bind::StorageTexture { texture: t, .. }) = bound(info.binding) {
                    let texture = texture(t);
                    let (format, ..) = texel_format(texture.format);
                    // SAFETY: the texture is alive.
                    unsafe {
                        (gl.compute.expect("storage pipeline").bind_image_texture)(
                            images,
                            texture.object.name,
                            0,
                            0,
                            0,
                            gl::READ_WRITE,
                            format,
                        );
                    }
                }
                images += 1;
            }
        }
        for (unit, pair) in shader.texture_units.iter().enumerate() {
            let unit = unit as u32;
            if let Some(Bind::Texture { texture: t, .. }) = bound(pair.texture) {
                // SAFETY: the texture is alive.
                unsafe {
                    (gl.active_texture)(gl::TEXTURE0 + unit);
                    (gl.bind_texture)(gl::TEXTURE_2D, texture(t).object.name)
                };
            }
            let sampler = match pair.sampler.and_then(bound) {
                Some(Bind::Sampler { sampler, .. }) => cast::<Sampler>(&*sampler.0.native).name,
                _ => 0,
            };
            // SAFETY: the sampler is alive, or 0 for none.
            unsafe { (gl.bind_sampler)(unit, sampler) };
        }
        if shader.push_constant_size > 0 && self.state.push_dirty {
            let mut data = self.state.push.clone();
            data.resize(shader.push_constant_size as usize, 0);
            if gl.compute.is_none() {
                data.resize(data.len().next_multiple_of(16), 0);
            }
            let mut name = 0;
            // SAFETY: the context is current; each push gets a fresh buffer so earlier draws keep
            // their values and drivers that cache bindings by buffer name see the updated block.
            unsafe {
                (gl.gen_buffers)(1, &mut name);
                (gl.bind_buffer)(target, name);
                (gl.buffer_data)(
                    target,
                    data.len() as isize,
                    data.as_ptr().cast(),
                    gl::STREAM_DRAW,
                );
                (gl.bind_buffer_range)(target, buffers, name, 0, data.len() as isize);
            }
            self.push_buffers.push(name);
        }
        self.state.push_dirty = false;
        gl.check("resource binding")
    }
}
