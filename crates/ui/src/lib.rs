//! What the interfaces of the TessOS apps share.

mod desktop;
mod gpu;
mod secret;
mod theme;
mod titlebar;

pub use gpu::avoid_broken_vulkan;
pub use secret::Secret;
pub use theme::{Appearance, THEME_FILE, Titlebar, custom_seed};
