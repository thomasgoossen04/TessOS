//! `cargo xtask repo`: builds packages in `pkg/` with `makepkg` into the pacman repository
//! `out/repo`, named `tessos`. Nothing is installed on the build machine and no root is needed.
//! By default only packages whose expected archive is missing or older than their source inputs
//! are rebuilt; pass `--clean` for a full rebuild from scratch. The packages and the database are
//! signed with the development key of the checkout.

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use crate::signing::{self, Key};

/// The name of the repository in `pacman.conf`.
pub(crate) const NAME: &str = "tessos";

/// Incrementally builds any stale packages in `pkg/` into `out/repo/` and refreshes
/// `tessos.db.tar.gz` when anything changed.
pub(crate) fn build(root: &Path) -> Result<(), String> {
    let out = root.join("out").join("repo");
    let work = root.join("work").join("makepkg");
    std::fs::create_dir_all(&out).map_err(|e| format!("can't create {}: {e}", out.display()))?;
    std::fs::create_dir_all(&work).map_err(|e| format!("can't create {}: {e}", work.display()))?;

    let dirs = subdirs(&root.join("pkg"))?;
    let g1_mtime = g1_newest_mtime(root);
    let mut expected_all = BTreeSet::new();
    let mut stale = Vec::new();
    let mut stale_names = Vec::new();

    for pkg_dir in &dirs {
        let Some(name) = pkg_dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let archives = expected_archives(pkg_dir, &out, &work)?;
        for archive in &archives {
            expected_all.insert(archive.clone());
        }
        if is_stale(root, name, pkg_dir, &archives, g1_mtime) {
            stale_names.push(name.to_owned());
            stale.push((name.to_owned(), pkg_dir.clone()));
        }
    }

    // Remove archives from older versions or removed packages so repo-add never keeps them.
    let mut orphans_removed = false;
    for existing in packages(&out)? {
        if !expected_all.contains(&existing) {
            let _ = std::fs::remove_file(&existing);
            orphans_removed = true;
        }
    }

    if stale.is_empty() && !orphans_removed && signed(root, &out)? {
        println!("repository is up to date ({} packages)", dirs.len());
        return Ok(());
    }

    if !stale.is_empty() {
        let skipped = dirs.len().saturating_sub(stale.len());
        println!(
            "rebuilding {} stale package(s): {} ({skipped} up to date)",
            stale.len(),
            stale_names.join(", ")
        );
    }

    for (name, pkg_dir) in &stale {
        clean_dir(&work.join(name))?;
        run_makepkg(pkg_dir, &out, &work)?;
    }

    finish(root, &out)
}

/// Wipes `out/repo/` and `work/makepkg/` and builds every package in `pkg/` from scratch.
pub(crate) fn build_clean(root: &Path) -> Result<(), String> {
    let out = root.join("out").join("repo");
    let work = root.join("work").join("makepkg");
    // Both start empty, so that no package of an earlier build or version stays behind.
    for dir in [&out, &work] {
        clean_dir(dir)?;
        std::fs::create_dir_all(dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    }
    let dirs = subdirs(&root.join("pkg"))?;
    for pkg_dir in &dirs {
        run_makepkg(pkg_dir, &out, &work)?;
    }
    finish(root, &out)
}

/// Incrementally builds only the named packages in `pkg/<name>` into `out/repo/` and refreshes
/// `tessos.db.tar.gz`.
pub(crate) fn build_only(root: &Path, names: &[String]) -> Result<(), String> {
    let out = root.join("out").join("repo");
    let work = root.join("work").join("makepkg");
    std::fs::create_dir_all(&out).map_err(|e| format!("can't create {}: {e}", out.display()))?;
    std::fs::create_dir_all(&work).map_err(|e| format!("can't create {}: {e}", work.display()))?;
    let mut dirs = Vec::new();
    for name in names {
        let pkg_dir = root.join("pkg").join(name);
        if !pkg_dir.join("PKGBUILD").is_file() {
            return Err(format!("no PKGBUILD found at {}", pkg_dir.display()));
        }
        // Remove older versions of the same package so repo-add picks only the new build.
        for existing in packages(&out)? {
            if existing
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(archive_pkg_name)
                == Some(name.as_str())
            {
                let _ = std::fs::remove_file(&existing);
            }
        }
        clean_dir(&work.join(name))?;
        dirs.push(pkg_dir);
    }
    for pkg_dir in &dirs {
        run_makepkg(pkg_dir, &out, &work)?;
    }
    finish(root, &out)
}

/// Builds those of the named packages that are stale into `out/local/`, for `install_local.sh`. They
/// stay unsigned: pacman refuses a file whose signature is from a key it doesn't trust.
pub(crate) fn build_local(root: &Path, names: &[&str]) -> Result<(), String> {
    let out = root.join("out").join("local");
    let work = root.join("work").join("makepkg");
    std::fs::create_dir_all(&out).map_err(|e| format!("can't create {}: {e}", out.display()))?;
    std::fs::create_dir_all(&work).map_err(|e| format!("can't create {}: {e}", work.display()))?;
    let g1_mtime = g1_newest_mtime(root);
    for (at, name) in names.iter().enumerate() {
        let pkg_dir = root.join("pkg").join(name);
        if !pkg_dir.join("PKGBUILD").is_file() {
            return Err(format!("no PKGBUILD found at {}", pkg_dir.display()));
        }
        let archives = expected_archives(&pkg_dir, &out, &work)?;
        if is_stale(root, name, &pkg_dir, &archives, g1_mtime) {
            println!("== {name} ({} of {})", at + 1, names.len());
            clean_dir(&work.join(name))?;
            run_makepkg(&pkg_dir, &out, &work)?;
        }
        for existing in packages(&out)? {
            let file = existing.file_name().and_then(|n| n.to_str());
            if file.and_then(archive_pkg_name) == Some(*name) && !archives.contains(&existing) {
                let _ = std::fs::remove_file(&existing);
            }
        }
    }
    Ok(())
}

fn run_makepkg(package: &Path, out: &Path, work: &Path) -> Result<(), String> {
    let status = Command::new("makepkg")
        // The dependencies belong to the system that installs the package.
        .args(["--force", "--nodeps"])
        .current_dir(package)
        .env("PKGDEST", out)
        .env("SRCDEST", work)
        .env("BUILDDIR", work)
        .status()
        .map_err(|e| format!("can't run makepkg: {e}"))?;
    if !status.success() {
        return Err(format!("makepkg failed in {}: {status}", package.display()));
    }
    Ok(())
}

fn expected_archives(package: &Path, out: &Path, work: &Path) -> Result<Vec<PathBuf>, String> {
    let output = Command::new("makepkg")
        .arg("--packagelist")
        .current_dir(package)
        .env("PKGDEST", out)
        .env("SRCDEST", work)
        .env("BUILDDIR", work)
        .output()
        .map_err(|e| format!("can't run makepkg --packagelist: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "makepkg --packagelist failed in {}: {}",
            package.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let paths: Vec<PathBuf> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        // Listed where makepkg.conf asks for debug packages, even when there is nothing for one.
        .filter(|path| {
            let file = path.file_name().and_then(|n| n.to_str());
            !file
                .and_then(archive_pkg_name)
                .is_some_and(|name| name.ends_with("-debug"))
        })
        .collect();
    if paths.is_empty() {
        return Err(format!(
            "makepkg --packagelist returned no archives for {}",
            package.display()
        ));
    }
    Ok(paths)
}

/// Whether the repository has a database signed with the key of this checkout.
fn signed(root: &Path, out: &Path) -> Result<bool, String> {
    let key = Key::development(root)?.public()?;
    let same = std::fs::read(out.join(signing::DEV_KEYRING)).is_ok_and(|there| there == key);
    Ok(same
        && databases(out)
            .iter()
            .all(|db| db.is_file() && signing::signature(db).is_file()))
}

/// Writes the database of the packages in `out`, signs both and puts the public key beside them.
fn finish(root: &Path, out: &Path) -> Result<(), String> {
    index(out)?;
    let key = Key::development(root)?;
    key.sign_repository(out)?;
    let write = |name: &str, contents: Vec<u8>| {
        let path = out.join(name);
        std::fs::write(&path, contents).map_err(|e| format!("can't write {}: {e}", path.display()))
    };
    write(signing::DEV_TRUSTED, signing::trusted(&key).into_bytes())?;
    write(signing::DEV_KEYRING, key.public()?)?;
    println!("repository written to {}", out.display());
    Ok(())
}

/// Writes the database of exactly the packages in `dir`.
pub(crate) fn index(dir: &Path) -> Result<(), String> {
    for suffix in [
        "db",
        "db.tar.gz",
        "db.tar.gz.old",
        "files",
        "files.tar.gz",
        "files.tar.gz.old",
    ] {
        let _ = std::fs::remove_file(dir.join(format!("{NAME}.{suffix}")));
    }
    let mut add = vec![
        "repo-add".to_string(),
        "--quiet".into(),
        dir.join(format!("{NAME}.db.tar.gz")).display().to_string(),
    ];
    add.extend(packages(dir)?.iter().map(|p| p.display().to_string()));
    crate::run(&add)
}

/// The databases pacman downloads, the one that says what there is last.
pub(crate) fn databases(dir: &Path) -> [PathBuf; 2] {
    ["files", "db"].map(|name| dir.join(format!("{NAME}.{name}")))
}

fn is_stale(
    root: &Path,
    name: &str,
    pkg_dir: &Path,
    archives: &[PathBuf],
    g1_mtime: Option<SystemTime>,
) -> bool {
    let mut oldest_archive: Option<SystemTime> = None;
    for archive in archives {
        let Ok(mtime) = std::fs::metadata(archive).and_then(|m| m.modified()) else {
            return true;
        };
        oldest_archive = Some(match oldest_archive {
            Some(prev) => prev.min(mtime),
            None => mtime,
        });
    }
    let Some(archive_mtime) = oldest_archive else {
        return true;
    };
    let input_mtime = newest_input_mtime(root, name, pkg_dir, g1_mtime);
    input_mtime.is_some_and(|t| t > archive_mtime)
}

fn newest_input_mtime(
    root: &Path,
    name: &str,
    pkg_dir: &Path,
    g1_mtime: Option<SystemTime>,
) -> Option<SystemTime> {
    let mut newest = None;
    walk_newest_mtime(pkg_dir, &mut newest);

    if name == "tess-titlebars" {
        walk_newest_mtime(&root.join("plugins").join("titlebars"), &mut newest);
        return newest;
    }

    if name == "tess-source" {
        for rel in ["crates", "plugins", "pkg", "iso", "xtask"] {
            walk_newest_mtime(&root.join(rel), &mut newest);
        }
        for file in ["Cargo.toml", "Cargo.lock"] {
            record_file_mtime(&root.join(file), &mut newest);
        }
        bump(&mut newest, g1_mtime);
        return newest;
    }

    if let Some(app) = name.strip_prefix("tess-") {
        let crate_dir = root.join("crates").join(app);
        if crate_dir.is_dir() {
            let closure = workspace_crate_closure(root, app);
            if closure.contains("plugins") {
                // `tess-plugins` holds the manifests of the plugin packages.
                for package in subdirs(&root.join("pkg")).unwrap_or_default() {
                    record_file_mtime(&package.join("plugin.conf"), &mut newest);
                }
            }
            for dep in closure {
                walk_newest_mtime(&root.join("crates").join(dep), &mut newest);
            }
            for file in ["Cargo.toml", "Cargo.lock"] {
                record_file_mtime(&root.join(file), &mut newest);
            }
            bump(&mut newest, g1_mtime);
        }
        if app == "wallpaper" {
            walk_newest_mtime(&root.join("assets").join("live-wallpapers"), &mut newest);
        }
    }

    newest
}

fn g1_newest_mtime(root: &Path) -> Option<SystemTime> {
    let g1 = root.join("g1");
    let mut newest = None;
    walk_newest_mtime(&g1.join("crates"), &mut newest);
    for file in ["Cargo.toml", "Cargo.lock"] {
        record_file_mtime(&g1.join(file), &mut newest);
    }
    newest
}

/// Returns `app` and every workspace `crates/<dep>` that it transitively depends on.
fn workspace_crate_closure(root: &Path, app: &str) -> BTreeSet<String> {
    let mut visited = BTreeSet::new();
    let mut stack = vec![app.to_owned()];
    while let Some(current) = stack.pop() {
        if !visited.insert(current.clone()) {
            continue;
        }
        let manifest = root.join("crates").join(&current).join("Cargo.toml");
        let Ok(text) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        for dep in local_tess_deps(&text) {
            if !visited.contains(&dep) && root.join("crates").join(&dep).is_dir() {
                stack.push(dep);
            }
        }
    }
    visited
}

fn local_tess_deps(manifest: &str) -> Vec<String> {
    let mut deps = Vec::new();
    let mut in_deps = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            let header = line.trim_matches(|c| c == '[' || c == ']');
            in_deps = header.ends_with("dependencies");
            continue;
        }
        if !in_deps || line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, _)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if let Some(app) = key.strip_prefix("tess-") {
            deps.push(app.to_owned());
        }
    }
    deps
}

fn walk_newest_mtime(path: &Path, newest: &mut Option<SystemTime>) {
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    if meta.is_file() {
        if let Ok(mtime) = meta.modified() {
            bump(newest, Some(mtime));
        }
        return;
    }
    if !meta.is_dir() {
        return;
    }
    let Ok(read_dir) = std::fs::read_dir(path) else {
        return;
    };
    for entry in read_dir.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if matches!(name.as_ref(), ".git" | "target" | "work" | "out") {
            continue;
        }
        walk_newest_mtime(&entry.path(), newest);
    }
}

fn record_file_mtime(path: &Path, newest: &mut Option<SystemTime>) {
    if let Ok(mtime) = std::fs::metadata(path).and_then(|m| m.modified()) {
        bump(newest, Some(mtime));
    }
}

fn bump(newest: &mut Option<SystemTime>, candidate: Option<SystemTime>) {
    if let Some(t) = candidate {
        *newest = Some(match *newest {
            Some(prev) => prev.max(t),
            None => t,
        });
    }
}

/// Extracts `<pkgname>` from `<pkgname>-<pkgver>-<pkgrel>-<arch>.pkg.tar.zst`.
fn archive_pkg_name(filename: &str) -> Option<&str> {
    let stem = filename.strip_suffix(".pkg.tar.zst")?;
    let mut parts = stem.rsplitn(4, '-');
    let _arch = parts.next()?;
    let _pkgrel = parts.next()?;
    let _pkgver = parts.next()?;
    parts.next()
}

pub(crate) fn clean_dir(dir: &Path) -> Result<(), String> {
    unlock(dir);
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("can't remove {}: {e}", dir.display()))
        }
        _ => Ok(()),
    }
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

pub(crate) fn entries(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .and_then(|entries| entries.map(|e| e.map(|e| e.path())).collect())
        .map_err(|e| format!("can't list {}: {e}", dir.display()))?;
    paths.sort();
    Ok(paths)
}

fn subdirs(dir: &Path) -> Result<Vec<PathBuf>, String> {
    Ok(entries(dir)?.into_iter().filter(|p| p.is_dir()).collect())
}

pub(crate) fn packages(dir: &Path) -> Result<Vec<PathBuf>, String> {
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

    #[test]
    fn parses_pacman_archive_names() {
        assert_eq!(
            archive_pkg_name("tess-bar-0.1.4-1-x86_64.pkg.tar.zst"),
            Some("tess-bar")
        );
        assert_eq!(
            archive_pkg_name("oh-my-bash-1.0.0.r20261028-1-any.pkg.tar.zst"),
            Some("oh-my-bash")
        );
        assert_eq!(
            archive_pkg_name("yay-13.1.0-1-x86_64.pkg.tar.zst"),
            Some("yay")
        );
        assert_eq!(archive_pkg_name("tessos.db.tar.gz"), None);
    }

    #[test]
    fn finds_local_tess_dependencies() {
        let manifest = r#"
[package]
name = "tess-setup"

[dependencies]
g1 = { workspace = true }
tess-ui = { workspace = true }
tess-bar = { workspace = true }
"#;
        assert_eq!(local_tess_deps(manifest), vec!["ui", "bar"]);
    }
}
