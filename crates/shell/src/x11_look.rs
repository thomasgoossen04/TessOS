//! How GTK programs on X11 are to look. On Wayland GTK reads that from `gsettings` itself; on X11 it
//! only asks the XSETTINGS manager (`x11_scale`) and otherwise is light Adwaita.

use std::process::Command;

use g1::dbus::{Connection, Error};

/// Names and values of XSETTINGS.
pub(crate) type Look = Vec<(&'static str, String)>;

const INTERFACE: &str = "org.gnome.desktop.interface";
const WINDOWS: &str = "org.gnome.desktop.wm.preferences";
/// The setting, and the schema and key it comes from.
const SETTINGS: [(&str, &str, &str); 4] = [
    ("Net/ThemeName", INTERFACE, "gtk-theme"),
    ("Net/IconThemeName", INTERFACE, "icon-theme"),
    ("Gtk/FontName", INTERFACE, "font-name"),
    ("Gtk/DecorationLayout", WINDOWS, "button-layout"),
];
/// dconf, which keeps what `gsettings` sets, sends this after every change.
const CHANGED: &str = "type='signal',interface='ca.desrt.dconf.Writer',member='Notify'";

/// Calls `tell` with the look now and after every change, until it returns `false`.
pub(crate) fn follow(tell: impl Fn(Look) -> bool) {
    if let Err(e) = watch(&tell) {
        eprintln!("tess-shell: can't follow the theme for X11 programs: {e}");
        // Without the changes, the look of now is better than none.
        tell(read());
    }
}

fn watch(tell: &impl Fn(Look) -> bool) -> Result<(), Error> {
    let mut bus = Connection::session()?;
    bus.add_match(CHANGED)?;
    let mut told = None;
    loop {
        let look = read();
        if told.as_ref() != Some(&look) {
            if !tell(look.clone()) {
                return Ok(());
            }
            told = Some(look);
        }
        while bus.receive()?.member != "Notify" {}
    }
}

fn read() -> Look {
    SETTINGS
        .iter()
        .filter_map(|(name, schema, key)| {
            let output = Command::new("/usr/bin/gsettings")
                .args(["get", schema, key])
                .output()
                .ok()?;
            Some((*name, value(&String::from_utf8_lossy(&output.stdout))?))
        })
        .collect()
}

/// The text in the answer of `gsettings get`, unless it is empty. GNOME's name for the menu in a
/// button layout is not GTK's.
fn value(answer: &str) -> Option<String> {
    let text = answer.trim().trim_matches('\'');
    (!text.is_empty()).then(|| text.replace("appmenu", "menu"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read_without_their_quotes() {
        assert_eq!(value("'tessos-a'\n").as_deref(), Some("tessos-a"));
        assert_eq!(value("'appmenu:'\n").as_deref(), Some("menu:"));
        assert_eq!(value("''\n"), None);
        assert_eq!(value(""), None);
    }
}
