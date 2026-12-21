//! The window buttons of programs that draw their own header bar, such as Firefox: hidden while the
//! title bars, which have the same buttons, are on.

use std::io;
use std::path::Path;
use std::process::Command;

/// The title bar plugin. `desktop.lua` names it when the owner's layout has title bars.
pub const TITLEBARS_PLUGIN: &str = "/usr/lib/tessos/tess-titlebars.so";

const SCHEMA: &str = "org.gnome.desktop.wm.preferences";
const KEY: &str = "button-layout";
/// GTK's own value, and the same without its button.
const SHOWN: &str = "appmenu:close";
const HIDDEN: &str = "appmenu:";

/// The `gsettings` action that follows the title bars; none when `current` already does or is a
/// layout the owner chose.
fn action(current: &str, titlebars: bool) -> Option<&'static [&'static str]> {
    match (current, titlebars) {
        (SHOWN, true) => Some(&["set", SCHEMA, KEY, HIDDEN]),
        (HIDDEN, false) => Some(&["reset", SCHEMA, KEY]),
        _ => None,
    }
}

/// Shows or hides the buttons as the `desktop.lua` in `home` has title bars. Running programs
/// follow at once. Needs the owner's session bus.
pub fn follow_titlebars(home: &Path) -> io::Result<()> {
    let desktop = match std::fs::read_to_string(home.join(".config/tessos/desktop.lua")) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let current = Command::new("/usr/bin/gsettings")
        .args(["get", SCHEMA, KEY])
        .output()?;
    let current = String::from_utf8_lossy(&current.stdout);
    let current = current.trim().trim_matches('\'');
    let Some(args) = action(current, desktop.contains(TITLEBARS_PLUGIN)) else {
        return Ok(());
    };
    if !Command::new("/usr/bin/gsettings")
        .args(args)
        .status()?
        .success()
    {
        return Err(io::Error::other(format!("gsettings could not set {KEY}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_follow_the_title_bars_unless_the_owner_chose_a_layout() {
        assert_eq!(action(SHOWN, true).and_then(<[_]>::last), Some(&HIDDEN));
        assert_eq!(action(HIDDEN, false).and_then(<[_]>::first), Some(&"reset"));
        assert_eq!(action(HIDDEN, true), None);
        assert_eq!(action(SHOWN, false), None);
        for titlebars in [true, false] {
            assert_eq!(action("close,minimize:", titlebars), None);
        }
    }
}
