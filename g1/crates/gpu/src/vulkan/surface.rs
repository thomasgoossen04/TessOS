//! Window surfaces and swapchains. A swapchain is rebuilt when the window changes size or the
//! driver reports it out of date. Each acquired image becomes a short-lived texture that carries
//! its acquire semaphore; `present` transitions the image and hands it to the presentation engine.

use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use g1_core::Mutex;

use super::resources::{NativeTexture, SwapImage};
use super::shared::{Garbage, Shared, check};
use super::sync::{Barriers, ImageState};
use super::vk::*;
use crate::backend::Acquired;
use crate::error::{Error, Result};
use crate::resource::{SurfaceOptions, TextureOptions};
use crate::types::{Format, TextureUsage};
use crate::window::{NativeHandle, NativeWindow};

struct Swapchain {
    handle: VkSwapchainKHR,
    images: Vec<VkImage>,
    views: Vec<VkImageView>,
    render_done: Vec<VkSemaphore>,
    format: Format,
    usage: TextureUsage,
    width: u32,
    height: u32,
}

pub(crate) struct NativeSurface {
    shared: Arc<Shared>,
    surface: VkSurfaceKHR,
    vsync: bool,
    transparent: bool,
    xlib: bool,
    state: Mutex<SurfaceState>,
    _keep_alive: Arc<dyn Any + Send + Sync>,
}

struct SurfaceState {
    swapchain: Option<Swapchain>,
    wanted: (u32, u32),
    dirty: bool,
}

pub(crate) fn create(
    shared: &Arc<Shared>,
    window: &NativeWindow,
    options: &SurfaceOptions,
) -> Result<NativeSurface> {
    if !shared.has_swapchain {
        return Err(Error::Unsupported {
            what: "window surfaces on this device",
        });
    }
    let mut surface = 0;
    let code = match window.handle {
        NativeHandle::Wayland {
            display,
            surface: wl_surface,
        } if shared.surface_extensions.wayland => {
            let mut info = VkWaylandSurfaceCreateInfoKHR::new();
            info.display = display;
            info.surface = wl_surface;
            // SAFETY: the handles stay valid while `window.keep_alive` lives, which the surface holds.
            unsafe {
                shared.ifns.create_wayland_surface_khr(
                    shared.instance,
                    &info,
                    std::ptr::null(),
                    &mut surface,
                )
            }
        }
        NativeHandle::Xlib {
            display,
            window: xwindow,
        } if shared.surface_extensions.xlib => {
            let mut info = VkXlibSurfaceCreateInfoKHR::new();
            info.dpy = display;
            info.window = xwindow as std::ffi::c_ulong;
            // SAFETY: as above.
            unsafe {
                shared.ifns.create_xlib_surface_khr(
                    shared.instance,
                    &info,
                    std::ptr::null(),
                    &mut surface,
                )
            }
        }
        _ => {
            return Err(Error::Unsupported {
                what: "this window system for Vulkan surfaces",
            });
        }
    };
    check("vkCreate*SurfaceKHR", code)?;
    let native = NativeSurface {
        shared: shared.clone(),
        surface,
        vsync: options.vsync,
        transparent: window.transparent,
        xlib: matches!(window.handle, NativeHandle::Xlib { .. }),
        state: Mutex::new(SurfaceState {
            swapchain: None,
            wanted: window.size,
            dirty: true,
        }),
        _keep_alive: window.keep_alive.clone(),
    };
    let mut supported = 0;
    // SAFETY: valid physical device, queue family and surface.
    let code = unsafe {
        shared.ifns.get_physical_device_surface_support_khr(
            shared.physical,
            shared.queue_family,
            surface,
            &mut supported,
        )
    };
    check("vkGetPhysicalDeviceSurfaceSupportKHR", code)?;
    if supported == 0 {
        return Err(Error::Unsupported {
            what: "presenting to this window from the device's queue",
        });
    }
    Ok(native)
}

fn pick_format(formats: &[VkSurfaceFormatKHR]) -> Option<(u32, u32, Format)> {
    let preferred = [
        (VK_FORMAT_B8G8R8A8_UNORM, Format::Bgra8Unorm),
        (VK_FORMAT_R8G8B8A8_UNORM, Format::Rgba8Unorm),
        (VK_FORMAT_B8G8R8A8_SRGB, Format::Bgra8Srgb),
        (VK_FORMAT_R8G8B8A8_SRGB, Format::Rgba8Srgb),
    ];
    for (vk, format) in preferred {
        if let Some(found) = formats.iter().find(|f| f.format == vk) {
            return Some((vk, found.color_space, format));
        }
    }
    None
}

/// How the window system reads the images' alpha. A transparent window wants premultiplied
/// colors; `INHERIT` leaves it to the window system, which for an X11 window with an alpha channel
/// means the same. NVIDIA offers only `OPAQUE` there, and an X compositor reads the alpha by the
/// window's visual whatever the swapchain says.
fn composite_alpha(supported: u32, transparent: bool, xlib: bool) -> Option<u32> {
    let wanted: &[u32] = match (transparent, xlib) {
        (false, _) => &[VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR],
        (true, false) => &[
            VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR,
            VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR,
        ],
        (true, true) => &[
            VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR,
            VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR,
            VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR,
        ],
    };
    let found = wanted.iter().copied().find(|&bit| supported & bit != 0);
    // An opaque window takes whatever there is.
    found.or_else(|| (!transparent && supported != 0).then(|| 1 << supported.trailing_zeros()))
}

impl NativeSurface {
    fn build_swapchain(&self, state: &mut SurfaceState) -> Result<()> {
        let shared = &self.shared;
        shared.wait_queue_idle()?;
        let mut caps = VkSurfaceCapabilitiesKHR::zeroed();
        // SAFETY: valid physical device and surface.
        let code = unsafe {
            shared.ifns.get_physical_device_surface_capabilities_khr(
                shared.physical,
                self.surface,
                &mut caps,
            )
        };
        check("vkGetPhysicalDeviceSurfaceCapabilitiesKHR", code)?;

        let formats = query_vec(
            |count, data| {
                // SAFETY: the standard two-call enumeration with a matching buffer.
                unsafe {
                    shared.ifns.get_physical_device_surface_formats_khr(
                        shared.physical,
                        self.surface,
                        count,
                        data,
                    )
                }
            },
            VkSurfaceFormatKHR::zeroed(),
        )?;
        let (vk_format, color_space, format) = pick_format(&formats).ok_or(Error::Unsupported {
            what: "an 8-bit surface format",
        })?;
        let modes = query_vec(
            |count, data| {
                // SAFETY: the standard two-call enumeration with a matching buffer.
                unsafe {
                    shared.ifns.get_physical_device_surface_present_modes_khr(
                        shared.physical,
                        self.surface,
                        count,
                        data,
                    )
                }
            },
            0u32,
        )?;
        let mode = if self.vsync {
            VK_PRESENT_MODE_FIFO_KHR
        } else if modes.contains(&VK_PRESENT_MODE_MAILBOX_KHR) {
            VK_PRESENT_MODE_MAILBOX_KHR
        } else if modes.contains(&VK_PRESENT_MODE_IMMEDIATE_KHR) {
            VK_PRESENT_MODE_IMMEDIATE_KHR
        } else {
            VK_PRESENT_MODE_FIFO_KHR
        };
        let extent = if caps.current_extent.width == u32::MAX {
            VkExtent2D {
                width: state.wanted.0.clamp(
                    caps.min_image_extent.width,
                    caps.max_image_extent.width.max(1),
                ),
                height: state.wanted.1.clamp(
                    caps.min_image_extent.height,
                    caps.max_image_extent.height.max(1),
                ),
            }
        } else {
            caps.current_extent
        };
        if extent.width == 0 || extent.height == 0 {
            return Err(Error::Window {
                message: "the window has no visible area to draw to".into(),
            });
        }
        let mut count = caps.min_image_count + 1;
        if caps.max_image_count > 0 {
            count = count.min(caps.max_image_count);
        }
        let wanted_usage = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT
            | VK_IMAGE_USAGE_TRANSFER_DST_BIT
            | VK_IMAGE_USAGE_TRANSFER_SRC_BIT;
        let old = state.swapchain.as_ref().map_or(0, |s| s.handle);
        let mut info = VkSwapchainCreateInfoKHR::new();
        info.surface = self.surface;
        info.min_image_count = count;
        info.image_format = vk_format;
        info.image_color_space = color_space;
        info.image_extent = extent;
        info.image_array_layers = 1;
        info.image_usage = wanted_usage & caps.supported_usage_flags;
        info.image_sharing_mode = VK_SHARING_MODE_EXCLUSIVE;
        info.pre_transform = caps.current_transform;
        info.composite_alpha =
            composite_alpha(caps.supported_composite_alpha, self.transparent, self.xlib).ok_or(
                Error::Unsupported {
                    what: "a transparent window on this device and window system",
                },
            )?;
        info.present_mode = mode;
        info.clipped = 1;
        info.old_swapchain = old;
        let mut handle = 0;
        // SAFETY: valid create info; the old swapchain is retired by this call.
        let code = unsafe {
            shared
                .dfns
                .create_swapchain_khr(shared.device, &info, std::ptr::null(), &mut handle)
        };
        check("vkCreateSwapchainKHR", code)?;
        if let Some(previous) = state.swapchain.take() {
            self.destroy_swapchain(previous);
        }
        let images = query_vec(
            |count, data| {
                // SAFETY: the standard two-call enumeration with a matching buffer.
                unsafe {
                    shared
                        .dfns
                        .get_swapchain_images_khr(shared.device, handle, count, data)
                }
            },
            0u64,
        )?;
        let mut views = Vec::new();
        let mut render_done = Vec::new();
        for image in &images {
            let mut view_info = VkImageViewCreateInfo::new();
            view_info.image = *image;
            view_info.view_type = VK_IMAGE_VIEW_TYPE_2D;
            view_info.format = vk_format;
            view_info.subresource_range = VkImageSubresourceRange {
                aspect_mask: VK_IMAGE_ASPECT_COLOR_BIT,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            };
            let mut view = 0;
            // SAFETY: valid create info and device.
            let code = unsafe {
                shared.dfns.create_image_view(
                    shared.device,
                    &view_info,
                    std::ptr::null(),
                    &mut view,
                )
            };
            check("vkCreateImageView", code)?;
            views.push(view);
            render_done.push(create_semaphore(shared)?);
        }
        state.swapchain = Some(Swapchain {
            handle,
            images,
            views,
            render_done,
            format,
            usage: image_usage(info.image_usage),
            width: extent.width,
            height: extent.height,
        });
        state.dirty = false;
        Ok(())
    }

    fn destroy_swapchain(&self, swapchain: Swapchain) {
        let shared = &self.shared;
        // SAFETY: the device is idle (`build_swapchain` waited), so nothing uses these.
        unsafe {
            for view in &swapchain.views {
                shared
                    .dfns
                    .destroy_image_view(shared.device, *view, std::ptr::null());
            }
            for semaphore in &swapchain.render_done {
                shared
                    .dfns
                    .destroy_semaphore(shared.device, *semaphore, std::ptr::null());
            }
            shared
                .dfns
                .destroy_swapchain_khr(shared.device, swapchain.handle, std::ptr::null());
        }
    }

    pub(crate) fn resize(&self, width: u32, height: u32) {
        let mut state = self.state.lock();
        if state.wanted != (width, height) {
            state.wanted = (width, height);
            state.dirty = true;
        }
    }

    pub(crate) fn format(&self) -> Result<Format> {
        let mut state = self.state.lock();
        if state.dirty || state.swapchain.is_none() {
            self.build_swapchain(&mut state)?;
        }
        Ok(state.swapchain.as_ref().expect("built above").format)
    }

    pub(crate) fn acquire(&self) -> Result<Acquired> {
        let shared = &self.shared;
        let mut state = self.state.lock();
        for _ in 0..3 {
            if state.dirty || state.swapchain.is_none() {
                self.build_swapchain(&mut state)?;
            }
            let swapchain = state.swapchain.as_ref().expect("built above");
            let acquire = create_semaphore(shared)?;
            let mut index = 0;
            // SAFETY: valid swapchain and an unsignaled semaphore.
            let code = unsafe {
                shared.dfns.acquire_next_image_khr(
                    shared.device,
                    swapchain.handle,
                    u64::MAX,
                    acquire,
                    0,
                    &mut index,
                )
            };
            if code == VK_ERROR_OUT_OF_DATE_KHR {
                shared.retire(Garbage::Semaphore(acquire));
                state.dirty = true;
                continue;
            }
            if code == VK_SUBOPTIMAL_KHR {
                state.dirty = true;
            } else if let Err(error) = check("vkAcquireNextImageKHR", code) {
                shared.retire(Garbage::Semaphore(acquire));
                return Err(error);
            }
            let swapchain = state.swapchain.as_ref().expect("built above");
            let options = TextureOptions {
                width: swapchain.width,
                height: swapchain.height,
                mip_levels: 1,
                format: swapchain.format,
                usage: swapchain.usage,
            };
            let slot = index as usize;
            let texture = NativeTexture {
                shared: shared.clone(),
                image: swapchain.images[slot],
                view: swapchain.views[slot],
                view_mip0: swapchain.views[slot],
                memory: 0,
                aspect: VK_IMAGE_ASPECT_COLOR_BIT,
                options: options.clone(),
                state: Mutex::new(ImageState::acquired()),
                swapchain: Some(SwapImage {
                    acquire,
                    render_done: swapchain.render_done[slot],
                    image_index: index,
                    waited: AtomicBool::new(false),
                }),
            };
            return Ok(Acquired {
                texture: Box::new(texture),
                texture_desc: options,
            });
        }
        Err(Error::SurfaceLost)
    }

    pub(crate) fn present(&self, frame: &NativeTexture) -> Result<()> {
        let shared = &self.shared;
        let swap = frame.swapchain.as_ref().ok_or_else(|| {
            crate::error::invalid("only frames from `Surface::acquire` can be presented")
        })?;
        let wait_acquire = !swap.waited.swap(true, Ordering::AcqRel);
        let waits: Vec<VkSemaphore> = if wait_acquire {
            vec![swap.acquire]
        } else {
            Vec::new()
        };
        let _guard = shared.queue_lock.lock();
        let (pool, cmd) = shared.begin_commands()?;
        let mut barriers = Barriers::default();
        barriers.image(frame, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR, 0, 0, false);
        barriers.flush(shared, cmd);
        // SAFETY: the command buffer is recording.
        let end = check("vkEndCommandBuffer", unsafe {
            shared.dfns.end_command_buffer(cmd)
        });
        let submitted =
            end.and_then(|()| shared.submit_locked(&[cmd], &waits, &[swap.render_done]));
        shared.retire(Garbage::Commands(pool, cmd));
        submitted?;

        let state = self.state.lock();
        let swapchain = state.swapchain.as_ref().ok_or(Error::SurfaceLost)?;
        let mut present = VkPresentInfoKHR::new();
        present.wait_semaphore_count = 1;
        present.p_wait_semaphores = &swap.render_done;
        present.swapchain_count = 1;
        present.p_swapchains = &swapchain.handle;
        present.p_image_indices = &swap.image_index;
        // SAFETY: the queue is externally synchronized by `queue_lock`; the arrays are locals.
        let code = unsafe { shared.dfns.queue_present_khr(shared.queue, &present) };
        drop(state);
        match code {
            VK_ERROR_OUT_OF_DATE_KHR | VK_SUBOPTIMAL_KHR => {
                self.state.lock().dirty = true;
                Ok(())
            }
            code => check("vkQueuePresentKHR", code),
        }
    }
}

impl Drop for NativeSurface {
    fn drop(&mut self) {
        let _ = self.shared.wait_queue_idle();
        let state = std::mem::replace(
            &mut *self.state.lock(),
            SurfaceState {
                swapchain: None,
                wanted: (0, 0),
                dirty: true,
            },
        );
        if let Some(swapchain) = state.swapchain {
            self.destroy_swapchain(swapchain);
        }
        // SAFETY: the swapchain is gone, so nothing uses the surface.
        unsafe {
            self.shared.ifns.destroy_surface_khr(
                self.shared.instance,
                self.surface,
                std::ptr::null(),
            );
        }
    }
}

fn image_usage(flags: u32) -> TextureUsage {
    let mut usage = TextureUsage::RENDER_TARGET;
    if flags & VK_IMAGE_USAGE_TRANSFER_DST_BIT != 0 {
        usage |= TextureUsage::COPY_DST;
    }
    if flags & VK_IMAGE_USAGE_TRANSFER_SRC_BIT != 0 {
        usage |= TextureUsage::COPY_SRC;
    }
    usage
}

fn create_semaphore(shared: &Shared) -> Result<VkSemaphore> {
    let info = VkSemaphoreCreateInfo::new();
    let mut semaphore = 0;
    // SAFETY: valid create info and device.
    let code = unsafe {
        shared
            .dfns
            .create_semaphore(shared.device, &info, std::ptr::null(), &mut semaphore)
    };
    check("vkCreateSemaphore", code)?;
    Ok(semaphore)
}

/// Runs a Vulkan "count, then fill" enumeration.
fn query_vec<T: Clone>(mut call: impl FnMut(&mut u32, *mut T) -> i32, zero: T) -> Result<Vec<T>> {
    let mut count = 0;
    check("enumeration", call(&mut count, std::ptr::null_mut()))?;
    let mut items = vec![zero; count as usize];
    let code = call(&mut count, items.as_mut_ptr());
    if code != VK_INCOMPLETE {
        check("enumeration", code)?;
    }
    items.truncate(count as usize);
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composite_alpha_fits_the_window() {
        let opaque = VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR;
        let premultiplied = VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR;
        let both = opaque | premultiplied;
        assert_eq!(composite_alpha(both, false, false), Some(opaque));
        assert_eq!(composite_alpha(both, true, false), Some(premultiplied));
        assert_eq!(composite_alpha(opaque, true, false), None);
        assert_eq!(composite_alpha(opaque, true, true), Some(opaque));
        assert_eq!(
            composite_alpha(premultiplied, false, false),
            Some(premultiplied)
        );
    }
}
