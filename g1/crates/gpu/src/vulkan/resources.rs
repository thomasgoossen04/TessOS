//! Buffers, textures and samplers. Host-visible memory is mapped for the life of the buffer;
//! device-local memory is reached through a staging buffer and a one-shot copy.

use std::sync::Arc;

use g1_core::Mutex;

use super::shared::{Allocation, Garbage, Shared, check};
use super::sync::{Barriers, Hazard, ImageState};
use super::vk::*;
use crate::error::{Error, Result, invalid};
use crate::resource::{BufferOptions, SamplerOptions, TextureOptions};
use crate::types::*;

pub(crate) struct NativeBuffer {
    pub shared: Arc<Shared>,
    pub buffer: VkBuffer,
    memory: VkDeviceMemory,
    mapped: *mut u8,
    pub size: u64,
    pub address: u64,
    pub state: Mutex<Hazard>,
}

// SAFETY: `mapped` points into memory owned by this buffer; reads and writes through it follow the
// same rules as any shared byte buffer (the caller synchronizes with the GPU).
unsafe impl Send for NativeBuffer {}
// SAFETY: as above.
unsafe impl Sync for NativeBuffer {}

pub(crate) fn buffer_usage_flags(usage: BufferUsage, accel: bool) -> u32 {
    let table = [
        (BufferUsage::VERTEX, VK_BUFFER_USAGE_VERTEX_BUFFER_BIT),
        (BufferUsage::INDEX, VK_BUFFER_USAGE_INDEX_BUFFER_BIT),
        (BufferUsage::UNIFORM, VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT),
        (BufferUsage::STORAGE, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT),
        (BufferUsage::INDIRECT, VK_BUFFER_USAGE_INDIRECT_BUFFER_BIT),
        (BufferUsage::COPY_SRC, VK_BUFFER_USAGE_TRANSFER_SRC_BIT),
        (BufferUsage::COPY_DST, VK_BUFFER_USAGE_TRANSFER_DST_BIT),
    ];
    let mut flags = 0;
    for (usage_bit, vk_bit) in table {
        if usage.contains(usage_bit) {
            flags |= vk_bit;
        }
    }
    if usage.contains(BufferUsage::ACCELERATION_INPUT) && accel {
        flags |= VK_BUFFER_USAGE_ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_BIT_KHR
            | VK_BUFFER_USAGE_STORAGE_BUFFER_BIT;
    }
    flags
}

impl NativeBuffer {
    /// `usage` is in Vulkan flags; transfer and device-address usage are always added.
    pub(crate) fn new(
        shared: &Arc<Shared>,
        size: u64,
        usage: u32,
        location: MemoryLocation,
    ) -> Result<NativeBuffer> {
        let mut info = VkBufferCreateInfo::new();
        info.size = size;
        info.usage = usage
            | VK_BUFFER_USAGE_TRANSFER_SRC_BIT
            | VK_BUFFER_USAGE_TRANSFER_DST_BIT
            | VK_BUFFER_USAGE_SHADER_DEVICE_ADDRESS_BIT;
        info.sharing_mode = VK_SHARING_MODE_EXCLUSIVE;
        let mut buffer = 0;
        // SAFETY: valid create info and device.
        let code = unsafe {
            shared
                .dfns
                .create_buffer(shared.device, &info, std::ptr::null(), &mut buffer)
        };
        check("vkCreateBuffer", code)?;
        let mut requirements = VkMemoryRequirements::zeroed();
        // SAFETY: the buffer was just created.
        unsafe {
            shared
                .dfns
                .get_buffer_memory_requirements(shared.device, buffer, &mut requirements);
        }
        let Allocation { memory, mapped } = match shared.allocate(&requirements, location, true) {
            Ok(allocation) => allocation,
            Err(error) => {
                shared.retire(Garbage::Buffer { buffer, memory: 0 });
                return Err(error);
            }
        };
        // SAFETY: buffer and memory are valid, unbound, and the memory is large enough.
        let code = unsafe {
            shared
                .dfns
                .bind_buffer_memory(shared.device, buffer, memory, 0)
        };
        if let Err(error) = check("vkBindBufferMemory", code) {
            shared.retire(Garbage::Buffer { buffer, memory });
            return Err(error);
        }
        let mut address_info = VkBufferDeviceAddressInfo::new();
        address_info.buffer = buffer;
        // SAFETY: the buffer has the device address usage flag.
        let address = unsafe {
            shared
                .dfns
                .get_buffer_device_address(shared.device, &address_info)
        };
        Ok(NativeBuffer {
            shared: shared.clone(),
            buffer,
            memory,
            mapped,
            size,
            address,
            state: Mutex::new(Hazard::default()),
        })
    }

    pub(crate) fn is_mapped(&self) -> bool {
        !self.mapped.is_null()
    }

    /// Copies into mapped memory.
    pub(crate) fn write_mapped(&self, offset: u64, data: &[u8]) {
        debug_assert!(self.is_mapped() && offset + data.len() as u64 <= self.size);
        // SAFETY: the mapping covers the whole buffer, and the range was checked by the caller.
        unsafe {
            std::ptr::copy_nonoverlapping(
                data.as_ptr(),
                self.mapped.add(offset as usize),
                data.len(),
            );
        }
    }

    pub(crate) fn read_mapped(&self, offset: u64, out: &mut [u8]) {
        debug_assert!(self.is_mapped() && offset + out.len() as u64 <= self.size);
        // SAFETY: the mapping covers the whole buffer, and the range was checked by the caller.
        unsafe {
            std::ptr::copy_nonoverlapping(
                self.mapped.add(offset as usize),
                out.as_mut_ptr(),
                out.len(),
            );
        }
    }
}

impl Drop for NativeBuffer {
    fn drop(&mut self) {
        self.shared.retire(Garbage::Buffer {
            buffer: self.buffer,
            memory: self.memory,
        });
    }
}

pub(crate) fn create_buffer(shared: &Arc<Shared>, options: &BufferOptions) -> Result<NativeBuffer> {
    let usage = buffer_usage_flags(options.usage, shared.caps.acceleration_structures);
    NativeBuffer::new(shared, options.size, usage, options.location)
}

pub(crate) fn write_buffer(
    shared: &Arc<Shared>,
    buffer: &NativeBuffer,
    offset: u64,
    data: &[u8],
) -> Result<()> {
    if buffer.is_mapped() {
        buffer.write_mapped(offset, data);
        return Ok(());
    }
    let staging = NativeBuffer::new(
        shared,
        data.len() as u64,
        VK_BUFFER_USAGE_TRANSFER_SRC_BIT,
        MemoryLocation::Upload,
    )?;
    staging.write_mapped(0, data);
    let ticket = shared.record_and_submit(&[], &[], |cmd| {
        let mut barriers = Barriers::default();
        barriers.buffer(
            buffer,
            VK_PIPELINE_STAGE_2_ALL_TRANSFER_BIT,
            VK_ACCESS_2_TRANSFER_WRITE_BIT,
            true,
        );
        barriers.flush(shared, cmd);
        let region = VkBufferCopy {
            src_offset: 0,
            dst_offset: offset,
            size: data.len() as u64,
        };
        // SAFETY: both buffers are alive and the region is within them.
        unsafe {
            shared
                .dfns
                .cmd_copy_buffer(cmd, staging.buffer, buffer.buffer, 1, &region)
        };
        Ok(())
    })?;
    shared.wait(ticket, u64::MAX)?;
    Ok(())
}

pub(crate) fn read_buffer(
    shared: &Arc<Shared>,
    buffer: &NativeBuffer,
    offset: u64,
    out: &mut [u8],
) -> Result<()> {
    shared.wait_idle()?;
    if buffer.is_mapped() {
        buffer.read_mapped(offset, out);
        return Ok(());
    }
    let staging = NativeBuffer::new(
        shared,
        out.len() as u64,
        VK_BUFFER_USAGE_TRANSFER_DST_BIT,
        MemoryLocation::Readback,
    )?;
    let ticket = shared.record_and_submit(&[], &[], |cmd| {
        let mut barriers = Barriers::default();
        barriers.buffer(
            buffer,
            VK_PIPELINE_STAGE_2_ALL_TRANSFER_BIT,
            VK_ACCESS_2_TRANSFER_READ_BIT,
            false,
        );
        barriers.flush(shared, cmd);
        let region = VkBufferCopy {
            src_offset: offset,
            dst_offset: 0,
            size: out.len() as u64,
        };
        // SAFETY: both buffers are alive and the region is within them.
        unsafe {
            shared
                .dfns
                .cmd_copy_buffer(cmd, buffer.buffer, staging.buffer, 1, &region)
        };
        Ok(())
    })?;
    shared.wait(ticket, u64::MAX)?;
    staging.read_mapped(0, out);
    Ok(())
}

pub(crate) fn vk_format(format: Format) -> u32 {
    match format {
        Format::Rgba8Unorm => VK_FORMAT_R8G8B8A8_UNORM,
        Format::Rgba8Srgb => VK_FORMAT_R8G8B8A8_SRGB,
        Format::Bgra8Unorm => VK_FORMAT_B8G8R8A8_UNORM,
        Format::Bgra8Srgb => VK_FORMAT_B8G8R8A8_SRGB,
        Format::Rgba16Float => VK_FORMAT_R16G16B16A16_SFLOAT,
        Format::Rgba32Float => VK_FORMAT_R32G32B32A32_SFLOAT,
        Format::R8Unorm => VK_FORMAT_R8_UNORM,
        Format::Rg8Unorm => VK_FORMAT_R8G8_UNORM,
        Format::R16Float => VK_FORMAT_R16_SFLOAT,
        Format::R32Float => VK_FORMAT_R32_SFLOAT,
        Format::Rg32Float => VK_FORMAT_R32G32_SFLOAT,
        Format::R32Uint => VK_FORMAT_R32_UINT,
        Format::Depth32Float => VK_FORMAT_D32_SFLOAT,
    }
}

pub(crate) struct NativeTexture {
    pub shared: Arc<Shared>,
    pub image: VkImage,
    /// All mip levels, for sampling. Both views are 0 for a copy-only texture.
    pub view: VkImageView,
    /// Mip 0 only, for storage access and attachments.
    pub view_mip0: VkImageView,
    pub memory: VkDeviceMemory,
    pub aspect: u32,
    pub options: TextureOptions,
    pub state: Mutex<ImageState>,
    /// A swapchain image: owned by the swapchain, never destroyed here.
    pub swapchain: Option<SwapImage>,
}

pub(crate) struct SwapImage {
    pub acquire: VkSemaphore,
    pub render_done: VkSemaphore,
    pub image_index: u32,
    /// Set once a submission waits on `acquire`.
    pub waited: std::sync::atomic::AtomicBool,
}

impl NativeTexture {
    pub(crate) fn new(shared: &Arc<Shared>, options: &TextureOptions) -> Result<NativeTexture> {
        let mut usage = VK_IMAGE_USAGE_TRANSFER_SRC_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT;
        let depth = options.format.is_depth();
        if options.usage.contains(TextureUsage::SAMPLED) {
            usage |= VK_IMAGE_USAGE_SAMPLED_BIT;
        }
        if options.usage.contains(TextureUsage::STORAGE) {
            usage |= VK_IMAGE_USAGE_STORAGE_BIT;
        }
        if options.usage.contains(TextureUsage::RENDER_TARGET) {
            usage |= if depth {
                VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT
            } else {
                VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT
            };
        }
        let mut info = VkImageCreateInfo::new();
        info.image_type = VK_IMAGE_TYPE_2D;
        info.format = vk_format(options.format);
        info.extent = VkExtent3D {
            width: options.width,
            height: options.height,
            depth: 1,
        };
        info.mip_levels = options.mip_levels;
        info.array_layers = 1;
        info.samples = VK_SAMPLE_COUNT_1_BIT;
        info.tiling = VK_IMAGE_TILING_OPTIMAL;
        info.usage = usage;
        info.sharing_mode = VK_SHARING_MODE_EXCLUSIVE;
        info.initial_layout = VK_IMAGE_LAYOUT_UNDEFINED;
        let mut image = 0;
        // SAFETY: valid create info and device.
        let code = unsafe {
            shared
                .dfns
                .create_image(shared.device, &info, std::ptr::null(), &mut image)
        };
        if code == VK_ERROR_FORMAT_NOT_SUPPORTED {
            return Err(Error::Unsupported {
                what: "this texture format and usage",
            });
        }
        check("vkCreateImage", code)?;
        let mut requirements = VkMemoryRequirements::zeroed();
        // SAFETY: the image was just created.
        unsafe {
            shared
                .dfns
                .get_image_memory_requirements(shared.device, image, &mut requirements);
        }
        let memory = match shared.allocate(&requirements, MemoryLocation::Device, false) {
            Ok(allocation) => allocation.memory,
            Err(error) => {
                shared.retire(Garbage::Image {
                    image,
                    views: [0, 0],
                    memory: 0,
                });
                return Err(error);
            }
        };
        // SAFETY: image and memory are valid and the memory is large enough.
        let code = unsafe {
            shared
                .dfns
                .bind_image_memory(shared.device, image, memory, 0)
        };
        let aspect = if depth {
            VK_IMAGE_ASPECT_DEPTH_BIT
        } else {
            VK_IMAGE_ASPECT_COLOR_BIT
        };
        let view_usage = VK_IMAGE_USAGE_SAMPLED_BIT
            | VK_IMAGE_USAGE_STORAGE_BIT
            | VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT
            | VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT;
        let views = check("vkBindImageMemory", code).and_then(|()| {
            if usage & view_usage == 0 {
                return Ok([0, 0]);
            }
            let all = create_view(shared, image, info.format, aspect, options.mip_levels)?;
            let mip0 = create_view(shared, image, info.format, aspect, 1);
            match mip0 {
                Ok(mip0) => Ok([all, mip0]),
                Err(error) => {
                    shared.retire(Garbage::Image {
                        image: 0,
                        views: [all, 0],
                        memory: 0,
                    });
                    Err(error)
                }
            }
        });
        match views {
            Ok([view, view_mip0]) => Ok(NativeTexture {
                shared: shared.clone(),
                image,
                view,
                view_mip0,
                memory,
                aspect,
                options: options.clone(),
                state: Mutex::new(ImageState::default()),
                swapchain: None,
            }),
            Err(error) => {
                shared.retire(Garbage::Image {
                    image,
                    views: [0, 0],
                    memory,
                });
                Err(error)
            }
        }
    }
}

fn create_view(
    shared: &Shared,
    image: VkImage,
    format: u32,
    aspect: u32,
    levels: u32,
) -> Result<VkImageView> {
    let mut info = VkImageViewCreateInfo::new();
    info.image = image;
    info.view_type = VK_IMAGE_VIEW_TYPE_2D;
    info.format = format;
    info.subresource_range = VkImageSubresourceRange {
        aspect_mask: aspect,
        base_mip_level: 0,
        level_count: levels,
        base_array_layer: 0,
        layer_count: 1,
    };
    let mut view = 0;
    // SAFETY: valid create info and device.
    let code = unsafe {
        shared
            .dfns
            .create_image_view(shared.device, &info, std::ptr::null(), &mut view)
    };
    check("vkCreateImageView", code)?;
    Ok(view)
}

impl Drop for NativeTexture {
    fn drop(&mut self) {
        if let Some(swap) = &self.swapchain {
            self.shared.retire(Garbage::Semaphore(swap.acquire));
            return;
        }
        self.shared.retire(Garbage::Image {
            image: self.image,
            views: [self.view, self.view_mip0],
            memory: self.memory,
        });
    }
}

fn mip_region(texture: &NativeTexture, mip: u32) -> VkBufferImageCopy {
    let (width, height) = texture.options.mip_size(mip);
    VkBufferImageCopy {
        buffer_offset: 0,
        buffer_row_length: 0,
        buffer_image_height: 0,
        image_subresource: VkImageSubresourceLayers {
            aspect_mask: texture.aspect,
            mip_level: mip,
            base_array_layer: 0,
            layer_count: 1,
        },
        image_offset: VkOffset3D { x: 0, y: 0, z: 0 },
        image_extent: VkExtent3D {
            width,
            height,
            depth: 1,
        },
    }
}

pub(crate) fn write_texture(
    shared: &Arc<Shared>,
    texture: &NativeTexture,
    mip: u32,
    data: &[u8],
) -> Result<()> {
    let staging = NativeBuffer::new(
        shared,
        data.len() as u64,
        VK_BUFFER_USAGE_TRANSFER_SRC_BIT,
        MemoryLocation::Upload,
    )?;
    staging.write_mapped(0, data);
    let ticket = shared.record_and_submit(&[], &[], |cmd| {
        let mut barriers = Barriers::default();
        barriers.image(
            texture,
            VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
            VK_PIPELINE_STAGE_2_ALL_TRANSFER_BIT,
            VK_ACCESS_2_TRANSFER_WRITE_BIT,
            true,
        );
        barriers.flush(shared, cmd);
        let region = mip_region(texture, mip);
        // SAFETY: the buffer holds the whole mip level and the image is in the transfer layout.
        unsafe {
            shared.dfns.cmd_copy_buffer_to_image(
                cmd,
                staging.buffer,
                texture.image,
                VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
                1,
                &region,
            );
        }
        Ok(())
    })?;
    shared.wait(ticket, u64::MAX)?;
    Ok(())
}

pub(crate) fn read_texture(
    shared: &Arc<Shared>,
    texture: &NativeTexture,
    mip: u32,
    out: &mut [u8],
) -> Result<()> {
    shared.wait_idle()?;
    let staging = NativeBuffer::new(
        shared,
        out.len() as u64,
        VK_BUFFER_USAGE_TRANSFER_DST_BIT,
        MemoryLocation::Readback,
    )?;
    let ticket = shared.record_and_submit(&[], &[], |cmd| {
        let mut barriers = Barriers::default();
        barriers.image(
            texture,
            VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
            VK_PIPELINE_STAGE_2_ALL_TRANSFER_BIT,
            VK_ACCESS_2_TRANSFER_READ_BIT,
            false,
        );
        barriers.flush(shared, cmd);
        let region = mip_region(texture, mip);
        // SAFETY: the buffer holds the whole mip level and the image is in the transfer layout.
        unsafe {
            shared.dfns.cmd_copy_image_to_buffer(
                cmd,
                texture.image,
                VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
                staging.buffer,
                1,
                &region,
            );
        }
        Ok(())
    })?;
    shared.wait(ticket, u64::MAX)?;
    staging.read_mapped(0, out);
    Ok(())
}

pub(crate) fn copy_region(texture: &NativeTexture, mip: u32) -> VkBufferImageCopy {
    mip_region(texture, mip)
}

pub(crate) struct NativeSampler {
    shared: Arc<Shared>,
    pub sampler: VkSampler,
}

impl Drop for NativeSampler {
    fn drop(&mut self) {
        self.shared.retire(Garbage::Sampler(self.sampler));
    }
}

fn filter(filter: Filter) -> u32 {
    match filter {
        Filter::Nearest => VK_FILTER_NEAREST,
        Filter::Linear => VK_FILTER_LINEAR,
    }
}

fn address_mode(mode: AddressMode) -> u32 {
    match mode {
        AddressMode::Repeat => VK_SAMPLER_ADDRESS_MODE_REPEAT,
        AddressMode::MirrorRepeat => VK_SAMPLER_ADDRESS_MODE_MIRRORED_REPEAT,
        AddressMode::ClampToEdge => VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
    }
}

pub(crate) fn create_sampler(
    shared: &Arc<Shared>,
    options: &SamplerOptions,
) -> Result<NativeSampler> {
    if options.max_anisotropy < 1.0 {
        return Err(invalid("max_anisotropy is at least 1.0"));
    }
    let mut info = VkSamplerCreateInfo::new();
    info.mag_filter = filter(options.mag);
    info.min_filter = filter(options.min);
    info.mipmap_mode = match options.mipmap {
        Filter::Nearest => VK_SAMPLER_MIPMAP_MODE_NEAREST,
        Filter::Linear => VK_SAMPLER_MIPMAP_MODE_LINEAR,
    };
    info.address_mode_u = address_mode(options.address_u);
    info.address_mode_v = address_mode(options.address_v);
    info.address_mode_w = address_mode(options.address_w);
    info.anisotropy_enable = u32::from(options.max_anisotropy > 1.0);
    info.max_anisotropy = options.max_anisotropy;
    info.max_lod = 1000.0;
    info.border_color = VK_BORDER_COLOR_FLOAT_TRANSPARENT_BLACK;
    let mut sampler = 0;
    // SAFETY: valid create info and device.
    let code = unsafe {
        shared
            .dfns
            .create_sampler(shared.device, &info, std::ptr::null(), &mut sampler)
    };
    check("vkCreateSampler", code)?;
    Ok(NativeSampler {
        shared: shared.clone(),
        sampler,
    })
}
