//! Ray tracing acceleration structures. Each is backed by a buffer, which also carries its
//! synchronization state, so builds and traces get their barriers like any other buffer use.
//! Builds take scratch memory and TLAS instance data from short-lived buffers that the submission
//! keeps alive.

use std::sync::Arc;

use super::resources::{NativeBuffer, buffer_usage_flags};
use super::shared::{Garbage, Shared, check};
use super::vk::*;
use crate::error::{Result, invalid};
use crate::resource::{AccelDesc, Geometry, Instance};
use crate::types::{BufferUsage, IndexType, MemoryLocation, VertexFormat};

pub(crate) struct NativeAccel {
    shared: Arc<Shared>,
    pub handle: VkAccelerationStructureKHR,
    pub backing: NativeBuffer,
    pub address: u64,
    scratch_size: u64,
    is_top_level: bool,
}

impl Drop for NativeAccel {
    fn drop(&mut self) {
        self.shared.retire(Garbage::Accel(self.handle));
    }
}

/// Vulkan geometry descriptions and their primitive counts; the arrays must outlive the call that
/// uses them.
struct GeometryList {
    geometries: Vec<VkAccelerationStructureGeometryKHR>,
    ranges: Vec<VkAccelerationStructureBuildRangeInfoKHR>,
}

fn device_address(buffer: &NativeBuffer, offset: u64) -> VkDeviceOrHostAddressConstKHR {
    let mut address = VkDeviceOrHostAddressConstKHR::zeroed();
    address.device_address = buffer.address + offset;
    address
}

fn blas_geometries(geometries: &[Geometry]) -> Result<GeometryList> {
    let mut list = GeometryList {
        geometries: Vec::new(),
        ranges: Vec::new(),
    };
    for geometry in geometries {
        let mut entry = VkAccelerationStructureGeometryKHR::new();
        let mut range = VkAccelerationStructureBuildRangeInfoKHR::zeroed();
        match geometry {
            Geometry::Triangles {
                vertices,
                vertex_offset,
                vertex_count,
                vertex_stride,
                vertex_format,
                indices,
                index_offset,
                index_count,
                opaque,
            } => {
                if *vertex_format != VertexFormat::Float32x3 {
                    return Err(invalid("triangle geometry needs Float32x3 positions"));
                }
                let native = native_buffer(vertices);
                let mut data = VkAccelerationStructureGeometryTrianglesDataKHR::new();
                data.vertex_format = VK_FORMAT_R32G32B32_SFLOAT;
                data.vertex_data = device_address(native, *vertex_offset);
                data.vertex_stride = u64::from(*vertex_stride);
                data.max_vertex = vertex_count.saturating_sub(1);
                data.index_type = VK_INDEX_TYPE_NONE_KHR;
                let primitives = match indices {
                    Some((buffer, index_type)) => {
                        data.index_type = match index_type {
                            IndexType::U16 => VK_INDEX_TYPE_UINT16,
                            IndexType::U32 => VK_INDEX_TYPE_UINT32,
                        };
                        data.index_data = device_address(native_buffer(buffer), *index_offset);
                        index_count / 3
                    }
                    None => vertex_count / 3,
                };
                entry.geometry_type = VK_GEOMETRY_TYPE_TRIANGLES_KHR;
                entry.geometry.triangles = data;
                entry.flags = if *opaque {
                    VK_GEOMETRY_OPAQUE_BIT_KHR
                } else {
                    0
                };
                range.primitive_count = primitives;
            }
            Geometry::Aabbs {
                boxes,
                offset,
                count,
                stride,
                opaque,
            } => {
                let mut data = VkAccelerationStructureGeometryAabbsDataKHR::new();
                data.data = device_address(native_buffer(boxes), *offset);
                data.stride = u64::from(*stride);
                entry.geometry_type = VK_GEOMETRY_TYPE_AABBS_KHR;
                entry.geometry.aabbs = data;
                entry.flags = if *opaque {
                    VK_GEOMETRY_OPAQUE_BIT_KHR
                } else {
                    0
                };
                range.primitive_count = *count;
            }
        }
        list.geometries.push(entry);
        list.ranges.push(range);
    }
    Ok(list)
}

fn native_buffer(buffer: &crate::resource::Buffer) -> &NativeBuffer {
    crate::backend::cast::<NativeBuffer>(&*buffer.0.native)
}

fn build_info(
    top_level: bool,
    geometries: &[VkAccelerationStructureGeometryKHR],
) -> VkAccelerationStructureBuildGeometryInfoKHR {
    let mut info = VkAccelerationStructureBuildGeometryInfoKHR::new();
    info.type_ = if top_level {
        VK_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL_KHR
    } else {
        VK_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL_KHR
    };
    info.flags = VK_BUILD_ACCELERATION_STRUCTURE_PREFER_FAST_TRACE_BIT_KHR;
    info.mode = VK_BUILD_ACCELERATION_STRUCTURE_MODE_BUILD_KHR;
    info.geometry_count = geometries.len() as u32;
    info.p_geometries = geometries.as_ptr();
    info
}

fn tlas_geometry(address: VkDeviceOrHostAddressConstKHR) -> VkAccelerationStructureGeometryKHR {
    let mut data = VkAccelerationStructureGeometryInstancesDataKHR::new();
    data.data = address;
    let mut entry = VkAccelerationStructureGeometryKHR::new();
    entry.geometry_type = VK_GEOMETRY_TYPE_INSTANCES_KHR;
    entry.geometry.instances = data;
    entry
}

pub(crate) fn create(shared: &Arc<Shared>, desc: &AccelDesc) -> Result<NativeAccel> {
    let (top_level, geometries, counts) = match desc {
        AccelDesc::Blas { geometries } => {
            let list = blas_geometries(geometries)?;
            let counts: Vec<u32> = list.ranges.iter().map(|r| r.primitive_count).collect();
            (false, list.geometries, counts)
        }
        AccelDesc::Tlas { max_instances } => (
            true,
            vec![tlas_geometry(VkDeviceOrHostAddressConstKHR::zeroed())],
            vec![*max_instances],
        ),
    };
    let info = build_info(top_level, &geometries);
    let mut sizes = VkAccelerationStructureBuildSizesInfoKHR::new();
    // SAFETY: `info`, the geometries and the counts outlive the call.
    unsafe {
        shared.dfns.get_acceleration_structure_build_sizes_khr(
            shared.device,
            VK_ACCELERATION_STRUCTURE_BUILD_TYPE_DEVICE_KHR,
            &info,
            counts.as_ptr(),
            &mut sizes,
        );
    }
    let backing = NativeBuffer::new(
        shared,
        sizes.acceleration_structure_size,
        VK_BUFFER_USAGE_ACCELERATION_STRUCTURE_STORAGE_BIT_KHR,
        MemoryLocation::Device,
    )?;
    let mut create = VkAccelerationStructureCreateInfoKHR::new();
    create.buffer = backing.buffer;
    create.size = sizes.acceleration_structure_size;
    create.type_ = info.type_;
    let mut handle = 0;
    // SAFETY: valid create info; the backing buffer is large enough.
    let code = unsafe {
        shared.dfns.create_acceleration_structure_khr(
            shared.device,
            &create,
            std::ptr::null(),
            &mut handle,
        )
    };
    check("vkCreateAccelerationStructureKHR", code)?;
    let mut address_info = VkAccelerationStructureDeviceAddressInfoKHR::new();
    address_info.acceleration_structure = handle;
    // SAFETY: the structure was just created.
    let address = unsafe {
        shared
            .dfns
            .get_acceleration_structure_device_address_khr(shared.device, &address_info)
    };
    Ok(NativeAccel {
        shared: shared.clone(),
        handle,
        backing,
        address,
        scratch_size: sizes.build_scratch_size,
        is_top_level: top_level,
    })
}

/// A scratch buffer and its aligned address.
fn scratch(shared: &Arc<Shared>, size: u64) -> Result<(NativeBuffer, u64)> {
    let align = u64::from(shared.rt.scratch_alignment.max(1));
    let buffer = NativeBuffer::new(
        shared,
        size + align,
        buffer_usage_flags(BufferUsage::STORAGE, false),
        MemoryLocation::Device,
    )?;
    let address = buffer.address.div_ceil(align) * align;
    Ok((buffer, address))
}

pub(crate) struct Build {
    pub keep_alive: Vec<NativeBuffer>,
}

pub(crate) fn record_blas_build(
    shared: &Arc<Shared>,
    cmd: VkCommandBuffer,
    accel: &NativeAccel,
    geometries: &[Geometry],
) -> Result<Build> {
    let list = blas_geometries(geometries)?;
    let (scratch_buffer, scratch_address) = scratch(shared, accel.scratch_size)?;
    let mut info = build_info(false, &list.geometries);
    info.dst_acceleration_structure = accel.handle;
    info.scratch_data.device_address = scratch_address;
    let range_pointer = list.ranges.as_ptr();
    // SAFETY: the geometry and range arrays outlive the call; one build with one range array.
    unsafe {
        shared
            .dfns
            .cmd_build_acceleration_structures_khr(cmd, 1, &info, &range_pointer);
    }
    Ok(Build {
        keep_alive: vec![scratch_buffer],
    })
}

pub(crate) fn record_tlas_build(
    shared: &Arc<Shared>,
    cmd: VkCommandBuffer,
    accel: &NativeAccel,
    instances: &[Instance],
) -> Result<Build> {
    debug_assert!(accel.is_top_level);
    let raw: Vec<VkAccelerationStructureInstanceKHR> = instances
        .iter()
        .map(|instance| {
            let blas = crate::backend::cast::<NativeAccel>(&*instance.blas.0.native);
            let mut transform = [0.0f32; 12];
            for (row, values) in instance.transform.iter().enumerate() {
                transform[row * 4..row * 4 + 4].copy_from_slice(values);
            }
            let flags = if instance.opaque {
                VK_GEOMETRY_INSTANCE_FORCE_OPAQUE_BIT_KHR
            } else {
                0
            };
            VkAccelerationStructureInstanceKHR {
                transform,
                custom_index_and_mask: (instance.custom_index & 0x00ff_ffff)
                    | (u32::from(instance.mask) << 24),
                sbt_offset_and_flags: (instance.hit_group_offset & 0x00ff_ffff) | (flags << 24),
                acceleration_structure_reference: blas.address,
            }
        })
        .collect();
    let bytes = raw.len().max(1) * std::mem::size_of::<VkAccelerationStructureInstanceKHR>();
    let buffer = NativeBuffer::new(
        shared,
        bytes as u64,
        buffer_usage_flags(BufferUsage::ACCELERATION_INPUT, true),
        MemoryLocation::Upload,
    )?;
    // SAFETY: `raw` is plain data and `bytes` covers it.
    let data = unsafe {
        std::slice::from_raw_parts(
            raw.as_ptr().cast::<u8>(),
            std::mem::size_of_val(raw.as_slice()),
        )
    };
    buffer.write_mapped(0, data);
    let (scratch_buffer, scratch_address) = scratch(shared, accel.scratch_size)?;
    let geometries = [tlas_geometry(device_address(&buffer, 0))];
    let mut info = build_info(true, &geometries);
    info.dst_acceleration_structure = accel.handle;
    info.scratch_data.device_address = scratch_address;
    let range = VkAccelerationStructureBuildRangeInfoKHR {
        primitive_count: raw.len() as u32,
        primitive_offset: 0,
        first_vertex: 0,
        transform_offset: 0,
    };
    let range_pointer = &range as *const VkAccelerationStructureBuildRangeInfoKHR;
    // SAFETY: `geometries`, `range` and the buffers outlive the call.
    unsafe {
        shared
            .dfns
            .cmd_build_acceleration_structures_khr(cmd, 1, &info, &range_pointer);
    }
    Ok(Build {
        keep_alive: vec![buffer, scratch_buffer],
    })
}
