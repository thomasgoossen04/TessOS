//! What the interfaces of the TessOS apps share.

mod buttons;
mod desktop;
mod gpu;
mod header;
pub mod i18n;
pub mod keyboard;
pub mod oled;
mod packages;
pub mod prompt;
mod theme;
mod titlebar;

pub use buttons::{TITLEBARS_PLUGIN, follow_titlebars};
pub use desktop::flat_colors;
pub use gpu::has_vulkan;
pub use header::section_header;
pub use packages::Packages;
pub use theme::{
    Appearance, ButtonSide, ICON_SETS, OPACITY_RANGE, THEME_FILE, Titlebar, WINDOW_OPACITY,
    custom_seed, has_theme, use_theme,
};
pub use titlebar::WindowFrame;
