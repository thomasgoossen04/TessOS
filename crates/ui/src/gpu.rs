//! GPU startup helpers shared by TessOS apps.
//!
//! `g1::gpu` falls back to OpenGL on any Vulkan failure and opens only the compositor's Vulkan ICD
//! when presenting, so apps do not enumerate all Vulkan drivers up front (which would load
//! unrelated GPU drivers and keep their device nodes open).

use g1::gpu::{BackendKind, Device, DeviceOptions, PowerPreference};

/// Whether g1 draws with Vulkan on the presenting GPU, without which a transparent window is black.
pub fn has_vulkan() -> bool {
    Device::open(DeviceOptions {
        backend: BackendKind::Vulkan,
        power: PowerPreference::LowPower,
        present: true,
        ..DeviceOptions::default()
    })
    .is_ok()
}

/// Entry hook kept for apps that call it before opening a window. `g1::gpu` falls back to OpenGL
/// on any Vulkan error itself.
pub fn avoid_broken_vulkan() -> Result<(), String> {
    Ok(())
}
