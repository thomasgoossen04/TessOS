//! Vulkan declarations used by the backend: structs and constants copied from the Vulkan
//! registry (`vk.xml`) with their exact layout, and the function pointer tables. Enums and flags are
//! plain integers; handles are `u64` (or a raw pointer when dispatchable).

#![allow(non_camel_case_types, dead_code, clippy::too_many_arguments)]

use std::ffi::{c_char, c_ulong, c_void};

pub(crate) type VkAllocationCallbacks = c_void;
pub(crate) type VkDebugUtilsMessengerEXT = u64;
pub(crate) type VkInstance = *mut c_void;
pub(crate) type VkPhysicalDevice = *mut c_void;
pub(crate) type VkDevice = *mut c_void;
pub(crate) type VkQueue = *mut c_void;
pub(crate) type VkCommandBuffer = *mut c_void;
pub(crate) type VkBuffer = u64;
pub(crate) type VkImage = u64;
pub(crate) type VkImageView = u64;
pub(crate) type VkSampler = u64;
pub(crate) type VkDeviceMemory = u64;
pub(crate) type VkShaderModule = u64;
pub(crate) type VkDescriptorSetLayout = u64;
pub(crate) type VkPipelineLayout = u64;
pub(crate) type VkPipeline = u64;
pub(crate) type VkCommandPool = u64;
pub(crate) type VkSemaphore = u64;
pub(crate) type VkFence = u64;
pub(crate) type VkSwapchainKHR = u64;
pub(crate) type VkSurfaceKHR = u64;
pub(crate) type VkAccelerationStructureKHR = u64;
pub(crate) type VkPipelineCache = u64;
pub(crate) type VkDeferredOperationKHR = u64;
pub(crate) type VkResult = i32;
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkApplicationInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub p_application_name: *const c_char,
    pub application_version: u32,
    pub p_engine_name: *const c_char,
    pub engine_version: u32,
    pub api_version: u32,
}
impl VkApplicationInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 0;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkInstanceCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub p_application_info: *const VkApplicationInfo,
    pub enabled_layer_count: u32,
    pub pp_enabled_layer_names: *const *const c_char,
    pub enabled_extension_count: u32,
    pub pp_enabled_extension_names: *const *const c_char,
}
impl VkInstanceCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkExtensionProperties {
    pub extension_name: [c_char; 256],
    pub spec_version: u32,
}
impl VkExtensionProperties {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkLayerProperties {
    pub layer_name: [c_char; 256],
    pub spec_version: u32,
    pub implementation_version: u32,
    pub description: [c_char; 256],
}
impl VkLayerProperties {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPhysicalDeviceLimits {
    pub max_image_dimension1_d: u32,
    pub max_image_dimension2_d: u32,
    pub max_image_dimension3_d: u32,
    pub max_image_dimension_cube: u32,
    pub max_image_array_layers: u32,
    pub max_texel_buffer_elements: u32,
    pub max_uniform_buffer_range: u32,
    pub max_storage_buffer_range: u32,
    pub max_push_constants_size: u32,
    pub max_memory_allocation_count: u32,
    pub max_sampler_allocation_count: u32,
    pub buffer_image_granularity: u64,
    pub sparse_address_space_size: u64,
    pub max_bound_descriptor_sets: u32,
    pub max_per_stage_descriptor_samplers: u32,
    pub max_per_stage_descriptor_uniform_buffers: u32,
    pub max_per_stage_descriptor_storage_buffers: u32,
    pub max_per_stage_descriptor_sampled_images: u32,
    pub max_per_stage_descriptor_storage_images: u32,
    pub max_per_stage_descriptor_input_attachments: u32,
    pub max_per_stage_resources: u32,
    pub max_descriptor_set_samplers: u32,
    pub max_descriptor_set_uniform_buffers: u32,
    pub max_descriptor_set_uniform_buffers_dynamic: u32,
    pub max_descriptor_set_storage_buffers: u32,
    pub max_descriptor_set_storage_buffers_dynamic: u32,
    pub max_descriptor_set_sampled_images: u32,
    pub max_descriptor_set_storage_images: u32,
    pub max_descriptor_set_input_attachments: u32,
    pub max_vertex_input_attributes: u32,
    pub max_vertex_input_bindings: u32,
    pub max_vertex_input_attribute_offset: u32,
    pub max_vertex_input_binding_stride: u32,
    pub max_vertex_output_components: u32,
    pub max_tessellation_generation_level: u32,
    pub max_tessellation_patch_size: u32,
    pub max_tessellation_control_per_vertex_input_components: u32,
    pub max_tessellation_control_per_vertex_output_components: u32,
    pub max_tessellation_control_per_patch_output_components: u32,
    pub max_tessellation_control_total_output_components: u32,
    pub max_tessellation_evaluation_input_components: u32,
    pub max_tessellation_evaluation_output_components: u32,
    pub max_geometry_shader_invocations: u32,
    pub max_geometry_input_components: u32,
    pub max_geometry_output_components: u32,
    pub max_geometry_output_vertices: u32,
    pub max_geometry_total_output_components: u32,
    pub max_fragment_input_components: u32,
    pub max_fragment_output_attachments: u32,
    pub max_fragment_dual_src_attachments: u32,
    pub max_fragment_combined_output_resources: u32,
    pub max_compute_shared_memory_size: u32,
    pub max_compute_work_group_count: [u32; 3],
    pub max_compute_work_group_invocations: u32,
    pub max_compute_work_group_size: [u32; 3],
    pub sub_pixel_precision_bits: u32,
    pub sub_texel_precision_bits: u32,
    pub mipmap_precision_bits: u32,
    pub max_draw_indexed_index_value: u32,
    pub max_draw_indirect_count: u32,
    pub max_sampler_lod_bias: f32,
    pub max_sampler_anisotropy: f32,
    pub max_viewports: u32,
    pub max_viewport_dimensions: [u32; 2],
    pub viewport_bounds_range: [f32; 2],
    pub viewport_sub_pixel_bits: u32,
    pub min_memory_map_alignment: usize,
    pub min_texel_buffer_offset_alignment: u64,
    pub min_uniform_buffer_offset_alignment: u64,
    pub min_storage_buffer_offset_alignment: u64,
    pub min_texel_offset: i32,
    pub max_texel_offset: u32,
    pub min_texel_gather_offset: i32,
    pub max_texel_gather_offset: u32,
    pub min_interpolation_offset: f32,
    pub max_interpolation_offset: f32,
    pub sub_pixel_interpolation_offset_bits: u32,
    pub max_framebuffer_width: u32,
    pub max_framebuffer_height: u32,
    pub max_framebuffer_layers: u32,
    pub framebuffer_color_sample_counts: u32,
    pub framebuffer_depth_sample_counts: u32,
    pub framebuffer_stencil_sample_counts: u32,
    pub framebuffer_no_attachments_sample_counts: u32,
    pub max_color_attachments: u32,
    pub sampled_image_color_sample_counts: u32,
    pub sampled_image_integer_sample_counts: u32,
    pub sampled_image_depth_sample_counts: u32,
    pub sampled_image_stencil_sample_counts: u32,
    pub storage_image_sample_counts: u32,
    pub max_sample_mask_words: u32,
    pub timestamp_compute_and_graphics: u32,
    pub timestamp_period: f32,
    pub max_clip_distances: u32,
    pub max_cull_distances: u32,
    pub max_combined_clip_and_cull_distances: u32,
    pub discrete_queue_priorities: u32,
    pub point_size_range: [f32; 2],
    pub line_width_range: [f32; 2],
    pub point_size_granularity: f32,
    pub line_width_granularity: f32,
    pub strict_lines: u32,
    pub standard_sample_locations: u32,
    pub optimal_buffer_copy_offset_alignment: u64,
    pub optimal_buffer_copy_row_pitch_alignment: u64,
    pub non_coherent_atom_size: u64,
}
impl VkPhysicalDeviceLimits {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPhysicalDeviceSparseProperties {
    pub residency_standard2_d_block_shape: u32,
    pub residency_standard2_d_multisample_block_shape: u32,
    pub residency_standard3_d_block_shape: u32,
    pub residency_aligned_mip_size: u32,
    pub residency_non_resident_strict: u32,
}
impl VkPhysicalDeviceSparseProperties {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPhysicalDeviceProperties {
    pub api_version: u32,
    pub driver_version: u32,
    pub vendor_id: u32,
    pub device_id: u32,
    pub device_type: u32,
    pub device_name: [c_char; 256],
    pub pipeline_cache_uuid: [u8; 16],
    pub limits: VkPhysicalDeviceLimits,
    pub sparse_properties: VkPhysicalDeviceSparseProperties,
}
impl VkPhysicalDeviceProperties {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPhysicalDeviceProperties2 {
    pub s_type: u32,
    pub p_next: *mut c_void,
    pub properties: VkPhysicalDeviceProperties,
}
impl VkPhysicalDeviceProperties2 {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000059001;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPhysicalDeviceFeatures {
    pub robust_buffer_access: u32,
    pub full_draw_index_uint32: u32,
    pub image_cube_array: u32,
    pub independent_blend: u32,
    pub geometry_shader: u32,
    pub tessellation_shader: u32,
    pub sample_rate_shading: u32,
    pub dual_src_blend: u32,
    pub logic_op: u32,
    pub multi_draw_indirect: u32,
    pub draw_indirect_first_instance: u32,
    pub depth_clamp: u32,
    pub depth_bias_clamp: u32,
    pub fill_mode_non_solid: u32,
    pub depth_bounds: u32,
    pub wide_lines: u32,
    pub large_points: u32,
    pub alpha_to_one: u32,
    pub multi_viewport: u32,
    pub sampler_anisotropy: u32,
    pub texture_compression_etc2: u32,
    pub texture_compression_astc_ldr: u32,
    pub texture_compression_bc: u32,
    pub occlusion_query_precise: u32,
    pub pipeline_statistics_query: u32,
    pub vertex_pipeline_stores_and_atomics: u32,
    pub fragment_stores_and_atomics: u32,
    pub shader_tessellation_and_geometry_point_size: u32,
    pub shader_image_gather_extended: u32,
    pub shader_storage_image_extended_formats: u32,
    pub shader_storage_image_multisample: u32,
    pub shader_storage_image_read_without_format: u32,
    pub shader_storage_image_write_without_format: u32,
    pub shader_uniform_buffer_array_dynamic_indexing: u32,
    pub shader_sampled_image_array_dynamic_indexing: u32,
    pub shader_storage_buffer_array_dynamic_indexing: u32,
    pub shader_storage_image_array_dynamic_indexing: u32,
    pub shader_clip_distance: u32,
    pub shader_cull_distance: u32,
    pub shader_float64: u32,
    pub shader_int64: u32,
    pub shader_int16: u32,
    pub shader_resource_residency: u32,
    pub shader_resource_min_lod: u32,
    pub sparse_binding: u32,
    pub sparse_residency_buffer: u32,
    pub sparse_residency_image2_d: u32,
    pub sparse_residency_image3_d: u32,
    pub sparse_residency2_samples: u32,
    pub sparse_residency4_samples: u32,
    pub sparse_residency8_samples: u32,
    pub sparse_residency16_samples: u32,
    pub sparse_residency_aliased: u32,
    pub variable_multisample_rate: u32,
    pub inherited_queries: u32,
}
impl VkPhysicalDeviceFeatures {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPhysicalDeviceFeatures2 {
    pub s_type: u32,
    pub p_next: *mut c_void,
    pub features: VkPhysicalDeviceFeatures,
}
impl VkPhysicalDeviceFeatures2 {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000059000;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPhysicalDeviceVulkan11Features {
    pub s_type: u32,
    pub p_next: *mut c_void,
    pub storage_buffer16_bit_access: u32,
    pub uniform_and_storage_buffer16_bit_access: u32,
    pub storage_push_constant16: u32,
    pub storage_input_output16: u32,
    pub multiview: u32,
    pub multiview_geometry_shader: u32,
    pub multiview_tessellation_shader: u32,
    pub variable_pointers_storage_buffer: u32,
    pub variable_pointers: u32,
    pub protected_memory: u32,
    pub sampler_ycbcr_conversion: u32,
    pub shader_draw_parameters: u32,
}
impl VkPhysicalDeviceVulkan11Features {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 49;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPhysicalDeviceVulkan12Features {
    pub s_type: u32,
    pub p_next: *mut c_void,
    pub sampler_mirror_clamp_to_edge: u32,
    pub draw_indirect_count: u32,
    pub storage_buffer8_bit_access: u32,
    pub uniform_and_storage_buffer8_bit_access: u32,
    pub storage_push_constant8: u32,
    pub shader_buffer_int64_atomics: u32,
    pub shader_shared_int64_atomics: u32,
    pub shader_float16: u32,
    pub shader_int8: u32,
    pub descriptor_indexing: u32,
    pub shader_input_attachment_array_dynamic_indexing: u32,
    pub shader_uniform_texel_buffer_array_dynamic_indexing: u32,
    pub shader_storage_texel_buffer_array_dynamic_indexing: u32,
    pub shader_uniform_buffer_array_non_uniform_indexing: u32,
    pub shader_sampled_image_array_non_uniform_indexing: u32,
    pub shader_storage_buffer_array_non_uniform_indexing: u32,
    pub shader_storage_image_array_non_uniform_indexing: u32,
    pub shader_input_attachment_array_non_uniform_indexing: u32,
    pub shader_uniform_texel_buffer_array_non_uniform_indexing: u32,
    pub shader_storage_texel_buffer_array_non_uniform_indexing: u32,
    pub descriptor_binding_uniform_buffer_update_after_bind: u32,
    pub descriptor_binding_sampled_image_update_after_bind: u32,
    pub descriptor_binding_storage_image_update_after_bind: u32,
    pub descriptor_binding_storage_buffer_update_after_bind: u32,
    pub descriptor_binding_uniform_texel_buffer_update_after_bind: u32,
    pub descriptor_binding_storage_texel_buffer_update_after_bind: u32,
    pub descriptor_binding_update_unused_while_pending: u32,
    pub descriptor_binding_partially_bound: u32,
    pub descriptor_binding_variable_descriptor_count: u32,
    pub runtime_descriptor_array: u32,
    pub sampler_filter_minmax: u32,
    pub scalar_block_layout: u32,
    pub imageless_framebuffer: u32,
    pub uniform_buffer_standard_layout: u32,
    pub shader_subgroup_extended_types: u32,
    pub separate_depth_stencil_layouts: u32,
    pub host_query_reset: u32,
    pub timeline_semaphore: u32,
    pub buffer_device_address: u32,
    pub buffer_device_address_capture_replay: u32,
    pub buffer_device_address_multi_device: u32,
    pub vulkan_memory_model: u32,
    pub vulkan_memory_model_device_scope: u32,
    pub vulkan_memory_model_availability_visibility_chains: u32,
    pub shader_output_viewport_index: u32,
    pub shader_output_layer: u32,
    pub subgroup_broadcast_dynamic_id: u32,
}
impl VkPhysicalDeviceVulkan12Features {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 51;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPhysicalDeviceVulkan13Features {
    pub s_type: u32,
    pub p_next: *mut c_void,
    pub robust_image_access: u32,
    pub inline_uniform_block: u32,
    pub descriptor_binding_inline_uniform_block_update_after_bind: u32,
    pub pipeline_creation_cache_control: u32,
    pub private_data: u32,
    pub shader_demote_to_helper_invocation: u32,
    pub shader_terminate_invocation: u32,
    pub subgroup_size_control: u32,
    pub compute_full_subgroups: u32,
    pub synchronization2: u32,
    pub texture_compression_astc_hdr: u32,
    pub shader_zero_initialize_workgroup_memory: u32,
    pub dynamic_rendering: u32,
    pub shader_integer_dot_product: u32,
    pub maintenance4: u32,
}
impl VkPhysicalDeviceVulkan13Features {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 53;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPhysicalDeviceRayTracingPipelineFeaturesKHR {
    pub s_type: u32,
    pub p_next: *mut c_void,
    pub ray_tracing_pipeline: u32,
    pub ray_tracing_pipeline_shader_group_handle_capture_replay: u32,
    pub ray_tracing_pipeline_shader_group_handle_capture_replay_mixed: u32,
    pub ray_tracing_pipeline_trace_rays_indirect: u32,
    pub ray_traversal_primitive_culling: u32,
}
impl VkPhysicalDeviceRayTracingPipelineFeaturesKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000347000;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPhysicalDeviceAccelerationStructureFeaturesKHR {
    pub s_type: u32,
    pub p_next: *mut c_void,
    pub acceleration_structure: u32,
    pub acceleration_structure_capture_replay: u32,
    pub acceleration_structure_indirect_build: u32,
    pub acceleration_structure_host_commands: u32,
    pub descriptor_binding_acceleration_structure_update_after_bind: u32,
}
impl VkPhysicalDeviceAccelerationStructureFeaturesKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000150013;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPhysicalDeviceRayQueryFeaturesKHR {
    pub s_type: u32,
    pub p_next: *mut c_void,
    pub ray_query: u32,
}
impl VkPhysicalDeviceRayQueryFeaturesKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000348013;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPhysicalDeviceRayTracingPipelinePropertiesKHR {
    pub s_type: u32,
    pub p_next: *mut c_void,
    pub shader_group_handle_size: u32,
    pub max_ray_recursion_depth: u32,
    pub max_shader_group_stride: u32,
    pub shader_group_base_alignment: u32,
    pub shader_group_handle_capture_replay_size: u32,
    pub max_ray_dispatch_invocation_count: u32,
    pub shader_group_handle_alignment: u32,
    pub max_ray_hit_attribute_size: u32,
}
impl VkPhysicalDeviceRayTracingPipelinePropertiesKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000347001;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPhysicalDeviceAccelerationStructurePropertiesKHR {
    pub s_type: u32,
    pub p_next: *mut c_void,
    pub max_geometry_count: u64,
    pub max_instance_count: u64,
    pub max_primitive_count: u64,
    pub max_per_stage_descriptor_acceleration_structures: u32,
    pub max_per_stage_descriptor_update_after_bind_acceleration_structures: u32,
    pub max_descriptor_set_acceleration_structures: u32,
    pub max_descriptor_set_update_after_bind_acceleration_structures: u32,
    pub min_acceleration_structure_scratch_offset_alignment: u32,
}
impl VkPhysicalDeviceAccelerationStructurePropertiesKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000150014;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPhysicalDeviceDrmPropertiesEXT {
    pub s_type: u32,
    pub p_next: *mut c_void,
    pub has_primary: u32,
    pub has_render: u32,
    pub primary_major: i64,
    pub primary_minor: i64,
    pub render_major: i64,
    pub render_minor: i64,
}
impl VkPhysicalDeviceDrmPropertiesEXT {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000353000;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkMemoryType {
    pub property_flags: u32,
    pub heap_index: u32,
}
impl VkMemoryType {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkMemoryHeap {
    pub size: u64,
    pub flags: u32,
}
impl VkMemoryHeap {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPhysicalDeviceMemoryProperties {
    pub memory_type_count: u32,
    pub memory_types: [VkMemoryType; 32],
    pub memory_heap_count: u32,
    pub memory_heaps: [VkMemoryHeap; 16],
}
impl VkPhysicalDeviceMemoryProperties {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkExtent3D {
    pub width: u32,
    pub height: u32,
    pub depth: u32,
}
impl VkExtent3D {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkQueueFamilyProperties {
    pub queue_flags: u32,
    pub queue_count: u32,
    pub timestamp_valid_bits: u32,
    pub min_image_transfer_granularity: VkExtent3D,
}
impl VkQueueFamilyProperties {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkDeviceQueueCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub queue_family_index: u32,
    pub queue_count: u32,
    pub p_queue_priorities: *const f32,
}
impl VkDeviceQueueCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 2;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkDeviceCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub queue_create_info_count: u32,
    pub p_queue_create_infos: *const VkDeviceQueueCreateInfo,
    pub enabled_layer_count: u32,
    pub pp_enabled_layer_names: *const *const c_char,
    pub enabled_extension_count: u32,
    pub pp_enabled_extension_names: *const *const c_char,
    pub p_enabled_features: *const VkPhysicalDeviceFeatures,
}
impl VkDeviceCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 3;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkFormatProperties {
    pub linear_tiling_features: u32,
    pub optimal_tiling_features: u32,
    pub buffer_features: u32,
}
impl VkFormatProperties {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkMemoryRequirements {
    pub size: u64,
    pub alignment: u64,
    pub memory_type_bits: u32,
}
impl VkMemoryRequirements {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkMemoryAllocateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub allocation_size: u64,
    pub memory_type_index: u32,
}
impl VkMemoryAllocateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 5;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkMemoryAllocateFlagsInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub device_mask: u32,
}
impl VkMemoryAllocateFlagsInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000060000;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkMappedMemoryRange {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub memory: u64,
    pub offset: u64,
    pub size: u64,
}
impl VkMappedMemoryRange {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 6;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkBufferCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub size: u64,
    pub usage: u32,
    pub sharing_mode: u32,
    pub queue_family_index_count: u32,
    pub p_queue_family_indices: *const u32,
}
impl VkBufferCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 12;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkBufferDeviceAddressInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub buffer: u64,
}
impl VkBufferDeviceAddressInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000244001;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkImageCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub image_type: u32,
    pub format: u32,
    pub extent: VkExtent3D,
    pub mip_levels: u32,
    pub array_layers: u32,
    pub samples: u32,
    pub tiling: u32,
    pub usage: u32,
    pub sharing_mode: u32,
    pub queue_family_index_count: u32,
    pub p_queue_family_indices: *const u32,
    pub initial_layout: u32,
}
impl VkImageCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 14;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkComponentMapping {
    pub r: u32,
    pub g: u32,
    pub b: u32,
    pub a: u32,
}
impl VkComponentMapping {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkImageSubresourceRange {
    pub aspect_mask: u32,
    pub base_mip_level: u32,
    pub level_count: u32,
    pub base_array_layer: u32,
    pub layer_count: u32,
}
impl VkImageSubresourceRange {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkImageViewCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub image: u64,
    pub view_type: u32,
    pub format: u32,
    pub components: VkComponentMapping,
    pub subresource_range: VkImageSubresourceRange,
}
impl VkImageViewCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 15;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkSamplerCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub mag_filter: u32,
    pub min_filter: u32,
    pub mipmap_mode: u32,
    pub address_mode_u: u32,
    pub address_mode_v: u32,
    pub address_mode_w: u32,
    pub mip_lod_bias: f32,
    pub anisotropy_enable: u32,
    pub max_anisotropy: f32,
    pub compare_enable: u32,
    pub compare_op: u32,
    pub min_lod: f32,
    pub max_lod: f32,
    pub border_color: u32,
    pub unnormalized_coordinates: u32,
}
impl VkSamplerCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 31;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkShaderModuleCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub code_size: usize,
    pub p_code: *const u32,
}
impl VkShaderModuleCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 16;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkDescriptorSetLayoutBinding {
    pub binding: u32,
    pub descriptor_type: u32,
    pub descriptor_count: u32,
    pub stage_flags: u32,
    pub p_immutable_samplers: *const u64,
}
impl VkDescriptorSetLayoutBinding {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkDescriptorSetLayoutCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub binding_count: u32,
    pub p_bindings: *const VkDescriptorSetLayoutBinding,
}
impl VkDescriptorSetLayoutCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 32;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPushConstantRange {
    pub stage_flags: u32,
    pub offset: u32,
    pub size: u32,
}
impl VkPushConstantRange {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPipelineLayoutCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub set_layout_count: u32,
    pub p_set_layouts: *const u64,
    pub push_constant_range_count: u32,
    pub p_push_constant_ranges: *const VkPushConstantRange,
}
impl VkPipelineLayoutCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 30;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkSpecializationMapEntry {
    pub constant_id: u32,
    pub offset: u32,
    pub size: usize,
}
impl VkSpecializationMapEntry {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkSpecializationInfo {
    pub map_entry_count: u32,
    pub p_map_entries: *const VkSpecializationMapEntry,
    pub data_size: usize,
    pub p_data: *const c_void,
}
impl VkSpecializationInfo {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPipelineShaderStageCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub stage: u32,
    pub module: u64,
    pub p_name: *const c_char,
    pub p_specialization_info: *const VkSpecializationInfo,
}
impl VkPipelineShaderStageCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 18;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkComputePipelineCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub stage: VkPipelineShaderStageCreateInfo,
    pub layout: u64,
    pub base_pipeline_handle: u64,
    pub base_pipeline_index: i32,
}
impl VkComputePipelineCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 29;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkVertexInputBindingDescription {
    pub binding: u32,
    pub stride: u32,
    pub input_rate: u32,
}
impl VkVertexInputBindingDescription {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkVertexInputAttributeDescription {
    pub location: u32,
    pub binding: u32,
    pub format: u32,
    pub offset: u32,
}
impl VkVertexInputAttributeDescription {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPipelineVertexInputStateCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub vertex_binding_description_count: u32,
    pub p_vertex_binding_descriptions: *const VkVertexInputBindingDescription,
    pub vertex_attribute_description_count: u32,
    pub p_vertex_attribute_descriptions: *const VkVertexInputAttributeDescription,
}
impl VkPipelineVertexInputStateCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 19;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPipelineInputAssemblyStateCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub topology: u32,
    pub primitive_restart_enable: u32,
}
impl VkPipelineInputAssemblyStateCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 20;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPipelineTessellationStateCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub patch_control_points: u32,
}
impl VkPipelineTessellationStateCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 21;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkViewport {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub min_depth: f32,
    pub max_depth: f32,
}
impl VkViewport {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkOffset2D {
    pub x: i32,
    pub y: i32,
}
impl VkOffset2D {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkExtent2D {
    pub width: u32,
    pub height: u32,
}
impl VkExtent2D {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkRect2D {
    pub offset: VkOffset2D,
    pub extent: VkExtent2D,
}
impl VkRect2D {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPipelineViewportStateCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub viewport_count: u32,
    pub p_viewports: *const VkViewport,
    pub scissor_count: u32,
    pub p_scissors: *const VkRect2D,
}
impl VkPipelineViewportStateCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 22;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPipelineRasterizationStateCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub depth_clamp_enable: u32,
    pub rasterizer_discard_enable: u32,
    pub polygon_mode: u32,
    pub cull_mode: u32,
    pub front_face: u32,
    pub depth_bias_enable: u32,
    pub depth_bias_constant_factor: f32,
    pub depth_bias_clamp: f32,
    pub depth_bias_slope_factor: f32,
    pub line_width: f32,
}
impl VkPipelineRasterizationStateCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 23;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPipelineMultisampleStateCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub rasterization_samples: u32,
    pub sample_shading_enable: u32,
    pub min_sample_shading: f32,
    pub p_sample_mask: *const u32,
    pub alpha_to_coverage_enable: u32,
    pub alpha_to_one_enable: u32,
}
impl VkPipelineMultisampleStateCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 24;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkStencilOpState {
    pub fail_op: u32,
    pub pass_op: u32,
    pub depth_fail_op: u32,
    pub compare_op: u32,
    pub compare_mask: u32,
    pub write_mask: u32,
    pub reference: u32,
}
impl VkStencilOpState {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPipelineDepthStencilStateCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub depth_test_enable: u32,
    pub depth_write_enable: u32,
    pub depth_compare_op: u32,
    pub depth_bounds_test_enable: u32,
    pub stencil_test_enable: u32,
    pub front: VkStencilOpState,
    pub back: VkStencilOpState,
    pub min_depth_bounds: f32,
    pub max_depth_bounds: f32,
}
impl VkPipelineDepthStencilStateCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 25;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPipelineColorBlendAttachmentState {
    pub blend_enable: u32,
    pub src_color_blend_factor: u32,
    pub dst_color_blend_factor: u32,
    pub color_blend_op: u32,
    pub src_alpha_blend_factor: u32,
    pub dst_alpha_blend_factor: u32,
    pub alpha_blend_op: u32,
    pub color_write_mask: u32,
}
impl VkPipelineColorBlendAttachmentState {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPipelineColorBlendStateCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub logic_op_enable: u32,
    pub logic_op: u32,
    pub attachment_count: u32,
    pub p_attachments: *const VkPipelineColorBlendAttachmentState,
    pub blend_constants: [f32; 4],
}
impl VkPipelineColorBlendStateCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 26;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPipelineDynamicStateCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub dynamic_state_count: u32,
    pub p_dynamic_states: *const u32,
}
impl VkPipelineDynamicStateCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 27;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkGraphicsPipelineCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub stage_count: u32,
    pub p_stages: *const VkPipelineShaderStageCreateInfo,
    pub p_vertex_input_state: *const VkPipelineVertexInputStateCreateInfo,
    pub p_input_assembly_state: *const VkPipelineInputAssemblyStateCreateInfo,
    pub p_tessellation_state: *const VkPipelineTessellationStateCreateInfo,
    pub p_viewport_state: *const VkPipelineViewportStateCreateInfo,
    pub p_rasterization_state: *const VkPipelineRasterizationStateCreateInfo,
    pub p_multisample_state: *const VkPipelineMultisampleStateCreateInfo,
    pub p_depth_stencil_state: *const VkPipelineDepthStencilStateCreateInfo,
    pub p_color_blend_state: *const VkPipelineColorBlendStateCreateInfo,
    pub p_dynamic_state: *const VkPipelineDynamicStateCreateInfo,
    pub layout: u64,
    pub render_pass: u64,
    pub subpass: u32,
    pub base_pipeline_handle: u64,
    pub base_pipeline_index: i32,
}
impl VkGraphicsPipelineCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 28;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPipelineRenderingCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub view_mask: u32,
    pub color_attachment_count: u32,
    pub p_color_attachment_formats: *const u32,
    pub depth_attachment_format: u32,
    pub stencil_attachment_format: u32,
}
impl VkPipelineRenderingCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000044002;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkRayTracingShaderGroupCreateInfoKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub type_: u32,
    pub general_shader: u32,
    pub closest_hit_shader: u32,
    pub any_hit_shader: u32,
    pub intersection_shader: u32,
    pub p_shader_group_capture_replay_handle: *const c_void,
}
impl VkRayTracingShaderGroupCreateInfoKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000150016;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPipelineLibraryCreateInfoKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub library_count: u32,
    pub p_libraries: *const u64,
}
impl VkPipelineLibraryCreateInfoKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000290000;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkRayTracingPipelineInterfaceCreateInfoKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub max_pipeline_ray_payload_size: u32,
    pub max_pipeline_ray_hit_attribute_size: u32,
}
impl VkRayTracingPipelineInterfaceCreateInfoKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000150018;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkRayTracingPipelineCreateInfoKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub stage_count: u32,
    pub p_stages: *const VkPipelineShaderStageCreateInfo,
    pub group_count: u32,
    pub p_groups: *const VkRayTracingShaderGroupCreateInfoKHR,
    pub max_pipeline_ray_recursion_depth: u32,
    pub p_library_info: *const VkPipelineLibraryCreateInfoKHR,
    pub p_library_interface: *const VkRayTracingPipelineInterfaceCreateInfoKHR,
    pub p_dynamic_state: *const VkPipelineDynamicStateCreateInfo,
    pub layout: u64,
    pub base_pipeline_handle: u64,
    pub base_pipeline_index: i32,
}
impl VkRayTracingPipelineCreateInfoKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000150015;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkStridedDeviceAddressRegionKHR {
    pub device_address: u64,
    pub stride: u64,
    pub size: u64,
}
impl VkStridedDeviceAddressRegionKHR {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkCommandPoolCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub queue_family_index: u32,
}
impl VkCommandPoolCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 39;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkCommandBufferAllocateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub command_pool: u64,
    pub level: u32,
    pub command_buffer_count: u32,
}
impl VkCommandBufferAllocateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 40;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkCommandBufferInheritanceInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub render_pass: u64,
    pub subpass: u32,
    pub framebuffer: u64,
    pub occlusion_query_enable: u32,
    pub query_flags: u32,
    pub pipeline_statistics: u32,
}
impl VkCommandBufferInheritanceInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 41;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkCommandBufferBeginInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub p_inheritance_info: *const VkCommandBufferInheritanceInfo,
}
impl VkCommandBufferBeginInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 42;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) union VkClearColorValue {
    pub float32: [f32; 4],
    pub int32: [i32; 4],
    pub uint32: [u32; 4],
}
impl VkClearColorValue {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every member is plain data for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkClearDepthStencilValue {
    pub depth: f32,
    pub stencil: u32,
}
impl VkClearDepthStencilValue {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) union VkClearValue {
    pub color: VkClearColorValue,
    pub depth_stencil: VkClearDepthStencilValue,
}
impl VkClearValue {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every member is plain data for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkRenderingAttachmentInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub image_view: u64,
    pub image_layout: u32,
    pub resolve_mode: u32,
    pub resolve_image_view: u64,
    pub resolve_image_layout: u32,
    pub load_op: u32,
    pub store_op: u32,
    pub clear_value: VkClearValue,
}
impl VkRenderingAttachmentInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000044001;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkRenderingInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub render_area: VkRect2D,
    pub layer_count: u32,
    pub view_mask: u32,
    pub color_attachment_count: u32,
    pub p_color_attachments: *const VkRenderingAttachmentInfo,
    pub p_depth_attachment: *const VkRenderingAttachmentInfo,
    pub p_stencil_attachment: *const VkRenderingAttachmentInfo,
}
impl VkRenderingInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000044000;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkOffset3D {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}
impl VkOffset3D {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkBufferCopy {
    pub src_offset: u64,
    pub dst_offset: u64,
    pub size: u64,
}
impl VkBufferCopy {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkImageSubresourceLayers {
    pub aspect_mask: u32,
    pub mip_level: u32,
    pub base_array_layer: u32,
    pub layer_count: u32,
}
impl VkImageSubresourceLayers {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkBufferImageCopy {
    pub buffer_offset: u64,
    pub buffer_row_length: u32,
    pub buffer_image_height: u32,
    pub image_subresource: VkImageSubresourceLayers,
    pub image_offset: VkOffset3D,
    pub image_extent: VkExtent3D,
}
impl VkBufferImageCopy {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkMemoryBarrier2 {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub src_stage_mask: u64,
    pub src_access_mask: u64,
    pub dst_stage_mask: u64,
    pub dst_access_mask: u64,
}
impl VkMemoryBarrier2 {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000314000;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkBufferMemoryBarrier2 {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub src_stage_mask: u64,
    pub src_access_mask: u64,
    pub dst_stage_mask: u64,
    pub dst_access_mask: u64,
    pub src_queue_family_index: u32,
    pub dst_queue_family_index: u32,
    pub buffer: u64,
    pub offset: u64,
    pub size: u64,
}
impl VkBufferMemoryBarrier2 {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000314001;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkImageMemoryBarrier2 {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub src_stage_mask: u64,
    pub src_access_mask: u64,
    pub dst_stage_mask: u64,
    pub dst_access_mask: u64,
    pub old_layout: u32,
    pub new_layout: u32,
    pub src_queue_family_index: u32,
    pub dst_queue_family_index: u32,
    pub image: u64,
    pub subresource_range: VkImageSubresourceRange,
}
impl VkImageMemoryBarrier2 {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000314002;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkDependencyInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub dependency_flags: u32,
    pub memory_barrier_count: u32,
    pub p_memory_barriers: *const VkMemoryBarrier2,
    pub buffer_memory_barrier_count: u32,
    pub p_buffer_memory_barriers: *const VkBufferMemoryBarrier2,
    pub image_memory_barrier_count: u32,
    pub p_image_memory_barriers: *const VkImageMemoryBarrier2,
}
impl VkDependencyInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000314003;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkSemaphoreSubmitInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub semaphore: u64,
    pub value: u64,
    pub stage_mask: u64,
    pub device_index: u32,
}
impl VkSemaphoreSubmitInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000314005;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkCommandBufferSubmitInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub command_buffer: *mut c_void,
    pub device_mask: u32,
}
impl VkCommandBufferSubmitInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000314006;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkSubmitInfo2 {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub wait_semaphore_info_count: u32,
    pub p_wait_semaphore_infos: *const VkSemaphoreSubmitInfo,
    pub command_buffer_info_count: u32,
    pub p_command_buffer_infos: *const VkCommandBufferSubmitInfo,
    pub signal_semaphore_info_count: u32,
    pub p_signal_semaphore_infos: *const VkSemaphoreSubmitInfo,
}
impl VkSubmitInfo2 {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000314004;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkSemaphoreCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
}
impl VkSemaphoreCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 9;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkSemaphoreTypeCreateInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub semaphore_type: u32,
    pub initial_value: u64,
}
impl VkSemaphoreTypeCreateInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000207002;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkSemaphoreWaitInfo {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub semaphore_count: u32,
    pub p_semaphores: *const u64,
    pub p_values: *const u64,
}
impl VkSemaphoreWaitInfo {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000207004;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkDescriptorImageInfo {
    pub sampler: u64,
    pub image_view: u64,
    pub image_layout: u32,
}
impl VkDescriptorImageInfo {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkDescriptorBufferInfo {
    pub buffer: u64,
    pub offset: u64,
    pub range: u64,
}
impl VkDescriptorBufferInfo {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkWriteDescriptorSet {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub dst_set: u64,
    pub dst_binding: u32,
    pub dst_array_element: u32,
    pub descriptor_count: u32,
    pub descriptor_type: u32,
    pub p_image_info: *const VkDescriptorImageInfo,
    pub p_buffer_info: *const VkDescriptorBufferInfo,
    pub p_texel_buffer_view: *const u64,
}
impl VkWriteDescriptorSet {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 35;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkWriteDescriptorSetAccelerationStructureKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub acceleration_structure_count: u32,
    pub p_acceleration_structures: *const u64,
}
impl VkWriteDescriptorSetAccelerationStructureKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000150007;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkAccelerationStructureCreateInfoKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub create_flags: u32,
    pub buffer: u64,
    pub offset: u64,
    pub size: u64,
    pub type_: u32,
    pub device_address: u64,
}
impl VkAccelerationStructureCreateInfoKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000150017;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) union VkDeviceOrHostAddressConstKHR {
    pub device_address: u64,
    pub host_address: *const c_void,
}
impl VkDeviceOrHostAddressConstKHR {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every member is plain data for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkAccelerationStructureGeometryTrianglesDataKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub vertex_format: u32,
    pub vertex_data: VkDeviceOrHostAddressConstKHR,
    pub vertex_stride: u64,
    pub max_vertex: u32,
    pub index_type: u32,
    pub index_data: VkDeviceOrHostAddressConstKHR,
    pub transform_data: VkDeviceOrHostAddressConstKHR,
}
impl VkAccelerationStructureGeometryTrianglesDataKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000150005;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkAccelerationStructureGeometryAabbsDataKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub data: VkDeviceOrHostAddressConstKHR,
    pub stride: u64,
}
impl VkAccelerationStructureGeometryAabbsDataKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000150003;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkAccelerationStructureGeometryInstancesDataKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub array_of_pointers: u32,
    pub data: VkDeviceOrHostAddressConstKHR,
}
impl VkAccelerationStructureGeometryInstancesDataKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000150004;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) union VkAccelerationStructureGeometryDataKHR {
    pub triangles: VkAccelerationStructureGeometryTrianglesDataKHR,
    pub aabbs: VkAccelerationStructureGeometryAabbsDataKHR,
    pub instances: VkAccelerationStructureGeometryInstancesDataKHR,
}
impl VkAccelerationStructureGeometryDataKHR {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every member is plain data for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkAccelerationStructureGeometryKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub geometry_type: u32,
    pub geometry: VkAccelerationStructureGeometryDataKHR,
    pub flags: u32,
}
impl VkAccelerationStructureGeometryKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000150006;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) union VkDeviceOrHostAddressKHR {
    pub device_address: u64,
    pub host_address: *mut c_void,
}
impl VkDeviceOrHostAddressKHR {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every member is plain data for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkAccelerationStructureBuildGeometryInfoKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub type_: u32,
    pub flags: u32,
    pub mode: u32,
    pub src_acceleration_structure: u64,
    pub dst_acceleration_structure: u64,
    pub geometry_count: u32,
    pub p_geometries: *const VkAccelerationStructureGeometryKHR,
    pub pp_geometries: *const *const VkAccelerationStructureGeometryKHR,
    pub scratch_data: VkDeviceOrHostAddressKHR,
}
impl VkAccelerationStructureBuildGeometryInfoKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000150000;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkAccelerationStructureBuildRangeInfoKHR {
    pub primitive_count: u32,
    pub primitive_offset: u32,
    pub first_vertex: u32,
    pub transform_offset: u32,
}
impl VkAccelerationStructureBuildRangeInfoKHR {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkAccelerationStructureBuildSizesInfoKHR {
    pub s_type: u32,
    pub p_next: *mut c_void,
    pub acceleration_structure_size: u64,
    pub update_scratch_size: u64,
    pub build_scratch_size: u64,
}
impl VkAccelerationStructureBuildSizesInfoKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000150020;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkAccelerationStructureDeviceAddressInfoKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub acceleration_structure: u64,
}
impl VkAccelerationStructureDeviceAddressInfoKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000150002;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkSwapchainCreateInfoKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub surface: u64,
    pub min_image_count: u32,
    pub image_format: u32,
    pub image_color_space: u32,
    pub image_extent: VkExtent2D,
    pub image_array_layers: u32,
    pub image_usage: u32,
    pub image_sharing_mode: u32,
    pub queue_family_index_count: u32,
    pub p_queue_family_indices: *const u32,
    pub pre_transform: u32,
    pub composite_alpha: u32,
    pub present_mode: u32,
    pub clipped: u32,
    pub old_swapchain: u64,
}
impl VkSwapchainCreateInfoKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000001000;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkPresentInfoKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub wait_semaphore_count: u32,
    pub p_wait_semaphores: *const u64,
    pub swapchain_count: u32,
    pub p_swapchains: *const u64,
    pub p_image_indices: *const u32,
    pub p_results: *mut u32,
}
impl VkPresentInfoKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000001001;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkSurfaceCapabilitiesKHR {
    pub min_image_count: u32,
    pub max_image_count: u32,
    pub current_extent: VkExtent2D,
    pub min_image_extent: VkExtent2D,
    pub max_image_extent: VkExtent2D,
    pub max_image_array_layers: u32,
    pub supported_transforms: u32,
    pub current_transform: u32,
    pub supported_composite_alpha: u32,
    pub supported_usage_flags: u32,
}
impl VkSurfaceCapabilitiesKHR {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkSurfaceFormatKHR {
    pub format: u32,
    pub color_space: u32,
}
impl VkSurfaceFormatKHR {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkWaylandSurfaceCreateInfoKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub display: *mut c_void,
    pub surface: *mut c_void,
}
impl VkWaylandSurfaceCreateInfoKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000006000;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkXlibSurfaceCreateInfoKHR {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub dpy: *mut c_void,
    pub window: c_ulong,
}
impl VkXlibSurfaceCreateInfoKHR {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000004000;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkImageBlit {
    pub src_subresource: VkImageSubresourceLayers,
    pub src_offsets: [VkOffset3D; 2],
    pub dst_subresource: VkImageSubresourceLayers,
    pub dst_offsets: [VkOffset3D; 2],
}
impl VkImageBlit {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkValidationFeaturesEXT {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub enabled_validation_feature_count: u32,
    pub p_enabled_validation_features: *const u32,
    pub disabled_validation_feature_count: u32,
    pub p_disabled_validation_features: *const u32,
}
impl VkValidationFeaturesEXT {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000247000;
        value
    }
}
pub(crate) const VK_DIRECT_DRIVER_LOADING_MODE_EXCLUSIVE_LUNARG: u32 = 0;
pub(crate) type PFN_vkGetInstanceProcAddrLUNARG =
    unsafe extern "system" fn(VkInstance, *const c_char) -> *const c_void;
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkDirectDriverLoadingInfoLUNARG {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub pfn_get_instance_proc_addr: Option<PFN_vkGetInstanceProcAddrLUNARG>,
}
impl VkDirectDriverLoadingInfoLUNARG {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, raw pointer or option of a function pointer, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000459000;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkDirectDriverLoadingListLUNARG {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub mode: u32,
    pub driver_count: u32,
    pub p_drivers: *const VkDirectDriverLoadingInfoLUNARG,
}
impl VkDirectDriverLoadingListLUNARG {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer or raw pointer, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000459001;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkDebugUtilsMessengerCreateInfoEXT {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub message_severity: u32,
    pub message_type: u32,
    pub pfn_user_callback: Option<
        unsafe extern "system" fn(
            u32,
            u32,
            *const VkDebugUtilsMessengerCallbackDataEXT,
            *mut c_void,
        ) -> u32,
    >,
    pub p_user_data: *mut c_void,
}
impl VkDebugUtilsMessengerCreateInfoEXT {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000128004;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkDebugUtilsLabelEXT {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub p_label_name: *const c_char,
    pub color: [f32; 4],
}
impl VkDebugUtilsLabelEXT {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000128002;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkDebugUtilsObjectNameInfoEXT {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub object_type: u32,
    pub object_handle: u64,
    pub p_object_name: *const c_char,
}
impl VkDebugUtilsObjectNameInfoEXT {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000128000;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkDebugUtilsMessengerCallbackDataEXT {
    pub s_type: u32,
    pub p_next: *const c_void,
    pub flags: u32,
    pub p_message_id_name: *const c_char,
    pub message_id_number: i32,
    pub p_message: *const c_char,
    pub queue_label_count: u32,
    pub p_queue_labels: *const VkDebugUtilsLabelEXT,
    pub cmd_buf_label_count: u32,
    pub p_cmd_buf_labels: *const VkDebugUtilsLabelEXT,
    pub object_count: u32,
    pub p_objects: *const VkDebugUtilsObjectNameInfoEXT,
}
impl VkDebugUtilsMessengerCallbackDataEXT {
    pub(crate) fn new() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        let mut value: Self = unsafe { std::mem::zeroed() };
        value.s_type = 1000128003;
        value
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkDispatchIndirectCommand {
    pub x: u32,
    pub y: u32,
    pub z: u32,
}
impl VkDispatchIndirectCommand {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkDrawIndirectCommand {
    pub vertex_count: u32,
    pub instance_count: u32,
    pub first_vertex: u32,
    pub first_instance: u32,
}
impl VkDrawIndirectCommand {
    pub(crate) fn zeroed() -> Self {
        // SAFETY: every field is an integer, float, raw pointer or union of those, for which zero is valid.
        unsafe { std::mem::zeroed() }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct VkAccelerationStructureInstanceKHR {
    pub transform: [f32; 12],
    /// `instanceCustomIndex` in the low 24 bits and `mask` in the high 8.
    pub custom_index_and_mask: u32,
    /// `instanceShaderBindingTableRecordOffset` in the low 24 bits and `flags` in the high 8.
    pub sbt_offset_and_flags: u32,
    pub acceleration_structure_reference: u64,
}
pub(crate) const VK_SUCCESS: i32 = 0;
pub(crate) const VK_NOT_READY: i32 = 1;
pub(crate) const VK_TIMEOUT: i32 = 2;
pub(crate) const VK_INCOMPLETE: i32 = 5;
pub(crate) const VK_SUBOPTIMAL_KHR: i32 = 1000001003;
pub(crate) const VK_ERROR_OUT_OF_HOST_MEMORY: i32 = -1;
pub(crate) const VK_ERROR_OUT_OF_DEVICE_MEMORY: i32 = -2;
pub(crate) const VK_ERROR_DEVICE_LOST: i32 = -4;
pub(crate) const VK_ERROR_SURFACE_LOST_KHR: i32 = -1000000000;
pub(crate) const VK_ERROR_OUT_OF_DATE_KHR: i32 = -1000001004;
pub(crate) const VK_ERROR_INITIALIZATION_FAILED: i32 = -3;
pub(crate) const VK_ERROR_EXTENSION_NOT_PRESENT: i32 = -7;
pub(crate) const VK_ERROR_FEATURE_NOT_PRESENT: i32 = -8;
pub(crate) const VK_ERROR_LAYER_NOT_PRESENT: i32 = -6;
pub(crate) const VK_ERROR_INCOMPATIBLE_DRIVER: i32 = -9;
pub(crate) const VK_ERROR_FORMAT_NOT_SUPPORTED: i32 = -11;
pub(crate) const VK_ERROR_TOO_MANY_OBJECTS: i32 = -10;
pub(crate) const VK_FORMAT_UNDEFINED: u32 = 0;
pub(crate) const VK_FORMAT_R8G8B8A8_UNORM: u32 = 37;
pub(crate) const VK_FORMAT_R8G8B8A8_SRGB: u32 = 43;
pub(crate) const VK_FORMAT_B8G8R8A8_UNORM: u32 = 44;
pub(crate) const VK_FORMAT_B8G8R8A8_SRGB: u32 = 50;
pub(crate) const VK_FORMAT_R16G16B16A16_SFLOAT: u32 = 97;
pub(crate) const VK_FORMAT_R32G32B32A32_SFLOAT: u32 = 109;
pub(crate) const VK_FORMAT_R8_UNORM: u32 = 9;
pub(crate) const VK_FORMAT_R8G8_UNORM: u32 = 16;
pub(crate) const VK_FORMAT_R16_SFLOAT: u32 = 76;
pub(crate) const VK_FORMAT_R32_SFLOAT: u32 = 100;
pub(crate) const VK_FORMAT_R32G32_SFLOAT: u32 = 103;
pub(crate) const VK_FORMAT_R32_UINT: u32 = 98;
pub(crate) const VK_FORMAT_D32_SFLOAT: u32 = 126;
pub(crate) const VK_FORMAT_R32G32B32_SFLOAT: u32 = 106;
pub(crate) const VK_FORMAT_R32_SINT: u32 = 99;
pub(crate) const VK_FORMAT_R32G32_UINT: u32 = 101;
pub(crate) const VK_COLOR_SPACE_SRGB_NONLINEAR_KHR: u32 = 0;
pub(crate) const VK_IMAGE_LAYOUT_UNDEFINED: u32 = 0;
pub(crate) const VK_IMAGE_LAYOUT_GENERAL: u32 = 1;
pub(crate) const VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL: u32 = 2;
pub(crate) const VK_IMAGE_LAYOUT_DEPTH_ATTACHMENT_OPTIMAL: u32 = 1000241000;
pub(crate) const VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL: u32 = 5;
pub(crate) const VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL: u32 = 6;
pub(crate) const VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL: u32 = 7;
pub(crate) const VK_IMAGE_LAYOUT_PRESENT_SRC_KHR: u32 = 1000001002;
pub(crate) const VK_IMAGE_USAGE_TRANSFER_SRC_BIT: u32 = 1;
pub(crate) const VK_IMAGE_USAGE_TRANSFER_DST_BIT: u32 = 2;
pub(crate) const VK_IMAGE_USAGE_SAMPLED_BIT: u32 = 4;
pub(crate) const VK_IMAGE_USAGE_STORAGE_BIT: u32 = 8;
pub(crate) const VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT: u32 = 16;
pub(crate) const VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT: u32 = 32;
pub(crate) const VK_IMAGE_ASPECT_COLOR_BIT: u32 = 1;
pub(crate) const VK_IMAGE_ASPECT_DEPTH_BIT: u32 = 2;
pub(crate) const VK_IMAGE_TYPE_2D: u32 = 1;
pub(crate) const VK_IMAGE_VIEW_TYPE_2D: u32 = 1;
pub(crate) const VK_IMAGE_TILING_OPTIMAL: u32 = 0;
pub(crate) const VK_SAMPLE_COUNT_1_BIT: u32 = 1;
pub(crate) const VK_SHARING_MODE_EXCLUSIVE: u32 = 0;
pub(crate) const VK_BUFFER_USAGE_TRANSFER_SRC_BIT: u32 = 1;
pub(crate) const VK_BUFFER_USAGE_TRANSFER_DST_BIT: u32 = 2;
pub(crate) const VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT: u32 = 16;
pub(crate) const VK_BUFFER_USAGE_STORAGE_BUFFER_BIT: u32 = 32;
pub(crate) const VK_BUFFER_USAGE_INDEX_BUFFER_BIT: u32 = 64;
pub(crate) const VK_BUFFER_USAGE_VERTEX_BUFFER_BIT: u32 = 128;
pub(crate) const VK_BUFFER_USAGE_INDIRECT_BUFFER_BIT: u32 = 256;
pub(crate) const VK_BUFFER_USAGE_SHADER_DEVICE_ADDRESS_BIT: u32 = 131072;
pub(crate) const VK_BUFFER_USAGE_ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_BIT_KHR: u32 = 524288;
pub(crate) const VK_BUFFER_USAGE_ACCELERATION_STRUCTURE_STORAGE_BIT_KHR: u32 = 1048576;
pub(crate) const VK_BUFFER_USAGE_SHADER_BINDING_TABLE_BIT_KHR: u32 = 1024;
pub(crate) const VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT: u32 = 1;
pub(crate) const VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT: u32 = 2;
pub(crate) const VK_MEMORY_PROPERTY_HOST_COHERENT_BIT: u32 = 4;
pub(crate) const VK_MEMORY_PROPERTY_HOST_CACHED_BIT: u32 = 8;
pub(crate) const VK_MEMORY_ALLOCATE_DEVICE_ADDRESS_BIT: u32 = 2;
pub(crate) const VK_QUEUE_GRAPHICS_BIT: u32 = 1;
pub(crate) const VK_QUEUE_COMPUTE_BIT: u32 = 2;
pub(crate) const VK_QUEUE_TRANSFER_BIT: u32 = 4;
pub(crate) const VK_PHYSICAL_DEVICE_TYPE_OTHER: u32 = 0;
pub(crate) const VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU: u32 = 1;
pub(crate) const VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU: u32 = 2;
pub(crate) const VK_PHYSICAL_DEVICE_TYPE_VIRTUAL_GPU: u32 = 3;
pub(crate) const VK_PHYSICAL_DEVICE_TYPE_CPU: u32 = 4;
pub(crate) const VK_SHADER_STAGE_VERTEX_BIT: u32 = 1;
pub(crate) const VK_SHADER_STAGE_FRAGMENT_BIT: u32 = 16;
pub(crate) const VK_SHADER_STAGE_COMPUTE_BIT: u32 = 32;
pub(crate) const VK_SHADER_STAGE_RAYGEN_BIT_KHR: u32 = 256;
pub(crate) const VK_SHADER_STAGE_ANY_HIT_BIT_KHR: u32 = 512;
pub(crate) const VK_SHADER_STAGE_CLOSEST_HIT_BIT_KHR: u32 = 1024;
pub(crate) const VK_SHADER_STAGE_MISS_BIT_KHR: u32 = 2048;
pub(crate) const VK_SHADER_STAGE_INTERSECTION_BIT_KHR: u32 = 4096;
pub(crate) const VK_SHADER_STAGE_ALL: u32 = 2147483647;
pub(crate) const VK_DESCRIPTOR_TYPE_SAMPLER: u32 = 0;
pub(crate) const VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE: u32 = 2;
pub(crate) const VK_DESCRIPTOR_TYPE_STORAGE_IMAGE: u32 = 3;
pub(crate) const VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER: u32 = 6;
pub(crate) const VK_DESCRIPTOR_TYPE_STORAGE_BUFFER: u32 = 7;
pub(crate) const VK_DESCRIPTOR_TYPE_ACCELERATION_STRUCTURE_KHR: u32 = 1000150000;
pub(crate) const VK_DESCRIPTOR_SET_LAYOUT_CREATE_PUSH_DESCRIPTOR_BIT_KHR: u32 = 1;
pub(crate) const VK_PIPELINE_BIND_POINT_GRAPHICS: u32 = 0;
pub(crate) const VK_PIPELINE_BIND_POINT_COMPUTE: u32 = 1;
pub(crate) const VK_PIPELINE_BIND_POINT_RAY_TRACING_KHR: u32 = 1000165000;
pub(crate) const VK_PRIMITIVE_TOPOLOGY_POINT_LIST: u32 = 0;
pub(crate) const VK_PRIMITIVE_TOPOLOGY_LINE_LIST: u32 = 1;
pub(crate) const VK_PRIMITIVE_TOPOLOGY_LINE_STRIP: u32 = 2;
pub(crate) const VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST: u32 = 3;
pub(crate) const VK_PRIMITIVE_TOPOLOGY_TRIANGLE_STRIP: u32 = 4;
pub(crate) const VK_POLYGON_MODE_FILL: u32 = 0;
pub(crate) const VK_CULL_MODE_NONE: u32 = 0;
pub(crate) const VK_CULL_MODE_FRONT_BIT: u32 = 1;
pub(crate) const VK_CULL_MODE_BACK_BIT: u32 = 2;
pub(crate) const VK_FRONT_FACE_COUNTER_CLOCKWISE: u32 = 0;
pub(crate) const VK_FRONT_FACE_CLOCKWISE: u32 = 1;
pub(crate) const VK_COMPARE_OP_NEVER: u32 = 0;
pub(crate) const VK_COMPARE_OP_LESS: u32 = 1;
pub(crate) const VK_COMPARE_OP_EQUAL: u32 = 2;
pub(crate) const VK_COMPARE_OP_LESS_OR_EQUAL: u32 = 3;
pub(crate) const VK_COMPARE_OP_GREATER: u32 = 4;
pub(crate) const VK_COMPARE_OP_NOT_EQUAL: u32 = 5;
pub(crate) const VK_COMPARE_OP_GREATER_OR_EQUAL: u32 = 6;
pub(crate) const VK_COMPARE_OP_ALWAYS: u32 = 7;
pub(crate) const VK_BLEND_FACTOR_ZERO: u32 = 0;
pub(crate) const VK_BLEND_FACTOR_ONE: u32 = 1;
pub(crate) const VK_BLEND_FACTOR_SRC_ALPHA: u32 = 6;
pub(crate) const VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA: u32 = 7;
pub(crate) const VK_BLEND_FACTOR_DST_ALPHA: u32 = 8;
pub(crate) const VK_BLEND_FACTOR_ONE_MINUS_DST_ALPHA: u32 = 9;
pub(crate) const VK_BLEND_OP_ADD: u32 = 0;
pub(crate) const VK_COLOR_COMPONENT_R_BIT: u32 = 1;
pub(crate) const VK_COLOR_COMPONENT_G_BIT: u32 = 2;
pub(crate) const VK_COLOR_COMPONENT_B_BIT: u32 = 4;
pub(crate) const VK_COLOR_COMPONENT_A_BIT: u32 = 8;
pub(crate) const VK_DYNAMIC_STATE_VIEWPORT: u32 = 0;
pub(crate) const VK_DYNAMIC_STATE_SCISSOR: u32 = 1;
pub(crate) const VK_VERTEX_INPUT_RATE_VERTEX: u32 = 0;
pub(crate) const VK_VERTEX_INPUT_RATE_INSTANCE: u32 = 1;
pub(crate) const VK_INDEX_TYPE_UINT16: u32 = 0;
pub(crate) const VK_INDEX_TYPE_UINT32: u32 = 1;
pub(crate) const VK_FILTER_NEAREST: u32 = 0;
pub(crate) const VK_INDEX_TYPE_NONE_KHR: u32 = 1000165000;
pub(crate) const VK_IMAGE_USAGE_TRANSIENT_ATTACHMENT_BIT: u32 = 64;
pub(crate) const VK_FILTER_LINEAR: u32 = 1;
pub(crate) const VK_SAMPLER_MIPMAP_MODE_NEAREST: u32 = 0;
pub(crate) const VK_SAMPLER_MIPMAP_MODE_LINEAR: u32 = 1;
pub(crate) const VK_SAMPLER_ADDRESS_MODE_REPEAT: u32 = 0;
pub(crate) const VK_SAMPLER_ADDRESS_MODE_MIRRORED_REPEAT: u32 = 1;
pub(crate) const VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE: u32 = 2;
pub(crate) const VK_BORDER_COLOR_FLOAT_TRANSPARENT_BLACK: u32 = 0;
pub(crate) const VK_ATTACHMENT_LOAD_OP_LOAD: u32 = 0;
pub(crate) const VK_ATTACHMENT_LOAD_OP_CLEAR: u32 = 1;
pub(crate) const VK_ATTACHMENT_STORE_OP_STORE: u32 = 0;
pub(crate) const VK_COMMAND_POOL_CREATE_TRANSIENT_BIT: u32 = 1;
pub(crate) const VK_COMMAND_BUFFER_LEVEL_PRIMARY: u32 = 0;
pub(crate) const VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT: u32 = 1;
pub(crate) const VK_SEMAPHORE_TYPE_BINARY: u32 = 0;
pub(crate) const VK_SEMAPHORE_TYPE_TIMELINE: u32 = 1;
pub(crate) const VK_PIPELINE_STAGE_2_NONE: u64 = 0;
pub(crate) const VK_PIPELINE_STAGE_2_HOST_BIT: u64 = 16384;
pub(crate) const VK_PIPELINE_STAGE_2_BLIT_BIT: u64 = 17179869184;
pub(crate) const VK_PIPELINE_STAGE_2_COPY_BIT: u64 = 4294967296;
pub(crate) const VK_PIPELINE_STAGE_2_ALL_COMMANDS_BIT: u64 = 65536;
pub(crate) const VK_PIPELINE_STAGE_2_ALL_TRANSFER_BIT: u64 = 4096;
pub(crate) const VK_PIPELINE_STAGE_2_COMPUTE_SHADER_BIT: u64 = 2048;
pub(crate) const VK_PIPELINE_STAGE_2_VERTEX_INPUT_BIT: u64 = 4;
pub(crate) const VK_PIPELINE_STAGE_2_VERTEX_SHADER_BIT: u64 = 8;
pub(crate) const VK_PIPELINE_STAGE_2_FRAGMENT_SHADER_BIT: u64 = 128;
pub(crate) const VK_PIPELINE_STAGE_2_COLOR_ATTACHMENT_OUTPUT_BIT: u64 = 1024;
pub(crate) const VK_PIPELINE_STAGE_2_EARLY_FRAGMENT_TESTS_BIT: u64 = 256;
pub(crate) const VK_PIPELINE_STAGE_2_LATE_FRAGMENT_TESTS_BIT: u64 = 512;
pub(crate) const VK_PIPELINE_STAGE_2_DRAW_INDIRECT_BIT: u64 = 2;
pub(crate) const VK_PIPELINE_STAGE_2_RAY_TRACING_SHADER_BIT_KHR: u64 = 2097152;
pub(crate) const VK_PIPELINE_STAGE_2_ACCELERATION_STRUCTURE_BUILD_BIT_KHR: u64 = 33554432;
pub(crate) const VK_PIPELINE_STAGE_2_TOP_OF_PIPE_BIT: u64 = 1;
pub(crate) const VK_PIPELINE_STAGE_2_BOTTOM_OF_PIPE_BIT: u64 = 8192;
pub(crate) const VK_ACCESS_2_NONE: u64 = 0;
pub(crate) const VK_ACCESS_2_HOST_READ_BIT: u64 = 8192;
pub(crate) const VK_ACCESS_2_HOST_WRITE_BIT: u64 = 16384;
pub(crate) const VK_ACCESS_2_MEMORY_READ_BIT: u64 = 32768;
pub(crate) const VK_ACCESS_2_MEMORY_WRITE_BIT: u64 = 65536;
pub(crate) const VK_ACCESS_2_TRANSFER_READ_BIT: u64 = 2048;
pub(crate) const VK_ACCESS_2_TRANSFER_WRITE_BIT: u64 = 4096;
pub(crate) const VK_ACCESS_2_SHADER_READ_BIT: u64 = 32;
pub(crate) const VK_ACCESS_2_SHADER_WRITE_BIT: u64 = 64;
pub(crate) const VK_ACCESS_2_UNIFORM_READ_BIT: u64 = 8;
pub(crate) const VK_ACCESS_2_VERTEX_ATTRIBUTE_READ_BIT: u64 = 4;
pub(crate) const VK_ACCESS_2_INDEX_READ_BIT: u64 = 2;
pub(crate) const VK_ACCESS_2_INDIRECT_COMMAND_READ_BIT: u64 = 1;
pub(crate) const VK_ACCESS_2_COLOR_ATTACHMENT_READ_BIT: u64 = 128;
pub(crate) const VK_ACCESS_2_COLOR_ATTACHMENT_WRITE_BIT: u64 = 256;
pub(crate) const VK_ACCESS_2_DEPTH_STENCIL_ATTACHMENT_READ_BIT: u64 = 512;
pub(crate) const VK_ACCESS_2_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT: u64 = 1024;
pub(crate) const VK_ACCESS_2_ACCELERATION_STRUCTURE_READ_BIT_KHR: u64 = 2097152;
pub(crate) const VK_ACCESS_2_ACCELERATION_STRUCTURE_WRITE_BIT_KHR: u64 = 4194304;
pub(crate) const VK_ACCESS_2_SHADER_STORAGE_READ_BIT: u64 = 8589934592;
pub(crate) const VK_ACCESS_2_SHADER_STORAGE_WRITE_BIT: u64 = 17179869184;
pub(crate) const VK_PRESENT_MODE_FIFO_KHR: u32 = 2;
pub(crate) const VK_PRESENT_MODE_MAILBOX_KHR: u32 = 1;
pub(crate) const VK_PRESENT_MODE_IMMEDIATE_KHR: u32 = 0;
pub(crate) const VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR: u32 = 1;
pub(crate) const VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR: u32 = 2;
pub(crate) const VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR: u32 = 8;
pub(crate) const VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR: u32 = 1;
pub(crate) const VK_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL_KHR: u32 = 0;
pub(crate) const VK_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL_KHR: u32 = 1;
pub(crate) const VK_GEOMETRY_TYPE_TRIANGLES_KHR: u32 = 0;
pub(crate) const VK_GEOMETRY_TYPE_AABBS_KHR: u32 = 1;
pub(crate) const VK_GEOMETRY_TYPE_INSTANCES_KHR: u32 = 2;
pub(crate) const VK_GEOMETRY_OPAQUE_BIT_KHR: u32 = 1;
pub(crate) const VK_BUILD_ACCELERATION_STRUCTURE_PREFER_FAST_TRACE_BIT_KHR: u32 = 4;
pub(crate) const VK_BUILD_ACCELERATION_STRUCTURE_MODE_BUILD_KHR: u32 = 0;
pub(crate) const VK_ACCELERATION_STRUCTURE_BUILD_TYPE_DEVICE_KHR: u32 = 1;
pub(crate) const VK_GEOMETRY_INSTANCE_TRIANGLE_FACING_CULL_DISABLE_BIT_KHR: u32 = 1;
pub(crate) const VK_GEOMETRY_INSTANCE_FORCE_OPAQUE_BIT_KHR: u32 = 4;
pub(crate) const VK_RAY_TRACING_SHADER_GROUP_TYPE_GENERAL_KHR: u32 = 0;
pub(crate) const VK_RAY_TRACING_SHADER_GROUP_TYPE_TRIANGLES_HIT_GROUP_KHR: u32 = 1;
pub(crate) const VK_RAY_TRACING_SHADER_GROUP_TYPE_PROCEDURAL_HIT_GROUP_KHR: u32 = 2;
pub(crate) const VK_SHADER_UNUSED_KHR: u32 = 4294967295;
pub(crate) const VK_ATTACHMENT_STORE_OP_DONT_CARE: u32 = 1;
pub(crate) const VK_STENCIL_OP_KEEP: u32 = 0;
pub(crate) const VK_LOGIC_OP_COPY: u32 = 3;
pub(crate) const VK_DEPENDENCY_BY_REGION_BIT: u32 = 1;
pub(crate) const VK_REMAINING_MIP_LEVELS: u32 = 4294967295;
pub(crate) const VK_REMAINING_ARRAY_LAYERS: u32 = 4294967295;
pub(crate) const VK_QUEUE_FAMILY_IGNORED: u32 = 4294967295;
pub(crate) const VK_WHOLE_SIZE: u64 = 18446744073709551615;
pub(crate) const VK_TRUE: u32 = 1;
pub(crate) const VK_FALSE: u32 = 0;
pub(crate) const VK_VALIDATION_FEATURE_ENABLE_SYNCHRONIZATION_VALIDATION_EXT: u32 = 4;
pub(crate) const VK_DEBUG_UTILS_MESSAGE_SEVERITY_WARNING_BIT_EXT: u32 = 256;
pub(crate) const VK_DEBUG_UTILS_MESSAGE_SEVERITY_ERROR_BIT_EXT: u32 = 4096;
pub(crate) const VK_DEBUG_UTILS_MESSAGE_TYPE_VALIDATION_BIT_EXT: u32 = 2;
pub(crate) const VK_DEBUG_UTILS_MESSAGE_TYPE_GENERAL_BIT_EXT: u32 = 1;
pub(crate) const VK_API_VERSION_1_3_VALUE: u32 = (1 << 22) | (3 << 12);
pub(crate) const VK_NULL_HANDLE: u64 = 0;
pub(crate) type PFN_vkCreateInstance = unsafe extern "system" fn(
    p_create_info: *const VkInstanceCreateInfo,
    p_allocator: *const VkAllocationCallbacks,
    p_instance: *mut *mut c_void,
) -> i32;
pub(crate) type PFN_vkEnumerateInstanceExtensionProperties = unsafe extern "system" fn(
    p_layer_name: *const c_char,
    p_property_count: *mut u32,
    p_properties: *mut VkExtensionProperties,
) -> i32;
pub(crate) type PFN_vkEnumerateInstanceLayerProperties = unsafe extern "system" fn(
    p_property_count: *mut u32,
    p_properties: *mut VkLayerProperties,
) -> i32;
pub(crate) type PFN_vkDestroyInstance =
    unsafe extern "system" fn(instance: *mut c_void, p_allocator: *const VkAllocationCallbacks);
pub(crate) type PFN_vkEnumeratePhysicalDevices = unsafe extern "system" fn(
    instance: *mut c_void,
    p_physical_device_count: *mut u32,
    p_physical_devices: *mut *mut c_void,
) -> i32;
pub(crate) type PFN_vkGetPhysicalDeviceProperties2 = unsafe extern "system" fn(
    physical_device: *mut c_void,
    p_properties: *mut VkPhysicalDeviceProperties2,
);
pub(crate) type PFN_vkGetPhysicalDeviceFeatures2 = unsafe extern "system" fn(
    physical_device: *mut c_void,
    p_features: *mut VkPhysicalDeviceFeatures2,
);
pub(crate) type PFN_vkGetPhysicalDeviceQueueFamilyProperties = unsafe extern "system" fn(
    physical_device: *mut c_void,
    p_queue_family_property_count: *mut u32,
    p_queue_family_properties: *mut VkQueueFamilyProperties,
);
pub(crate) type PFN_vkGetPhysicalDeviceMemoryProperties = unsafe extern "system" fn(
    physical_device: *mut c_void,
    p_memory_properties: *mut VkPhysicalDeviceMemoryProperties,
);
pub(crate) type PFN_vkEnumerateDeviceExtensionProperties = unsafe extern "system" fn(
    physical_device: *mut c_void,
    p_layer_name: *const c_char,
    p_property_count: *mut u32,
    p_properties: *mut VkExtensionProperties,
) -> i32;
pub(crate) type PFN_vkCreateDevice = unsafe extern "system" fn(
    physical_device: *mut c_void,
    p_create_info: *const VkDeviceCreateInfo,
    p_allocator: *const VkAllocationCallbacks,
    p_device: *mut *mut c_void,
) -> i32;
pub(crate) type PFN_vkGetDeviceProcAddr =
    unsafe extern "system" fn(
        device: *mut c_void,
        p_name: *const c_char,
    ) -> Option<unsafe extern "system" fn()>;
pub(crate) type PFN_vkGetPhysicalDeviceSurfaceSupportKHR = unsafe extern "system" fn(
    physical_device: *mut c_void,
    queue_family_index: u32,
    surface: u64,
    p_supported: *mut u32,
) -> i32;
pub(crate) type PFN_vkGetPhysicalDeviceSurfaceCapabilitiesKHR = unsafe extern "system" fn(
    physical_device: *mut c_void,
    surface: u64,
    p_surface_capabilities: *mut VkSurfaceCapabilitiesKHR,
) -> i32;
pub(crate) type PFN_vkGetPhysicalDeviceSurfaceFormatsKHR = unsafe extern "system" fn(
    physical_device: *mut c_void,
    surface: u64,
    p_surface_format_count: *mut u32,
    p_surface_formats: *mut VkSurfaceFormatKHR,
) -> i32;
pub(crate) type PFN_vkGetPhysicalDeviceSurfacePresentModesKHR = unsafe extern "system" fn(
    physical_device: *mut c_void,
    surface: u64,
    p_present_mode_count: *mut u32,
    p_present_modes: *mut u32,
) -> i32;
pub(crate) type PFN_vkDestroySurfaceKHR = unsafe extern "system" fn(
    instance: *mut c_void,
    surface: u64,
    p_allocator: *const VkAllocationCallbacks,
);
pub(crate) type PFN_vkCreateWaylandSurfaceKHR = unsafe extern "system" fn(
    instance: *mut c_void,
    p_create_info: *const VkWaylandSurfaceCreateInfoKHR,
    p_allocator: *const VkAllocationCallbacks,
    p_surface: *mut u64,
) -> i32;
pub(crate) type PFN_vkCreateXlibSurfaceKHR = unsafe extern "system" fn(
    instance: *mut c_void,
    p_create_info: *const VkXlibSurfaceCreateInfoKHR,
    p_allocator: *const VkAllocationCallbacks,
    p_surface: *mut u64,
) -> i32;
pub(crate) type PFN_vkGetPhysicalDeviceFormatProperties = unsafe extern "system" fn(
    physical_device: *mut c_void,
    format: u32,
    p_format_properties: *mut VkFormatProperties,
);
pub(crate) type PFN_vkDestroyDevice =
    unsafe extern "system" fn(device: *mut c_void, p_allocator: *const VkAllocationCallbacks);
pub(crate) type PFN_vkGetDeviceQueue = unsafe extern "system" fn(
    device: *mut c_void,
    queue_family_index: u32,
    queue_index: u32,
    p_queue: *mut *mut c_void,
);
pub(crate) type PFN_vkDeviceWaitIdle = unsafe extern "system" fn(device: *mut c_void) -> i32;
pub(crate) type PFN_vkQueueSubmit2 = unsafe extern "system" fn(
    queue: *mut c_void,
    submit_count: u32,
    p_submits: *const VkSubmitInfo2,
    fence: u64,
) -> i32;
pub(crate) type PFN_vkQueuePresentKHR =
    unsafe extern "system" fn(queue: *mut c_void, p_present_info: *const VkPresentInfoKHR) -> i32;
pub(crate) type PFN_vkCreateBuffer = unsafe extern "system" fn(
    device: *mut c_void,
    p_create_info: *const VkBufferCreateInfo,
    p_allocator: *const VkAllocationCallbacks,
    p_buffer: *mut u64,
) -> i32;
pub(crate) type PFN_vkDestroyBuffer = unsafe extern "system" fn(
    device: *mut c_void,
    buffer: u64,
    p_allocator: *const VkAllocationCallbacks,
);
pub(crate) type PFN_vkGetBufferMemoryRequirements = unsafe extern "system" fn(
    device: *mut c_void,
    buffer: u64,
    p_memory_requirements: *mut VkMemoryRequirements,
);
pub(crate) type PFN_vkAllocateMemory = unsafe extern "system" fn(
    device: *mut c_void,
    p_allocate_info: *const VkMemoryAllocateInfo,
    p_allocator: *const VkAllocationCallbacks,
    p_memory: *mut u64,
) -> i32;
pub(crate) type PFN_vkFreeMemory = unsafe extern "system" fn(
    device: *mut c_void,
    memory: u64,
    p_allocator: *const VkAllocationCallbacks,
);
pub(crate) type PFN_vkBindBufferMemory = unsafe extern "system" fn(
    device: *mut c_void,
    buffer: u64,
    memory: u64,
    memory_offset: u64,
) -> i32;
pub(crate) type PFN_vkMapMemory = unsafe extern "system" fn(
    device: *mut c_void,
    memory: u64,
    offset: u64,
    size: u64,
    flags: u32,
    pp_data: *mut *mut c_void,
) -> i32;
pub(crate) type PFN_vkUnmapMemory = unsafe extern "system" fn(device: *mut c_void, memory: u64);
pub(crate) type PFN_vkFlushMappedMemoryRanges = unsafe extern "system" fn(
    device: *mut c_void,
    memory_range_count: u32,
    p_memory_ranges: *const VkMappedMemoryRange,
) -> i32;
pub(crate) type PFN_vkInvalidateMappedMemoryRanges = unsafe extern "system" fn(
    device: *mut c_void,
    memory_range_count: u32,
    p_memory_ranges: *const VkMappedMemoryRange,
) -> i32;
pub(crate) type PFN_vkGetBufferDeviceAddress =
    unsafe extern "system" fn(device: *mut c_void, p_info: *const VkBufferDeviceAddressInfo) -> u64;
pub(crate) type PFN_vkCreateImage = unsafe extern "system" fn(
    device: *mut c_void,
    p_create_info: *const VkImageCreateInfo,
    p_allocator: *const VkAllocationCallbacks,
    p_image: *mut u64,
) -> i32;
pub(crate) type PFN_vkDestroyImage = unsafe extern "system" fn(
    device: *mut c_void,
    image: u64,
    p_allocator: *const VkAllocationCallbacks,
);
pub(crate) type PFN_vkGetImageMemoryRequirements = unsafe extern "system" fn(
    device: *mut c_void,
    image: u64,
    p_memory_requirements: *mut VkMemoryRequirements,
);
pub(crate) type PFN_vkBindImageMemory = unsafe extern "system" fn(
    device: *mut c_void,
    image: u64,
    memory: u64,
    memory_offset: u64,
) -> i32;
pub(crate) type PFN_vkCreateImageView = unsafe extern "system" fn(
    device: *mut c_void,
    p_create_info: *const VkImageViewCreateInfo,
    p_allocator: *const VkAllocationCallbacks,
    p_view: *mut u64,
) -> i32;
pub(crate) type PFN_vkDestroyImageView = unsafe extern "system" fn(
    device: *mut c_void,
    image_view: u64,
    p_allocator: *const VkAllocationCallbacks,
);
pub(crate) type PFN_vkCreateSampler = unsafe extern "system" fn(
    device: *mut c_void,
    p_create_info: *const VkSamplerCreateInfo,
    p_allocator: *const VkAllocationCallbacks,
    p_sampler: *mut u64,
) -> i32;
pub(crate) type PFN_vkDestroySampler = unsafe extern "system" fn(
    device: *mut c_void,
    sampler: u64,
    p_allocator: *const VkAllocationCallbacks,
);
pub(crate) type PFN_vkCreateShaderModule = unsafe extern "system" fn(
    device: *mut c_void,
    p_create_info: *const VkShaderModuleCreateInfo,
    p_allocator: *const VkAllocationCallbacks,
    p_shader_module: *mut u64,
) -> i32;
pub(crate) type PFN_vkDestroyShaderModule = unsafe extern "system" fn(
    device: *mut c_void,
    shader_module: u64,
    p_allocator: *const VkAllocationCallbacks,
);
pub(crate) type PFN_vkCreateDescriptorSetLayout = unsafe extern "system" fn(
    device: *mut c_void,
    p_create_info: *const VkDescriptorSetLayoutCreateInfo,
    p_allocator: *const VkAllocationCallbacks,
    p_set_layout: *mut u64,
) -> i32;
pub(crate) type PFN_vkDestroyDescriptorSetLayout = unsafe extern "system" fn(
    device: *mut c_void,
    descriptor_set_layout: u64,
    p_allocator: *const VkAllocationCallbacks,
);
pub(crate) type PFN_vkCreatePipelineLayout = unsafe extern "system" fn(
    device: *mut c_void,
    p_create_info: *const VkPipelineLayoutCreateInfo,
    p_allocator: *const VkAllocationCallbacks,
    p_pipeline_layout: *mut u64,
) -> i32;
pub(crate) type PFN_vkDestroyPipelineLayout = unsafe extern "system" fn(
    device: *mut c_void,
    pipeline_layout: u64,
    p_allocator: *const VkAllocationCallbacks,
);
pub(crate) type PFN_vkCreateComputePipelines = unsafe extern "system" fn(
    device: *mut c_void,
    pipeline_cache: u64,
    create_info_count: u32,
    p_create_infos: *const VkComputePipelineCreateInfo,
    p_allocator: *const VkAllocationCallbacks,
    p_pipelines: *mut u64,
) -> i32;
pub(crate) type PFN_vkCreateGraphicsPipelines = unsafe extern "system" fn(
    device: *mut c_void,
    pipeline_cache: u64,
    create_info_count: u32,
    p_create_infos: *const VkGraphicsPipelineCreateInfo,
    p_allocator: *const VkAllocationCallbacks,
    p_pipelines: *mut u64,
) -> i32;
pub(crate) type PFN_vkCreateRayTracingPipelinesKHR = unsafe extern "system" fn(
    device: *mut c_void,
    deferred_operation: u64,
    pipeline_cache: u64,
    create_info_count: u32,
    p_create_infos: *const VkRayTracingPipelineCreateInfoKHR,
    p_allocator: *const VkAllocationCallbacks,
    p_pipelines: *mut u64,
) -> i32;
pub(crate) type PFN_vkGetRayTracingShaderGroupHandlesKHR = unsafe extern "system" fn(
    device: *mut c_void,
    pipeline: u64,
    first_group: u32,
    group_count: u32,
    data_size: usize,
    p_data: *mut c_void,
) -> i32;
pub(crate) type PFN_vkDestroyPipeline = unsafe extern "system" fn(
    device: *mut c_void,
    pipeline: u64,
    p_allocator: *const VkAllocationCallbacks,
);
pub(crate) type PFN_vkCreateCommandPool = unsafe extern "system" fn(
    device: *mut c_void,
    p_create_info: *const VkCommandPoolCreateInfo,
    p_allocator: *const VkAllocationCallbacks,
    p_command_pool: *mut u64,
) -> i32;
pub(crate) type PFN_vkResetCommandPool = unsafe extern "system" fn(*mut c_void, u64, u32) -> i32;
pub(crate) type PFN_vkDestroyCommandPool = unsafe extern "system" fn(
    device: *mut c_void,
    command_pool: u64,
    p_allocator: *const VkAllocationCallbacks,
);
pub(crate) type PFN_vkAllocateCommandBuffers = unsafe extern "system" fn(
    device: *mut c_void,
    p_allocate_info: *const VkCommandBufferAllocateInfo,
    p_command_buffers: *mut *mut c_void,
) -> i32;
pub(crate) type PFN_vkBeginCommandBuffer = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    p_begin_info: *const VkCommandBufferBeginInfo,
) -> i32;
pub(crate) type PFN_vkEndCommandBuffer =
    unsafe extern "system" fn(command_buffer: *mut c_void) -> i32;
pub(crate) type PFN_vkCmdBindPipeline =
    unsafe extern "system" fn(command_buffer: *mut c_void, pipeline_bind_point: u32, pipeline: u64);
pub(crate) type PFN_vkCmdPushDescriptorSetKHR = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    pipeline_bind_point: u32,
    layout: u64,
    set: u32,
    descriptor_write_count: u32,
    p_descriptor_writes: *const VkWriteDescriptorSet,
);
pub(crate) type PFN_vkCmdPushConstants = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    layout: u64,
    stage_flags: u32,
    offset: u32,
    size: u32,
    p_values: *const c_void,
);
pub(crate) type PFN_vkCmdDispatch = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    group_count_x: u32,
    group_count_y: u32,
    group_count_z: u32,
);
pub(crate) type PFN_vkCmdDispatchIndirect =
    unsafe extern "system" fn(command_buffer: *mut c_void, buffer: u64, offset: u64);
pub(crate) type PFN_vkCmdDraw = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    vertex_count: u32,
    instance_count: u32,
    first_vertex: u32,
    first_instance: u32,
);
pub(crate) type PFN_vkCmdDrawIndexed = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    vertex_offset: i32,
    first_instance: u32,
);
pub(crate) type PFN_vkCmdDrawIndirect = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    buffer: u64,
    offset: u64,
    draw_count: u32,
    stride: u32,
);
pub(crate) type PFN_vkCmdBindVertexBuffers = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    first_binding: u32,
    binding_count: u32,
    p_buffers: *const u64,
    p_offsets: *const u64,
);
pub(crate) type PFN_vkCmdBindIndexBuffer = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    buffer: u64,
    offset: u64,
    index_type: u32,
);
pub(crate) type PFN_vkCmdSetViewport = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    first_viewport: u32,
    viewport_count: u32,
    p_viewports: *const VkViewport,
);
pub(crate) type PFN_vkCmdSetScissor = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    first_scissor: u32,
    scissor_count: u32,
    p_scissors: *const VkRect2D,
);
pub(crate) type PFN_vkCmdBeginRendering = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    p_rendering_info: *const VkRenderingInfo,
);
pub(crate) type PFN_vkCmdEndRendering = unsafe extern "system" fn(command_buffer: *mut c_void);
pub(crate) type PFN_vkCmdCopyBuffer = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    src_buffer: u64,
    dst_buffer: u64,
    region_count: u32,
    p_regions: *const VkBufferCopy,
);
pub(crate) type PFN_vkCmdCopyBufferToImage = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    src_buffer: u64,
    dst_image: u64,
    dst_image_layout: u32,
    region_count: u32,
    p_regions: *const VkBufferImageCopy,
);
pub(crate) type PFN_vkCmdCopyImageToBuffer = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    src_image: u64,
    src_image_layout: u32,
    dst_buffer: u64,
    region_count: u32,
    p_regions: *const VkBufferImageCopy,
);
pub(crate) type PFN_vkCmdBlitImage = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    src_image: u64,
    src_image_layout: u32,
    dst_image: u64,
    dst_image_layout: u32,
    region_count: u32,
    p_regions: *const VkImageBlit,
    filter: u32,
);
pub(crate) type PFN_vkQueueWaitIdle = unsafe extern "system" fn(queue: *mut c_void) -> i32;
pub(crate) type PFN_vkCreateDebugUtilsMessengerEXT = unsafe extern "system" fn(
    instance: *mut c_void,
    p_create_info: *const VkDebugUtilsMessengerCreateInfoEXT,
    p_allocator: *const VkAllocationCallbacks,
    p_messenger: *mut u64,
) -> i32;
pub(crate) type PFN_vkDestroyDebugUtilsMessengerEXT = unsafe extern "system" fn(
    instance: *mut c_void,
    messenger: u64,
    p_allocator: *const VkAllocationCallbacks,
);
pub(crate) type PFN_vkCmdPipelineBarrier2 = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    p_dependency_info: *const VkDependencyInfo,
);
pub(crate) type PFN_vkCmdTraceRaysKHR = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    p_raygen_shader_binding_table: *const VkStridedDeviceAddressRegionKHR,
    p_miss_shader_binding_table: *const VkStridedDeviceAddressRegionKHR,
    p_hit_shader_binding_table: *const VkStridedDeviceAddressRegionKHR,
    p_callable_shader_binding_table: *const VkStridedDeviceAddressRegionKHR,
    width: u32,
    height: u32,
    depth: u32,
);
pub(crate) type PFN_vkCmdBuildAccelerationStructuresKHR = unsafe extern "system" fn(
    command_buffer: *mut c_void,
    info_count: u32,
    p_infos: *const VkAccelerationStructureBuildGeometryInfoKHR,
    pp_build_range_infos: *const *const VkAccelerationStructureBuildRangeInfoKHR,
);
pub(crate) type PFN_vkGetAccelerationStructureBuildSizesKHR = unsafe extern "system" fn(
    device: *mut c_void,
    build_type: u32,
    p_build_info: *const VkAccelerationStructureBuildGeometryInfoKHR,
    p_max_primitive_counts: *const u32,
    p_size_info: *mut VkAccelerationStructureBuildSizesInfoKHR,
);
pub(crate) type PFN_vkCreateAccelerationStructureKHR = unsafe extern "system" fn(
    device: *mut c_void,
    p_create_info: *const VkAccelerationStructureCreateInfoKHR,
    p_allocator: *const VkAllocationCallbacks,
    p_acceleration_structure: *mut u64,
) -> i32;
pub(crate) type PFN_vkDestroyAccelerationStructureKHR = unsafe extern "system" fn(
    device: *mut c_void,
    acceleration_structure: u64,
    p_allocator: *const VkAllocationCallbacks,
);
pub(crate) type PFN_vkGetAccelerationStructureDeviceAddressKHR = unsafe extern "system" fn(
    device: *mut c_void,
    p_info: *const VkAccelerationStructureDeviceAddressInfoKHR,
) -> u64;
pub(crate) type PFN_vkCreateSemaphore = unsafe extern "system" fn(
    device: *mut c_void,
    p_create_info: *const VkSemaphoreCreateInfo,
    p_allocator: *const VkAllocationCallbacks,
    p_semaphore: *mut u64,
) -> i32;
pub(crate) type PFN_vkDestroySemaphore = unsafe extern "system" fn(
    device: *mut c_void,
    semaphore: u64,
    p_allocator: *const VkAllocationCallbacks,
);
pub(crate) type PFN_vkWaitSemaphores = unsafe extern "system" fn(
    device: *mut c_void,
    p_wait_info: *const VkSemaphoreWaitInfo,
    timeout: u64,
) -> i32;
pub(crate) type PFN_vkGetSemaphoreCounterValue =
    unsafe extern "system" fn(device: *mut c_void, semaphore: u64, p_value: *mut u64) -> i32;
pub(crate) type PFN_vkCreateSwapchainKHR = unsafe extern "system" fn(
    device: *mut c_void,
    p_create_info: *const VkSwapchainCreateInfoKHR,
    p_allocator: *const VkAllocationCallbacks,
    p_swapchain: *mut u64,
) -> i32;
pub(crate) type PFN_vkDestroySwapchainKHR = unsafe extern "system" fn(
    device: *mut c_void,
    swapchain: u64,
    p_allocator: *const VkAllocationCallbacks,
);
pub(crate) type PFN_vkGetSwapchainImagesKHR = unsafe extern "system" fn(
    device: *mut c_void,
    swapchain: u64,
    p_swapchain_image_count: *mut u32,
    p_swapchain_images: *mut u64,
) -> i32;
pub(crate) type PFN_vkAcquireNextImageKHR = unsafe extern "system" fn(
    device: *mut c_void,
    swapchain: u64,
    timeout: u64,
    semaphore: u64,
    fence: u64,
    p_image_index: *mut u32,
) -> i32;
pub(crate) struct GlobalFns {
    create_instance_fn: Option<PFN_vkCreateInstance>,
    enumerate_instance_extension_properties_fn: Option<PFN_vkEnumerateInstanceExtensionProperties>,
    enumerate_instance_layer_properties_fn: Option<PFN_vkEnumerateInstanceLayerProperties>,
}

impl GlobalFns {
    /// # Safety
    /// `get` must be the `vkGet*ProcAddr` of `handle`, and `handle` must be valid.
    pub(crate) unsafe fn load(
        get: unsafe extern "system" fn(
            *mut c_void,
            *const c_char,
        ) -> Option<unsafe extern "system" fn()>,
        handle: *mut c_void,
    ) -> Self {
        Self {
            create_instance_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateInstance>>(
                    get(handle, c"vkCreateInstance".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            enumerate_instance_extension_properties_fn: unsafe {
                std::mem::transmute::<
                    *const c_void,
                    Option<PFN_vkEnumerateInstanceExtensionProperties>,
                >(
                    get(handle, c"vkEnumerateInstanceExtensionProperties".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            enumerate_instance_layer_properties_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkEnumerateInstanceLayerProperties>>(
                    get(handle, c"vkEnumerateInstanceLayerProperties".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
        }
    }

    pub(crate) unsafe fn create_instance(
        &self,
        p_create_info: *const VkInstanceCreateInfo,
        p_allocator: *const VkAllocationCallbacks,
        p_instance: *mut *mut c_void,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateInstance`.
        unsafe {
            (self
                .create_instance_fn
                .expect("vkCreateInstance is not loaded"))(
                p_create_info, p_allocator, p_instance
            )
        }
    }
    pub(crate) fn has_create_instance(&self) -> bool {
        self.create_instance_fn.is_some()
    }
    pub(crate) unsafe fn enumerate_instance_extension_properties(
        &self,
        p_layer_name: *const c_char,
        p_property_count: *mut u32,
        p_properties: *mut VkExtensionProperties,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkEnumerateInstanceExtensionProperties`.
        unsafe {
            (self
                .enumerate_instance_extension_properties_fn
                .expect("vkEnumerateInstanceExtensionProperties is not loaded"))(
                p_layer_name,
                p_property_count,
                p_properties,
            )
        }
    }
    pub(crate) fn has_enumerate_instance_extension_properties(&self) -> bool {
        self.enumerate_instance_extension_properties_fn.is_some()
    }
    pub(crate) unsafe fn enumerate_instance_layer_properties(
        &self,
        p_property_count: *mut u32,
        p_properties: *mut VkLayerProperties,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkEnumerateInstanceLayerProperties`.
        unsafe {
            (self
                .enumerate_instance_layer_properties_fn
                .expect("vkEnumerateInstanceLayerProperties is not loaded"))(
                p_property_count,
                p_properties,
            )
        }
    }
    pub(crate) fn has_enumerate_instance_layer_properties(&self) -> bool {
        self.enumerate_instance_layer_properties_fn.is_some()
    }
}
pub(crate) struct InstanceFns {
    destroy_instance_fn: Option<PFN_vkDestroyInstance>,
    enumerate_physical_devices_fn: Option<PFN_vkEnumeratePhysicalDevices>,
    get_physical_device_properties2_fn: Option<PFN_vkGetPhysicalDeviceProperties2>,
    get_physical_device_features2_fn: Option<PFN_vkGetPhysicalDeviceFeatures2>,
    get_physical_device_queue_family_properties_fn:
        Option<PFN_vkGetPhysicalDeviceQueueFamilyProperties>,
    get_physical_device_memory_properties_fn: Option<PFN_vkGetPhysicalDeviceMemoryProperties>,
    enumerate_device_extension_properties_fn: Option<PFN_vkEnumerateDeviceExtensionProperties>,
    create_device_fn: Option<PFN_vkCreateDevice>,
    get_physical_device_surface_support_khr_fn: Option<PFN_vkGetPhysicalDeviceSurfaceSupportKHR>,
    get_physical_device_surface_capabilities_khr_fn:
        Option<PFN_vkGetPhysicalDeviceSurfaceCapabilitiesKHR>,
    get_physical_device_surface_formats_khr_fn: Option<PFN_vkGetPhysicalDeviceSurfaceFormatsKHR>,
    get_physical_device_surface_present_modes_khr_fn:
        Option<PFN_vkGetPhysicalDeviceSurfacePresentModesKHR>,
    destroy_surface_khr_fn: Option<PFN_vkDestroySurfaceKHR>,
    create_wayland_surface_khr_fn: Option<PFN_vkCreateWaylandSurfaceKHR>,
    create_xlib_surface_khr_fn: Option<PFN_vkCreateXlibSurfaceKHR>,
    get_physical_device_format_properties_fn: Option<PFN_vkGetPhysicalDeviceFormatProperties>,
    create_debug_utils_messenger_ext_fn: Option<PFN_vkCreateDebugUtilsMessengerEXT>,
    destroy_debug_utils_messenger_ext_fn: Option<PFN_vkDestroyDebugUtilsMessengerEXT>,
}

impl InstanceFns {
    /// # Safety
    /// `get` must be the `vkGet*ProcAddr` of `handle`, and `handle` must be valid.
    pub(crate) unsafe fn load(
        get: unsafe extern "system" fn(
            VkInstance,
            *const c_char,
        ) -> Option<unsafe extern "system" fn()>,
        handle: VkInstance,
    ) -> Self {
        Self {
            destroy_instance_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkDestroyInstance>>(
                    get(handle, c"vkDestroyInstance".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            enumerate_physical_devices_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkEnumeratePhysicalDevices>>(
                    get(handle, c"vkEnumeratePhysicalDevices".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_physical_device_properties2_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkGetPhysicalDeviceProperties2>>(
                    get(handle, c"vkGetPhysicalDeviceProperties2".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_physical_device_features2_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkGetPhysicalDeviceFeatures2>>(
                    get(handle, c"vkGetPhysicalDeviceFeatures2".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_physical_device_queue_family_properties_fn: unsafe {
                std::mem::transmute::<
                    *const c_void,
                    Option<PFN_vkGetPhysicalDeviceQueueFamilyProperties>,
                >(
                    get(handle, c"vkGetPhysicalDeviceQueueFamilyProperties".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_physical_device_memory_properties_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkGetPhysicalDeviceMemoryProperties>>(
                    get(handle, c"vkGetPhysicalDeviceMemoryProperties".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            enumerate_device_extension_properties_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkEnumerateDeviceExtensionProperties>>(
                    get(handle, c"vkEnumerateDeviceExtensionProperties".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_device_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateDevice>>(
                    get(handle, c"vkCreateDevice".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_physical_device_surface_support_khr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkGetPhysicalDeviceSurfaceSupportKHR>>(
                    get(handle, c"vkGetPhysicalDeviceSurfaceSupportKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_physical_device_surface_capabilities_khr_fn: unsafe {
                std::mem::transmute::<
                    *const c_void,
                    Option<PFN_vkGetPhysicalDeviceSurfaceCapabilitiesKHR>,
                >(
                    get(
                        handle,
                        c"vkGetPhysicalDeviceSurfaceCapabilitiesKHR".as_ptr(),
                    )
                    .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_physical_device_surface_formats_khr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkGetPhysicalDeviceSurfaceFormatsKHR>>(
                    get(handle, c"vkGetPhysicalDeviceSurfaceFormatsKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_physical_device_surface_present_modes_khr_fn: unsafe {
                std::mem::transmute::<
                    *const c_void,
                    Option<PFN_vkGetPhysicalDeviceSurfacePresentModesKHR>,
                >(
                    get(
                        handle,
                        c"vkGetPhysicalDeviceSurfacePresentModesKHR".as_ptr(),
                    )
                    .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            destroy_surface_khr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkDestroySurfaceKHR>>(
                    get(handle, c"vkDestroySurfaceKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_wayland_surface_khr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateWaylandSurfaceKHR>>(
                    get(handle, c"vkCreateWaylandSurfaceKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_xlib_surface_khr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateXlibSurfaceKHR>>(
                    get(handle, c"vkCreateXlibSurfaceKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_physical_device_format_properties_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkGetPhysicalDeviceFormatProperties>>(
                    get(handle, c"vkGetPhysicalDeviceFormatProperties".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_debug_utils_messenger_ext_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateDebugUtilsMessengerEXT>>(
                    get(handle, c"vkCreateDebugUtilsMessengerEXT".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            destroy_debug_utils_messenger_ext_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkDestroyDebugUtilsMessengerEXT>>(
                    get(handle, c"vkDestroyDebugUtilsMessengerEXT".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
        }
    }

    pub(crate) unsafe fn destroy_instance(
        &self,
        instance: *mut c_void,
        p_allocator: *const VkAllocationCallbacks,
    ) {
        // SAFETY: the caller upholds the contract of `vkDestroyInstance`.
        unsafe {
            (self
                .destroy_instance_fn
                .expect("vkDestroyInstance is not loaded"))(instance, p_allocator)
        }
    }
    pub(crate) fn has_destroy_instance(&self) -> bool {
        self.destroy_instance_fn.is_some()
    }
    pub(crate) unsafe fn enumerate_physical_devices(
        &self,
        instance: *mut c_void,
        p_physical_device_count: *mut u32,
        p_physical_devices: *mut *mut c_void,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkEnumeratePhysicalDevices`.
        unsafe {
            (self
                .enumerate_physical_devices_fn
                .expect("vkEnumeratePhysicalDevices is not loaded"))(
                instance,
                p_physical_device_count,
                p_physical_devices,
            )
        }
    }
    pub(crate) fn has_enumerate_physical_devices(&self) -> bool {
        self.enumerate_physical_devices_fn.is_some()
    }
    pub(crate) unsafe fn get_physical_device_properties2(
        &self,
        physical_device: *mut c_void,
        p_properties: *mut VkPhysicalDeviceProperties2,
    ) {
        // SAFETY: the caller upholds the contract of `vkGetPhysicalDeviceProperties2`.
        unsafe {
            (self
                .get_physical_device_properties2_fn
                .expect("vkGetPhysicalDeviceProperties2 is not loaded"))(
                physical_device,
                p_properties,
            )
        }
    }
    pub(crate) fn has_get_physical_device_properties2(&self) -> bool {
        self.get_physical_device_properties2_fn.is_some()
    }
    pub(crate) unsafe fn get_physical_device_features2(
        &self,
        physical_device: *mut c_void,
        p_features: *mut VkPhysicalDeviceFeatures2,
    ) {
        // SAFETY: the caller upholds the contract of `vkGetPhysicalDeviceFeatures2`.
        unsafe {
            (self
                .get_physical_device_features2_fn
                .expect("vkGetPhysicalDeviceFeatures2 is not loaded"))(
                physical_device, p_features
            )
        }
    }
    pub(crate) fn has_get_physical_device_features2(&self) -> bool {
        self.get_physical_device_features2_fn.is_some()
    }
    pub(crate) unsafe fn get_physical_device_queue_family_properties(
        &self,
        physical_device: *mut c_void,
        p_queue_family_property_count: *mut u32,
        p_queue_family_properties: *mut VkQueueFamilyProperties,
    ) {
        // SAFETY: the caller upholds the contract of `vkGetPhysicalDeviceQueueFamilyProperties`.
        unsafe {
            (self
                .get_physical_device_queue_family_properties_fn
                .expect("vkGetPhysicalDeviceQueueFamilyProperties is not loaded"))(
                physical_device,
                p_queue_family_property_count,
                p_queue_family_properties,
            )
        }
    }
    pub(crate) fn has_get_physical_device_queue_family_properties(&self) -> bool {
        self.get_physical_device_queue_family_properties_fn
            .is_some()
    }
    pub(crate) unsafe fn get_physical_device_memory_properties(
        &self,
        physical_device: *mut c_void,
        p_memory_properties: *mut VkPhysicalDeviceMemoryProperties,
    ) {
        // SAFETY: the caller upholds the contract of `vkGetPhysicalDeviceMemoryProperties`.
        unsafe {
            (self
                .get_physical_device_memory_properties_fn
                .expect("vkGetPhysicalDeviceMemoryProperties is not loaded"))(
                physical_device,
                p_memory_properties,
            )
        }
    }
    pub(crate) fn has_get_physical_device_memory_properties(&self) -> bool {
        self.get_physical_device_memory_properties_fn.is_some()
    }
    pub(crate) unsafe fn enumerate_device_extension_properties(
        &self,
        physical_device: *mut c_void,
        p_layer_name: *const c_char,
        p_property_count: *mut u32,
        p_properties: *mut VkExtensionProperties,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkEnumerateDeviceExtensionProperties`.
        unsafe {
            (self
                .enumerate_device_extension_properties_fn
                .expect("vkEnumerateDeviceExtensionProperties is not loaded"))(
                physical_device,
                p_layer_name,
                p_property_count,
                p_properties,
            )
        }
    }
    pub(crate) fn has_enumerate_device_extension_properties(&self) -> bool {
        self.enumerate_device_extension_properties_fn.is_some()
    }
    pub(crate) unsafe fn create_device(
        &self,
        physical_device: *mut c_void,
        p_create_info: *const VkDeviceCreateInfo,
        p_allocator: *const VkAllocationCallbacks,
        p_device: *mut *mut c_void,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateDevice`.
        unsafe {
            (self.create_device_fn.expect("vkCreateDevice is not loaded"))(
                physical_device,
                p_create_info,
                p_allocator,
                p_device,
            )
        }
    }
    pub(crate) fn has_create_device(&self) -> bool {
        self.create_device_fn.is_some()
    }
    pub(crate) unsafe fn get_physical_device_surface_support_khr(
        &self,
        physical_device: *mut c_void,
        queue_family_index: u32,
        surface: u64,
        p_supported: *mut u32,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkGetPhysicalDeviceSurfaceSupportKHR`.
        unsafe {
            (self
                .get_physical_device_surface_support_khr_fn
                .expect("vkGetPhysicalDeviceSurfaceSupportKHR is not loaded"))(
                physical_device,
                queue_family_index,
                surface,
                p_supported,
            )
        }
    }
    pub(crate) fn has_get_physical_device_surface_support_khr(&self) -> bool {
        self.get_physical_device_surface_support_khr_fn.is_some()
    }
    pub(crate) unsafe fn get_physical_device_surface_capabilities_khr(
        &self,
        physical_device: *mut c_void,
        surface: u64,
        p_surface_capabilities: *mut VkSurfaceCapabilitiesKHR,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkGetPhysicalDeviceSurfaceCapabilitiesKHR`.
        unsafe {
            (self
                .get_physical_device_surface_capabilities_khr_fn
                .expect("vkGetPhysicalDeviceSurfaceCapabilitiesKHR is not loaded"))(
                physical_device,
                surface,
                p_surface_capabilities,
            )
        }
    }
    pub(crate) fn has_get_physical_device_surface_capabilities_khr(&self) -> bool {
        self.get_physical_device_surface_capabilities_khr_fn
            .is_some()
    }
    pub(crate) unsafe fn get_physical_device_surface_formats_khr(
        &self,
        physical_device: *mut c_void,
        surface: u64,
        p_surface_format_count: *mut u32,
        p_surface_formats: *mut VkSurfaceFormatKHR,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkGetPhysicalDeviceSurfaceFormatsKHR`.
        unsafe {
            (self
                .get_physical_device_surface_formats_khr_fn
                .expect("vkGetPhysicalDeviceSurfaceFormatsKHR is not loaded"))(
                physical_device,
                surface,
                p_surface_format_count,
                p_surface_formats,
            )
        }
    }
    pub(crate) fn has_get_physical_device_surface_formats_khr(&self) -> bool {
        self.get_physical_device_surface_formats_khr_fn.is_some()
    }
    pub(crate) unsafe fn get_physical_device_surface_present_modes_khr(
        &self,
        physical_device: *mut c_void,
        surface: u64,
        p_present_mode_count: *mut u32,
        p_present_modes: *mut u32,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkGetPhysicalDeviceSurfacePresentModesKHR`.
        unsafe {
            (self
                .get_physical_device_surface_present_modes_khr_fn
                .expect("vkGetPhysicalDeviceSurfacePresentModesKHR is not loaded"))(
                physical_device,
                surface,
                p_present_mode_count,
                p_present_modes,
            )
        }
    }
    pub(crate) fn has_get_physical_device_surface_present_modes_khr(&self) -> bool {
        self.get_physical_device_surface_present_modes_khr_fn
            .is_some()
    }
    pub(crate) unsafe fn destroy_surface_khr(
        &self,
        instance: *mut c_void,
        surface: u64,
        p_allocator: *const VkAllocationCallbacks,
    ) {
        // SAFETY: the caller upholds the contract of `vkDestroySurfaceKHR`.
        unsafe {
            (self
                .destroy_surface_khr_fn
                .expect("vkDestroySurfaceKHR is not loaded"))(
                instance, surface, p_allocator
            )
        }
    }
    pub(crate) fn has_destroy_surface_khr(&self) -> bool {
        self.destroy_surface_khr_fn.is_some()
    }
    pub(crate) unsafe fn create_wayland_surface_khr(
        &self,
        instance: *mut c_void,
        p_create_info: *const VkWaylandSurfaceCreateInfoKHR,
        p_allocator: *const VkAllocationCallbacks,
        p_surface: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateWaylandSurfaceKHR`.
        unsafe {
            (self
                .create_wayland_surface_khr_fn
                .expect("vkCreateWaylandSurfaceKHR is not loaded"))(
                instance,
                p_create_info,
                p_allocator,
                p_surface,
            )
        }
    }
    pub(crate) fn has_create_wayland_surface_khr(&self) -> bool {
        self.create_wayland_surface_khr_fn.is_some()
    }
    pub(crate) unsafe fn create_xlib_surface_khr(
        &self,
        instance: *mut c_void,
        p_create_info: *const VkXlibSurfaceCreateInfoKHR,
        p_allocator: *const VkAllocationCallbacks,
        p_surface: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateXlibSurfaceKHR`.
        unsafe {
            (self
                .create_xlib_surface_khr_fn
                .expect("vkCreateXlibSurfaceKHR is not loaded"))(
                instance,
                p_create_info,
                p_allocator,
                p_surface,
            )
        }
    }
    pub(crate) fn has_create_xlib_surface_khr(&self) -> bool {
        self.create_xlib_surface_khr_fn.is_some()
    }
    pub(crate) unsafe fn get_physical_device_format_properties(
        &self,
        physical_device: *mut c_void,
        format: u32,
        p_format_properties: *mut VkFormatProperties,
    ) {
        // SAFETY: the caller upholds the contract of `vkGetPhysicalDeviceFormatProperties`.
        unsafe {
            (self
                .get_physical_device_format_properties_fn
                .expect("vkGetPhysicalDeviceFormatProperties is not loaded"))(
                physical_device,
                format,
                p_format_properties,
            )
        }
    }
    pub(crate) fn has_get_physical_device_format_properties(&self) -> bool {
        self.get_physical_device_format_properties_fn.is_some()
    }
    pub(crate) unsafe fn create_debug_utils_messenger_ext(
        &self,
        instance: *mut c_void,
        p_create_info: *const VkDebugUtilsMessengerCreateInfoEXT,
        p_allocator: *const VkAllocationCallbacks,
        p_messenger: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateDebugUtilsMessengerEXT`.
        unsafe {
            (self
                .create_debug_utils_messenger_ext_fn
                .expect("vkCreateDebugUtilsMessengerEXT is not loaded"))(
                instance,
                p_create_info,
                p_allocator,
                p_messenger,
            )
        }
    }
    pub(crate) fn has_create_debug_utils_messenger_ext(&self) -> bool {
        self.create_debug_utils_messenger_ext_fn.is_some()
    }
    pub(crate) unsafe fn destroy_debug_utils_messenger_ext(
        &self,
        instance: *mut c_void,
        messenger: u64,
        p_allocator: *const VkAllocationCallbacks,
    ) {
        // SAFETY: the caller upholds the contract of `vkDestroyDebugUtilsMessengerEXT`.
        unsafe {
            (self
                .destroy_debug_utils_messenger_ext_fn
                .expect("vkDestroyDebugUtilsMessengerEXT is not loaded"))(
                instance,
                messenger,
                p_allocator,
            )
        }
    }
    pub(crate) fn has_destroy_debug_utils_messenger_ext(&self) -> bool {
        self.destroy_debug_utils_messenger_ext_fn.is_some()
    }
}
pub(crate) struct DeviceFns {
    get_device_proc_addr_fn: Option<PFN_vkGetDeviceProcAddr>,
    destroy_device_fn: Option<PFN_vkDestroyDevice>,
    get_device_queue_fn: Option<PFN_vkGetDeviceQueue>,
    device_wait_idle_fn: Option<PFN_vkDeviceWaitIdle>,
    queue_submit2_fn: Option<PFN_vkQueueSubmit2>,
    queue_present_khr_fn: Option<PFN_vkQueuePresentKHR>,
    create_buffer_fn: Option<PFN_vkCreateBuffer>,
    destroy_buffer_fn: Option<PFN_vkDestroyBuffer>,
    get_buffer_memory_requirements_fn: Option<PFN_vkGetBufferMemoryRequirements>,
    allocate_memory_fn: Option<PFN_vkAllocateMemory>,
    free_memory_fn: Option<PFN_vkFreeMemory>,
    bind_buffer_memory_fn: Option<PFN_vkBindBufferMemory>,
    map_memory_fn: Option<PFN_vkMapMemory>,
    unmap_memory_fn: Option<PFN_vkUnmapMemory>,
    flush_mapped_memory_ranges_fn: Option<PFN_vkFlushMappedMemoryRanges>,
    invalidate_mapped_memory_ranges_fn: Option<PFN_vkInvalidateMappedMemoryRanges>,
    get_buffer_device_address_fn: Option<PFN_vkGetBufferDeviceAddress>,
    create_image_fn: Option<PFN_vkCreateImage>,
    destroy_image_fn: Option<PFN_vkDestroyImage>,
    get_image_memory_requirements_fn: Option<PFN_vkGetImageMemoryRequirements>,
    bind_image_memory_fn: Option<PFN_vkBindImageMemory>,
    create_image_view_fn: Option<PFN_vkCreateImageView>,
    destroy_image_view_fn: Option<PFN_vkDestroyImageView>,
    create_sampler_fn: Option<PFN_vkCreateSampler>,
    destroy_sampler_fn: Option<PFN_vkDestroySampler>,
    create_shader_module_fn: Option<PFN_vkCreateShaderModule>,
    destroy_shader_module_fn: Option<PFN_vkDestroyShaderModule>,
    create_descriptor_set_layout_fn: Option<PFN_vkCreateDescriptorSetLayout>,
    destroy_descriptor_set_layout_fn: Option<PFN_vkDestroyDescriptorSetLayout>,
    create_pipeline_layout_fn: Option<PFN_vkCreatePipelineLayout>,
    destroy_pipeline_layout_fn: Option<PFN_vkDestroyPipelineLayout>,
    create_compute_pipelines_fn: Option<PFN_vkCreateComputePipelines>,
    create_graphics_pipelines_fn: Option<PFN_vkCreateGraphicsPipelines>,
    create_ray_tracing_pipelines_khr_fn: Option<PFN_vkCreateRayTracingPipelinesKHR>,
    get_ray_tracing_shader_group_handles_khr_fn: Option<PFN_vkGetRayTracingShaderGroupHandlesKHR>,
    destroy_pipeline_fn: Option<PFN_vkDestroyPipeline>,
    create_command_pool_fn: Option<PFN_vkCreateCommandPool>,
    destroy_command_pool_fn: Option<PFN_vkDestroyCommandPool>,
    reset_command_pool_fn: Option<PFN_vkResetCommandPool>,
    allocate_command_buffers_fn: Option<PFN_vkAllocateCommandBuffers>,
    begin_command_buffer_fn: Option<PFN_vkBeginCommandBuffer>,
    end_command_buffer_fn: Option<PFN_vkEndCommandBuffer>,
    cmd_bind_pipeline_fn: Option<PFN_vkCmdBindPipeline>,
    cmd_push_descriptor_set_khr_fn: Option<PFN_vkCmdPushDescriptorSetKHR>,
    cmd_push_constants_fn: Option<PFN_vkCmdPushConstants>,
    cmd_dispatch_fn: Option<PFN_vkCmdDispatch>,
    cmd_dispatch_indirect_fn: Option<PFN_vkCmdDispatchIndirect>,
    cmd_draw_fn: Option<PFN_vkCmdDraw>,
    cmd_draw_indexed_fn: Option<PFN_vkCmdDrawIndexed>,
    cmd_draw_indirect_fn: Option<PFN_vkCmdDrawIndirect>,
    cmd_bind_vertex_buffers_fn: Option<PFN_vkCmdBindVertexBuffers>,
    cmd_bind_index_buffer_fn: Option<PFN_vkCmdBindIndexBuffer>,
    cmd_set_viewport_fn: Option<PFN_vkCmdSetViewport>,
    cmd_set_scissor_fn: Option<PFN_vkCmdSetScissor>,
    cmd_begin_rendering_fn: Option<PFN_vkCmdBeginRendering>,
    cmd_end_rendering_fn: Option<PFN_vkCmdEndRendering>,
    cmd_copy_buffer_fn: Option<PFN_vkCmdCopyBuffer>,
    cmd_copy_buffer_to_image_fn: Option<PFN_vkCmdCopyBufferToImage>,
    cmd_copy_image_to_buffer_fn: Option<PFN_vkCmdCopyImageToBuffer>,
    cmd_blit_image_fn: Option<PFN_vkCmdBlitImage>,
    queue_wait_idle_fn: Option<PFN_vkQueueWaitIdle>,
    cmd_pipeline_barrier2_fn: Option<PFN_vkCmdPipelineBarrier2>,
    cmd_trace_rays_khr_fn: Option<PFN_vkCmdTraceRaysKHR>,
    cmd_build_acceleration_structures_khr_fn: Option<PFN_vkCmdBuildAccelerationStructuresKHR>,
    get_acceleration_structure_build_sizes_khr_fn:
        Option<PFN_vkGetAccelerationStructureBuildSizesKHR>,
    create_acceleration_structure_khr_fn: Option<PFN_vkCreateAccelerationStructureKHR>,
    destroy_acceleration_structure_khr_fn: Option<PFN_vkDestroyAccelerationStructureKHR>,
    get_acceleration_structure_device_address_khr_fn:
        Option<PFN_vkGetAccelerationStructureDeviceAddressKHR>,
    create_semaphore_fn: Option<PFN_vkCreateSemaphore>,
    destroy_semaphore_fn: Option<PFN_vkDestroySemaphore>,
    wait_semaphores_fn: Option<PFN_vkWaitSemaphores>,
    get_semaphore_counter_value_fn: Option<PFN_vkGetSemaphoreCounterValue>,
    create_swapchain_khr_fn: Option<PFN_vkCreateSwapchainKHR>,
    destroy_swapchain_khr_fn: Option<PFN_vkDestroySwapchainKHR>,
    get_swapchain_images_khr_fn: Option<PFN_vkGetSwapchainImagesKHR>,
    acquire_next_image_khr_fn: Option<PFN_vkAcquireNextImageKHR>,
}

impl DeviceFns {
    /// # Safety
    /// `get` must be the `vkGet*ProcAddr` of `handle`, and `handle` must be valid.
    pub(crate) unsafe fn load(
        get: unsafe extern "system" fn(
            VkDevice,
            *const c_char,
        ) -> Option<unsafe extern "system" fn()>,
        handle: VkDevice,
    ) -> Self {
        Self {
            get_device_proc_addr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkGetDeviceProcAddr>>(
                    get(handle, c"vkGetDeviceProcAddr".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            destroy_device_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkDestroyDevice>>(
                    get(handle, c"vkDestroyDevice".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_device_queue_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkGetDeviceQueue>>(
                    get(handle, c"vkGetDeviceQueue".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            device_wait_idle_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkDeviceWaitIdle>>(
                    get(handle, c"vkDeviceWaitIdle".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            queue_submit2_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkQueueSubmit2>>(
                    get(handle, c"vkQueueSubmit2".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            queue_present_khr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkQueuePresentKHR>>(
                    get(handle, c"vkQueuePresentKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_buffer_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateBuffer>>(
                    get(handle, c"vkCreateBuffer".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            destroy_buffer_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkDestroyBuffer>>(
                    get(handle, c"vkDestroyBuffer".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_buffer_memory_requirements_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkGetBufferMemoryRequirements>>(
                    get(handle, c"vkGetBufferMemoryRequirements".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            allocate_memory_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkAllocateMemory>>(
                    get(handle, c"vkAllocateMemory".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            free_memory_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkFreeMemory>>(
                    get(handle, c"vkFreeMemory".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            bind_buffer_memory_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkBindBufferMemory>>(
                    get(handle, c"vkBindBufferMemory".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            map_memory_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkMapMemory>>(
                    get(handle, c"vkMapMemory".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            unmap_memory_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkUnmapMemory>>(
                    get(handle, c"vkUnmapMemory".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            flush_mapped_memory_ranges_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkFlushMappedMemoryRanges>>(
                    get(handle, c"vkFlushMappedMemoryRanges".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            invalidate_mapped_memory_ranges_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkInvalidateMappedMemoryRanges>>(
                    get(handle, c"vkInvalidateMappedMemoryRanges".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_buffer_device_address_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkGetBufferDeviceAddress>>(
                    get(handle, c"vkGetBufferDeviceAddress".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_image_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateImage>>(
                    get(handle, c"vkCreateImage".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            destroy_image_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkDestroyImage>>(
                    get(handle, c"vkDestroyImage".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_image_memory_requirements_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkGetImageMemoryRequirements>>(
                    get(handle, c"vkGetImageMemoryRequirements".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            bind_image_memory_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkBindImageMemory>>(
                    get(handle, c"vkBindImageMemory".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_image_view_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateImageView>>(
                    get(handle, c"vkCreateImageView".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            destroy_image_view_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkDestroyImageView>>(
                    get(handle, c"vkDestroyImageView".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_sampler_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateSampler>>(
                    get(handle, c"vkCreateSampler".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            destroy_sampler_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkDestroySampler>>(
                    get(handle, c"vkDestroySampler".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_shader_module_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateShaderModule>>(
                    get(handle, c"vkCreateShaderModule".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            destroy_shader_module_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkDestroyShaderModule>>(
                    get(handle, c"vkDestroyShaderModule".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_descriptor_set_layout_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateDescriptorSetLayout>>(
                    get(handle, c"vkCreateDescriptorSetLayout".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            destroy_descriptor_set_layout_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkDestroyDescriptorSetLayout>>(
                    get(handle, c"vkDestroyDescriptorSetLayout".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_pipeline_layout_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreatePipelineLayout>>(
                    get(handle, c"vkCreatePipelineLayout".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            destroy_pipeline_layout_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkDestroyPipelineLayout>>(
                    get(handle, c"vkDestroyPipelineLayout".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_compute_pipelines_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateComputePipelines>>(
                    get(handle, c"vkCreateComputePipelines".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_graphics_pipelines_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateGraphicsPipelines>>(
                    get(handle, c"vkCreateGraphicsPipelines".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_ray_tracing_pipelines_khr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateRayTracingPipelinesKHR>>(
                    get(handle, c"vkCreateRayTracingPipelinesKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_ray_tracing_shader_group_handles_khr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkGetRayTracingShaderGroupHandlesKHR>>(
                    get(handle, c"vkGetRayTracingShaderGroupHandlesKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            destroy_pipeline_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkDestroyPipeline>>(
                    get(handle, c"vkDestroyPipeline".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_command_pool_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateCommandPool>>(
                    get(handle, c"vkCreateCommandPool".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            destroy_command_pool_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkDestroyCommandPool>>(
                    get(handle, c"vkDestroyCommandPool".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            reset_command_pool_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkResetCommandPool>>(
                    get(handle, c"vkResetCommandPool".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            allocate_command_buffers_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkAllocateCommandBuffers>>(
                    get(handle, c"vkAllocateCommandBuffers".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            begin_command_buffer_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkBeginCommandBuffer>>(
                    get(handle, c"vkBeginCommandBuffer".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            end_command_buffer_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkEndCommandBuffer>>(
                    get(handle, c"vkEndCommandBuffer".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_bind_pipeline_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdBindPipeline>>(
                    get(handle, c"vkCmdBindPipeline".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_push_descriptor_set_khr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdPushDescriptorSetKHR>>(
                    get(handle, c"vkCmdPushDescriptorSetKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_push_constants_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdPushConstants>>(
                    get(handle, c"vkCmdPushConstants".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_dispatch_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdDispatch>>(
                    get(handle, c"vkCmdDispatch".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_dispatch_indirect_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdDispatchIndirect>>(
                    get(handle, c"vkCmdDispatchIndirect".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_draw_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdDraw>>(
                    get(handle, c"vkCmdDraw".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_draw_indexed_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdDrawIndexed>>(
                    get(handle, c"vkCmdDrawIndexed".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_draw_indirect_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdDrawIndirect>>(
                    get(handle, c"vkCmdDrawIndirect".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_bind_vertex_buffers_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdBindVertexBuffers>>(
                    get(handle, c"vkCmdBindVertexBuffers".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_bind_index_buffer_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdBindIndexBuffer>>(
                    get(handle, c"vkCmdBindIndexBuffer".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_set_viewport_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdSetViewport>>(
                    get(handle, c"vkCmdSetViewport".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_set_scissor_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdSetScissor>>(
                    get(handle, c"vkCmdSetScissor".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_begin_rendering_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdBeginRendering>>(
                    get(handle, c"vkCmdBeginRendering".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_end_rendering_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdEndRendering>>(
                    get(handle, c"vkCmdEndRendering".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_copy_buffer_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdCopyBuffer>>(
                    get(handle, c"vkCmdCopyBuffer".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_copy_buffer_to_image_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdCopyBufferToImage>>(
                    get(handle, c"vkCmdCopyBufferToImage".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_copy_image_to_buffer_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdCopyImageToBuffer>>(
                    get(handle, c"vkCmdCopyImageToBuffer".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_blit_image_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdBlitImage>>(
                    get(handle, c"vkCmdBlitImage".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            queue_wait_idle_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkQueueWaitIdle>>(
                    get(handle, c"vkQueueWaitIdle".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_pipeline_barrier2_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdPipelineBarrier2>>(
                    get(handle, c"vkCmdPipelineBarrier2".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_trace_rays_khr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdTraceRaysKHR>>(
                    get(handle, c"vkCmdTraceRaysKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            cmd_build_acceleration_structures_khr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCmdBuildAccelerationStructuresKHR>>(
                    get(handle, c"vkCmdBuildAccelerationStructuresKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_acceleration_structure_build_sizes_khr_fn: unsafe {
                std::mem::transmute::<
                    *const c_void,
                    Option<PFN_vkGetAccelerationStructureBuildSizesKHR>,
                >(
                    get(handle, c"vkGetAccelerationStructureBuildSizesKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_acceleration_structure_khr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateAccelerationStructureKHR>>(
                    get(handle, c"vkCreateAccelerationStructureKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            destroy_acceleration_structure_khr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkDestroyAccelerationStructureKHR>>(
                    get(handle, c"vkDestroyAccelerationStructureKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_acceleration_structure_device_address_khr_fn: unsafe {
                std::mem::transmute::<
                    *const c_void,
                    Option<PFN_vkGetAccelerationStructureDeviceAddressKHR>,
                >(
                    get(
                        handle,
                        c"vkGetAccelerationStructureDeviceAddressKHR".as_ptr(),
                    )
                    .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_semaphore_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateSemaphore>>(
                    get(handle, c"vkCreateSemaphore".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            destroy_semaphore_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkDestroySemaphore>>(
                    get(handle, c"vkDestroySemaphore".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            wait_semaphores_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkWaitSemaphores>>(
                    get(handle, c"vkWaitSemaphores".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_semaphore_counter_value_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkGetSemaphoreCounterValue>>(
                    get(handle, c"vkGetSemaphoreCounterValue".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            create_swapchain_khr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkCreateSwapchainKHR>>(
                    get(handle, c"vkCreateSwapchainKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            destroy_swapchain_khr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkDestroySwapchainKHR>>(
                    get(handle, c"vkDestroySwapchainKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            get_swapchain_images_khr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkGetSwapchainImagesKHR>>(
                    get(handle, c"vkGetSwapchainImagesKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
            acquire_next_image_khr_fn: unsafe {
                std::mem::transmute::<*const c_void, Option<PFN_vkAcquireNextImageKHR>>(
                    get(handle, c"vkAcquireNextImageKHR".as_ptr())
                        .map_or(std::ptr::null(), |f| f as *const c_void),
                )
            },
        }
    }

    pub(crate) unsafe fn get_device_proc_addr(
        &self,
        device: *mut c_void,
        p_name: *const c_char,
    ) -> Option<unsafe extern "system" fn()> {
        // SAFETY: the caller upholds the contract of `vkGetDeviceProcAddr`.
        unsafe {
            (self
                .get_device_proc_addr_fn
                .expect("vkGetDeviceProcAddr is not loaded"))(device, p_name)
        }
    }
    pub(crate) fn has_get_device_proc_addr(&self) -> bool {
        self.get_device_proc_addr_fn.is_some()
    }
    pub(crate) unsafe fn destroy_device(
        &self,
        device: *mut c_void,
        p_allocator: *const VkAllocationCallbacks,
    ) {
        // SAFETY: the caller upholds the contract of `vkDestroyDevice`.
        unsafe {
            (self
                .destroy_device_fn
                .expect("vkDestroyDevice is not loaded"))(device, p_allocator)
        }
    }
    pub(crate) fn has_destroy_device(&self) -> bool {
        self.destroy_device_fn.is_some()
    }
    pub(crate) unsafe fn get_device_queue(
        &self,
        device: *mut c_void,
        queue_family_index: u32,
        queue_index: u32,
        p_queue: *mut *mut c_void,
    ) {
        // SAFETY: the caller upholds the contract of `vkGetDeviceQueue`.
        unsafe {
            (self
                .get_device_queue_fn
                .expect("vkGetDeviceQueue is not loaded"))(
                device,
                queue_family_index,
                queue_index,
                p_queue,
            )
        }
    }
    pub(crate) fn has_get_device_queue(&self) -> bool {
        self.get_device_queue_fn.is_some()
    }
    pub(crate) unsafe fn device_wait_idle(&self, device: *mut c_void) -> i32 {
        // SAFETY: the caller upholds the contract of `vkDeviceWaitIdle`.
        unsafe {
            (self
                .device_wait_idle_fn
                .expect("vkDeviceWaitIdle is not loaded"))(device)
        }
    }
    pub(crate) fn has_device_wait_idle(&self) -> bool {
        self.device_wait_idle_fn.is_some()
    }
    pub(crate) unsafe fn queue_submit2(
        &self,
        queue: *mut c_void,
        submit_count: u32,
        p_submits: *const VkSubmitInfo2,
        fence: u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkQueueSubmit2`.
        unsafe {
            (self.queue_submit2_fn.expect("vkQueueSubmit2 is not loaded"))(
                queue,
                submit_count,
                p_submits,
                fence,
            )
        }
    }
    pub(crate) fn has_queue_submit2(&self) -> bool {
        self.queue_submit2_fn.is_some()
    }
    pub(crate) unsafe fn queue_present_khr(
        &self,
        queue: *mut c_void,
        p_present_info: *const VkPresentInfoKHR,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkQueuePresentKHR`.
        unsafe {
            (self
                .queue_present_khr_fn
                .expect("vkQueuePresentKHR is not loaded"))(queue, p_present_info)
        }
    }
    pub(crate) fn has_queue_present_khr(&self) -> bool {
        self.queue_present_khr_fn.is_some()
    }
    pub(crate) unsafe fn create_buffer(
        &self,
        device: *mut c_void,
        p_create_info: *const VkBufferCreateInfo,
        p_allocator: *const VkAllocationCallbacks,
        p_buffer: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateBuffer`.
        unsafe {
            (self.create_buffer_fn.expect("vkCreateBuffer is not loaded"))(
                device,
                p_create_info,
                p_allocator,
                p_buffer,
            )
        }
    }
    pub(crate) fn has_create_buffer(&self) -> bool {
        self.create_buffer_fn.is_some()
    }
    pub(crate) unsafe fn destroy_buffer(
        &self,
        device: *mut c_void,
        buffer: u64,
        p_allocator: *const VkAllocationCallbacks,
    ) {
        // SAFETY: the caller upholds the contract of `vkDestroyBuffer`.
        unsafe {
            (self
                .destroy_buffer_fn
                .expect("vkDestroyBuffer is not loaded"))(device, buffer, p_allocator)
        }
    }
    pub(crate) fn has_destroy_buffer(&self) -> bool {
        self.destroy_buffer_fn.is_some()
    }
    pub(crate) unsafe fn get_buffer_memory_requirements(
        &self,
        device: *mut c_void,
        buffer: u64,
        p_memory_requirements: *mut VkMemoryRequirements,
    ) {
        // SAFETY: the caller upholds the contract of `vkGetBufferMemoryRequirements`.
        unsafe {
            (self
                .get_buffer_memory_requirements_fn
                .expect("vkGetBufferMemoryRequirements is not loaded"))(
                device,
                buffer,
                p_memory_requirements,
            )
        }
    }
    pub(crate) fn has_get_buffer_memory_requirements(&self) -> bool {
        self.get_buffer_memory_requirements_fn.is_some()
    }
    pub(crate) unsafe fn allocate_memory(
        &self,
        device: *mut c_void,
        p_allocate_info: *const VkMemoryAllocateInfo,
        p_allocator: *const VkAllocationCallbacks,
        p_memory: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkAllocateMemory`.
        unsafe {
            (self
                .allocate_memory_fn
                .expect("vkAllocateMemory is not loaded"))(
                device,
                p_allocate_info,
                p_allocator,
                p_memory,
            )
        }
    }
    pub(crate) fn has_allocate_memory(&self) -> bool {
        self.allocate_memory_fn.is_some()
    }
    pub(crate) unsafe fn free_memory(
        &self,
        device: *mut c_void,
        memory: u64,
        p_allocator: *const VkAllocationCallbacks,
    ) {
        // SAFETY: the caller upholds the contract of `vkFreeMemory`.
        unsafe {
            (self.free_memory_fn.expect("vkFreeMemory is not loaded"))(device, memory, p_allocator)
        }
    }
    pub(crate) fn has_free_memory(&self) -> bool {
        self.free_memory_fn.is_some()
    }
    pub(crate) unsafe fn bind_buffer_memory(
        &self,
        device: *mut c_void,
        buffer: u64,
        memory: u64,
        memory_offset: u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkBindBufferMemory`.
        unsafe {
            (self
                .bind_buffer_memory_fn
                .expect("vkBindBufferMemory is not loaded"))(
                device, buffer, memory, memory_offset
            )
        }
    }
    pub(crate) fn has_bind_buffer_memory(&self) -> bool {
        self.bind_buffer_memory_fn.is_some()
    }
    pub(crate) unsafe fn map_memory(
        &self,
        device: *mut c_void,
        memory: u64,
        offset: u64,
        size: u64,
        flags: u32,
        pp_data: *mut *mut c_void,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkMapMemory`.
        unsafe {
            (self.map_memory_fn.expect("vkMapMemory is not loaded"))(
                device, memory, offset, size, flags, pp_data,
            )
        }
    }
    pub(crate) fn has_map_memory(&self) -> bool {
        self.map_memory_fn.is_some()
    }
    pub(crate) unsafe fn unmap_memory(&self, device: *mut c_void, memory: u64) {
        // SAFETY: the caller upholds the contract of `vkUnmapMemory`.
        unsafe { (self.unmap_memory_fn.expect("vkUnmapMemory is not loaded"))(device, memory) }
    }
    pub(crate) fn has_unmap_memory(&self) -> bool {
        self.unmap_memory_fn.is_some()
    }
    pub(crate) unsafe fn flush_mapped_memory_ranges(
        &self,
        device: *mut c_void,
        memory_range_count: u32,
        p_memory_ranges: *const VkMappedMemoryRange,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkFlushMappedMemoryRanges`.
        unsafe {
            (self
                .flush_mapped_memory_ranges_fn
                .expect("vkFlushMappedMemoryRanges is not loaded"))(
                device,
                memory_range_count,
                p_memory_ranges,
            )
        }
    }
    pub(crate) fn has_flush_mapped_memory_ranges(&self) -> bool {
        self.flush_mapped_memory_ranges_fn.is_some()
    }
    pub(crate) unsafe fn invalidate_mapped_memory_ranges(
        &self,
        device: *mut c_void,
        memory_range_count: u32,
        p_memory_ranges: *const VkMappedMemoryRange,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkInvalidateMappedMemoryRanges`.
        unsafe {
            (self
                .invalidate_mapped_memory_ranges_fn
                .expect("vkInvalidateMappedMemoryRanges is not loaded"))(
                device,
                memory_range_count,
                p_memory_ranges,
            )
        }
    }
    pub(crate) fn has_invalidate_mapped_memory_ranges(&self) -> bool {
        self.invalidate_mapped_memory_ranges_fn.is_some()
    }
    pub(crate) unsafe fn get_buffer_device_address(
        &self,
        device: *mut c_void,
        p_info: *const VkBufferDeviceAddressInfo,
    ) -> u64 {
        // SAFETY: the caller upholds the contract of `vkGetBufferDeviceAddress`.
        unsafe {
            (self
                .get_buffer_device_address_fn
                .expect("vkGetBufferDeviceAddress is not loaded"))(device, p_info)
        }
    }
    pub(crate) fn has_get_buffer_device_address(&self) -> bool {
        self.get_buffer_device_address_fn.is_some()
    }
    pub(crate) unsafe fn create_image(
        &self,
        device: *mut c_void,
        p_create_info: *const VkImageCreateInfo,
        p_allocator: *const VkAllocationCallbacks,
        p_image: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateImage`.
        unsafe {
            (self.create_image_fn.expect("vkCreateImage is not loaded"))(
                device,
                p_create_info,
                p_allocator,
                p_image,
            )
        }
    }
    pub(crate) fn has_create_image(&self) -> bool {
        self.create_image_fn.is_some()
    }
    pub(crate) unsafe fn destroy_image(
        &self,
        device: *mut c_void,
        image: u64,
        p_allocator: *const VkAllocationCallbacks,
    ) {
        // SAFETY: the caller upholds the contract of `vkDestroyImage`.
        unsafe {
            (self.destroy_image_fn.expect("vkDestroyImage is not loaded"))(
                device,
                image,
                p_allocator,
            )
        }
    }
    pub(crate) fn has_destroy_image(&self) -> bool {
        self.destroy_image_fn.is_some()
    }
    pub(crate) unsafe fn get_image_memory_requirements(
        &self,
        device: *mut c_void,
        image: u64,
        p_memory_requirements: *mut VkMemoryRequirements,
    ) {
        // SAFETY: the caller upholds the contract of `vkGetImageMemoryRequirements`.
        unsafe {
            (self
                .get_image_memory_requirements_fn
                .expect("vkGetImageMemoryRequirements is not loaded"))(
                device,
                image,
                p_memory_requirements,
            )
        }
    }
    pub(crate) fn has_get_image_memory_requirements(&self) -> bool {
        self.get_image_memory_requirements_fn.is_some()
    }
    pub(crate) unsafe fn bind_image_memory(
        &self,
        device: *mut c_void,
        image: u64,
        memory: u64,
        memory_offset: u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkBindImageMemory`.
        unsafe {
            (self
                .bind_image_memory_fn
                .expect("vkBindImageMemory is not loaded"))(
                device, image, memory, memory_offset
            )
        }
    }
    pub(crate) fn has_bind_image_memory(&self) -> bool {
        self.bind_image_memory_fn.is_some()
    }
    pub(crate) unsafe fn create_image_view(
        &self,
        device: *mut c_void,
        p_create_info: *const VkImageViewCreateInfo,
        p_allocator: *const VkAllocationCallbacks,
        p_view: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateImageView`.
        unsafe {
            (self
                .create_image_view_fn
                .expect("vkCreateImageView is not loaded"))(
                device,
                p_create_info,
                p_allocator,
                p_view,
            )
        }
    }
    pub(crate) fn has_create_image_view(&self) -> bool {
        self.create_image_view_fn.is_some()
    }
    pub(crate) unsafe fn destroy_image_view(
        &self,
        device: *mut c_void,
        image_view: u64,
        p_allocator: *const VkAllocationCallbacks,
    ) {
        // SAFETY: the caller upholds the contract of `vkDestroyImageView`.
        unsafe {
            (self
                .destroy_image_view_fn
                .expect("vkDestroyImageView is not loaded"))(
                device, image_view, p_allocator
            )
        }
    }
    pub(crate) fn has_destroy_image_view(&self) -> bool {
        self.destroy_image_view_fn.is_some()
    }
    pub(crate) unsafe fn create_sampler(
        &self,
        device: *mut c_void,
        p_create_info: *const VkSamplerCreateInfo,
        p_allocator: *const VkAllocationCallbacks,
        p_sampler: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateSampler`.
        unsafe {
            (self
                .create_sampler_fn
                .expect("vkCreateSampler is not loaded"))(
                device,
                p_create_info,
                p_allocator,
                p_sampler,
            )
        }
    }
    pub(crate) fn has_create_sampler(&self) -> bool {
        self.create_sampler_fn.is_some()
    }
    pub(crate) unsafe fn destroy_sampler(
        &self,
        device: *mut c_void,
        sampler: u64,
        p_allocator: *const VkAllocationCallbacks,
    ) {
        // SAFETY: the caller upholds the contract of `vkDestroySampler`.
        unsafe {
            (self
                .destroy_sampler_fn
                .expect("vkDestroySampler is not loaded"))(device, sampler, p_allocator)
        }
    }
    pub(crate) fn has_destroy_sampler(&self) -> bool {
        self.destroy_sampler_fn.is_some()
    }
    pub(crate) unsafe fn create_shader_module(
        &self,
        device: *mut c_void,
        p_create_info: *const VkShaderModuleCreateInfo,
        p_allocator: *const VkAllocationCallbacks,
        p_shader_module: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateShaderModule`.
        unsafe {
            (self
                .create_shader_module_fn
                .expect("vkCreateShaderModule is not loaded"))(
                device,
                p_create_info,
                p_allocator,
                p_shader_module,
            )
        }
    }
    pub(crate) fn has_create_shader_module(&self) -> bool {
        self.create_shader_module_fn.is_some()
    }
    pub(crate) unsafe fn destroy_shader_module(
        &self,
        device: *mut c_void,
        shader_module: u64,
        p_allocator: *const VkAllocationCallbacks,
    ) {
        // SAFETY: the caller upholds the contract of `vkDestroyShaderModule`.
        unsafe {
            (self
                .destroy_shader_module_fn
                .expect("vkDestroyShaderModule is not loaded"))(
                device, shader_module, p_allocator
            )
        }
    }
    pub(crate) fn has_destroy_shader_module(&self) -> bool {
        self.destroy_shader_module_fn.is_some()
    }
    pub(crate) unsafe fn create_descriptor_set_layout(
        &self,
        device: *mut c_void,
        p_create_info: *const VkDescriptorSetLayoutCreateInfo,
        p_allocator: *const VkAllocationCallbacks,
        p_set_layout: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateDescriptorSetLayout`.
        unsafe {
            (self
                .create_descriptor_set_layout_fn
                .expect("vkCreateDescriptorSetLayout is not loaded"))(
                device,
                p_create_info,
                p_allocator,
                p_set_layout,
            )
        }
    }
    pub(crate) fn has_create_descriptor_set_layout(&self) -> bool {
        self.create_descriptor_set_layout_fn.is_some()
    }
    pub(crate) unsafe fn destroy_descriptor_set_layout(
        &self,
        device: *mut c_void,
        descriptor_set_layout: u64,
        p_allocator: *const VkAllocationCallbacks,
    ) {
        // SAFETY: the caller upholds the contract of `vkDestroyDescriptorSetLayout`.
        unsafe {
            (self
                .destroy_descriptor_set_layout_fn
                .expect("vkDestroyDescriptorSetLayout is not loaded"))(
                device,
                descriptor_set_layout,
                p_allocator,
            )
        }
    }
    pub(crate) fn has_destroy_descriptor_set_layout(&self) -> bool {
        self.destroy_descriptor_set_layout_fn.is_some()
    }
    pub(crate) unsafe fn create_pipeline_layout(
        &self,
        device: *mut c_void,
        p_create_info: *const VkPipelineLayoutCreateInfo,
        p_allocator: *const VkAllocationCallbacks,
        p_pipeline_layout: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreatePipelineLayout`.
        unsafe {
            (self
                .create_pipeline_layout_fn
                .expect("vkCreatePipelineLayout is not loaded"))(
                device,
                p_create_info,
                p_allocator,
                p_pipeline_layout,
            )
        }
    }
    pub(crate) fn has_create_pipeline_layout(&self) -> bool {
        self.create_pipeline_layout_fn.is_some()
    }
    pub(crate) unsafe fn destroy_pipeline_layout(
        &self,
        device: *mut c_void,
        pipeline_layout: u64,
        p_allocator: *const VkAllocationCallbacks,
    ) {
        // SAFETY: the caller upholds the contract of `vkDestroyPipelineLayout`.
        unsafe {
            (self
                .destroy_pipeline_layout_fn
                .expect("vkDestroyPipelineLayout is not loaded"))(
                device,
                pipeline_layout,
                p_allocator,
            )
        }
    }
    pub(crate) fn has_destroy_pipeline_layout(&self) -> bool {
        self.destroy_pipeline_layout_fn.is_some()
    }
    pub(crate) unsafe fn create_compute_pipelines(
        &self,
        device: *mut c_void,
        pipeline_cache: u64,
        create_info_count: u32,
        p_create_infos: *const VkComputePipelineCreateInfo,
        p_allocator: *const VkAllocationCallbacks,
        p_pipelines: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateComputePipelines`.
        unsafe {
            (self
                .create_compute_pipelines_fn
                .expect("vkCreateComputePipelines is not loaded"))(
                device,
                pipeline_cache,
                create_info_count,
                p_create_infos,
                p_allocator,
                p_pipelines,
            )
        }
    }
    pub(crate) fn has_create_compute_pipelines(&self) -> bool {
        self.create_compute_pipelines_fn.is_some()
    }
    pub(crate) unsafe fn create_graphics_pipelines(
        &self,
        device: *mut c_void,
        pipeline_cache: u64,
        create_info_count: u32,
        p_create_infos: *const VkGraphicsPipelineCreateInfo,
        p_allocator: *const VkAllocationCallbacks,
        p_pipelines: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateGraphicsPipelines`.
        unsafe {
            (self
                .create_graphics_pipelines_fn
                .expect("vkCreateGraphicsPipelines is not loaded"))(
                device,
                pipeline_cache,
                create_info_count,
                p_create_infos,
                p_allocator,
                p_pipelines,
            )
        }
    }
    pub(crate) fn has_create_graphics_pipelines(&self) -> bool {
        self.create_graphics_pipelines_fn.is_some()
    }
    pub(crate) unsafe fn create_ray_tracing_pipelines_khr(
        &self,
        device: *mut c_void,
        deferred_operation: u64,
        pipeline_cache: u64,
        create_info_count: u32,
        p_create_infos: *const VkRayTracingPipelineCreateInfoKHR,
        p_allocator: *const VkAllocationCallbacks,
        p_pipelines: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateRayTracingPipelinesKHR`.
        unsafe {
            (self
                .create_ray_tracing_pipelines_khr_fn
                .expect("vkCreateRayTracingPipelinesKHR is not loaded"))(
                device,
                deferred_operation,
                pipeline_cache,
                create_info_count,
                p_create_infos,
                p_allocator,
                p_pipelines,
            )
        }
    }
    pub(crate) fn has_create_ray_tracing_pipelines_khr(&self) -> bool {
        self.create_ray_tracing_pipelines_khr_fn.is_some()
    }
    pub(crate) unsafe fn get_ray_tracing_shader_group_handles_khr(
        &self,
        device: *mut c_void,
        pipeline: u64,
        first_group: u32,
        group_count: u32,
        data_size: usize,
        p_data: *mut c_void,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkGetRayTracingShaderGroupHandlesKHR`.
        unsafe {
            (self
                .get_ray_tracing_shader_group_handles_khr_fn
                .expect("vkGetRayTracingShaderGroupHandlesKHR is not loaded"))(
                device,
                pipeline,
                first_group,
                group_count,
                data_size,
                p_data,
            )
        }
    }
    pub(crate) fn has_get_ray_tracing_shader_group_handles_khr(&self) -> bool {
        self.get_ray_tracing_shader_group_handles_khr_fn.is_some()
    }
    pub(crate) unsafe fn destroy_pipeline(
        &self,
        device: *mut c_void,
        pipeline: u64,
        p_allocator: *const VkAllocationCallbacks,
    ) {
        // SAFETY: the caller upholds the contract of `vkDestroyPipeline`.
        unsafe {
            (self
                .destroy_pipeline_fn
                .expect("vkDestroyPipeline is not loaded"))(
                device, pipeline, p_allocator
            )
        }
    }
    pub(crate) fn has_destroy_pipeline(&self) -> bool {
        self.destroy_pipeline_fn.is_some()
    }
    pub(crate) unsafe fn create_command_pool(
        &self,
        device: *mut c_void,
        p_create_info: *const VkCommandPoolCreateInfo,
        p_allocator: *const VkAllocationCallbacks,
        p_command_pool: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateCommandPool`.
        unsafe {
            (self
                .create_command_pool_fn
                .expect("vkCreateCommandPool is not loaded"))(
                device,
                p_create_info,
                p_allocator,
                p_command_pool,
            )
        }
    }
    pub(crate) fn has_create_command_pool(&self) -> bool {
        self.create_command_pool_fn.is_some()
    }
    pub(crate) unsafe fn destroy_command_pool(
        &self,
        device: *mut c_void,
        command_pool: u64,
        p_allocator: *const VkAllocationCallbacks,
    ) {
        // SAFETY: the caller upholds the contract of `vkDestroyCommandPool`.
        unsafe {
            (self
                .destroy_command_pool_fn
                .expect("vkDestroyCommandPool is not loaded"))(
                device, command_pool, p_allocator
            )
        }
    }
    pub(crate) fn has_destroy_command_pool(&self) -> bool {
        self.destroy_command_pool_fn.is_some()
    }
    pub(crate) unsafe fn reset_command_pool(
        &self,
        device: *mut c_void,
        command_pool: u64,
        flags: u32,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkResetCommandPool`.
        unsafe {
            (self
                .reset_command_pool_fn
                .expect("vkResetCommandPool is not loaded"))(device, command_pool, flags)
        }
    }
    pub(crate) fn has_reset_command_pool(&self) -> bool {
        self.reset_command_pool_fn.is_some()
    }
    pub(crate) unsafe fn allocate_command_buffers(
        &self,
        device: *mut c_void,
        p_allocate_info: *const VkCommandBufferAllocateInfo,
        p_command_buffers: *mut *mut c_void,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkAllocateCommandBuffers`.
        unsafe {
            (self
                .allocate_command_buffers_fn
                .expect("vkAllocateCommandBuffers is not loaded"))(
                device,
                p_allocate_info,
                p_command_buffers,
            )
        }
    }
    pub(crate) fn has_allocate_command_buffers(&self) -> bool {
        self.allocate_command_buffers_fn.is_some()
    }
    pub(crate) unsafe fn begin_command_buffer(
        &self,
        command_buffer: *mut c_void,
        p_begin_info: *const VkCommandBufferBeginInfo,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkBeginCommandBuffer`.
        unsafe {
            (self
                .begin_command_buffer_fn
                .expect("vkBeginCommandBuffer is not loaded"))(
                command_buffer, p_begin_info
            )
        }
    }
    pub(crate) fn has_begin_command_buffer(&self) -> bool {
        self.begin_command_buffer_fn.is_some()
    }
    pub(crate) unsafe fn end_command_buffer(&self, command_buffer: *mut c_void) -> i32 {
        // SAFETY: the caller upholds the contract of `vkEndCommandBuffer`.
        unsafe {
            (self
                .end_command_buffer_fn
                .expect("vkEndCommandBuffer is not loaded"))(command_buffer)
        }
    }
    pub(crate) fn has_end_command_buffer(&self) -> bool {
        self.end_command_buffer_fn.is_some()
    }
    pub(crate) unsafe fn cmd_bind_pipeline(
        &self,
        command_buffer: *mut c_void,
        pipeline_bind_point: u32,
        pipeline: u64,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdBindPipeline`.
        unsafe {
            (self
                .cmd_bind_pipeline_fn
                .expect("vkCmdBindPipeline is not loaded"))(
                command_buffer,
                pipeline_bind_point,
                pipeline,
            )
        }
    }
    pub(crate) fn has_cmd_bind_pipeline(&self) -> bool {
        self.cmd_bind_pipeline_fn.is_some()
    }
    pub(crate) unsafe fn cmd_push_descriptor_set_khr(
        &self,
        command_buffer: *mut c_void,
        pipeline_bind_point: u32,
        layout: u64,
        set: u32,
        descriptor_write_count: u32,
        p_descriptor_writes: *const VkWriteDescriptorSet,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdPushDescriptorSetKHR`.
        unsafe {
            (self
                .cmd_push_descriptor_set_khr_fn
                .expect("vkCmdPushDescriptorSetKHR is not loaded"))(
                command_buffer,
                pipeline_bind_point,
                layout,
                set,
                descriptor_write_count,
                p_descriptor_writes,
            )
        }
    }
    pub(crate) fn has_cmd_push_descriptor_set_khr(&self) -> bool {
        self.cmd_push_descriptor_set_khr_fn.is_some()
    }
    pub(crate) unsafe fn cmd_push_constants(
        &self,
        command_buffer: *mut c_void,
        layout: u64,
        stage_flags: u32,
        offset: u32,
        size: u32,
        p_values: *const c_void,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdPushConstants`.
        unsafe {
            (self
                .cmd_push_constants_fn
                .expect("vkCmdPushConstants is not loaded"))(
                command_buffer,
                layout,
                stage_flags,
                offset,
                size,
                p_values,
            )
        }
    }
    pub(crate) fn has_cmd_push_constants(&self) -> bool {
        self.cmd_push_constants_fn.is_some()
    }
    pub(crate) unsafe fn cmd_dispatch(
        &self,
        command_buffer: *mut c_void,
        group_count_x: u32,
        group_count_y: u32,
        group_count_z: u32,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdDispatch`.
        unsafe {
            (self.cmd_dispatch_fn.expect("vkCmdDispatch is not loaded"))(
                command_buffer,
                group_count_x,
                group_count_y,
                group_count_z,
            )
        }
    }
    pub(crate) fn has_cmd_dispatch(&self) -> bool {
        self.cmd_dispatch_fn.is_some()
    }
    pub(crate) unsafe fn cmd_dispatch_indirect(
        &self,
        command_buffer: *mut c_void,
        buffer: u64,
        offset: u64,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdDispatchIndirect`.
        unsafe {
            (self
                .cmd_dispatch_indirect_fn
                .expect("vkCmdDispatchIndirect is not loaded"))(
                command_buffer, buffer, offset
            )
        }
    }
    pub(crate) fn has_cmd_dispatch_indirect(&self) -> bool {
        self.cmd_dispatch_indirect_fn.is_some()
    }
    pub(crate) unsafe fn cmd_draw(
        &self,
        command_buffer: *mut c_void,
        vertex_count: u32,
        instance_count: u32,
        first_vertex: u32,
        first_instance: u32,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdDraw`.
        unsafe {
            (self.cmd_draw_fn.expect("vkCmdDraw is not loaded"))(
                command_buffer,
                vertex_count,
                instance_count,
                first_vertex,
                first_instance,
            )
        }
    }
    pub(crate) fn has_cmd_draw(&self) -> bool {
        self.cmd_draw_fn.is_some()
    }
    pub(crate) unsafe fn cmd_draw_indexed(
        &self,
        command_buffer: *mut c_void,
        index_count: u32,
        instance_count: u32,
        first_index: u32,
        vertex_offset: i32,
        first_instance: u32,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdDrawIndexed`.
        unsafe {
            (self
                .cmd_draw_indexed_fn
                .expect("vkCmdDrawIndexed is not loaded"))(
                command_buffer,
                index_count,
                instance_count,
                first_index,
                vertex_offset,
                first_instance,
            )
        }
    }
    pub(crate) fn has_cmd_draw_indexed(&self) -> bool {
        self.cmd_draw_indexed_fn.is_some()
    }
    pub(crate) unsafe fn cmd_draw_indirect(
        &self,
        command_buffer: *mut c_void,
        buffer: u64,
        offset: u64,
        draw_count: u32,
        stride: u32,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdDrawIndirect`.
        unsafe {
            (self
                .cmd_draw_indirect_fn
                .expect("vkCmdDrawIndirect is not loaded"))(
                command_buffer,
                buffer,
                offset,
                draw_count,
                stride,
            )
        }
    }
    pub(crate) fn has_cmd_draw_indirect(&self) -> bool {
        self.cmd_draw_indirect_fn.is_some()
    }
    pub(crate) unsafe fn cmd_bind_vertex_buffers(
        &self,
        command_buffer: *mut c_void,
        first_binding: u32,
        binding_count: u32,
        p_buffers: *const u64,
        p_offsets: *const u64,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdBindVertexBuffers`.
        unsafe {
            (self
                .cmd_bind_vertex_buffers_fn
                .expect("vkCmdBindVertexBuffers is not loaded"))(
                command_buffer,
                first_binding,
                binding_count,
                p_buffers,
                p_offsets,
            )
        }
    }
    pub(crate) fn has_cmd_bind_vertex_buffers(&self) -> bool {
        self.cmd_bind_vertex_buffers_fn.is_some()
    }
    pub(crate) unsafe fn cmd_bind_index_buffer(
        &self,
        command_buffer: *mut c_void,
        buffer: u64,
        offset: u64,
        index_type: u32,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdBindIndexBuffer`.
        unsafe {
            (self
                .cmd_bind_index_buffer_fn
                .expect("vkCmdBindIndexBuffer is not loaded"))(
                command_buffer,
                buffer,
                offset,
                index_type,
            )
        }
    }
    pub(crate) fn has_cmd_bind_index_buffer(&self) -> bool {
        self.cmd_bind_index_buffer_fn.is_some()
    }
    pub(crate) unsafe fn cmd_set_viewport(
        &self,
        command_buffer: *mut c_void,
        first_viewport: u32,
        viewport_count: u32,
        p_viewports: *const VkViewport,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdSetViewport`.
        unsafe {
            (self
                .cmd_set_viewport_fn
                .expect("vkCmdSetViewport is not loaded"))(
                command_buffer,
                first_viewport,
                viewport_count,
                p_viewports,
            )
        }
    }
    pub(crate) fn has_cmd_set_viewport(&self) -> bool {
        self.cmd_set_viewport_fn.is_some()
    }
    pub(crate) unsafe fn cmd_set_scissor(
        &self,
        command_buffer: *mut c_void,
        first_scissor: u32,
        scissor_count: u32,
        p_scissors: *const VkRect2D,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdSetScissor`.
        unsafe {
            (self
                .cmd_set_scissor_fn
                .expect("vkCmdSetScissor is not loaded"))(
                command_buffer,
                first_scissor,
                scissor_count,
                p_scissors,
            )
        }
    }
    pub(crate) fn has_cmd_set_scissor(&self) -> bool {
        self.cmd_set_scissor_fn.is_some()
    }
    pub(crate) unsafe fn cmd_begin_rendering(
        &self,
        command_buffer: *mut c_void,
        p_rendering_info: *const VkRenderingInfo,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdBeginRendering`.
        unsafe {
            (self
                .cmd_begin_rendering_fn
                .expect("vkCmdBeginRendering is not loaded"))(
                command_buffer, p_rendering_info
            )
        }
    }
    pub(crate) fn has_cmd_begin_rendering(&self) -> bool {
        self.cmd_begin_rendering_fn.is_some()
    }
    pub(crate) unsafe fn cmd_end_rendering(&self, command_buffer: *mut c_void) {
        // SAFETY: the caller upholds the contract of `vkCmdEndRendering`.
        unsafe {
            (self
                .cmd_end_rendering_fn
                .expect("vkCmdEndRendering is not loaded"))(command_buffer)
        }
    }
    pub(crate) fn has_cmd_end_rendering(&self) -> bool {
        self.cmd_end_rendering_fn.is_some()
    }
    pub(crate) unsafe fn cmd_copy_buffer(
        &self,
        command_buffer: *mut c_void,
        src_buffer: u64,
        dst_buffer: u64,
        region_count: u32,
        p_regions: *const VkBufferCopy,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdCopyBuffer`.
        unsafe {
            (self
                .cmd_copy_buffer_fn
                .expect("vkCmdCopyBuffer is not loaded"))(
                command_buffer,
                src_buffer,
                dst_buffer,
                region_count,
                p_regions,
            )
        }
    }
    pub(crate) fn has_cmd_copy_buffer(&self) -> bool {
        self.cmd_copy_buffer_fn.is_some()
    }
    pub(crate) unsafe fn cmd_copy_buffer_to_image(
        &self,
        command_buffer: *mut c_void,
        src_buffer: u64,
        dst_image: u64,
        dst_image_layout: u32,
        region_count: u32,
        p_regions: *const VkBufferImageCopy,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdCopyBufferToImage`.
        unsafe {
            (self
                .cmd_copy_buffer_to_image_fn
                .expect("vkCmdCopyBufferToImage is not loaded"))(
                command_buffer,
                src_buffer,
                dst_image,
                dst_image_layout,
                region_count,
                p_regions,
            )
        }
    }
    pub(crate) fn has_cmd_copy_buffer_to_image(&self) -> bool {
        self.cmd_copy_buffer_to_image_fn.is_some()
    }
    pub(crate) unsafe fn cmd_copy_image_to_buffer(
        &self,
        command_buffer: *mut c_void,
        src_image: u64,
        src_image_layout: u32,
        dst_buffer: u64,
        region_count: u32,
        p_regions: *const VkBufferImageCopy,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdCopyImageToBuffer`.
        unsafe {
            (self
                .cmd_copy_image_to_buffer_fn
                .expect("vkCmdCopyImageToBuffer is not loaded"))(
                command_buffer,
                src_image,
                src_image_layout,
                dst_buffer,
                region_count,
                p_regions,
            )
        }
    }
    pub(crate) fn has_cmd_copy_image_to_buffer(&self) -> bool {
        self.cmd_copy_image_to_buffer_fn.is_some()
    }
    pub(crate) unsafe fn cmd_blit_image(
        &self,
        command_buffer: *mut c_void,
        src_image: u64,
        src_image_layout: u32,
        dst_image: u64,
        dst_image_layout: u32,
        region_count: u32,
        p_regions: *const VkImageBlit,
        filter: u32,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdBlitImage`.
        unsafe {
            (self
                .cmd_blit_image_fn
                .expect("vkCmdBlitImage is not loaded"))(
                command_buffer,
                src_image,
                src_image_layout,
                dst_image,
                dst_image_layout,
                region_count,
                p_regions,
                filter,
            )
        }
    }
    pub(crate) fn has_cmd_blit_image(&self) -> bool {
        self.cmd_blit_image_fn.is_some()
    }
    pub(crate) unsafe fn queue_wait_idle(&self, queue: *mut c_void) -> i32 {
        // SAFETY: the caller upholds the contract of `vkQueueWaitIdle`.
        unsafe {
            (self
                .queue_wait_idle_fn
                .expect("vkQueueWaitIdle is not loaded"))(queue)
        }
    }
    pub(crate) fn has_queue_wait_idle(&self) -> bool {
        self.queue_wait_idle_fn.is_some()
    }
    pub(crate) unsafe fn cmd_pipeline_barrier2(
        &self,
        command_buffer: *mut c_void,
        p_dependency_info: *const VkDependencyInfo,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdPipelineBarrier2`.
        unsafe {
            (self
                .cmd_pipeline_barrier2_fn
                .expect("vkCmdPipelineBarrier2 is not loaded"))(
                command_buffer, p_dependency_info
            )
        }
    }
    pub(crate) fn has_cmd_pipeline_barrier2(&self) -> bool {
        self.cmd_pipeline_barrier2_fn.is_some()
    }
    pub(crate) unsafe fn cmd_trace_rays_khr(
        &self,
        command_buffer: *mut c_void,
        p_raygen_shader_binding_table: *const VkStridedDeviceAddressRegionKHR,
        p_miss_shader_binding_table: *const VkStridedDeviceAddressRegionKHR,
        p_hit_shader_binding_table: *const VkStridedDeviceAddressRegionKHR,
        p_callable_shader_binding_table: *const VkStridedDeviceAddressRegionKHR,
        width: u32,
        height: u32,
        depth: u32,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdTraceRaysKHR`.
        unsafe {
            (self
                .cmd_trace_rays_khr_fn
                .expect("vkCmdTraceRaysKHR is not loaded"))(
                command_buffer,
                p_raygen_shader_binding_table,
                p_miss_shader_binding_table,
                p_hit_shader_binding_table,
                p_callable_shader_binding_table,
                width,
                height,
                depth,
            )
        }
    }
    pub(crate) fn has_cmd_trace_rays_khr(&self) -> bool {
        self.cmd_trace_rays_khr_fn.is_some()
    }
    pub(crate) unsafe fn cmd_build_acceleration_structures_khr(
        &self,
        command_buffer: *mut c_void,
        info_count: u32,
        p_infos: *const VkAccelerationStructureBuildGeometryInfoKHR,
        pp_build_range_infos: *const *const VkAccelerationStructureBuildRangeInfoKHR,
    ) {
        // SAFETY: the caller upholds the contract of `vkCmdBuildAccelerationStructuresKHR`.
        unsafe {
            (self
                .cmd_build_acceleration_structures_khr_fn
                .expect("vkCmdBuildAccelerationStructuresKHR is not loaded"))(
                command_buffer,
                info_count,
                p_infos,
                pp_build_range_infos,
            )
        }
    }
    pub(crate) fn has_cmd_build_acceleration_structures_khr(&self) -> bool {
        self.cmd_build_acceleration_structures_khr_fn.is_some()
    }
    pub(crate) unsafe fn get_acceleration_structure_build_sizes_khr(
        &self,
        device: *mut c_void,
        build_type: u32,
        p_build_info: *const VkAccelerationStructureBuildGeometryInfoKHR,
        p_max_primitive_counts: *const u32,
        p_size_info: *mut VkAccelerationStructureBuildSizesInfoKHR,
    ) {
        // SAFETY: the caller upholds the contract of `vkGetAccelerationStructureBuildSizesKHR`.
        unsafe {
            (self
                .get_acceleration_structure_build_sizes_khr_fn
                .expect("vkGetAccelerationStructureBuildSizesKHR is not loaded"))(
                device,
                build_type,
                p_build_info,
                p_max_primitive_counts,
                p_size_info,
            )
        }
    }
    pub(crate) fn has_get_acceleration_structure_build_sizes_khr(&self) -> bool {
        self.get_acceleration_structure_build_sizes_khr_fn.is_some()
    }
    pub(crate) unsafe fn create_acceleration_structure_khr(
        &self,
        device: *mut c_void,
        p_create_info: *const VkAccelerationStructureCreateInfoKHR,
        p_allocator: *const VkAllocationCallbacks,
        p_acceleration_structure: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateAccelerationStructureKHR`.
        unsafe {
            (self
                .create_acceleration_structure_khr_fn
                .expect("vkCreateAccelerationStructureKHR is not loaded"))(
                device,
                p_create_info,
                p_allocator,
                p_acceleration_structure,
            )
        }
    }
    pub(crate) fn has_create_acceleration_structure_khr(&self) -> bool {
        self.create_acceleration_structure_khr_fn.is_some()
    }
    pub(crate) unsafe fn destroy_acceleration_structure_khr(
        &self,
        device: *mut c_void,
        acceleration_structure: u64,
        p_allocator: *const VkAllocationCallbacks,
    ) {
        // SAFETY: the caller upholds the contract of `vkDestroyAccelerationStructureKHR`.
        unsafe {
            (self
                .destroy_acceleration_structure_khr_fn
                .expect("vkDestroyAccelerationStructureKHR is not loaded"))(
                device,
                acceleration_structure,
                p_allocator,
            )
        }
    }
    pub(crate) fn has_destroy_acceleration_structure_khr(&self) -> bool {
        self.destroy_acceleration_structure_khr_fn.is_some()
    }
    pub(crate) unsafe fn get_acceleration_structure_device_address_khr(
        &self,
        device: *mut c_void,
        p_info: *const VkAccelerationStructureDeviceAddressInfoKHR,
    ) -> u64 {
        // SAFETY: the caller upholds the contract of `vkGetAccelerationStructureDeviceAddressKHR`.
        unsafe {
            (self
                .get_acceleration_structure_device_address_khr_fn
                .expect("vkGetAccelerationStructureDeviceAddressKHR is not loaded"))(
                device, p_info
            )
        }
    }
    pub(crate) fn has_get_acceleration_structure_device_address_khr(&self) -> bool {
        self.get_acceleration_structure_device_address_khr_fn
            .is_some()
    }
    pub(crate) unsafe fn create_semaphore(
        &self,
        device: *mut c_void,
        p_create_info: *const VkSemaphoreCreateInfo,
        p_allocator: *const VkAllocationCallbacks,
        p_semaphore: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateSemaphore`.
        unsafe {
            (self
                .create_semaphore_fn
                .expect("vkCreateSemaphore is not loaded"))(
                device,
                p_create_info,
                p_allocator,
                p_semaphore,
            )
        }
    }
    pub(crate) fn has_create_semaphore(&self) -> bool {
        self.create_semaphore_fn.is_some()
    }
    pub(crate) unsafe fn destroy_semaphore(
        &self,
        device: *mut c_void,
        semaphore: u64,
        p_allocator: *const VkAllocationCallbacks,
    ) {
        // SAFETY: the caller upholds the contract of `vkDestroySemaphore`.
        unsafe {
            (self
                .destroy_semaphore_fn
                .expect("vkDestroySemaphore is not loaded"))(
                device, semaphore, p_allocator
            )
        }
    }
    pub(crate) fn has_destroy_semaphore(&self) -> bool {
        self.destroy_semaphore_fn.is_some()
    }
    pub(crate) unsafe fn wait_semaphores(
        &self,
        device: *mut c_void,
        p_wait_info: *const VkSemaphoreWaitInfo,
        timeout: u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkWaitSemaphores`.
        unsafe {
            (self
                .wait_semaphores_fn
                .expect("vkWaitSemaphores is not loaded"))(device, p_wait_info, timeout)
        }
    }
    pub(crate) fn has_wait_semaphores(&self) -> bool {
        self.wait_semaphores_fn.is_some()
    }
    pub(crate) unsafe fn get_semaphore_counter_value(
        &self,
        device: *mut c_void,
        semaphore: u64,
        p_value: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkGetSemaphoreCounterValue`.
        unsafe {
            (self
                .get_semaphore_counter_value_fn
                .expect("vkGetSemaphoreCounterValue is not loaded"))(
                device, semaphore, p_value
            )
        }
    }
    pub(crate) fn has_get_semaphore_counter_value(&self) -> bool {
        self.get_semaphore_counter_value_fn.is_some()
    }
    pub(crate) unsafe fn create_swapchain_khr(
        &self,
        device: *mut c_void,
        p_create_info: *const VkSwapchainCreateInfoKHR,
        p_allocator: *const VkAllocationCallbacks,
        p_swapchain: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkCreateSwapchainKHR`.
        unsafe {
            (self
                .create_swapchain_khr_fn
                .expect("vkCreateSwapchainKHR is not loaded"))(
                device,
                p_create_info,
                p_allocator,
                p_swapchain,
            )
        }
    }
    pub(crate) fn has_create_swapchain_khr(&self) -> bool {
        self.create_swapchain_khr_fn.is_some()
    }
    pub(crate) unsafe fn destroy_swapchain_khr(
        &self,
        device: *mut c_void,
        swapchain: u64,
        p_allocator: *const VkAllocationCallbacks,
    ) {
        // SAFETY: the caller upholds the contract of `vkDestroySwapchainKHR`.
        unsafe {
            (self
                .destroy_swapchain_khr_fn
                .expect("vkDestroySwapchainKHR is not loaded"))(
                device, swapchain, p_allocator
            )
        }
    }
    pub(crate) fn has_destroy_swapchain_khr(&self) -> bool {
        self.destroy_swapchain_khr_fn.is_some()
    }
    pub(crate) unsafe fn get_swapchain_images_khr(
        &self,
        device: *mut c_void,
        swapchain: u64,
        p_swapchain_image_count: *mut u32,
        p_swapchain_images: *mut u64,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkGetSwapchainImagesKHR`.
        unsafe {
            (self
                .get_swapchain_images_khr_fn
                .expect("vkGetSwapchainImagesKHR is not loaded"))(
                device,
                swapchain,
                p_swapchain_image_count,
                p_swapchain_images,
            )
        }
    }
    pub(crate) fn has_get_swapchain_images_khr(&self) -> bool {
        self.get_swapchain_images_khr_fn.is_some()
    }
    pub(crate) unsafe fn acquire_next_image_khr(
        &self,
        device: *mut c_void,
        swapchain: u64,
        timeout: u64,
        semaphore: u64,
        fence: u64,
        p_image_index: *mut u32,
    ) -> i32 {
        // SAFETY: the caller upholds the contract of `vkAcquireNextImageKHR`.
        unsafe {
            (self
                .acquire_next_image_khr_fn
                .expect("vkAcquireNextImageKHR is not loaded"))(
                device,
                swapchain,
                timeout,
                semaphore,
                fence,
                p_image_index,
            )
        }
    }
    pub(crate) fn has_acquire_next_image_khr(&self) -> bool {
        self.acquire_next_image_khr_fn.is_some()
    }
}
