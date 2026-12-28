//! State shared by every Vulkan object: the loaded functions, the device and its single queue, the
//! timeline semaphore that numbers submissions, memory allocation and deferred destruction.
//!
//! Every submission signals the timeline with the next value, so `completed()` says which
//! submissions the GPU has finished. A dropped resource is not destroyed at once: its handles go
//! to the garbage list tagged with the last submission, and are destroyed when the timeline
//! reaches that tag.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};

use g1_core::Mutex;

use super::vk::*;
use crate::device::Capabilities;
use crate::error::{Error, Result};
use crate::sys::Library;
use crate::types::MemoryLocation;

pub(crate) fn check(call: &'static str, code: i32) -> Result<()> {
    match code {
        VK_SUCCESS => Ok(()),
        VK_ERROR_OUT_OF_HOST_MEMORY | VK_ERROR_OUT_OF_DEVICE_MEMORY => Err(Error::OutOfMemory),
        VK_ERROR_DEVICE_LOST => Err(Error::DeviceLost),
        VK_ERROR_SURFACE_LOST_KHR => Err(Error::SurfaceLost),
        code => Err(Error::Backend { call, code }),
    }
}

pub(crate) enum Garbage {
    Buffer {
        buffer: VkBuffer,
        memory: VkDeviceMemory,
    },
    Image {
        image: VkImage,
        views: [VkImageView; 2],
        memory: VkDeviceMemory,
    },
    Sampler(VkSampler),
    Pipeline {
        pipeline: VkPipeline,
        layout: VkPipelineLayout,
        set_layout: VkDescriptorSetLayout,
    },
    Accel(VkAccelerationStructureKHR),
    Semaphore(VkSemaphore),
    /// Goes to `Shared::idle_commands` instead of being destroyed.
    Commands(VkCommandPool, VkCommandBuffer),
}

#[derive(Clone, Copy, Default)]
pub(crate) struct RayTracingProps {
    pub handle_size: u32,
    pub handle_alignment: u32,
    pub base_alignment: u32,
    pub max_recursion_depth: u32,
    pub scratch_alignment: u32,
}

pub(crate) struct Allocation {
    pub memory: VkDeviceMemory,
    pub mapped: *mut u8,
}

pub(crate) struct Shared {
    pub(crate) instance: VkInstance,
    pub(crate) physical: VkPhysicalDevice,
    pub(crate) device: VkDevice,
    pub(crate) queue: VkQueue,
    pub(crate) queue_family: u32,
    pub(crate) ifns: InstanceFns,
    pub(crate) dfns: DeviceFns,
    pub(crate) memory: VkPhysicalDeviceMemoryProperties,
    pub(crate) timeline: VkSemaphore,
    pub(crate) submitted: AtomicU64,
    pub(crate) queue_lock: Mutex<()>,
    garbage: Mutex<Vec<(u64, Garbage)>>,
    /// Reset command pools with their one buffer, for the next submission. NVIDIA's driver never
    /// frees what a buffer with push descriptors took, so a pool per submission would leak.
    idle_commands: Mutex<Vec<(VkCommandPool, VkCommandBuffer)>>,
    pub(crate) caps: Capabilities,
    pub(crate) rt: RayTracingProps,
    pub(crate) has_swapchain: bool,
    pub(crate) surface_extensions: SurfaceExtensions,
    pub(crate) destroy_instance_fn: PFN_vkDestroyInstance,
    messenger: VkDebugUtilsMessengerEXT,
    drivers: Vec<Library>,
    _library: Option<Library>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct SurfaceExtensions {
    pub wayland: bool,
    pub xlib: bool,
}

// SAFETY: Vulkan handles are plain values; every call that needs external synchronization
// (queue submission, command pools) is made under `queue_lock` or on a pool owned by one list.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Sync for Shared {}

pub(crate) struct Parts {
    pub instance: VkInstance,
    pub physical: VkPhysicalDevice,
    pub device: VkDevice,
    pub queue: VkQueue,
    pub queue_family: u32,
    pub ifns: InstanceFns,
    pub dfns: DeviceFns,
    pub memory: VkPhysicalDeviceMemoryProperties,
    pub caps: Capabilities,
    pub rt: RayTracingProps,
    pub has_swapchain: bool,
    pub surface_extensions: SurfaceExtensions,
    pub destroy_instance_fn: PFN_vkDestroyInstance,
    pub drivers: Vec<Library>,
    pub library: Option<Library>,
    pub messenger: VkDebugUtilsMessengerEXT,
}

impl Shared {
    pub(crate) fn new(parts: Parts) -> Result<Shared> {
        let mut type_info = VkSemaphoreTypeCreateInfo::new();
        type_info.semaphore_type = VK_SEMAPHORE_TYPE_TIMELINE;
        let mut info = VkSemaphoreCreateInfo::new();
        info.p_next = (&type_info as *const VkSemaphoreTypeCreateInfo).cast();
        let mut timeline = 0;
        // SAFETY: `info` and its `p_next` chain are alive, and the device is valid.
        let code = unsafe {
            parts
                .dfns
                .create_semaphore(parts.device, &info, std::ptr::null(), &mut timeline)
        };
        check("vkCreateSemaphore", code)?;
        Ok(Shared {
            instance: parts.instance,
            physical: parts.physical,
            device: parts.device,
            queue: parts.queue,
            queue_family: parts.queue_family,
            ifns: parts.ifns,
            dfns: parts.dfns,
            memory: parts.memory,
            timeline,
            submitted: AtomicU64::new(0),
            queue_lock: Mutex::new(()),
            garbage: Mutex::new(Vec::new()),
            idle_commands: Mutex::new(Vec::new()),
            caps: parts.caps,
            rt: parts.rt,
            has_swapchain: parts.has_swapchain,
            surface_extensions: parts.surface_extensions,
            destroy_instance_fn: parts.destroy_instance_fn,
            messenger: parts.messenger,
            drivers: parts.drivers,
            _library: parts.library,
        })
    }

    pub(crate) fn completed(&self) -> u64 {
        let mut value = 0;
        // SAFETY: the timeline belongs to this device.
        unsafe {
            self.dfns
                .get_semaphore_counter_value(self.device, self.timeline, &mut value);
        }
        value
    }

    /// `Ok(false)` if `timeout_ns` passed first.
    pub(crate) fn wait(&self, ticket: u64, timeout_ns: u64) -> Result<bool> {
        if ticket == 0 || self.completed() >= ticket {
            return Ok(true);
        }
        if timeout_ns == 0 {
            return Ok(false);
        }
        let mut info = VkSemaphoreWaitInfo::new();
        info.semaphore_count = 1;
        info.p_semaphores = &self.timeline;
        info.p_values = &ticket;
        // SAFETY: the pointers refer to locals that outlive the call.
        let code = unsafe { self.dfns.wait_semaphores(self.device, &info, timeout_ns) };
        match code {
            VK_TIMEOUT => Ok(false),
            code => check("vkWaitSemaphores", code).map(|()| true),
        }
    }

    pub(crate) fn wait_idle(&self) -> Result<()> {
        self.wait(self.submitted.load(Ordering::Acquire), u64::MAX)
            .map(|_| ())
    }

    /// Waits until the queue has finished everything, presentation included (the timeline does
    /// not cover presentation).
    pub(crate) fn wait_queue_idle(&self) -> Result<()> {
        let _guard = self.queue_lock.lock();
        // SAFETY: the queue is externally synchronized by `queue_lock`.
        check("vkQueueWaitIdle", unsafe {
            self.dfns.queue_wait_idle(self.queue)
        })
    }

    pub(crate) fn retire(&self, item: Garbage) {
        let ticket = self.submitted.load(Ordering::Acquire);
        self.garbage.lock().push((ticket, item));
        self.collect();
    }

    pub(crate) fn collect(&self) {
        let completed = self.completed();
        let ready: Vec<Garbage> = {
            let mut garbage = self.garbage.lock();
            let mut ready = Vec::new();
            let mut index = 0;
            while index < garbage.len() {
                if garbage[index].0 <= completed {
                    ready.push(garbage.swap_remove(index).1);
                } else {
                    index += 1;
                }
            }
            ready
        };
        for item in ready {
            self.destroy(item);
        }
    }

    fn destroy(&self, item: Garbage) {
        let null = std::ptr::null();
        // SAFETY: the item's handles were created on this device and the GPU no longer uses them.
        unsafe {
            match item {
                Garbage::Buffer { buffer, memory } => {
                    self.dfns.destroy_buffer(self.device, buffer, null);
                    self.dfns.free_memory(self.device, memory, null);
                }
                Garbage::Image {
                    image,
                    views,
                    memory,
                } => {
                    for view in views {
                        self.dfns.destroy_image_view(self.device, view, null);
                    }
                    self.dfns.destroy_image(self.device, image, null);
                    self.dfns.free_memory(self.device, memory, null);
                }
                Garbage::Sampler(sampler) => self.dfns.destroy_sampler(self.device, sampler, null),
                Garbage::Pipeline {
                    pipeline,
                    layout,
                    set_layout,
                } => {
                    self.dfns.destroy_pipeline(self.device, pipeline, null);
                    self.dfns.destroy_pipeline_layout(self.device, layout, null);
                    self.dfns
                        .destroy_descriptor_set_layout(self.device, set_layout, null);
                }
                Garbage::Accel(handle) => {
                    self.dfns
                        .destroy_acceleration_structure_khr(self.device, handle, null);
                }
                Garbage::Semaphore(semaphore) => {
                    self.dfns.destroy_semaphore(self.device, semaphore, null);
                }
                Garbage::Commands(pool, cmd) => {
                    if self.dfns.reset_command_pool(self.device, pool, 0) == VK_SUCCESS {
                        self.idle_commands.lock().push((pool, cmd));
                    } else {
                        self.dfns.destroy_command_pool(self.device, pool, null);
                    }
                }
            }
        }
    }

    /// Picks a memory type allowed by `type_bits` with all of `required` flags, preferring one that
    /// also has `preferred`.
    fn memory_type(&self, type_bits: u32, required: u32, preferred: u32) -> Option<u32> {
        let count = self.memory.memory_type_count as usize;
        let matches = |flags: u32, want: u32| flags & want == want;
        (0..count)
            .find(|i| {
                type_bits & (1 << i) != 0
                    && matches(
                        self.memory.memory_types[*i].property_flags,
                        required | preferred,
                    )
            })
            .or_else(|| {
                (0..count).find(|i| {
                    type_bits & (1 << i) != 0
                        && matches(self.memory.memory_types[*i].property_flags, required)
                })
            })
            .map(|i| i as u32)
    }

    pub(crate) fn allocate(
        &self,
        requirements: &VkMemoryRequirements,
        location: MemoryLocation,
        device_address: bool,
    ) -> Result<Allocation> {
        let host = VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;
        let (required, preferred) = match location {
            MemoryLocation::Device => (0, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT),
            MemoryLocation::Upload => (host, 0),
            MemoryLocation::Readback => (host, VK_MEMORY_PROPERTY_HOST_CACHED_BIT),
        };
        let index = self
            .memory_type(requirements.memory_type_bits, required, preferred)
            .ok_or(Error::OutOfMemory)?;
        let mut flags = VkMemoryAllocateFlagsInfo::new();
        flags.flags = VK_MEMORY_ALLOCATE_DEVICE_ADDRESS_BIT;
        let mut info = VkMemoryAllocateInfo::new();
        info.allocation_size = requirements.size;
        info.memory_type_index = index;
        if device_address {
            info.p_next = (&flags as *const VkMemoryAllocateFlagsInfo).cast();
        }
        let mut memory = 0;
        // SAFETY: `info` and the flags it points to are alive for the call.
        let code = unsafe {
            self.dfns
                .allocate_memory(self.device, &info, std::ptr::null(), &mut memory)
        };
        check("vkAllocateMemory", code)?;
        let mut mapped = std::ptr::null_mut();
        if required & VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT != 0 {
            let mut pointer: *mut c_void = std::ptr::null_mut();
            // SAFETY: the memory is host visible, unmapped, and the range is within it.
            let code = unsafe {
                self.dfns
                    .map_memory(self.device, memory, 0, VK_WHOLE_SIZE, 0, &mut pointer)
            };
            check("vkMapMemory", code)?;
            mapped = pointer.cast();
        }
        Ok(Allocation { memory, mapped })
    }

    /// Records into a fresh command buffer and submits it, returning the ticket. The command pool
    /// is retired with it.
    pub(crate) fn record_and_submit(
        &self,
        waits: &[VkSemaphore],
        signals: &[VkSemaphore],
        record: impl FnOnce(VkCommandBuffer) -> Result<()>,
    ) -> Result<u64> {
        let (pool, cmd) = self.begin_commands()?;
        let result = record(cmd).and_then(|()| {
            // SAFETY: the command buffer is in the recording state.
            check("vkEndCommandBuffer", unsafe {
                self.dfns.end_command_buffer(cmd)
            })
        });
        if let Err(error) = result {
            self.retire(Garbage::Commands(pool, cmd));
            return Err(error);
        }
        let ticket = self.submit_buffers(&[cmd], waits, signals);
        self.retire(Garbage::Commands(pool, cmd));
        ticket
    }

    fn create_commands(&self) -> Result<(VkCommandPool, VkCommandBuffer)> {
        let mut pool_info = VkCommandPoolCreateInfo::new();
        pool_info.flags = VK_COMMAND_POOL_CREATE_TRANSIENT_BIT;
        pool_info.queue_family_index = self.queue_family;
        let mut pool = 0;
        // SAFETY: valid create info and device.
        let code = unsafe {
            self.dfns
                .create_command_pool(self.device, &pool_info, std::ptr::null(), &mut pool)
        };
        check("vkCreateCommandPool", code)?;
        let mut alloc = VkCommandBufferAllocateInfo::new();
        alloc.command_pool = pool;
        alloc.level = VK_COMMAND_BUFFER_LEVEL_PRIMARY;
        alloc.command_buffer_count = 1;
        let mut cmd: VkCommandBuffer = std::ptr::null_mut();
        // SAFETY: `alloc` is valid and `cmd` has room for one handle.
        let code = unsafe {
            self.dfns
                .allocate_command_buffers(self.device, &alloc, &mut cmd)
        };
        if let Err(error) = check("vkAllocateCommandBuffers", code) {
            // SAFETY: the pool was just created and has no buffers.
            unsafe {
                self.dfns
                    .destroy_command_pool(self.device, pool, std::ptr::null());
            }
            return Err(error);
        }
        Ok((pool, cmd))
    }

    /// A command buffer that is recording, alone in its pool.
    pub(crate) fn begin_commands(&self) -> Result<(VkCommandPool, VkCommandBuffer)> {
        self.collect();
        let idle = self.idle_commands.lock().pop();
        let (pool, cmd) = match idle {
            Some(commands) => commands,
            None => self.create_commands()?,
        };
        let mut begin = VkCommandBufferBeginInfo::new();
        begin.flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT;
        // SAFETY: the buffer is new or was reset with its pool.
        let code = unsafe { self.dfns.begin_command_buffer(cmd, &begin) };
        if let Err(error) = check("vkBeginCommandBuffer", code) {
            self.retire(Garbage::Commands(pool, cmd));
            return Err(error);
        }
        Ok((pool, cmd))
    }

    /// Submits finished command buffers; waits and signals are binary semaphores. Returns the
    /// timeline value that completes with them.
    pub(crate) fn submit_buffers(
        &self,
        buffers: &[VkCommandBuffer],
        waits: &[VkSemaphore],
        signals: &[VkSemaphore],
    ) -> Result<u64> {
        let _guard = self.queue_lock.lock();
        self.submit_locked(buffers, waits, signals)
    }

    pub(crate) fn submit_locked(
        &self,
        buffers: &[VkCommandBuffer],
        waits: &[VkSemaphore],
        signals: &[VkSemaphore],
    ) -> Result<u64> {
        let ticket = self.submitted.load(Ordering::Acquire) + 1;
        let command_infos: Vec<VkCommandBufferSubmitInfo> = buffers
            .iter()
            .map(|cmd| {
                let mut info = VkCommandBufferSubmitInfo::new();
                info.command_buffer = *cmd;
                info
            })
            .collect();
        let semaphore_info = |semaphore: VkSemaphore, value: u64| {
            let mut info = VkSemaphoreSubmitInfo::new();
            info.semaphore = semaphore;
            info.value = value;
            info.stage_mask = VK_PIPELINE_STAGE_2_ALL_COMMANDS_BIT;
            info
        };
        let wait_infos: Vec<VkSemaphoreSubmitInfo> =
            waits.iter().map(|s| semaphore_info(*s, 0)).collect();
        let mut signal_infos: Vec<VkSemaphoreSubmitInfo> =
            signals.iter().map(|s| semaphore_info(*s, 0)).collect();
        signal_infos.push(semaphore_info(self.timeline, ticket));
        let mut submit = VkSubmitInfo2::new();
        submit.wait_semaphore_info_count = wait_infos.len() as u32;
        submit.p_wait_semaphore_infos = wait_infos.as_ptr();
        submit.command_buffer_info_count = command_infos.len() as u32;
        submit.p_command_buffer_infos = command_infos.as_ptr();
        submit.signal_semaphore_info_count = signal_infos.len() as u32;
        submit.p_signal_semaphore_infos = signal_infos.as_ptr();
        // SAFETY: the infos live until the call returns, and the queue is externally synchronized
        // by the caller holding `queue_lock`.
        let code = unsafe { self.dfns.queue_submit2(self.queue, 1, &submit, 0) };
        check("vkQueueSubmit2", code)?;
        self.submitted.store(ticket, Ordering::Release);
        Ok(ticket)
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        let _ = self.wait_idle();
        let items: Vec<(u64, Garbage)> = std::mem::take(&mut *self.garbage.lock());
        for (_, item) in items {
            self.destroy(item);
        }
        for (pool, _) in std::mem::take(&mut *self.idle_commands.lock()) {
            // SAFETY: the GPU has finished with the pool's buffer.
            unsafe {
                self.dfns
                    .destroy_command_pool(self.device, pool, std::ptr::null());
            }
        }
        // SAFETY: nothing uses the device any more; handles are destroyed once, children first.
        unsafe {
            self.dfns
                .destroy_semaphore(self.device, self.timeline, std::ptr::null());
            self.dfns.destroy_device(self.device, std::ptr::null());
            if self.messenger != 0 {
                self.ifns.destroy_debug_utils_messenger_ext(
                    self.instance,
                    self.messenger,
                    std::ptr::null(),
                );
            }
        }
        let drivers = std::mem::take(&mut self.drivers);
        super::instances::retire(self.destroy_instance_fn, self.instance, drivers);
    }
}
