//! When Vulkan instances are created and destroyed. Some drivers (NVIDIA's) crash when two
//! threads are in the loader's global functions at once, as they initialize themselves there, or
//! when one instance is destroyed while another is in use on another thread, as they keep
//! window-system state per process. So instances are created under one lock, and an instance that
//! is done with is only retired: retired instances are destroyed once no instance is in use.

use std::sync::Mutex;

use super::vk::{PFN_vkDestroyInstance, VkInstance};
use crate::error::Result;
use crate::sys::Library;

struct Retired {
    destroy: PFN_vkDestroyInstance,
    instance: VkInstance,
    _drivers: Vec<Library>,
}

// SAFETY: an instance handle may be destroyed from any thread once nothing uses it.
unsafe impl Send for Retired {}

struct Instances {
    live: usize,
    retired: Vec<Retired>,
}

static INSTANCES: Mutex<Instances> = Mutex::new(Instances {
    live: 0,
    retired: Vec::new(),
});

fn lock() -> std::sync::MutexGuard<'static, Instances> {
    INSTANCES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Runs `create`, which makes an instance, while no instance is being destroyed, and counts the
/// instance as in use when it succeeds.
pub(crate) fn create<T>(create: impl FnOnce() -> Result<T>) -> Result<T> {
    let mut instances = lock();
    let created = create()?;
    instances.live += 1;
    Ok(created)
}

/// Marks an instance created through `create` as unused; nothing may use it afterwards. It is
/// destroyed, with every other retired instance, once no instance is in use.
pub(crate) fn retire(destroy: PFN_vkDestroyInstance, instance: VkInstance, drivers: Vec<Library>) {
    let mut instances = lock();
    instances.live -= 1;
    instances.retired.push(Retired {
        destroy,
        instance,
        _drivers: drivers,
    });
    if instances.live == 0 {
        for retired in instances.retired.drain(..) {
            // SAFETY: retired instances have no users, and no other instance exists.
            unsafe { (retired.destroy)(retired.instance, std::ptr::null()) };
        }
    }
}
