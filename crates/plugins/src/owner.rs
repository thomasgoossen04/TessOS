//! The plugins one owner has turned on, and running their hooks.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::{DIR, word};

/// The home the plugins are turned on in, and where the plugins are installed.
#[derive(Debug, Clone)]
pub struct Owner {
    pub home: PathBuf,
    pub plugins: PathBuf,
}

impl Owner {
    pub fn new(home: &Path) -> Owner {
        Owner {
            home: home.into(),
            plugins: DIR.into(),
        }
    }

    fn list(&self) -> PathBuf {
        self.home.join(".config/tessos/plugins.conf")
    }

    /// The ids of the plugins that are on, in the order they were turned on.
    pub fn enabled(&self) -> Vec<String> {
        std::fs::read_to_string(self.list())
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|id| word(id))
            .map(str::to_owned)
            .collect()
    }

    fn save(&self, ids: &[String]) -> Result<(), String> {
        let path = self.list();
        let write = || {
            std::fs::create_dir_all(path.parent().expect("a file in a folder"))?;
            let text: String = ids.iter().map(|id| format!("{id}\n")).collect();
            g1::fs::write_atomic(&path, text.as_bytes()).map_err(std::io::Error::other)
        };
        write().map_err(|e| format!("can't write {}: {e}", path.display()))
    }

    /// Runs the hook `name` of the plugin `id`, if it has one.
    fn hook(&self, id: &str, name: &str) -> Result<(), String> {
        let dir = self.plugins.join(id);
        let program = dir.join(name);
        if !program.is_file() {
            return Ok(());
        }
        let output = Command::new(&program)
            .env("HOME", &self.home)
            .env("PLUGIN", &dir)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("can't run {}: {e}", program.display()))?;
        if output.status.success() {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&output.stderr);
        Err(match said.trim() {
            "" => format!("{} failed ({})", program.display(), output.status),
            said => format!("{id}: {said}"),
        })
    }

    /// Runs the plugin's `enable` hook and adds it to the ones that are on.
    pub fn enable(&self, id: &str) -> Result<(), String> {
        if !word(id) || !self.plugins.join(id).join("plugin.conf").is_file() {
            return Err(format!("the plugin `{id}` is not installed"));
        }
        self.hook(id, "enable")?;
        let mut ids = self.enabled();
        if !ids.iter().any(|on| on == id) {
            ids.push(id.into());
            self.save(&ids)?;
        }
        self.hook(id, "theme")
    }

    /// Runs the plugin's `disable` hook and takes it off the ones that are on.
    pub fn disable(&self, id: &str) -> Result<(), String> {
        let mut ids = self.enabled();
        if !ids.iter().any(|on| on == id) {
            return Ok(());
        }
        self.hook(id, "disable")?;
        ids.retain(|on| on != id);
        self.save(&ids)
    }

    /// Has every plugin that is on follow the theme.
    pub fn theme(&self) -> Result<(), String> {
        self.each("theme")
    }

    /// Tells every plugin that is on that the screen locks.
    pub fn lock(&self) -> Result<(), String> {
        self.each("lock")
    }

    /// Runs the hook `name` of every plugin that is on. One that fails doesn't hold up the others.
    fn each(&self, name: &str) -> Result<(), String> {
        let ids = self.enabled();
        let failed: Vec<String> = ids
            .iter()
            .filter_map(|id| self.hook(id, name).err())
            .collect();
        if failed.is_empty() {
            Ok(())
        } else {
            Err(failed.join("\n"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn hooks_run_for_the_plugins_that_are_on() {
        let root = std::env::temp_dir().join(format!("tess-plugins-{}", std::process::id()));
        let owner = Owner {
            home: root.join("home"),
            plugins: root.join("plugins"),
        };
        let plugin = |id: &str, hooks: &[(&str, &str)]| {
            let dir = owner.plugins.join(id);
            std::fs::create_dir_all(&dir).expect("scratch");
            std::fs::write(dir.join("plugin.conf"), "").expect("manifest");
            for (name, script) in hooks {
                let path = dir.join(name);
                std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).expect("hook");
                std::fs::set_permissions(&path, PermissionsExt::from_mode(0o755)).expect("mode");
            }
        };
        std::fs::create_dir_all(&owner.home).expect("home");
        let log = |name| format!("echo {name} \"${{PLUGIN##*/}}\" >>\"$HOME/log\"");
        plugin(
            "loud",
            &[
                ("enable", &log("on")),
                ("disable", &log("off")),
                ("theme", &log("theme")),
                ("lock", &log("lock")),
            ],
        );
        plugin("quiet", &[]);
        plugin("broken", &[("enable", "echo no disk >&2; exit 1")]);

        owner.enable("quiet").expect("no hooks");
        owner.enable("loud").expect("hooks");
        assert_eq!(owner.enable("broken"), Err("broken: no disk".into()));
        assert!(owner.enable("missing").is_err() && owner.enable("../loud").is_err());
        assert_eq!(owner.enabled(), ["quiet", "loud"]);
        owner.theme().expect("theme");
        owner.lock().expect("lock");
        owner.disable("loud").expect("off");
        owner.disable("loud").expect("off already");
        assert_eq!(owner.enabled(), ["quiet"]);
        let said = std::fs::read_to_string(owner.home.join("log")).expect("log");
        assert_eq!(
            said,
            "on loud\ntheme loud\ntheme loud\nlock loud\noff loud\n"
        );
        std::fs::remove_dir_all(root).expect("remove scratch");
    }
}
