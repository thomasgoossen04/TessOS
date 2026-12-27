//! Plugins: optional parts of TessOS. A plugin is a package with a manifest, `plugin.conf`, and
//! hooks that turn it on and off for one owner. See `docs/plugins/index.md`.

mod fresh;
mod graphics;
mod owner;

pub use fresh::fresh;
pub use owner::Owner;

use g1::uic::UiIcon;
use std::path::Path;

/// Where the packages install their manifests and hooks, a folder for each plugin.
pub const DIR: &str = "/usr/share/tessos/plugins";

/// The manifests of TessOS's own plugins, so that they can be offered before they are installed.
const OFFICIAL: [(&str, &str); 9] = [
    ("dev", include_str!("../../../pkg/tess-dev/plugin.conf")),
    (
        "firefox",
        include_str!("../../../pkg/tess-firefox/plugin.conf"),
    ),
    (
        "proton",
        include_str!("../../../pkg/tess-proton/plugin.conf"),
    ),
    (
        "syncthing",
        include_str!("../../../pkg/tess-syncthing/plugin.conf"),
    ),
    (
        "tailscale",
        include_str!("../../../pkg/tess-tailscale/plugin.conf"),
    ),
    ("music", include_str!("../../../pkg/tess-music/plugin.conf")),
    ("vault", include_str!("../../../pkg/tess-vault/plugin.conf")),
    ("vm", include_str!("../../../pkg/tess-vm/plugin.conf")),
    (
        "wallpaper-engine",
        include_str!("../../../pkg/tess-wallpaper-engine/plugin.conf"),
    ),
];

/// What a manifest says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plugin {
    /// The name of its folder in [`DIR`].
    pub id: String,
    /// The package that installs it.
    pub package: String,
    pub name: String,
    pub summary: String,
    /// What the owner does after turning it on.
    pub next: String,
    /// The name of a [`UiIcon`].
    pub icon: String,
    /// The page of Settings that is there while it is installed, as `--page` takes it.
    pub settings: String,
    /// The systemd units that run while it is installed.
    pub services: Vec<String>,
    /// The groups that its owner has to be in, which takes effect at the next login.
    pub groups: Vec<String>,
    /// Whether its programs draw with the 32-bit drivers of the graphics cards.
    pub graphics32: bool,
}

/// Whether `text` can be a folder, package, unit, group or user name in a command.
fn word(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.+@".contains(&b))
}

fn command(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

impl Plugin {
    /// Reads the manifest of the plugin `id`. Unknown keys are skipped.
    pub fn parse(id: &str, manifest: &str) -> Result<Plugin, String> {
        let mut plugin = Plugin {
            id: id.into(),
            ..Plugin::default()
        };
        for line in manifest.lines().map(str::trim) {
            if line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            let list = || value.split_whitespace().map(str::to_owned).collect();
            match key.trim() {
                "package" => plugin.package = value.into(),
                "name" => plugin.name = value.into(),
                "summary" => plugin.summary = value.into(),
                "next" => plugin.next = value.into(),
                "icon" => plugin.icon = value.into(),
                "settings" => plugin.settings = value.into(),
                "services" => plugin.services = list(),
                "groups" => plugin.groups = list(),
                "graphics32" => plugin.graphics32 = value == "yes",
                _ => {}
            }
        }
        let valid = word(&plugin.id)
            && word(&plugin.package)
            && (plugin.settings.is_empty() || word(&plugin.settings))
            && plugin.services.iter().all(|unit| word(unit))
            && plugin.groups.iter().all(|group| word(group));
        if plugin.name.is_empty() || !valid {
            return Err(format!("the manifest of the plugin `{id}` is not valid"));
        }
        Ok(plugin)
    }

    pub fn icon(&self) -> UiIcon {
        let named = UiIcon::ALL.iter().find(|icon| icon.name() == self.icon);
        named.copied().unwrap_or(UiIcon::Puzzle)
    }

    pub fn installed(&self) -> bool {
        Path::new(DIR).join(&self.id).join("plugin.conf").is_file()
    }

    /// What to install in one go: the plugin's package and the drivers this computer needs for it.
    pub fn packages(&self) -> Vec<String> {
        let mut packages = vec![self.package.clone()];
        if self.graphics32 {
            packages.extend(graphics::packages());
        }
        packages
    }

    /// The commands root runs once the package of the plugin is there, for the owner `user`.
    pub fn after_install(&self, user: &str) -> Result<Vec<Vec<String>>, String> {
        if !word(user) {
            return Err("The name of the owner is unknown.".into());
        }
        let mut commands = Vec::new();
        if !self.groups.is_empty() {
            let groups = self.groups.join(",");
            commands.push(command(&["/usr/bin/usermod", "-aG", &groups, user]));
        }
        if !self.services.is_empty() {
            let mut enable = command(&["/usr/bin/systemctl", "enable", "--now", "--"]);
            enable.extend(self.services.iter().cloned());
            commands.push(enable);
        }
        Ok(commands)
    }

    /// The commands root runs before the package of the plugin goes.
    pub fn before_remove(&self) -> Vec<Vec<String>> {
        if self.services.is_empty() {
            return Vec::new();
        }
        let mut disable = command(&["/usr/bin/systemctl", "disable", "--now", "--"]);
        disable.extend(self.services.iter().cloned());
        vec![disable]
    }
}

/// TessOS's own plugins, then the ones other packages installed.
pub fn all() -> Vec<Plugin> {
    all_in(Path::new(DIR))
}

fn all_in(dir: &Path) -> Vec<Plugin> {
    let installed = |id: &str| std::fs::read_to_string(dir.join(id).join("plugin.conf")).ok();
    let mut plugins: Vec<Plugin> = OFFICIAL
        .iter()
        .filter_map(|(id, manifest)| {
            // The installed manifest is the one that fits the installed package.
            installed(id)
                .and_then(|text| Plugin::parse(id, &text).ok())
                .or_else(|| Plugin::parse(id, manifest).ok())
        })
        .collect();
    let mut others: Vec<Plugin> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|id| !OFFICIAL.iter().any(|(known, _)| known == id))
        .filter_map(|id| Plugin::parse(&id, &installed(&id)?).ok())
        .collect();
    others.sort_by(|a, b| a.name.cmp(&b.name));
    plugins.extend(others);
    plugins
}

pub fn find(id: &str) -> Option<Plugin> {
    all().into_iter().find(|plugin| plugin.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_manifest_in_pkg_is_offered() {
        let pkg = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../pkg");
        let mut packages: Vec<String> = std::fs::read_dir(&pkg)
            .expect("pkg")
            .map(|entry| entry.expect("entry").path())
            .filter(|path| path.join("plugin.conf").is_file())
            .map(|path| path.file_name().expect("name").to_string_lossy().into())
            .collect();
        packages.sort();
        let mut offered: Vec<String> = OFFICIAL
            .iter()
            .map(|(id, manifest)| Plugin::parse(id, manifest).expect("manifest"))
            .map(|plugin| {
                assert!(!plugin.summary.is_empty() && !plugin.next.is_empty());
                assert_eq!(plugin.icon().name(), plugin.icon, "{}", plugin.id);
                plugin.package
            })
            .collect();
        offered.sort();
        assert_eq!(packages, offered);
    }

    #[test]
    fn root_only_runs_what_the_manifest_names() {
        let text = "# x = y\npackage = p\nname = P\nservices = a.socket b.service\ngroups = kvm\n";
        let plugin = Plugin::parse("p", text).expect("manifest");
        assert_eq!(
            plugin.after_install("alex").expect("commands"),
            [
                command(&["/usr/bin/usermod", "-aG", "kvm", "alex"]),
                command(&[
                    "/usr/bin/systemctl",
                    "enable",
                    "--now",
                    "--",
                    "a.socket",
                    "b.service"
                ]),
            ]
        );
        assert_eq!(plugin.before_remove().len(), 1);
        assert!(plugin.after_install("--root").is_err());
        assert!(Plugin::parse("../p", text).is_err());
        assert!(Plugin::parse("p", "package = --config\nname = P\n").is_err());
        assert!(Plugin::parse("p", "package = p\nname = P\ngroups = a,b\n").is_err());
        assert!(Plugin::parse("p", "package = p\nname = P\nsettings = --page\n").is_err());
    }

    #[test]
    fn plugins_of_other_packages_are_found() {
        let dir = std::env::temp_dir().join(format!("tess-plugins-all-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("radio")).expect("scratch");
        std::fs::create_dir_all(dir.join("broken")).expect("scratch");
        std::fs::write(
            dir.join("radio/plugin.conf"),
            "package = my-radio\nname = Radio\n",
        )
        .expect("manifest");
        std::fs::write(dir.join("broken/plugin.conf"), "name = Broken\n").expect("manifest");
        let found = all_in(&dir);
        assert_eq!(found.len(), OFFICIAL.len() + 1);
        assert_eq!(found[OFFICIAL.len()].package, "my-radio");
        std::fs::remove_dir_all(dir).expect("remove scratch");
    }
}
