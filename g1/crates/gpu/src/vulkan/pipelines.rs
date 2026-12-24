//! Compute, graphics and ray tracing pipelines. The pipeline layout comes from the shader's own
//! reflection: one push-descriptor set for its bindings and one push constant range, so users
//! never describe layouts. Ray tracing pipelines also build their shader binding table.

use std::ffi::CString;
use std::sync::Arc;

use super::resources::NativeBuffer;
use super::shared::{Garbage, Shared, check};
use super::vk::*;
use crate::error::{Result, invalid};
use crate::resource::{PipelineDesc, RasterOptions, RayTracingOptions};
use crate::shader::{BindingKind, ShaderModule, Stage};
use crate::types::*;

pub(crate) struct Sbt {
    pub _buffer: NativeBuffer,
    pub raygen: VkStridedDeviceAddressRegionKHR,
    pub miss: VkStridedDeviceAddressRegionKHR,
    pub hit: VkStridedDeviceAddressRegionKHR,
    pub callable: VkStridedDeviceAddressRegionKHR,
}

pub(crate) struct NativePipeline {
    shared: Arc<Shared>,
    pub pipeline: VkPipeline,
    pub layout: VkPipelineLayout,
    set_layout: VkDescriptorSetLayout,
    pub bind_point: u32,
    pub shader: &'static ShaderModule,
    pub sbt: Option<Sbt>,
}

impl Drop for NativePipeline {
    fn drop(&mut self) {
        self.shared.retire(Garbage::Pipeline {
            pipeline: self.pipeline,
            layout: self.layout,
            set_layout: self.set_layout,
        });
    }
}

pub(crate) fn descriptor_type(kind: BindingKind) -> u32 {
    match kind {
        BindingKind::StorageBuffer { .. } => VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,
        BindingKind::UniformBuffer => VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER,
        BindingKind::SampledTexture => VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE,
        BindingKind::Sampler => VK_DESCRIPTOR_TYPE_SAMPLER,
        BindingKind::StorageTexture => VK_DESCRIPTOR_TYPE_STORAGE_IMAGE,
        BindingKind::AccelerationStructure => VK_DESCRIPTOR_TYPE_ACCELERATION_STRUCTURE_KHR,
    }
}

fn stage_flag(stage: Stage) -> u32 {
    match stage {
        Stage::Vertex => VK_SHADER_STAGE_VERTEX_BIT,
        Stage::Fragment => VK_SHADER_STAGE_FRAGMENT_BIT,
        Stage::Compute => VK_SHADER_STAGE_COMPUTE_BIT,
        Stage::RayGeneration => VK_SHADER_STAGE_RAYGEN_BIT_KHR,
        Stage::Miss => VK_SHADER_STAGE_MISS_BIT_KHR,
        Stage::ClosestHit => VK_SHADER_STAGE_CLOSEST_HIT_BIT_KHR,
        Stage::AnyHit => VK_SHADER_STAGE_ANY_HIT_BIT_KHR,
        Stage::Intersection => VK_SHADER_STAGE_INTERSECTION_BIT_KHR,
    }
}

struct Layouts {
    set_layout: VkDescriptorSetLayout,
    layout: VkPipelineLayout,
}

fn create_layouts(shared: &Shared, shader: &ShaderModule) -> Result<Layouts> {
    let bindings: Vec<VkDescriptorSetLayoutBinding> = shader
        .bindings
        .iter()
        .map(|b| VkDescriptorSetLayoutBinding {
            binding: b.binding,
            descriptor_type: descriptor_type(b.kind),
            descriptor_count: 1,
            stage_flags: VK_SHADER_STAGE_ALL,
            p_immutable_samplers: std::ptr::null(),
        })
        .collect();
    let mut set_info = VkDescriptorSetLayoutCreateInfo::new();
    set_info.flags = VK_DESCRIPTOR_SET_LAYOUT_CREATE_PUSH_DESCRIPTOR_BIT_KHR;
    set_info.binding_count = bindings.len() as u32;
    set_info.p_bindings = bindings.as_ptr();
    let mut set_layout = 0;
    // SAFETY: `set_info` and `bindings` outlive the call.
    let code = unsafe {
        shared.dfns.create_descriptor_set_layout(
            shared.device,
            &set_info,
            std::ptr::null(),
            &mut set_layout,
        )
    };
    check("vkCreateDescriptorSetLayout", code)?;
    let range = VkPushConstantRange {
        stage_flags: VK_SHADER_STAGE_ALL,
        offset: 0,
        size: shader.push_constant_size,
    };
    let mut info = VkPipelineLayoutCreateInfo::new();
    info.set_layout_count = 1;
    info.p_set_layouts = &set_layout;
    if shader.push_constant_size > 0 {
        info.push_constant_range_count = 1;
        info.p_push_constant_ranges = &range;
    }
    let mut layout = 0;
    // SAFETY: `info`, the set layout and the range outlive the call.
    let code = unsafe {
        shared
            .dfns
            .create_pipeline_layout(shared.device, &info, std::ptr::null(), &mut layout)
    };
    if let Err(error) = check("vkCreatePipelineLayout", code) {
        shared.retire(Garbage::Pipeline {
            pipeline: 0,
            layout: 0,
            set_layout,
        });
        return Err(error);
    }
    Ok(Layouts { set_layout, layout })
}

fn create_module(shared: &Shared, shader: &ShaderModule) -> Result<VkShaderModule> {
    let words = shader.words();
    let mut info = VkShaderModuleCreateInfo::new();
    info.code_size = words.len() * 4;
    info.p_code = words.as_ptr();
    let mut module = 0;
    // SAFETY: `words` outlives the call.
    let code = unsafe {
        shared
            .dfns
            .create_shader_module(shared.device, &info, std::ptr::null(), &mut module)
    };
    check("vkCreateShaderModule", code)?;
    Ok(module)
}

fn stage_info(
    stage: Stage,
    module: VkShaderModule,
    name: &std::ffi::CStr,
) -> VkPipelineShaderStageCreateInfo {
    let mut info = VkPipelineShaderStageCreateInfo::new();
    info.stage = stage_flag(stage);
    info.module = module;
    info.p_name = name.as_ptr();
    info
}

pub(crate) fn create_pipeline(shared: &Arc<Shared>, desc: &PipelineDesc) -> Result<NativePipeline> {
    let shader = match desc {
        PipelineDesc::Compute { shader, .. }
        | PipelineDesc::Raster { shader, .. }
        | PipelineDesc::RayTracing { shader, .. } => *shader,
    };
    if shader.push_constant_size > shared.caps.max_push_constant_size {
        return Err(invalid(format!(
            "the shader needs {} bytes of push constants, the device allows {}",
            shader.push_constant_size, shared.caps.max_push_constant_size
        )));
    }
    let layouts = create_layouts(shared, shader)?;
    let module = match create_module(shared, shader) {
        Ok(module) => module,
        Err(error) => {
            shared.retire(Garbage::Pipeline {
                pipeline: 0,
                layout: layouts.layout,
                set_layout: layouts.set_layout,
            });
            return Err(error);
        }
    };
    let result = match desc {
        PipelineDesc::Compute { entry, .. } => create_compute(shared, &layouts, module, entry),
        PipelineDesc::Raster {
            vertex,
            fragment,
            options,
            ..
        } => create_graphics(
            shared,
            &layouts,
            module,
            vertex,
            fragment.as_deref(),
            options,
        ),
        PipelineDesc::RayTracing {
            raygen, options, ..
        } => create_ray_tracing(shared, &layouts, module, shader, raygen, options),
    };
    // SAFETY: the module is only needed while the pipeline is created.
    unsafe {
        shared
            .dfns
            .destroy_shader_module(shared.device, module, std::ptr::null());
    }
    match result {
        Ok((pipeline, bind_point, sbt)) => Ok(NativePipeline {
            shared: shared.clone(),
            pipeline,
            layout: layouts.layout,
            set_layout: layouts.set_layout,
            bind_point,
            shader,
            sbt,
        }),
        Err(error) => {
            shared.retire(Garbage::Pipeline {
                pipeline: 0,
                layout: layouts.layout,
                set_layout: layouts.set_layout,
            });
            Err(error)
        }
    }
}

type Created = (VkPipeline, u32, Option<Sbt>);

fn create_compute(
    shared: &Shared,
    layouts: &Layouts,
    module: VkShaderModule,
    entry: &str,
) -> Result<Created> {
    let name = CString::new(entry).map_err(|_| invalid("entry point names have no NUL"))?;
    let mut info = VkComputePipelineCreateInfo::new();
    info.stage = stage_info(Stage::Compute, module, &name);
    info.layout = layouts.layout;
    let mut pipeline = 0;
    // SAFETY: `info` and the entry name outlive the call.
    let code = unsafe {
        shared.dfns.create_compute_pipelines(
            shared.device,
            0,
            1,
            &info,
            std::ptr::null(),
            &mut pipeline,
        )
    };
    check("vkCreateComputePipelines", code)?;
    Ok((pipeline, VK_PIPELINE_BIND_POINT_COMPUTE, None))
}

fn vertex_format(format: VertexFormat) -> u32 {
    match format {
        VertexFormat::Float32 => VK_FORMAT_R32_SFLOAT,
        VertexFormat::Float32x2 => VK_FORMAT_R32G32_SFLOAT,
        VertexFormat::Float32x3 => VK_FORMAT_R32G32B32_SFLOAT,
        VertexFormat::Float32x4 => VK_FORMAT_R32G32B32A32_SFLOAT,
        VertexFormat::Uint32 => VK_FORMAT_R32_UINT,
        VertexFormat::Sint32 => VK_FORMAT_R32_SINT,
        VertexFormat::Unorm8x4 => VK_FORMAT_R8G8B8A8_UNORM,
    }
}

fn alpha_blend_factor(factor: BlendFactor) -> u32 {
    match factor {
        BlendFactor::SrcAlphaOver => VK_BLEND_FACTOR_ONE,
        other => blend_factor(other),
    }
}

fn blend_factor(factor: BlendFactor) -> u32 {
    match factor {
        BlendFactor::Zero => VK_BLEND_FACTOR_ZERO,
        BlendFactor::One => VK_BLEND_FACTOR_ONE,
        BlendFactor::SrcAlpha | BlendFactor::SrcAlphaOver => VK_BLEND_FACTOR_SRC_ALPHA,
        BlendFactor::OneMinusSrcAlpha => VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA,
        BlendFactor::DstAlpha => VK_BLEND_FACTOR_DST_ALPHA,
        BlendFactor::OneMinusDstAlpha => VK_BLEND_FACTOR_ONE_MINUS_DST_ALPHA,
    }
}

pub(crate) fn compare_op(op: CompareOp) -> u32 {
    match op {
        CompareOp::Never => VK_COMPARE_OP_NEVER,
        CompareOp::Less => VK_COMPARE_OP_LESS,
        CompareOp::Equal => VK_COMPARE_OP_EQUAL,
        CompareOp::LessEqual => VK_COMPARE_OP_LESS_OR_EQUAL,
        CompareOp::Greater => VK_COMPARE_OP_GREATER,
        CompareOp::NotEqual => VK_COMPARE_OP_NOT_EQUAL,
        CompareOp::GreaterEqual => VK_COMPARE_OP_GREATER_OR_EQUAL,
        CompareOp::Always => VK_COMPARE_OP_ALWAYS,
    }
}

fn create_graphics(
    shared: &Shared,
    layouts: &Layouts,
    module: VkShaderModule,
    vertex: &str,
    fragment: Option<&str>,
    options: &RasterOptions,
) -> Result<Created> {
    let vertex_name = CString::new(vertex).map_err(|_| invalid("entry point names have no NUL"))?;
    let fragment_name = fragment
        .map(CString::new)
        .transpose()
        .map_err(|_| invalid("entry point names have no NUL"))?;
    let mut stages = vec![stage_info(Stage::Vertex, module, &vertex_name)];
    if let Some(name) = &fragment_name {
        stages.push(stage_info(Stage::Fragment, module, name));
    }

    let mut bindings = Vec::new();
    let mut attributes = Vec::new();
    for (slot, buffer) in options.vertex_buffers.iter().enumerate() {
        bindings.push(VkVertexInputBindingDescription {
            binding: slot as u32,
            stride: buffer.stride,
            input_rate: match buffer.step {
                VertexStep::Vertex => VK_VERTEX_INPUT_RATE_VERTEX,
                VertexStep::Instance => VK_VERTEX_INPUT_RATE_INSTANCE,
            },
        });
        for attribute in &buffer.attributes {
            attributes.push(VkVertexInputAttributeDescription {
                location: attribute.location,
                binding: slot as u32,
                format: vertex_format(attribute.format),
                offset: attribute.offset,
            });
        }
    }
    let mut vertex_input = VkPipelineVertexInputStateCreateInfo::new();
    vertex_input.vertex_binding_description_count = bindings.len() as u32;
    vertex_input.p_vertex_binding_descriptions = bindings.as_ptr();
    vertex_input.vertex_attribute_description_count = attributes.len() as u32;
    vertex_input.p_vertex_attribute_descriptions = attributes.as_ptr();

    let mut assembly = VkPipelineInputAssemblyStateCreateInfo::new();
    assembly.topology = match options.topology {
        Topology::TriangleList => VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST,
        Topology::TriangleStrip => VK_PRIMITIVE_TOPOLOGY_TRIANGLE_STRIP,
        Topology::LineList => VK_PRIMITIVE_TOPOLOGY_LINE_LIST,
        Topology::LineStrip => VK_PRIMITIVE_TOPOLOGY_LINE_STRIP,
        Topology::PointList => VK_PRIMITIVE_TOPOLOGY_POINT_LIST,
    };

    let mut viewport = VkPipelineViewportStateCreateInfo::new();
    viewport.viewport_count = 1;
    viewport.scissor_count = 1;

    let mut raster = VkPipelineRasterizationStateCreateInfo::new();
    raster.polygon_mode = VK_POLYGON_MODE_FILL;
    raster.cull_mode = match options.cull_mode {
        CullMode::None => VK_CULL_MODE_NONE,
        CullMode::Front => VK_CULL_MODE_FRONT_BIT,
        CullMode::Back => VK_CULL_MODE_BACK_BIT,
    };
    raster.front_face = match options.front_face {
        FrontFace::CounterClockwise => VK_FRONT_FACE_COUNTER_CLOCKWISE,
        FrontFace::Clockwise => VK_FRONT_FACE_CLOCKWISE,
    };
    raster.line_width = 1.0;

    let mut multisample = VkPipelineMultisampleStateCreateInfo::new();
    multisample.rasterization_samples = VK_SAMPLE_COUNT_1_BIT;

    let mut depth_stencil = VkPipelineDepthStencilStateCreateInfo::new();
    if let Some(depth) = &options.depth {
        depth_stencil.depth_test_enable = 1;
        depth_stencil.depth_write_enable = u32::from(depth.write);
        depth_stencil.depth_compare_op = compare_op(depth.compare);
    }

    let write_all = VK_COLOR_COMPONENT_R_BIT
        | VK_COLOR_COMPONENT_G_BIT
        | VK_COLOR_COMPONENT_B_BIT
        | VK_COLOR_COMPONENT_A_BIT;
    let attachments: Vec<VkPipelineColorBlendAttachmentState> = options
        .color_targets
        .iter()
        .map(|target| {
            let mut state = VkPipelineColorBlendAttachmentState::zeroed();
            state.color_write_mask = write_all;
            if let Some(blend) = target.blend {
                state.blend_enable = 1;
                state.src_color_blend_factor = blend_factor(blend.src);
                state.dst_color_blend_factor = blend_factor(blend.dst);
                state.color_blend_op = VK_BLEND_OP_ADD;
                state.src_alpha_blend_factor = alpha_blend_factor(blend.src);
                state.dst_alpha_blend_factor = alpha_blend_factor(blend.dst);
                state.alpha_blend_op = VK_BLEND_OP_ADD;
            }
            state
        })
        .collect();
    let mut blend = VkPipelineColorBlendStateCreateInfo::new();
    blend.attachment_count = attachments.len() as u32;
    blend.p_attachments = attachments.as_ptr();

    let dynamic_states = [VK_DYNAMIC_STATE_VIEWPORT, VK_DYNAMIC_STATE_SCISSOR];
    let mut dynamic = VkPipelineDynamicStateCreateInfo::new();
    dynamic.dynamic_state_count = dynamic_states.len() as u32;
    dynamic.p_dynamic_states = dynamic_states.as_ptr();

    let color_formats: Vec<u32> = options
        .color_targets
        .iter()
        .map(|t| super::resources::vk_format(t.format))
        .collect();
    let mut rendering = VkPipelineRenderingCreateInfo::new();
    rendering.color_attachment_count = color_formats.len() as u32;
    rendering.p_color_attachment_formats = color_formats.as_ptr();
    if let Some(depth) = &options.depth {
        rendering.depth_attachment_format = super::resources::vk_format(depth.format);
    }

    let mut info = VkGraphicsPipelineCreateInfo::new();
    info.p_next = (&rendering as *const VkPipelineRenderingCreateInfo).cast();
    info.stage_count = stages.len() as u32;
    info.p_stages = stages.as_ptr();
    info.p_vertex_input_state = &vertex_input;
    info.p_input_assembly_state = &assembly;
    info.p_viewport_state = &viewport;
    info.p_rasterization_state = &raster;
    info.p_multisample_state = &multisample;
    info.p_depth_stencil_state = &depth_stencil;
    info.p_color_blend_state = &blend;
    info.p_dynamic_state = &dynamic;
    info.layout = layouts.layout;
    let mut pipeline = 0;
    // SAFETY: every state struct and array referenced by `info` is a local alive for the call.
    let code = unsafe {
        shared.dfns.create_graphics_pipelines(
            shared.device,
            0,
            1,
            &info,
            std::ptr::null(),
            &mut pipeline,
        )
    };
    check("vkCreateGraphicsPipelines", code)?;
    Ok((pipeline, VK_PIPELINE_BIND_POINT_GRAPHICS, None))
}

fn align_up(value: u64, align: u64) -> u64 {
    value.div_ceil(align) * align
}

fn create_ray_tracing(
    shared: &Arc<Shared>,
    layouts: &Layouts,
    module: VkShaderModule,
    shader: &'static ShaderModule,
    raygen: &str,
    options: &RayTracingOptions,
) -> Result<Created> {
    let mut names: Vec<CString> = Vec::new();
    let mut stage_kinds: Vec<Stage> = Vec::new();
    let mut add = |name: &str| -> Result<u32> {
        let entry = shader
            .entry(name)
            .ok_or_else(|| invalid(format!("no entry point `{name}`")))?;
        names.push(CString::new(name).map_err(|_| invalid("entry point names have no NUL"))?);
        stage_kinds.push(entry.stage);
        Ok(names.len() as u32 - 1)
    };
    let mut groups = Vec::new();
    let general = |index: u32| {
        let mut group = VkRayTracingShaderGroupCreateInfoKHR::new();
        group.type_ = VK_RAY_TRACING_SHADER_GROUP_TYPE_GENERAL_KHR;
        group.general_shader = index;
        group.closest_hit_shader = VK_SHADER_UNUSED_KHR;
        group.any_hit_shader = VK_SHADER_UNUSED_KHR;
        group.intersection_shader = VK_SHADER_UNUSED_KHR;
        group
    };
    groups.push(general(add(raygen)?));
    for miss in &options.miss {
        groups.push(general(add(miss)?));
    }
    for hit in &options.hit_groups {
        let mut group = VkRayTracingShaderGroupCreateInfoKHR::new();
        group.general_shader = VK_SHADER_UNUSED_KHR;
        group.closest_hit_shader = VK_SHADER_UNUSED_KHR;
        group.any_hit_shader = VK_SHADER_UNUSED_KHR;
        group.intersection_shader = VK_SHADER_UNUSED_KHR;
        group.type_ = if hit.intersection.is_some() {
            VK_RAY_TRACING_SHADER_GROUP_TYPE_PROCEDURAL_HIT_GROUP_KHR
        } else {
            VK_RAY_TRACING_SHADER_GROUP_TYPE_TRIANGLES_HIT_GROUP_KHR
        };
        if let Some(name) = hit.closest_hit {
            group.closest_hit_shader = add(name)?;
        }
        if let Some(name) = hit.any_hit {
            group.any_hit_shader = add(name)?;
        }
        if let Some(name) = hit.intersection {
            group.intersection_shader = add(name)?;
        }
        groups.push(group);
    }
    let stages: Vec<VkPipelineShaderStageCreateInfo> = names
        .iter()
        .zip(&stage_kinds)
        .map(|(name, stage)| stage_info(*stage, module, name))
        .collect();
    let mut info = VkRayTracingPipelineCreateInfoKHR::new();
    info.stage_count = stages.len() as u32;
    info.p_stages = stages.as_ptr();
    info.group_count = groups.len() as u32;
    info.p_groups = groups.as_ptr();
    info.max_pipeline_ray_recursion_depth = options
        .max_recursion_depth
        .min(shared.rt.max_recursion_depth);
    info.layout = layouts.layout;
    let mut pipeline = 0;
    // SAFETY: `info` and everything it points to are locals alive for the call.
    let code = unsafe {
        shared.dfns.create_ray_tracing_pipelines_khr(
            shared.device,
            0,
            0,
            1,
            &info,
            std::ptr::null(),
            &mut pipeline,
        )
    };
    check("vkCreateRayTracingPipelinesKHR", code)?;

    let sbt = build_sbt(shared, pipeline, groups.len() as u32, options);
    match sbt {
        Ok(sbt) => Ok((pipeline, VK_PIPELINE_BIND_POINT_RAY_TRACING_KHR, Some(sbt))),
        Err(error) => {
            shared.retire(Garbage::Pipeline {
                pipeline,
                layout: 0,
                set_layout: 0,
            });
            Err(error)
        }
    }
}

fn build_sbt(
    shared: &Arc<Shared>,
    pipeline: VkPipeline,
    group_count: u32,
    options: &RayTracingOptions,
) -> Result<Sbt> {
    let rt = shared.rt;
    let handle = u64::from(rt.handle_size);
    let stride = align_up(handle, u64::from(rt.handle_alignment));
    let base = u64::from(rt.base_alignment);
    let miss_count = options.miss.len() as u64;
    let hit_count = options.hit_groups.len() as u64;
    let raygen_size = align_up(stride, base);
    let miss_size = align_up(stride * miss_count.max(1), base);
    let hit_size = align_up(stride * hit_count.max(1), base);
    let total = raygen_size + miss_size + hit_size;

    let mut handles = vec![0u8; group_count as usize * rt.handle_size as usize];
    // SAFETY: `handles` has room for `group_count` handles.
    let code = unsafe {
        shared.dfns.get_ray_tracing_shader_group_handles_khr(
            shared.device,
            pipeline,
            0,
            group_count,
            handles.len(),
            handles.as_mut_ptr().cast(),
        )
    };
    check("vkGetRayTracingShaderGroupHandlesKHR", code)?;

    let buffer = NativeBuffer::new(
        shared,
        total,
        VK_BUFFER_USAGE_SHADER_BINDING_TABLE_BIT_KHR,
        MemoryLocation::Upload,
    )?;
    let handle_at = |group: u64| {
        let start = (group * handle) as usize;
        &handles[start..start + handle as usize]
    };
    buffer.write_mapped(0, handle_at(0));
    for i in 0..miss_count {
        buffer.write_mapped(raygen_size + i * stride, handle_at(1 + i));
    }
    for i in 0..hit_count {
        buffer.write_mapped(
            raygen_size + miss_size + i * stride,
            handle_at(1 + miss_count + i),
        );
    }
    let region =
        |offset: u64, size: u64, stride: u64, used: bool| VkStridedDeviceAddressRegionKHR {
            device_address: if used { buffer.address + offset } else { 0 },
            stride,
            size: if used { size } else { 0 },
        };
    Ok(Sbt {
        raygen: region(0, raygen_size, raygen_size, true),
        miss: region(raygen_size, miss_size, stride, miss_count > 0),
        hit: region(raygen_size + miss_size, hit_size, stride, hit_count > 0),
        callable: region(0, 0, 0, false),
        _buffer: buffer,
    })
}
