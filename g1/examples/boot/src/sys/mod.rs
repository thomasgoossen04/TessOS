//! What the probe asks the system directly.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::console_is_text;

/// Only Linux has the console.
#[cfg(not(target_os = "linux"))]
pub fn console_is_text() -> Option<bool> {
    None
}
