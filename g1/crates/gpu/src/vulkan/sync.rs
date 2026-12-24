//! Automatic synchronization. Every buffer and image remembers how it was last used; before a
//! command uses it again, `Barriers` adds the pipeline barrier (and image layout transition) the
//! change of use needs. Submissions are numbered by the timeline, and barriers see everything
//! submitted before them, so tracking per resource is enough across command lists.

use super::resources::{NativeBuffer, NativeTexture};
use super::shared::Shared;
use super::vk::*;

/// What is still outstanding on a resource: its last write and the stages that read it since.
#[derive(Default)]
pub(crate) struct Hazard {
    write: Option<(u64, u64)>,
    reads: u64,
    visible_stages: u64,
    visible_access: u64,
}

impl Hazard {
    /// The last write and the reads since, which a layout transition must always wait for because
    /// it writes the image whatever the visibility of earlier accesses.
    fn outstanding(&self) -> Option<(u64, u64)> {
        self.write
            .map(|(stage, access)| (stage | self.reads, access))
    }

    /// Records an access and returns the `(stage, access)` scope it must wait for, if any.
    pub(crate) fn access(&mut self, stage: u64, access: u64, write: bool) -> Option<(u64, u64)> {
        if write {
            let pending = match (self.write, self.reads) {
                (None, 0) => None,
                (write, reads) => {
                    Some((write.map_or(0, |w| w.0) | reads, write.map_or(0, |w| w.1)))
                }
            };
            *self = Hazard {
                write: Some((stage, access)),
                ..Hazard::default()
            };
            return pending;
        }
        self.reads |= stage;
        let write = self.write?;
        if self.visible_stages & stage == stage && self.visible_access & access == access {
            return None;
        }
        self.visible_stages |= stage;
        self.visible_access |= access;
        Some(write)
    }
}

pub(crate) struct ImageState {
    pub layout: u32,
    pub hazard: Hazard,
}

impl Default for ImageState {
    fn default() -> Self {
        ImageState {
            layout: VK_IMAGE_LAYOUT_UNDEFINED,
            hazard: Hazard::default(),
        }
    }
}

impl ImageState {
    /// The state of a freshly acquired swapchain image: contents undefined, and the first use must
    /// chain with the acquire semaphore, which is waited at all stages.
    pub(crate) fn acquired() -> Self {
        ImageState {
            layout: VK_IMAGE_LAYOUT_UNDEFINED,
            hazard: Hazard {
                write: Some((VK_PIPELINE_STAGE_2_ALL_COMMANDS_BIT, 0)),
                ..Hazard::default()
            },
        }
    }

    /// Returns `(old_layout, src_stage, src_access)` when a barrier is needed.
    pub(crate) fn access(
        &mut self,
        layout: u32,
        stage: u64,
        access: u64,
        write: bool,
    ) -> Option<(u32, u64, u64)> {
        let outstanding = self.hazard.outstanding();
        let pending = self.hazard.access(stage, access, write);
        if layout == self.layout {
            return pending.map(|(s, a)| (layout, s, a));
        }
        let old = self.layout;
        self.layout = layout;
        let (src_stage, src_access) = pending.or(outstanding).unwrap_or((0, 0));
        if !write {
            self.hazard.visible_stages |= stage;
            self.hazard.visible_access |= access;
        }
        Some((old, src_stage, src_access))
    }
}

#[derive(Default)]
pub(crate) struct Barriers {
    buffers: Vec<VkBufferMemoryBarrier2>,
    images: Vec<VkImageMemoryBarrier2>,
}

impl Barriers {
    pub(crate) fn buffer(&mut self, buffer: &NativeBuffer, stage: u64, access: u64, write: bool) {
        let Some((src_stage, src_access)) = buffer.state.lock().access(stage, access, write) else {
            return;
        };
        let mut barrier = VkBufferMemoryBarrier2::new();
        barrier.src_stage_mask = src_stage;
        barrier.src_access_mask = src_access;
        barrier.dst_stage_mask = stage;
        barrier.dst_access_mask = access;
        barrier.src_queue_family_index = VK_QUEUE_FAMILY_IGNORED;
        barrier.dst_queue_family_index = VK_QUEUE_FAMILY_IGNORED;
        barrier.buffer = buffer.buffer;
        barrier.size = VK_WHOLE_SIZE;
        self.buffers.push(barrier);
    }

    pub(crate) fn image(
        &mut self,
        texture: &NativeTexture,
        layout: u32,
        stage: u64,
        access: u64,
        write: bool,
    ) {
        let Some((old, src_stage, src_access)) =
            texture.state.lock().access(layout, stage, access, write)
        else {
            return;
        };
        let mut barrier = VkImageMemoryBarrier2::new();
        barrier.src_stage_mask = src_stage;
        barrier.src_access_mask = src_access;
        barrier.dst_stage_mask = stage;
        barrier.dst_access_mask = access;
        barrier.old_layout = old;
        barrier.new_layout = layout;
        barrier.src_queue_family_index = VK_QUEUE_FAMILY_IGNORED;
        barrier.dst_queue_family_index = VK_QUEUE_FAMILY_IGNORED;
        barrier.image = texture.image;
        barrier.subresource_range = VkImageSubresourceRange {
            aspect_mask: texture.aspect,
            base_mip_level: 0,
            level_count: VK_REMAINING_MIP_LEVELS,
            base_array_layer: 0,
            layer_count: VK_REMAINING_ARRAY_LAYERS,
        };
        self.images.push(barrier);
    }

    pub(crate) fn flush(&mut self, shared: &Shared, cmd: VkCommandBuffer) {
        if self.buffers.is_empty() && self.images.is_empty() {
            return;
        }
        let mut dependency = VkDependencyInfo::new();
        dependency.buffer_memory_barrier_count = self.buffers.len() as u32;
        dependency.p_buffer_memory_barriers = self.buffers.as_ptr();
        dependency.image_memory_barrier_count = self.images.len() as u32;
        dependency.p_image_memory_barriers = self.images.as_ptr();
        // SAFETY: the command buffer is recording and the barrier arrays outlive the call.
        unsafe { shared.dfns.cmd_pipeline_barrier2(cmd, &dependency) };
        self.buffers.clear();
        self.images.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMPUTE: u64 = 1;
    const TRANSFER: u64 = 2;
    const READ: u64 = 4;
    const WRITE: u64 = 8;

    #[test]
    fn read_after_read_needs_no_barrier() {
        let mut hazard = Hazard::default();
        assert_eq!(hazard.access(COMPUTE, READ, false), None);
        assert_eq!(hazard.access(TRANSFER, READ, false), None);
    }

    #[test]
    fn read_after_write_waits_for_the_write_once() {
        let mut hazard = Hazard::default();
        assert_eq!(hazard.access(COMPUTE, WRITE, true), None);
        assert_eq!(hazard.access(TRANSFER, READ, false), Some((COMPUTE, WRITE)));
        assert_eq!(hazard.access(TRANSFER, READ, false), None);
        assert_eq!(hazard.access(COMPUTE, READ, false), Some((COMPUTE, WRITE)));
    }

    #[test]
    fn write_after_read_waits_for_the_readers() {
        let mut hazard = Hazard::default();
        hazard.access(COMPUTE, READ, false);
        hazard.access(TRANSFER, READ, false);
        assert_eq!(
            hazard.access(COMPUTE, WRITE, true),
            Some((COMPUTE | TRANSFER, 0))
        );
        assert_eq!(hazard.access(COMPUTE, WRITE, true), Some((COMPUTE, WRITE)));
    }

    #[test]
    fn layout_changes_always_need_a_barrier() {
        let mut state = ImageState::default();
        assert_eq!(
            state.access(VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, TRANSFER, WRITE, true),
            Some((VK_IMAGE_LAYOUT_UNDEFINED, 0, 0))
        );
        let barrier = state.access(
            VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
            COMPUTE,
            READ,
            false,
        );
        assert_eq!(
            barrier,
            Some((VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, TRANSFER, WRITE))
        );
        assert_eq!(
            state.access(
                VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
                COMPUTE,
                READ,
                false
            ),
            None
        );
    }
}
