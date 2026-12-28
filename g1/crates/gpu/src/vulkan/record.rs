//! Turns recorded command lists into Vulkan command buffers and submits them. Before each command
//! the resources it uses go through `Barriers`, so the right pipeline barriers and image layout
//! transitions are in the stream. Descriptors are pushed (`VK_KHR_push_descriptor`) just before a
//! draw, dispatch or trace, from the bindings the shader declares.

use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::accel::{self, NativeAccel};
use super::pipelines::NativePipeline;
use super::resources::{NativeBuffer, NativeSampler, NativeTexture, copy_region};
use super::shared::{Garbage, Shared, check};
use super::sync::Barriers;
use super::vk::*;
use crate::backend::cast;
use crate::commands::{Bind, Command, CommandList, LoadOp, RenderPass};
use crate::error::{Result, invalid};
use crate::resource::{Pipeline, PipelineKind};
use crate::shader::{BindingKind, ShaderModule};
use crate::types::{IndexType, Rect, Viewport};

const TRANSFER: u64 = VK_PIPELINE_STAGE_2_ALL_TRANSFER_BIT;
const GRAPHICS_STAGES: u64 =
    VK_PIPELINE_STAGE_2_VERTEX_SHADER_BIT | VK_PIPELINE_STAGE_2_FRAGMENT_SHADER_BIT;

pub(crate) fn submit(shared: &Arc<Shared>, lists: &[&CommandList]) -> Result<u64> {
    let _guard = shared.queue_lock.lock();
    let mut buffers = Vec::new();
    let mut pools = Vec::new();
    let mut waits = Vec::new();
    let mut keep_alive: Vec<Box<dyn Any>> = Vec::new();
    let mut failure = None;
    for list in lists {
        match translate(shared, list, &mut waits, &mut keep_alive) {
            Ok((pool, cmd)) => {
                pools.push(pool);
                buffers.push(cmd);
            }
            Err(error) => {
                failure = Some(error);
                break;
            }
        }
    }
    let result = match failure {
        Some(error) => Err(error),
        None => shared.submit_locked(&buffers, &waits, &[]),
    };
    for (pool, cmd) in pools.into_iter().zip(buffers) {
        shared.retire(Garbage::Commands(pool, cmd));
    }
    drop(keep_alive);
    result
}

struct Recorder<'a> {
    shared: &'a Arc<Shared>,
    cmd: VkCommandBuffer,
    barriers: Barriers,
    pipeline: Option<Pipeline>,
    binds: Vec<Bind>,
    push: Vec<u8>,
    descriptors_dirty: bool,
    push_dirty: bool,
    waits: &'a mut Vec<VkSemaphore>,
    keep_alive: &'a mut Vec<Box<dyn Any>>,
}

fn translate(
    shared: &Arc<Shared>,
    list: &CommandList,
    waits: &mut Vec<VkSemaphore>,
    keep_alive: &mut Vec<Box<dyn Any>>,
) -> Result<(VkCommandPool, VkCommandBuffer)> {
    let (pool, cmd) = shared.begin_commands()?;
    let mut recorder = Recorder {
        shared,
        cmd,
        barriers: Barriers::default(),
        pipeline: None,
        binds: Vec::new(),
        push: Vec::new(),
        descriptors_dirty: false,
        push_dirty: false,
        waits,
        keep_alive,
    };
    let result = recorder
        .run(&list.commands)
        .and_then(|()| recorder.finish());
    if let Err(error) = result {
        shared.retire(Garbage::Commands(pool, cmd));
        return Err(error);
    }
    Ok((pool, cmd))
}

fn native_buffer(buffer: &crate::resource::Buffer) -> &NativeBuffer {
    cast::<NativeBuffer>(&*buffer.0.native)
}

fn native_texture(texture: &crate::resource::Texture) -> &NativeTexture {
    cast::<NativeTexture>(&*texture.0.native)
}

fn required_view(view: VkImageView) -> Result<VkImageView> {
    if view == 0 {
        return Err(invalid(
            "a texture used in shaders or as an attachment needs SAMPLED, STORAGE or RENDER_TARGET usage",
        ));
    }
    Ok(view)
}

fn native_pipeline(pipeline: &Pipeline) -> &NativePipeline {
    cast::<NativePipeline>(&*pipeline.0.native)
}

fn native_accel_of_tlas(tlas: &crate::resource::Tlas) -> &NativeAccel {
    cast::<NativeAccel>(&*tlas.0.native)
}

impl Recorder<'_> {
    fn dfns(&self) -> &DeviceFns {
        &self.shared.dfns
    }

    fn flush_barriers(&mut self) {
        self.barriers.flush(self.shared, self.cmd);
    }

    fn finish(&mut self) -> Result<()> {
        let mut memory = VkMemoryBarrier2::new();
        memory.src_stage_mask = VK_PIPELINE_STAGE_2_ALL_COMMANDS_BIT;
        memory.src_access_mask = VK_ACCESS_2_MEMORY_WRITE_BIT;
        memory.dst_stage_mask = VK_PIPELINE_STAGE_2_HOST_BIT;
        memory.dst_access_mask = VK_ACCESS_2_HOST_READ_BIT;
        let mut dependency = VkDependencyInfo::new();
        dependency.memory_barrier_count = 1;
        dependency.p_memory_barriers = &memory;
        // SAFETY: the command buffer is recording and `memory` outlives the calls.
        unsafe {
            self.dfns().cmd_pipeline_barrier2(self.cmd, &dependency);
            check(
                "vkEndCommandBuffer",
                self.dfns().end_command_buffer(self.cmd),
            )
        }
    }

    fn note_swapchain(&mut self, texture: &NativeTexture) {
        if let Some(swap) = &texture.swapchain
            && !swap.waited.swap(true, Ordering::AcqRel)
        {
            self.waits.push(swap.acquire);
        }
    }

    fn run(&mut self, commands: &[Command]) -> Result<()> {
        let mut index = 0;
        while index < commands.len() {
            match &commands[index] {
                Command::BeginRender(pass) => {
                    self.begin_render(pass, &commands[index + 1..])?;
                }
                Command::EndRender => {
                    // SAFETY: a render pass is active (checked at submit).
                    unsafe { self.dfns().cmd_end_rendering(self.cmd) };
                }
                Command::SetPipeline(pipeline) => {
                    let native = native_pipeline(pipeline);
                    // SAFETY: the pipeline is alive (the list holds it) and the buffer is recording.
                    unsafe {
                        self.dfns()
                            .cmd_bind_pipeline(self.cmd, native.bind_point, native.pipeline);
                    }
                    self.pipeline = Some(pipeline.clone());
                    self.descriptors_dirty = true;
                    self.push_dirty = true;
                }
                Command::Bind(binds) => {
                    for bind in binds {
                        match self
                            .binds
                            .iter_mut()
                            .find(|b| b.binding() == bind.binding())
                        {
                            Some(slot) => *slot = bind.clone(),
                            None => self.binds.push(bind.clone()),
                        }
                    }
                    self.descriptors_dirty = true;
                }
                Command::PushConstants(bytes) => {
                    self.push = bytes.clone();
                    self.push_dirty = true;
                }
                Command::SetViewport(viewport) => self.set_viewport(viewport),
                Command::SetScissor(rect) => self.set_scissor(rect),
                Command::VertexBuffer {
                    slot,
                    buffer,
                    offset,
                } => {
                    let native = native_buffer(buffer);
                    // SAFETY: the buffer is alive and the buffer is recording.
                    unsafe {
                        self.dfns().cmd_bind_vertex_buffers(
                            self.cmd,
                            *slot,
                            1,
                            &native.buffer,
                            offset,
                        );
                    }
                }
                Command::IndexBuffer {
                    buffer,
                    offset,
                    index_type,
                } => {
                    let native = native_buffer(buffer);
                    let vk_type = match index_type {
                        IndexType::U16 => VK_INDEX_TYPE_UINT16,
                        IndexType::U32 => VK_INDEX_TYPE_UINT32,
                    };
                    // SAFETY: the buffer is alive and the buffer is recording.
                    unsafe {
                        self.dfns().cmd_bind_index_buffer(
                            self.cmd,
                            native.buffer,
                            *offset,
                            vk_type,
                        );
                    }
                }
                Command::Draw {
                    vertices,
                    instances,
                    first_vertex,
                    first_instance,
                } => {
                    self.prepare_draw()?;
                    // SAFETY: a render pass and graphics pipeline are active.
                    unsafe {
                        self.dfns().cmd_draw(
                            self.cmd,
                            *vertices,
                            *instances,
                            *first_vertex,
                            *first_instance,
                        );
                    }
                }
                Command::DrawIndexed {
                    indices,
                    instances,
                    first_index,
                    vertex_offset,
                    first_instance,
                } => {
                    self.prepare_draw()?;
                    // SAFETY: a render pass, graphics pipeline and index buffer are active.
                    unsafe {
                        self.dfns().cmd_draw_indexed(
                            self.cmd,
                            *indices,
                            *instances,
                            *first_index,
                            *vertex_offset,
                            *first_instance,
                        );
                    }
                }
                Command::DrawIndirect {
                    buffer,
                    offset,
                    count,
                } => {
                    self.prepare_draw()?;
                    let native = native_buffer(buffer);
                    // SAFETY: the indirect buffer was synchronized at the start of the pass.
                    unsafe {
                        self.dfns()
                            .cmd_draw_indirect(self.cmd, native.buffer, *offset, *count, 16);
                    }
                }
                Command::Dispatch(groups) => {
                    self.prepare_compute_like(VK_PIPELINE_STAGE_2_COMPUTE_SHADER_BIT)?;
                    // SAFETY: a compute pipeline is bound.
                    unsafe {
                        self.dfns()
                            .cmd_dispatch(self.cmd, groups[0], groups[1], groups[2]);
                    }
                }
                Command::DispatchIndirect { buffer, offset } => {
                    let native = native_buffer(buffer);
                    self.barriers.buffer(
                        native,
                        VK_PIPELINE_STAGE_2_DRAW_INDIRECT_BIT,
                        VK_ACCESS_2_INDIRECT_COMMAND_READ_BIT,
                        false,
                    );
                    self.prepare_compute_like(VK_PIPELINE_STAGE_2_COMPUTE_SHADER_BIT)?;
                    // SAFETY: a compute pipeline is bound and the buffer was synchronized above.
                    unsafe {
                        self.dfns()
                            .cmd_dispatch_indirect(self.cmd, native.buffer, *offset);
                    }
                }
                Command::CopyBuffer {
                    src,
                    src_offset,
                    dst,
                    dst_offset,
                    size,
                } => {
                    let (src, dst) = (native_buffer(src), native_buffer(dst));
                    self.barriers
                        .buffer(src, TRANSFER, VK_ACCESS_2_TRANSFER_READ_BIT, false);
                    self.barriers
                        .buffer(dst, TRANSFER, VK_ACCESS_2_TRANSFER_WRITE_BIT, true);
                    self.flush_barriers();
                    let region = VkBufferCopy {
                        src_offset: *src_offset,
                        dst_offset: *dst_offset,
                        size: *size,
                    };
                    // SAFETY: both buffers are alive and the barriers above ordered the access.
                    unsafe {
                        self.dfns()
                            .cmd_copy_buffer(self.cmd, src.buffer, dst.buffer, 1, &region);
                    }
                }
                Command::CopyBufferToTexture {
                    buffer,
                    offset,
                    texture,
                    mip,
                } => {
                    let (buffer, texture) = (native_buffer(buffer), native_texture(texture));
                    self.note_swapchain(texture);
                    self.barriers
                        .buffer(buffer, TRANSFER, VK_ACCESS_2_TRANSFER_READ_BIT, false);
                    self.barriers.image(
                        texture,
                        VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                        TRANSFER,
                        VK_ACCESS_2_TRANSFER_WRITE_BIT,
                        true,
                    );
                    self.flush_barriers();
                    let mut region = copy_region(texture, *mip);
                    region.buffer_offset = *offset;
                    // SAFETY: the resources are alive and the barriers ordered the access.
                    unsafe {
                        self.dfns().cmd_copy_buffer_to_image(
                            self.cmd,
                            buffer.buffer,
                            texture.image,
                            VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                            1,
                            &region,
                        );
                    }
                }
                Command::CopyTextureToBuffer {
                    texture,
                    mip,
                    buffer,
                    offset,
                } => {
                    let (buffer, texture) = (native_buffer(buffer), native_texture(texture));
                    self.note_swapchain(texture);
                    self.barriers.image(
                        texture,
                        VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
                        TRANSFER,
                        VK_ACCESS_2_TRANSFER_READ_BIT,
                        false,
                    );
                    self.barriers
                        .buffer(buffer, TRANSFER, VK_ACCESS_2_TRANSFER_WRITE_BIT, true);
                    self.flush_barriers();
                    let mut region = copy_region(texture, *mip);
                    region.buffer_offset = *offset;
                    // SAFETY: the resources are alive and the barriers ordered the access.
                    unsafe {
                        self.dfns().cmd_copy_image_to_buffer(
                            self.cmd,
                            texture.image,
                            VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
                            buffer.buffer,
                            1,
                            &region,
                        );
                    }
                }
                Command::BlitTexture { src, dst } => self.blit(src, dst),
                Command::BuildBlas(blas) => {
                    let native = cast::<NativeAccel>(&*blas.0.native);
                    for geometry in &blas.0.geometries {
                        self.barrier_geometry(geometry);
                    }
                    self.barriers.buffer(
                        &native.backing,
                        VK_PIPELINE_STAGE_2_ACCELERATION_STRUCTURE_BUILD_BIT_KHR,
                        VK_ACCESS_2_ACCELERATION_STRUCTURE_WRITE_BIT_KHR,
                        true,
                    );
                    self.flush_barriers();
                    let build = accel::record_blas_build(
                        self.shared,
                        self.cmd,
                        native,
                        &blas.0.geometries,
                    )?;
                    self.keep_alive.push(Box::new(build.keep_alive));
                }
                Command::BuildTlas { tlas, instances } => {
                    let native = native_accel_of_tlas(tlas);
                    if instances.len() > tlas.max_instances() as usize {
                        return Err(invalid(format!(
                            "{} instances don't fit a TLAS made for {}",
                            instances.len(),
                            tlas.max_instances()
                        )));
                    }
                    for instance in instances {
                        let blas = cast::<NativeAccel>(&*instance.blas.0.native);
                        self.barriers.buffer(
                            &blas.backing,
                            VK_PIPELINE_STAGE_2_ACCELERATION_STRUCTURE_BUILD_BIT_KHR,
                            VK_ACCESS_2_ACCELERATION_STRUCTURE_READ_BIT_KHR,
                            false,
                        );
                    }
                    self.barriers.buffer(
                        &native.backing,
                        VK_PIPELINE_STAGE_2_ACCELERATION_STRUCTURE_BUILD_BIT_KHR,
                        VK_ACCESS_2_ACCELERATION_STRUCTURE_WRITE_BIT_KHR,
                        true,
                    );
                    self.flush_barriers();
                    let build = accel::record_tlas_build(self.shared, self.cmd, native, instances)?;
                    self.keep_alive.push(Box::new(build.keep_alive));
                }
                Command::TraceRays(size) => {
                    self.prepare_compute_like(VK_PIPELINE_STAGE_2_RAY_TRACING_SHADER_BIT_KHR)?;
                    let pipeline = self.current_pipeline()?;
                    let sbt = native_pipeline(&pipeline)
                        .sbt
                        .as_ref()
                        .ok_or_else(|| invalid("trace_rays needs a ray tracing pipeline"))?;
                    // SAFETY: the SBT regions are valid for the bound ray tracing pipeline.
                    unsafe {
                        self.dfns().cmd_trace_rays_khr(
                            self.cmd,
                            &sbt.raygen,
                            &sbt.miss,
                            &sbt.hit,
                            &sbt.callable,
                            size[0],
                            size[1],
                            size[2],
                        );
                    }
                }
            }
            index += 1;
        }
        Ok(())
    }

    fn current_pipeline(&self) -> Result<Pipeline> {
        self.pipeline
            .clone()
            .ok_or_else(|| invalid("no pipeline is set"))
    }

    fn barrier_geometry(&mut self, geometry: &crate::resource::Geometry) {
        use crate::resource::Geometry;
        let read = |this: &mut Self, buffer: &crate::resource::Buffer| {
            this.barriers.buffer(
                native_buffer(buffer),
                VK_PIPELINE_STAGE_2_ACCELERATION_STRUCTURE_BUILD_BIT_KHR,
                VK_ACCESS_2_SHADER_READ_BIT,
                false,
            );
        };
        match geometry {
            Geometry::Triangles {
                vertices, indices, ..
            } => {
                read(self, vertices);
                if let Some((indices, _)) = indices {
                    read(self, indices);
                }
            }
            Geometry::Aabbs { boxes, .. } => read(self, boxes),
        }
    }

    fn set_viewport(&mut self, viewport: &Viewport) {
        let vk = VkViewport {
            x: viewport.x,
            y: viewport.y,
            width: viewport.width,
            height: viewport.height,
            min_depth: viewport.min_depth,
            max_depth: viewport.max_depth,
        };
        // SAFETY: the buffer is recording.
        unsafe { self.dfns().cmd_set_viewport(self.cmd, 0, 1, &vk) };
    }

    fn set_scissor(&mut self, rect: &Rect) {
        let vk = VkRect2D {
            offset: VkOffset2D {
                x: rect.x,
                y: rect.y,
            },
            extent: VkExtent2D {
                width: rect.width,
                height: rect.height,
            },
        };
        // SAFETY: the buffer is recording.
        unsafe { self.dfns().cmd_set_scissor(self.cmd, 0, 1, &vk) };
    }

    fn blit(&mut self, src: &crate::resource::Texture, dst: &crate::resource::Texture) {
        let (src, dst) = (native_texture(src), native_texture(dst));
        self.note_swapchain(src);
        self.note_swapchain(dst);
        self.barriers.image(
            src,
            VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
            TRANSFER,
            VK_ACCESS_2_TRANSFER_READ_BIT,
            false,
        );
        self.barriers.image(
            dst,
            VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
            TRANSFER,
            VK_ACCESS_2_TRANSFER_WRITE_BIT,
            true,
        );
        self.flush_barriers();
        let layers = |texture: &NativeTexture| VkImageSubresourceLayers {
            aspect_mask: texture.aspect,
            mip_level: 0,
            base_array_layer: 0,
            layer_count: 1,
        };
        let corner = |texture: &NativeTexture| VkOffset3D {
            x: texture.options.width as i32,
            y: texture.options.height as i32,
            z: 1,
        };
        let region = VkImageBlit {
            src_subresource: layers(src),
            src_offsets: [VkOffset3D { x: 0, y: 0, z: 0 }, corner(src)],
            dst_subresource: layers(dst),
            dst_offsets: [VkOffset3D { x: 0, y: 0, z: 0 }, corner(dst)],
        };
        // SAFETY: both images are alive and in the transfer layouts the barriers set.
        unsafe {
            self.dfns().cmd_blit_image(
                self.cmd,
                src.image,
                VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
                dst.image,
                VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                1,
                &region,
                VK_FILTER_LINEAR,
            );
        }
    }

    /// Barriers for the bindings of the current shader at `stage`, then descriptors and push
    /// constants.
    fn prepare_compute_like(&mut self, stage: u64) -> Result<()> {
        let pipeline = self.current_pipeline()?;
        let native = native_pipeline(&pipeline);
        self.barrier_binds(native.shader, stage)?;
        self.flush_barriers();
        self.push_state(native)
    }

    fn prepare_draw(&mut self) -> Result<()> {
        let pipeline = self.current_pipeline()?;
        self.push_state(native_pipeline(&pipeline))
    }

    fn barrier_binds(&mut self, shader: &ShaderModule, stage: u64) -> Result<()> {
        let binds = self.binds.clone();
        for bind in &binds {
            self.barrier_bind(shader, bind, stage)?;
        }
        Ok(())
    }

    fn barrier_bind(&mut self, shader: &ShaderModule, bind: &Bind, stage: u64) -> Result<()> {
        let Some(info) = shader.bindings.iter().find(|b| b.binding == bind.binding()) else {
            return Ok(());
        };
        match (bind, info.kind) {
            (Bind::Buffer { buffer, .. }, BindingKind::StorageBuffer { read_only }) => {
                let access = if read_only {
                    VK_ACCESS_2_SHADER_STORAGE_READ_BIT
                } else {
                    VK_ACCESS_2_SHADER_STORAGE_READ_BIT | VK_ACCESS_2_SHADER_STORAGE_WRITE_BIT
                };
                self.barriers
                    .buffer(native_buffer(buffer), stage, access, !read_only);
            }
            (Bind::Buffer { buffer, .. }, BindingKind::UniformBuffer) => {
                self.barriers.buffer(
                    native_buffer(buffer),
                    stage,
                    VK_ACCESS_2_UNIFORM_READ_BIT,
                    false,
                );
            }
            (Bind::Texture { texture, .. }, BindingKind::SampledTexture) => {
                let texture = native_texture(texture);
                self.note_swapchain(texture);
                self.barriers.image(
                    texture,
                    VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
                    stage,
                    VK_ACCESS_2_SHADER_READ_BIT,
                    false,
                );
            }
            (Bind::StorageTexture { texture, .. }, BindingKind::StorageTexture) => {
                let texture = native_texture(texture);
                self.note_swapchain(texture);
                self.barriers.image(
                    texture,
                    VK_IMAGE_LAYOUT_GENERAL,
                    stage,
                    VK_ACCESS_2_SHADER_READ_BIT | VK_ACCESS_2_SHADER_WRITE_BIT,
                    true,
                );
            }
            (Bind::Accel { tlas, .. }, BindingKind::AccelerationStructure) => {
                self.barriers.buffer(
                    &native_accel_of_tlas(tlas).backing,
                    stage,
                    VK_ACCESS_2_ACCELERATION_STRUCTURE_READ_BIT_KHR,
                    false,
                );
            }
            (Bind::Sampler { .. }, BindingKind::Sampler) => {}
            _ => {
                return Err(invalid(format!(
                    "binding {} (`{}`) is bound to the wrong kind of resource",
                    info.binding, info.name
                )));
            }
        }
        Ok(())
    }

    fn push_state(&mut self, native: &NativePipeline) -> Result<()> {
        if self.descriptors_dirty && !native.shader.bindings.is_empty() {
            self.push_descriptors(native)?;
        }
        self.descriptors_dirty = false;
        if self.push_dirty && !self.push.is_empty() {
            if self.push.len() as u32 > native.shader.push_constant_size {
                return Err(invalid(format!(
                    "{} bytes of push constants, the shader declares {}",
                    self.push.len(),
                    native.shader.push_constant_size
                )));
            }
            // SAFETY: the range is within the pipeline layout's push constant range.
            unsafe {
                self.dfns().cmd_push_constants(
                    self.cmd,
                    native.layout,
                    VK_SHADER_STAGE_ALL,
                    0,
                    self.push.len() as u32,
                    self.push.as_ptr().cast(),
                );
            }
        }
        self.push_dirty = false;
        Ok(())
    }

    fn push_descriptors(&mut self, native: &NativePipeline) -> Result<()> {
        let bindings = native.shader.bindings;
        let mut buffer_infos: Vec<VkDescriptorBufferInfo> = Vec::with_capacity(bindings.len());
        let mut image_infos: Vec<VkDescriptorImageInfo> = Vec::with_capacity(bindings.len());
        let mut accel_handles: Vec<VkAccelerationStructureKHR> = Vec::with_capacity(bindings.len());
        let mut accel_writes: Vec<VkWriteDescriptorSetAccelerationStructureKHR> =
            Vec::with_capacity(bindings.len());
        let mut kinds = Vec::new();
        for info in bindings {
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
            match bind {
                Bind::Buffer {
                    buffer,
                    offset,
                    size,
                    ..
                } => {
                    let native = native_buffer(buffer);
                    buffer_infos.push(VkDescriptorBufferInfo {
                        buffer: native.buffer,
                        offset: *offset,
                        range: if *size == 0 { VK_WHOLE_SIZE } else { *size },
                    });
                    kinds.push((info, Slot::Buffer(buffer_infos.len() - 1)));
                }
                Bind::Texture { texture, .. } => {
                    image_infos.push(VkDescriptorImageInfo {
                        sampler: 0,
                        image_view: required_view(native_texture(texture).view)?,
                        image_layout: VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
                    });
                    kinds.push((info, Slot::Image(image_infos.len() - 1)));
                }
                Bind::StorageTexture { texture, .. } => {
                    image_infos.push(VkDescriptorImageInfo {
                        sampler: 0,
                        image_view: required_view(native_texture(texture).view_mip0)?,
                        image_layout: VK_IMAGE_LAYOUT_GENERAL,
                    });
                    kinds.push((info, Slot::Image(image_infos.len() - 1)));
                }
                Bind::Sampler { sampler, .. } => {
                    image_infos.push(VkDescriptorImageInfo {
                        sampler: cast::<NativeSampler>(&*sampler.0.native).sampler,
                        image_view: 0,
                        image_layout: VK_IMAGE_LAYOUT_UNDEFINED,
                    });
                    kinds.push((info, Slot::Image(image_infos.len() - 1)));
                }
                Bind::Accel { tlas, .. } => {
                    accel_handles.push(native_accel_of_tlas(tlas).handle);
                    let mut write = VkWriteDescriptorSetAccelerationStructureKHR::new();
                    write.acceleration_structure_count = 1;
                    write.p_acceleration_structures = &accel_handles[accel_handles.len() - 1];
                    accel_writes.push(write);
                    kinds.push((info, Slot::Accel(accel_writes.len() - 1)));
                }
            }
        }
        let writes: Vec<VkWriteDescriptorSet> = kinds
            .iter()
            .map(|(info, slot)| {
                let mut write = VkWriteDescriptorSet::new();
                write.dst_binding = info.binding;
                write.descriptor_count = 1;
                write.descriptor_type = super::pipelines::descriptor_type(info.kind);
                match slot {
                    Slot::Buffer(i) => write.p_buffer_info = &buffer_infos[*i],
                    Slot::Image(i) => write.p_image_info = &image_infos[*i],
                    Slot::Accel(i) => {
                        write.p_next = (&accel_writes[*i]
                            as *const VkWriteDescriptorSetAccelerationStructureKHR)
                            .cast();
                    }
                }
                write
            })
            .collect();
        // SAFETY: every pointer in `writes` refers to one of the vectors above, which are not
        // modified after the pointers were taken and outlive the call.
        unsafe {
            self.dfns().cmd_push_descriptor_set_khr(
                self.cmd,
                native.bind_point,
                native.layout,
                0,
                writes.len() as u32,
                writes.as_ptr(),
            );
        }
        Ok(())
    }

    fn begin_render(&mut self, pass: &RenderPass, rest: &[Command]) -> Result<()> {
        let first = pass
            .colors
            .first()
            .map(|c| &c.texture)
            .or(pass.depth.as_ref().map(|d| &d.texture))
            .ok_or_else(|| invalid("a render pass needs an attachment"))?;
        let (width, height) = (first.width(), first.height());
        for attachment in pass
            .colors
            .iter()
            .map(|c| &c.texture)
            .chain(pass.depth.iter().map(|d| &d.texture))
        {
            if attachment.width() != width || attachment.height() != height {
                return Err(invalid("all attachments of a pass have the same size"));
            }
        }
        let mut colors = Vec::new();
        for attachment in &pass.colors {
            let texture = native_texture(&attachment.texture);
            self.note_swapchain(texture);
            self.barriers.image(
                texture,
                VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL,
                VK_PIPELINE_STAGE_2_COLOR_ATTACHMENT_OUTPUT_BIT,
                VK_ACCESS_2_COLOR_ATTACHMENT_READ_BIT | VK_ACCESS_2_COLOR_ATTACHMENT_WRITE_BIT,
                true,
            );
            let mut info = VkRenderingAttachmentInfo::new();
            info.image_view = required_view(texture.view_mip0)?;
            info.image_layout = VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL;
            info.store_op = VK_ATTACHMENT_STORE_OP_STORE;
            match attachment.load {
                LoadOp::Clear(color) => {
                    info.load_op = VK_ATTACHMENT_LOAD_OP_CLEAR;
                    info.clear_value.color.float32 = color;
                }
                LoadOp::Load => info.load_op = VK_ATTACHMENT_LOAD_OP_LOAD,
            }
            colors.push(info);
        }
        let mut depth_info = None;
        if let Some(depth) = &pass.depth {
            let texture = native_texture(&depth.texture);
            self.barriers.image(
                texture,
                VK_IMAGE_LAYOUT_DEPTH_ATTACHMENT_OPTIMAL,
                VK_PIPELINE_STAGE_2_EARLY_FRAGMENT_TESTS_BIT
                    | VK_PIPELINE_STAGE_2_LATE_FRAGMENT_TESTS_BIT,
                VK_ACCESS_2_DEPTH_STENCIL_ATTACHMENT_READ_BIT
                    | VK_ACCESS_2_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT,
                true,
            );
            let mut info = VkRenderingAttachmentInfo::new();
            info.image_view = required_view(texture.view_mip0)?;
            info.image_layout = VK_IMAGE_LAYOUT_DEPTH_ATTACHMENT_OPTIMAL;
            info.store_op = VK_ATTACHMENT_STORE_OP_STORE;
            match depth.clear {
                Some(value) => {
                    info.load_op = VK_ATTACHMENT_LOAD_OP_CLEAR;
                    info.clear_value.depth_stencil.depth = value;
                }
                None => info.load_op = VK_ATTACHMENT_LOAD_OP_LOAD,
            }
            depth_info = Some(info);
        }
        self.barrier_pass_resources(rest)?;
        self.flush_barriers();

        let mut rendering = VkRenderingInfo::new();
        rendering.render_area = VkRect2D {
            offset: VkOffset2D { x: 0, y: 0 },
            extent: VkExtent2D { width, height },
        };
        rendering.layer_count = 1;
        rendering.color_attachment_count = colors.len() as u32;
        rendering.p_color_attachments = colors.as_ptr();
        if let Some(info) = &depth_info {
            rendering.p_depth_attachment = info;
        }
        // SAFETY: the attachment infos outlive the call and the images are in the layouts set above.
        unsafe { self.dfns().cmd_begin_rendering(self.cmd, &rendering) };
        self.set_viewport(&Viewport {
            x: 0.0,
            y: 0.0,
            width: width as f32,
            height: height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        });
        self.set_scissor(&Rect {
            x: 0,
            y: 0,
            width,
            height,
        });
        Ok(())
    }

    /// Barriers can't be placed inside a render pass, so everything the pass's draws read is
    /// synchronized before it begins.
    fn barrier_pass_resources(&mut self, rest: &[Command]) -> Result<()> {
        let mut pipeline = self.pipeline.clone();
        let mut binds = self.binds.clone();
        for command in rest {
            match command {
                Command::EndRender => break,
                Command::SetPipeline(p) => pipeline = Some(p.clone()),
                Command::Bind(new) => {
                    for bind in new {
                        match binds.iter_mut().find(|b| b.binding() == bind.binding()) {
                            Some(slot) => *slot = bind.clone(),
                            None => binds.push(bind.clone()),
                        }
                    }
                }
                Command::VertexBuffer { buffer, .. } => self.barriers.buffer(
                    native_buffer(buffer),
                    VK_PIPELINE_STAGE_2_VERTEX_INPUT_BIT,
                    VK_ACCESS_2_VERTEX_ATTRIBUTE_READ_BIT,
                    false,
                ),
                Command::IndexBuffer { buffer, .. } => self.barriers.buffer(
                    native_buffer(buffer),
                    VK_PIPELINE_STAGE_2_VERTEX_INPUT_BIT,
                    VK_ACCESS_2_INDEX_READ_BIT,
                    false,
                ),
                Command::DrawIndirect { buffer, .. } => self.barriers.buffer(
                    native_buffer(buffer),
                    VK_PIPELINE_STAGE_2_DRAW_INDIRECT_BIT,
                    VK_ACCESS_2_INDIRECT_COMMAND_READ_BIT,
                    false,
                ),
                _ => {}
            }
        }
        if let Some(pipeline) = pipeline
            && pipeline.kind() == PipelineKind::Raster
        {
            let shader = native_pipeline(&pipeline).shader;
            for bind in &binds {
                self.barrier_bind(shader, bind, GRAPHICS_STAGES)?;
            }
        }
        Ok(())
    }
}

enum Slot {
    Buffer(usize),
    Image(usize),
    Accel(usize),
}
