//! `Theme`: the colors and sizes built-in controls use, readable by views through `Cx::theme`.

use crate::color::Color;
use crate::style::{Motion, Shadows};
use crate::text::Font;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub dark: bool,
    pub background: Color,
    pub surface: Color,
    pub panel: Color,
    pub control: Color,
    pub control_hover: Color,
    pub control_active: Color,
    pub border: Color,
    pub border_strong: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_text: Color,
    pub selection: Color,
    pub text: Color,
    pub text_muted: Color,
    pub danger: Color,
    pub warning: Color,
    pub success: Color,
    pub font: Font,
    pub text_size: f32,
    /// Line height as a multiple of the text size.
    pub line_height: f32,
    pub corner_radius: f32,
    pub control_height: f32,
    /// Shadows of the wells controls sit in: boxes, tracks and text inputs.
    pub field_shadows: Shadows,
    /// Shadows of slider thumbs and switch knobs.
    pub knob_shadows: Shadows,
    pub motion: Motion,
}

impl Default for Theme {
    fn default() -> Theme {
        Theme::dark()
    }
}

impl Theme {
    pub fn dark() -> Theme {
        Theme {
            dark: true,
            background: Color::hex(0x0E1015),
            surface: Color::hex(0x151821),
            panel: Color::hex(0x1C202B),
            control: Color::hex(0x252A38),
            control_hover: Color::hex(0x2F3647),
            control_active: Color::hex(0x3A4256),
            border: Color::rgba(1.0, 1.0, 1.0, 0.10),
            border_strong: Color::rgba(1.0, 1.0, 1.0, 0.22),
            accent: Color::hex(0x4F8CFF),
            accent_hover: Color::hex(0x699FFF),
            accent_text: Color::WHITE,
            selection: Color::hex(0x4F8CFF).with_alpha(0.35),
            text: Color::hex(0xF2F4F8),
            text_muted: Color::rgba(0.95, 0.96, 0.98, 0.56),
            danger: Color::hex(0xE05A5A),
            warning: Color::hex(0xE2A545),
            success: Color::hex(0x4EB87B),
            font: Font::REGULAR,
            text_size: 14.0,
            line_height: 1.35,
            corner_radius: 8.0,
            control_height: 34.0,
            field_shadows: Shadows::default(),
            knob_shadows: Shadows::default(),
            motion: Motion::Subtle,
        }
    }

    pub fn light() -> Theme {
        Theme {
            dark: false,
            background: Color::hex(0xF5F6F8),
            surface: Color::hex(0xFFFFFF),
            panel: Color::hex(0xEBEEF3),
            control: Color::hex(0xE3E7EF),
            control_hover: Color::hex(0xD6DCE8),
            control_active: Color::hex(0xC6CFDF),
            border: Color::rgba(0.0, 0.0, 0.0, 0.10),
            border_strong: Color::rgba(0.0, 0.0, 0.0, 0.22),
            accent: Color::hex(0x2B6EF2),
            accent_hover: Color::hex(0x1F5DD9),
            accent_text: Color::WHITE,
            selection: Color::hex(0x2B6EF2).with_alpha(0.30),
            text: Color::hex(0x12151C),
            text_muted: Color::rgba(0.07, 0.08, 0.11, 0.56),
            danger: Color::hex(0xC93E3E),
            warning: Color::hex(0xC5821D),
            success: Color::hex(0x2E945B),
            ..Theme::dark()
        }
    }
}
