//! Giving the whole desktop a look of `tess_ui`: the owner's theme file and everything that has to
//! change with it.

use std::path::{Path, PathBuf};
use tess_ui::{Appearance, Titlebar};

fn write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    g1::fs::write_atomic(path, text.as_bytes())
        .map_err(|e| format!("can't write {}: {e}", path.display()))
}

/// `desktop.lua` for `look`: the window frame of its theme and the title bar plugin, the layout
/// as it was.
fn desktop_lua(text: &str, look: Appearance) -> String {
    let framed = crate::set_window_frame(text, &look.window_frame().lua());
    match crate::desktop_layout(text) {
        Some(layout) => crate::set_desktop_layout(&framed, layout, look.titlebar != Titlebar::Off),
        None => framed,
    }
}

/// Writes `look` into the owner's theme file only.
pub fn save(home: &Path, look: Appearance) -> Result<(), String> {
    write(&home.join(".config/tessos/theme.conf"), &look.file())
}

/// Gives the desktop `look`: the owner's theme file, Hyprland's window frame, GTK, Qt, the
/// terminal and the title bars, then has Hyprland `reload`
/// so the frame and title bars change too. Blocks for as long as the programs it runs.
pub fn apply(
    home: &Path,
    look: Appearance,
    reload: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let config: PathBuf = home.join(".config/tessos");
    save(home, look)?;
    let lua = config.join("desktop.lua");
    if let Ok(text) = std::fs::read_to_string(&lua) {
        write(&lua, &desktop_lua(&text, look))?;
    }
    let desktop = look
        .apply_desktop(home)
        .map_err(|e| format!("GTK, Qt, the terminal or the title bars: {e}"));
    let prompt = tess_ui::prompt::refresh(home, look);
    reload()?;
    desktop.and(prompt.map(drop))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Layout;
    use g1::uic::ThemePreset;

    #[test]
    fn the_frame_follows_the_theme_and_the_layout_stays() {
        let look = Appearance::default();
        let text = crate::set_desktop_layout(
            "hl.config({ general = { layout = \"dwindle\" } })\n",
            Layout::Floating,
            true,
        );
        let themed = desktop_lua(&text, look);
        assert!(themed.contains(&look.window_frame().lua()));
        assert_eq!(crate::desktop_layout(&themed), Some(Layout::Floating));
        assert!(themed.contains(crate::TITLEBARS_PLUGIN));

        let other = Appearance {
            preset: ThemePreset::Pixel,
            titlebar: Titlebar::Off,
            ..look
        };
        let again = desktop_lua(&themed, other);
        assert!(again.contains(&other.window_frame().lua()));
        assert_eq!(again.matches("border_size").count(), 1);
        assert!(!again.contains(crate::TITLEBARS_PLUGIN));
        assert_eq!(crate::desktop_layout(&again), Some(Layout::Floating));
    }
}
