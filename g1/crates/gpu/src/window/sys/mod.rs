//! Picks the window backend of the target platform.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::{Lock, Monitors, Waker, Window, compositor_device};

#[cfg(not(target_os = "linux"))]
mod no_monitors;
#[cfg(not(target_os = "linux"))]
pub(crate) use no_monitors::{Lock, Monitors, compositor_device};

#[cfg(target_family = "wasm")]
mod web;
#[cfg(target_family = "wasm")]
pub(crate) use web::{Waker, Window};

#[cfg(not(any(target_os = "linux", target_family = "wasm")))]
mod unsupported;
#[cfg(not(any(target_os = "linux", target_family = "wasm")))]
pub(crate) use unsupported::{Waker, Window};
