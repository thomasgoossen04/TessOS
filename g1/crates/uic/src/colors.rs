//! A theme's colors as plain data, for programs that theme something else with them: a window
//! manager, a toolkit or a terminal.

use g1_ui::Color;

use crate::theme::UicTheme;

/// Every color of a theme in its mode and seed, with the roles a theme leaves unset filled in the
/// way the components fill them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeColors {
    /// The window background.
    pub canvas: Color,
    /// Panels and cards.
    pub surface: Color,
    /// Inputs and other wells.
    pub field: Color,
    pub text: Color,
    /// Secondary text.
    pub muted: Color,
    /// Separators.
    pub line: Color,
    /// Control outlines.
    pub border: Color,
    pub accent: Color,
    /// Text on `accent`.
    pub on_accent: Color,
    /// Accented text on `surface`.
    pub emphasis: Color,
    pub secondary: Color,
    /// Text on `secondary`.
    pub on_secondary: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
    /// Text on `danger`.
    pub on_danger: Color,
    /// Code keywords.
    pub syntax: Color,
    /// Code strings and numbers.
    pub literal: Color,
    /// Fully transparent in themes whose panels have no outline.
    pub panel_border: Color,
    pub control_border: Color,
    /// Code blocks and other sunken areas.
    pub inset: Color,
    /// May be translucent.
    pub selection: Color,
    pub focus_ring: Color,
    /// The chosen segment of a segmented control.
    pub segment_fill: Color,
    pub segment_text: Color,
    pub danger_border: Color,
    /// The fill of controls that show `text`.
    pub control: Color,
}

impl ThemeColors {
    /// Each color with its name: the keys of `themes.json`, and `control`.
    pub fn named(&self) -> [(&'static str, Color); 27] {
        [
            ("canvas", self.canvas),
            ("surface", self.surface),
            ("field", self.field),
            ("text", self.text),
            ("muted", self.muted),
            ("line", self.line),
            ("border", self.border),
            ("accent", self.accent),
            ("onAccent", self.on_accent),
            ("emphasis", self.emphasis),
            ("secondary", self.secondary),
            ("onSecondary", self.on_secondary),
            ("success", self.success),
            ("warning", self.warning),
            ("danger", self.danger),
            ("onDanger", self.on_danger),
            ("syntax", self.syntax),
            ("literal", self.literal),
            ("panelBorder", self.panel_border),
            ("controlBorder", self.control_border),
            ("inset", self.inset),
            ("selection", self.selection),
            ("focusRing", self.focus_ring),
            ("segmentFill", self.segment_fill),
            ("segmentText", self.segment_text),
            ("dangerBorder", self.danger_border),
            ("control", self.control),
        ]
    }
}

impl UicTheme {
    /// The theme's colors, for use outside `g1-uic`.
    pub fn colors(&self) -> ThemeColors {
        let p = &self.palette;
        ThemeColors {
            canvas: p.canvas,
            surface: p.surface,
            field: p.field,
            text: p.text,
            muted: p.muted,
            line: p.line,
            border: p.border,
            accent: p.accent,
            on_accent: p.on_accent,
            emphasis: p.emphasis,
            secondary: p.secondary,
            on_secondary: p.on_secondary,
            success: p.success,
            warning: p.warning,
            danger: p.danger,
            on_danger: p.on_danger,
            syntax: p.syntax,
            literal: p.literal,
            panel_border: self.panel_border(),
            control_border: p.control_border.unwrap_or(p.accent),
            inset: p.inset.unwrap_or(p.field),
            selection: self.to_ui_theme().selection,
            focus_ring: self.focus_color(),
            segment_fill: p.segment_fill.unwrap_or(p.accent),
            segment_text: p.segment_text.unwrap_or(p.on_accent),
            danger_border: p.danger_border.unwrap_or(p.danger),
            control: self.control_fill(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mode, Seed, ThemePreset};

    #[test]
    fn colors_follow_the_seed_and_fill_unset_roles() {
        let plain = UicTheme::preset(ThemePreset::Dusk, Mode::Dark, Seed::Original).colors();
        assert_eq!(plain.inset, plain.field);
        assert_eq!(plain.segment_text, plain.on_accent);
        let seeded = UicTheme::preset(ThemePreset::Dusk, Mode::Dark, Seed::Green).colors();
        assert_ne!(plain.accent, seeded.accent);
        assert_eq!(seeded.control_border, seeded.accent);
    }
}
