//! `cargo xtask repo`: builds every package in `pkg/` with `makepkg` into the pacman repository
//! `out/repo`, named `tessos`. Nothing is installed on the build machine and no root is needed.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The name of the repository in `pacman.conf`.
pub(crate) const NAME: &str = "tessos";

pub(crate) fn build(root: &Path) -> Result<(), String> {
    let out = root.join("out").join("repo");
    let work = root.join("work").join("makepkg");
    // Both start empty, so that no package of an earlier build or version stays behind.
    for dir in [&out, &work] {
        unlock(dir);
        match std::fs::remove_dir_all(dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("can't remove {}: {e}", dir.display()));
            }
            _ => {}
        }
        std::fs::create_dir_all(dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    }
    for package in subdirs(&root.join("pkg"))? {
        let status = Command::new("makepkg")
            // The dependencies belong to the system that installs the package.
            .args(["--force", "--nodeps"])
            .current_dir(&package)
            .env("PKGDEST", &out)
            .env("SRCDEST", &work)
            .env("BUILDDIR", &work)
            .status()
            .map_err(|e| format!("can't run makepkg: {e}"))?;
        if !status.success() {
            return Err(format!("makepkg failed in {}: {status}", package.display()));
        }
    }
    let mut add = vec![
        "repo-add".to_string(),
        "--quiet".into(),
        out.join(format!("{NAME}.db.tar.gz")).display().to_string(),
    ];
    add.extend(packages(&out)?.iter().map(|p| p.display().to_string()));
    crate::run(&add)?;
    println!("repository written to {}", out.display());
    Ok(())
}

/// Lets the owner list and change every folder under `dir`. An interrupted `makepkg` leaves its
/// package folder closed, which stops the removal. What can't be changed is left for that to report.
fn unlock(dir: &Path) {
    let Ok(meta) = std::fs::symlink_metadata(dir) else {
        return;
    };
    if !meta.is_dir() {
        return;
    }
    let mut permissions = meta.permissions();
    permissions.set_mode(permissions.mode() | 0o700);
    let _ = std::fs::set_permissions(dir, permissions);
    for path in entries(dir).unwrap_or_default() {
        unlock(&path);
    }
}

fn entries(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .and_then(|entries| entries.map(|e| e.map(|e| e.path())).collect())
        .map_err(|e| format!("can't list {}: {e}", dir.display()))?;
    paths.sort();
    Ok(paths)
}

fn subdirs(dir: &Path) -> Result<Vec<PathBuf>, String> {
    Ok(entries(dir)?.into_iter().filter(|p| p.is_dir()).collect())
}

fn packages(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let is_package = |p: &PathBuf| p.to_string_lossy().ends_with(".pkg.tar.zst");
    Ok(entries(dir)?.into_iter().filter(is_package).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_makepkg_left_closed_can_be_removed() {
        let dir = std::env::temp_dir().join(format!("xtask-repo-{}", std::process::id()));
        let closed = dir.join("pkg");
        std::fs::create_dir_all(closed.join("inside")).expect("folders");
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o111)).expect("close");
        unlock(&dir);
        std::fs::remove_dir_all(&dir).expect("removed");
    }
}
