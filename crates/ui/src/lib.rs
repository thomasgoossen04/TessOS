//! What the interfaces of the TessOS apps share.

mod buttons;
mod desktop;
mod gpu;
pub mod keyboard;
mod packages;
pub mod prompt;
mod secret;
mod theme;
mod titlebar;

pub use buttons::{TITLEBARS_PLUGIN, follow_titlebars};
pub use gpu::avoid_broken_vulkan;
pub use packages::Packages;
pub use secret::Secret;
pub use theme::{
    Appearance, ICON_SETS, OPACITY_RANGE, THEME_FILE, Titlebar, WINDOW_OPACITY, custom_seed,
    use_theme,
};
pub use titlebar::WindowFrame;
