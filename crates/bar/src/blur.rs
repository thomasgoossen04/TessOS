//! How Hyprland blurs what is behind see-through windows and the bars.

use crate::Block;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Blur {
    /// What is behind shows sharp, which costs the graphics card nothing.
    Off,
    /// The wallpaper is blurred once and shown behind windows and bars until it changes, as
    /// `session.lua` of `tess-shell` sets it.
    #[default]
    Fast,
    /// Everything behind is blurred, other windows too, each time some of it changes.
    High,
}

impl Blur {
    pub const ALL: [Blur; 3] = [Blur::Off, Blur::Fast, Blur::High];

    pub fn label(self) -> &'static str {
        match self {
            Blur::Off => "Off",
            Blur::Fast => "Fast",
            Blur::High => "High quality",
        }
    }

    /// The choice in a `desktop.lua`.
    pub fn read(text: &str) -> Blur {
        let lua = Block::Blur.lua(text);
        if lua.contains("enabled = false") {
            Blur::Off
        } else if lua.contains("xray = false") {
            Blur::High
        } else {
            Blur::Fast
        }
    }

    /// What [`Block::Blur`] holds for the choice.
    pub fn lua(self) -> &'static str {
        match self {
            Blur::Off => "hl.config({ decoration = { blur = { enabled = false } } })\n",
            Blur::Fast => "",
            Blur::High => {
                "hl.config({ decoration = { blur = { xray = false } } })\n\
                 hl.layer_rule({ match = { namespace = \"^tess-(bar|taskbar)$\" }, xray = false })\n"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_survives_desktop_lua_and_setup() {
        let base = "hl.config({ decoration = { blur = { enabled = true } } })\n";
        assert_eq!(Blur::read(base), Blur::Fast);
        for blur in Blur::ALL {
            let text = Block::Blur.set(base, blur.lua());
            assert_eq!(Blur::read(&text), blur);
            assert_eq!(crate::keep_settings_blocks(&text, base), text);
            assert_eq!(Block::Blur.set(&text, Blur::Fast.lua()), base);
        }
    }

    #[test]
    fn high_quality_undoes_what_the_session_sets() {
        let session = include_str!("../../shell/files/session.lua");
        for line in Blur::High.lua().lines() {
            let fast = line.replace("xray = false", "xray = true");
            assert!(session.contains(&fast), "{fast}");
        }
    }
}
