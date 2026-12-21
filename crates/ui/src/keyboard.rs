//! The keyboard layouts TessOS offers, and the line that gives Hyprland one.

/// A keyboard layout: what the console calls it and what Wayland (XKB) calls it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keyboard {
    pub name: &'static str,
    pub keymap: &'static str,
    pub layout: &'static str,
    pub variant: &'static str,
}

/// The layouts offered. All type Latin letters, so a user name and a passphrase can be typed.
pub const KEYBOARDS: &[Keyboard] = &[
    keyboard("English (US)", "us", "us", ""),
    keyboard("English (US, international)", "us-acentos", "us", "intl"),
    keyboard("English (UK)", "uk", "gb", ""),
    keyboard("English (Dvorak)", "dvorak", "us", "dvorak"),
    keyboard("English (Colemak)", "colemak", "us", "colemak"),
    keyboard("Belgian", "be-latin1", "be", ""),
    keyboard("Danish", "dk-latin1", "dk", ""),
    keyboard("Dutch", "nl", "nl", ""),
    keyboard("Finnish", "fi", "fi", ""),
    keyboard("French", "fr-latin1", "fr", ""),
    keyboard("French (Switzerland)", "fr_CH-latin1", "ch", "fr"),
    keyboard("German", "de-latin1", "de", ""),
    keyboard("German (Switzerland)", "de_CH-latin1", "ch", ""),
    keyboard("Italian", "it", "it", ""),
    keyboard("Norwegian", "no-latin1", "no", ""),
    keyboard("Polish", "pl", "pl", ""),
    keyboard("Portuguese", "pt-latin1", "pt", ""),
    keyboard("Portuguese (Brazil)", "br-abnt2", "br", ""),
    keyboard("Spanish", "es", "es", ""),
    keyboard("Swedish", "sv-latin1", "se", ""),
];

const fn keyboard(
    name: &'static str,
    keymap: &'static str,
    layout: &'static str,
    variant: &'static str,
) -> Keyboard {
    Keyboard {
        name,
        keymap,
        layout,
        variant,
    }
}

/// How the line starts that sets the layout in the system's Hyprland configs.
const LINE: &str = "hl.config({ input = { kb_layout = ";

impl Keyboard {
    /// The layout with this XKB name and variant.
    pub fn find(layout: &str, variant: &str) -> Option<&'static Keyboard> {
        KEYBOARDS
            .iter()
            .find(|k| k.layout == layout && k.variant == variant)
    }

    /// The Hyprland config `text` with this layout, set right after its opening comment so that
    /// everything the file does or loads later can still change it. Hyprland's own default is US.
    pub fn set_in(&self, text: &str) -> String {
        let mut out = String::new();
        let mut line = (self.layout != "us" || !self.variant.is_empty()).then(|| {
            format!(
                "{LINE}\"{}\", kb_variant = \"{}\" }} }})\n",
                self.layout, self.variant
            )
        });
        for old in text.lines().filter(|l| !l.starts_with(LINE)) {
            if !old.starts_with("--")
                && let Some(line) = line.take()
            {
                out += &line;
            }
            out += old;
            out.push('\n');
        }
        out + &line.unwrap_or_default()
    }

    /// The layout and variant a Hyprland config sets with [`Keyboard::set_in`]'s line.
    pub fn read_from(text: &str) -> Option<(String, String)> {
        let line = text.lines().rfind(|l| l.starts_with(LINE))?;
        let mut quoted = line.split('"').skip(1).step_by(2).map(str::to_owned);
        Some((quoted.next()?, quoted.next().unwrap_or_default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_goes_before_what_the_file_loads() {
        let text = "-- A session.\n\nhl.bind(1)\ndofile(desktop)\n";
        let swiss = Keyboard::find("ch", "fr").expect("Swiss French");
        let set = swiss.set_in(text);
        assert!(set.starts_with("-- A session.\nhl.config({ input = { kb_layout = \"ch\""));
        assert_eq!(Keyboard::read_from(&set), Some(("ch".into(), "fr".into())));
        assert_eq!(swiss.set_in(&set), set);
        // A line at the end, after `desktop.lua` is loaded, moves up.
        let late = format!("{text}{}", set.lines().nth(1).expect("line"));
        assert_eq!(swiss.set_in(&late), set);
        let us = Keyboard::find("us", "").expect("US");
        assert_eq!(us.set_in(&set), text);
        assert_eq!(Keyboard::read_from(text), None);
    }
}
