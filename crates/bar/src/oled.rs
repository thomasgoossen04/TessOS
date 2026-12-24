//! Saving the OLED protection (`tess_ui::oled`) with everything that follows from it. The bars and
//! the wallpaper follow `oled.conf` by themselves; Hyprland, its title bars and Hypridle have files
//! of their own.

use crate::Block;
use std::io::ErrorKind;
use std::path::Path;
use tess_ui::oled::{Oled, is_connector};

/// The border of a window without focus on a monitor that keeps those dark.
const BORDER: &str = "rgba(80808030)";

/// What a running session has to do after [`save`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Changed {
    /// Hyprland reads its config and the title bars again.
    pub hyprland: bool,
    /// Hypridle starts again.
    pub idle: bool,
}

impl Changed {
    /// The requests for Hyprland's socket, or arguments of `hyprctl`.
    pub fn requests(self) -> Vec<[&'static str; 2]> {
        let mut requests = Vec::new();
        if self.hyprland {
            requests.push(["reload", ""]);
        }
        if self.idle {
            // Hyprland starts it, so it outlives the program that asks.
            requests.push(["eval", "hl.exec_cmd(\"tess-shell idle\")"]);
        }
        requests
    }
}

fn dimmed(oled: &Oled) -> impl Iterator<Item = &str> {
    oled.monitors
        .iter()
        .filter(|(name, protection)| protection.dim_windows && is_connector(name))
        .map(|(name, _)| name.as_str())
}

/// The window rules of `desktop.lua`.
fn windows_lua(oled: &Oled) -> String {
    dimmed(oled)
        .map(|name| {
            format!(
                "hl.window_rule({{ name = \"tess-oled-{name}\", match = {{ workspace = \"m[{name}]\", focus = false }}, border_color = \"{BORDER}\" }})\n"
            )
        })
        .collect()
}

fn read(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("can't read {}: {e}", path.display())),
    }
}

/// Writes `text` unless the file holds it, and says whether it did.
fn update(path: &Path, old: Option<&str>, text: &str) -> Result<bool, String> {
    if old.unwrap_or_default() == text {
        return Ok(false);
    }
    g1::fs::write_atomic(path, text.as_bytes())
        .map_err(|e| format!("can't write {}: {e}", path.display()))?;
    Ok(true)
}

pub fn save(home: &Path, oled: &Oled) -> Result<Changed, String> {
    oled.save(home)?;
    let config = home.join(".config/tessos");
    let mut changed = Changed::default();

    let path = config.join("desktop.lua");
    let old = read(&path)?;
    let new = Block::Oled.set(old.as_deref().unwrap_or_default(), &windows_lua(oled));
    changed.hyprland |= update(&path, old.as_deref(), &new)?;

    let folder = config.join("titlebar");
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("can't make {}: {e}", folder.display()))?;
    let path = folder.join("dim");
    let names: String = dimmed(oled).map(|name| format!("{name}\n")).collect();
    changed.hyprland |= update(&path, read(&path)?.as_deref(), &names)?;

    let path = tess_shell::idle::user_file(home);
    let timed = |p: &tess_ui::oled::Protection| p.idle_dim > 0 || p.saver > 0 || p.standby > 0;
    if path.is_file() || oled.monitors.values().any(timed) {
        let old = tess_shell::idle::read(home)?;
        let new = tess_shell::idle::set_monitors(&old, oled);
        changed.idle = update(&path, Some(&old), &new)?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tess_ui::oled::Preset;

    #[test]
    fn protection_reaches_the_files_of_one_monitor_and_leaves_them_again() {
        let home = std::env::temp_dir().join(format!("tess-oled-{}", std::process::id()));
        let config = home.join(".config/tessos");
        std::fs::create_dir_all(&config).expect("a folder");
        let lua = "hl.config({ general = { layout = \"dwindle\" } })\n";
        let idle = "general {\n    lock_cmd = tess-shell lock\n}\n";
        std::fs::write(config.join("desktop.lua"), lua).expect("lua");
        std::fs::write(config.join("hypridle.conf"), idle).expect("idle");
        let read = |name: &str| std::fs::read_to_string(config.join(name)).expect("a file");

        let mut oled = Oled::default();
        oled.monitors
            .insert("DP-1".into(), Preset::Balanced.protection());
        oled.monitors
            .insert("DP-2".into(), Preset::Off.protection());
        let all = Changed {
            hyprland: true,
            idle: true,
        };
        assert_eq!(save(&home, &oled), Ok(all));
        assert_eq!(save(&home, &oled), Ok(Changed::default()));
        assert_eq!(Oled::load(&home), oled);
        assert!(read("desktop.lua").contains("workspace = \"m[DP-1]\", focus = false"));
        assert_eq!(read("titlebar/dim"), "DP-1\n");
        assert!(read("hypridle.conf").contains("tess-shell dim DP-1"));
        for name in ["desktop.lua", "hypridle.conf"] {
            assert!(!read(name).contains("DP-2"), "{name}");
        }
        // Desktop setup writes the file again and keeps the rules.
        assert!(crate::keep_settings_blocks(&read("desktop.lua"), lua).contains("m[DP-1]"));

        // A screen saver alone reaches Hypridle too.
        let saver = tess_ui::oled::Protection {
            saver: 240,
            ..Default::default()
        };
        assert_eq!(save(&home, &Oled::default()), Ok(all));
        oled.monitors = [("DP-1".to_owned(), saver)].into();
        assert!(save(&home, &oled).is_ok_and(|changed| changed.idle && !changed.hyprland));
        assert!(read("hypridle.conf").contains("tess-shell saver DP-1"));
        assert!(save(&home, &Oled::default()).is_ok_and(|changed| changed.idle));
        assert_eq!(
            (read("desktop.lua"), read("hypridle.conf")),
            (lua.into(), idle.into())
        );
        std::fs::remove_dir_all(&home).expect("clean");
    }
}
