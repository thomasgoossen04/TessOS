//! The apps as packages: which can be forked, which are, and building one from the owner's source.
//!
//! A forked app is its package built with `epoch=1`. The repository's packages have no epoch, so
//! pacman never takes one for newer than a fork, and only naming the repository replaces a fork.

use std::path::{Path, PathBuf};

/// The packages of the source that are no app to fork.
const NOT_APPS: &[&str] = &["tess-source"];

/// The package of `app`, which may be named with or without `tess-`.
pub(crate) fn package(source: &Path, app: &str) -> Result<String, String> {
    let name = format!("tess-{}", app.strip_prefix("tess-").unwrap_or(app));
    let valid = name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
    if valid && !NOT_APPS.contains(&name.as_str()) && recipe(source, &name).is_file() {
        Ok(name)
    } else {
        Err(format!("there is no app `{app}` to fork"))
    }
}

fn recipe(source: &Path, package: &str) -> PathBuf {
    source.join("pkg").join(package).join("PKGBUILD")
}

/// The folders of the source that are one app's own.
pub(crate) fn paths(package: &str) -> Vec<String> {
    let app = package.strip_prefix("tess-").unwrap_or(package);
    ["pkg/tess-", "crates/", "plugins/"]
        .iter()
        .map(|folder| format!("{folder}{app}"))
        .collect()
}

/// The forked packages in the output of `pacman -Q`.
pub(crate) fn forked(installed: &str) -> Vec<String> {
    installed
        .lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(name, version)| name.starts_with("tess-") && version.contains(':'))
        .map(|(name, _)| name.to_string())
        .collect()
}

/// Writes the recipe of the forked package beside the shipped one.
pub(crate) fn fork_recipe(source: &Path, package: &str) -> Result<(), String> {
    let recipe = recipe(source, package);
    let text = std::fs::read_to_string(&recipe)
        .map_err(|e| format!("can't read {}: {e}", recipe.display()))?;
    let fork = recipe.with_file_name("PKGBUILD.fork");
    std::fs::write(&fork, format!("{text}\nepoch=1\n"))
        .map_err(|e| format!("can't write {}: {e}", fork.display()))
}

/// The archive `makepkg` wrote for `package` in `folder`.
pub(crate) fn built(folder: &Path, package: &str) -> Result<PathBuf, String> {
    let prefix = format!("{package}-1:");
    std::fs::read_dir(folder)
        .map_err(|e| format!("can't list {}: {e}", folder.display()))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .find(|path| {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.starts_with(&prefix) && name.ends_with(".pkg.tar.zst")
        })
        .ok_or_else(|| format!("makepkg wrote no package for {package}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_packages_with_an_epoch_are_forks() {
        let installed = "bash 5.3-1\ntess-aur 1:0.1.0-1\ntess-setup 0.1.8-1\ngit 1:2.0-1\n";
        assert_eq!(forked(installed), ["tess-aur"]);
    }

    #[test]
    fn apps_are_the_recipes_of_the_source() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for app in ["aur", "tess-setup", "titlebars", "cli"] {
            assert!(package(&root, app).is_ok(), "{app}");
        }
        for app in ["source", "yay", "../x", "nothing"] {
            assert!(package(&root, app).is_err(), "{app}");
        }
    }
}
