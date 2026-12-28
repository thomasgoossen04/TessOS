//! The keys that move between the columns, size them and open what is beside them, which the owner can
//! change.

use g1::ui::{Key, KeyPress, Shortcut};
use g1::uic::tr;

/// What each shortcut is called in the settings file and in the window, and its first keys.
const ALL: [(&str, &str, &str); Shortcuts::COUNT] = [
    ("next", "Next agent", "Ctrl+Right Ctrl+PageDown"),
    ("previous", "Previous agent", "Ctrl+Left Ctrl+PageUp"),
    ("wider", "Wider column", "Alt+Right"),
    ("narrower", "Narrower column", "Alt+Left"),
    ("terminal", "Show or hide the terminal", "Ctrl+`"),
    ("changes", "Agents or changes", "Ctrl+Shift+G"),
];

/// The keys of each shortcut, any of which works.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Shortcuts([Vec<Shortcut>; Shortcuts::COUNT]);

impl Default for Shortcuts {
    fn default() -> Shortcuts {
        Shortcuts(ALL.map(|(_, _, keys)| parse(keys).unwrap_or_default()))
    }
}

impl Shortcuts {
    pub(crate) const COUNT: usize = 6;

    /// [`Self::name`] in the interface's language.
    pub(crate) fn title(at: usize) -> String {
        match Self::name(at) {
            "Next agent" => tr!("Next agent"),
            "Previous agent" => tr!("Previous agent"),
            "Wider column" => tr!("Wider column"),
            "Narrower column" => tr!("Narrower column"),
            "Show or hide the terminal" => tr!("Show or hide the terminal"),
            "Agents or changes" => tr!("Agents or changes"),
            other => other.to_owned(),
        }
    }

    pub(crate) fn name(at: usize) -> &'static str {
        ALL[at].1
    }

    /// The keys of a shortcut, as [`Shortcut::parse`] reads them.
    pub(crate) fn keys(&self, at: usize) -> Vec<String> {
        self.0[at].iter().filter_map(spell).collect()
    }

    /// Reads `keys` from the settings file. Ones that make no sense leave the shortcut as it is.
    pub(crate) fn read(&mut self, id: &str, keys: &str) {
        if let Some(at) = ALL.iter().position(|(known, _, _)| *known == id)
            && let Some(keys) = parse(keys)
        {
            self.0[at] = keys;
        }
    }

    /// The lines of the settings file for the shortcuts that were changed.
    pub(crate) fn file(&self) -> String {
        let changed = (0..Self::COUNT).filter(|at| self.is_changed(*at));
        changed
            .map(|at| format!("shortcut.{} = {}\n", ALL[at].0, self.keys(at).join(" ")))
            .collect()
    }

    pub(crate) fn is_changed(&self, at: usize) -> bool {
        self.0[at] != Shortcuts::default().0[at]
    }

    /// Gives a shortcut the pressed keys in place of its own, or says why it can't have them.
    pub(crate) fn set(&mut self, at: usize, press: &KeyPress) -> Result<(), String> {
        let keys = Shortcut {
            key: press.key,
            modifiers: press.modifiers,
        };
        let name = spell(&keys).ok_or_else(|| tr!("This key can't be used."))?;
        let held = keys.modifiers;
        let function = name.rsplit('+').next().is_some_and(|key| {
            key.strip_prefix('F')
                .is_some_and(|number| !number.is_empty())
        });
        if !(held.ctrl || held.alt || held.meta || function) {
            return Err(tr!(
                "Agents need {name} for themselves. Hold Ctrl, Alt or Super with it.",
                name = name
            ));
        }
        self.give(at, vec![keys])
    }

    /// Goes back to the first keys of a shortcut, unless another has them by now.
    pub(crate) fn reset(&mut self, at: usize) -> Result<(), String> {
        self.give(at, Shortcuts::default().0[at].clone())
    }

    fn give(&mut self, at: usize, keys: Vec<Shortcut>) -> Result<(), String> {
        for (other, taken) in self.0.iter().enumerate() {
            if let Some(keys) = taken.iter().find(|taken| keys.contains(taken))
                && other != at
            {
                let keys = spell(keys).unwrap_or_default();
                return Err(tr!(
                    "{keys} is taken by “{shortcut}”.",
                    keys = keys,
                    shortcut = Self::title(other)
                ));
            }
        }
        self.0[at] = keys;
        Ok(())
    }
}

/// Whether a key only counts together with another one.
pub(crate) fn is_modifier(key: Key) -> bool {
    matches!(key, Key::Ctrl | Key::Alt | Key::Shift | Key::Meta)
}

fn parse(keys: &str) -> Option<Vec<Shortcut>> {
    keys.split_whitespace().map(Shortcut::parse).collect()
}

/// The keys in the form [`Shortcut::parse`] reads.
fn spell(keys: &Shortcut) -> Option<String> {
    let name = format!("{:?}", keys.key);
    let name = name.strip_prefix("Num").unwrap_or(&name);
    let sign = || {
        let signs = "- = [ ] \\ ; ' ` , . /".split(' ');
        let mut signs = signs.filter(|sign| Key::from_name(sign) == Some(keys.key));
        signs.next()
    };
    let name = if Key::from_name(name) == Some(keys.key) {
        name
    } else {
        sign()?
    };
    let held = keys.modifiers;
    let held = [
        (held.meta, "Super+"),
        (held.ctrl, "Ctrl+"),
        (held.alt, "Alt+"),
        (held.shift, "Shift+"),
    ];
    let held: String = held.iter().filter(|(on, _)| *on).map(|(_, n)| *n).collect();
    Some(held + name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(keys: &str) -> KeyPress {
        let keys = Shortcut::parse(keys).expect("keys");
        KeyPress {
            key: keys.key,
            modifiers: keys.modifiers,
            repeat: false,
        }
    }

    #[test]
    fn every_kind_of_key_is_spelled_as_it_is_read() {
        for keys in [
            "Super+Ctrl+Alt+Shift+A",
            "Ctrl+1",
            "Alt+PageDown",
            "Ctrl+[",
            "Ctrl+=",
            "F12",
        ] {
            let read = Shortcut::parse(keys).expect("keys");
            assert_eq!(spell(&read).as_deref(), Some(keys));
        }
    }

    #[test]
    fn keys_for_typing_and_taken_ones_are_refused() {
        let mut shortcuts = Shortcuts::default();
        assert!(shortcuts.set(0, &press("Shift+N")).is_err());
        assert!(shortcuts.set(0, &press("F")).is_err());
        assert!(shortcuts.set(0, &press("Alt+Right")).is_err());
        assert_eq!(shortcuts, Shortcuts::default());
        shortcuts.set(0, &press("F6")).expect("a function key");
        shortcuts.set(2, &press("Ctrl+Right")).expect("free now");
        assert!(shortcuts.reset(0).is_err());
        shortcuts.reset(2).expect("its own keys");
        shortcuts.reset(0).expect("free again");
        assert_eq!(shortcuts, Shortcuts::default());
    }

    #[test]
    fn changed_keys_survive_the_file() {
        let mut shortcuts = Shortcuts::default();
        assert!(shortcuts.file().is_empty());
        shortcuts.set(1, &press("Ctrl+=")).expect("keys");
        assert_eq!(shortcuts.file(), "shortcut.previous = Ctrl+=\n");
        let mut read = Shortcuts::default();
        read.read("previous", "Ctrl+=");
        read.read("next", "Ctrl+Nothing");
        assert_eq!(read, shortcuts);
    }
}
