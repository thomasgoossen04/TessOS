//! Gets g1 onto OpenGL where Vulkan is installed but none of its drivers starts, as in a virtual
//! machine without Venus. g1 falls back to OpenGL only when Vulkan says it has no backend, and a
//! driver that fails to start is another error; with every driver hidden it is the former.

use std::os::unix::process::CommandExt;
use std::process::Command;

use g1::gpu::{BackendKind, Device};

/// Which drivers the Vulkan loader reads; an empty file hides them all.
const DRIVERS: &str = "VK_DRIVER_FILES";

/// Whether g1 draws with Vulkan, without which a transparent window is black.
pub fn has_vulkan() -> bool {
    Device::adapters(BackendKind::Vulkan).is_ok_and(|adapters| !adapters.is_empty())
}

/// Starts the program again without Vulkan drivers if Vulkan can't list its GPUs. Returns when
/// there is nothing to do; call it before anything is shown.
pub fn avoid_broken_vulkan() -> Result<(), String> {
    // Already set by the owner, or by the first start.
    if std::env::var_os(DRIVERS).is_some() || Device::adapters(BackendKind::Vulkan).is_ok() {
        return Ok(());
    }
    let program = std::env::current_exe().map_err(|e| format!("can't find myself: {e}"))?;
    let error = Command::new(program)
        .args(std::env::args_os().skip(1))
        .env(DRIVERS, "/dev/null")
        .exec();
    Err(format!("can't start again without Vulkan: {error}"))
}
