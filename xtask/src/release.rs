//! `cargo xtask release`: builds the repository from committed sources, signs it with the release key
//! and uploads it to the GitHub release that installed systems update from. Publishing is the human's
//! step.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::repo;
use crate::signing::{self, Key};

const GITHUB: &str = "thomasgoossen04/TessOS";
/// The tag of the release holding the repository, as in the installer's server address.
const TAG: &str = "repo";

pub(crate) fn publish(root: &Path) -> Result<(), String> {
    let dir = prepare(root)?;
    let exists = Command::new("gh")
        .args(["release", "view", TAG, "--repo", GITHUB])
        .output()
        .map_err(|e| format!("can't run gh: {e}"))?
        .status
        .success();
    if !exists {
        crate::run(&release(
            "create",
            &[
                "--title",
                "TessOS package repository",
                "--notes",
                "The pacman repository installed systems update from.",
            ],
        ))?;
    }
    // gh uploads the files of one command side by side. The database goes in a second one, so that it
    // never names a package still missing.
    let [packages, databases] = assets(&dir)?;
    for files in [&packages, &databases] {
        let mut upload = release("upload", &["--clobber"]);
        upload.extend(files.iter().map(|f| f.display().to_string()));
        crate::run(&upload)?;
    }
    let current = packages.iter().chain(&databases);
    remove_others(&current.filter_map(|f| f.file_name()?.to_str()).collect())
}

/// Builds the packages and writes the repository a release holds to `out/release`.
pub(crate) fn prepare(root: &Path) -> Result<PathBuf, String> {
    crate::refuse_agents("sign a release")?;
    let key = Key::release(root)?;
    for dir in [root.to_path_buf(), root.join("vendor/g1/")] {
        clean(&dir)?;
    }
    repo::build(root)?;
    let dir = root.join("out").join("release");
    collect(&root.join("out").join("repo"), &dir, &key)?;
    // Installed systems have the key in this file, whatever the keyring of this user holds.
    let public = signing::keyring(root).join("tessos.gpg");
    for file in repo::databases(&dir) {
        signing::verify(&public, &file)?;
    }
    Ok(dir)
}

/// Makes `dir` a repository of the packages in `built`, signed with `key`.
fn collect(built: &Path, dir: &Path, key: &Key) -> Result<(), String> {
    repo::clean_dir(dir)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    for package in repo::packages(built)? {
        let name = package.file_name().ok_or("missing archive name")?;
        std::fs::copy(&package, dir.join(name))
            .map_err(|e| format!("can't copy {}: {e}", package.display()))?;
    }
    repo::index(dir)?;
    key.sign_repository(dir)
}

/// A release holds what is committed, so that the source it ships has a commit to name.
fn clean(dir: &Path) -> Result<(), String> {
    let out = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(dir)
        .output()
        .map_err(|e| format!("can't run git: {e}"))?;
    if out.status.success() && out.stdout.is_empty() {
        Ok(())
    } else {
        Err(format!("commit the changes in {} first", dir.display()))
    }
}

/// The packages and the databases, each with its signature.
fn assets(dir: &Path) -> Result<[Vec<PathBuf>; 2], String> {
    let signed = |files: Vec<PathBuf>| -> Vec<PathBuf> {
        files
            .into_iter()
            .flat_map(|file| [signing::signature(&file), file])
            .collect()
    };
    Ok([
        signed(repo::packages(dir)?),
        signed(repo::databases(dir).into()),
    ])
}

/// Removes the files of earlier releases, because GitHub takes 1000 in one.
fn remove_others(current: &BTreeSet<&str>) -> Result<(), String> {
    let list = release("view", &["--json", "assets", "--jq", ".assets[].name"]);
    let out = Command::new(&list[0])
        .args(&list[1..])
        .output()
        .map_err(|e| format!("can't run gh: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    for name in String::from_utf8_lossy(&out.stdout).lines() {
        if !current.contains(name) {
            crate::run(&release("delete-asset", &[name, "--yes"]))?;
        }
    }
    Ok(())
}

/// A `gh release` command about the release of the repository.
fn release(action: &str, args: &[&str]) -> Vec<String> {
    let mut command = vec!["gh", "release", action, TAG];
    command.extend_from_slice(args);
    command.extend(["--repo", GITHUB]);
    command.into_iter().map(str::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_holds_the_built_packages_with_new_signatures() {
        let root = std::env::temp_dir().join(format!("xtask-collect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (built, dir) = (root.join("built"), root.join("release"));
        std::fs::create_dir_all(&built).expect("folder");
        std::fs::write(
            built.join(".PKGINFO"),
            "pkgname = a\npkgver = 1-1\narch = any\n",
        )
        .expect("package info");
        let archive = "a-1-1-any.pkg.tar.zst";
        let packed = Command::new("bsdtar")
            .args(["--zstd", "-cf", archive, ".PKGINFO"])
            .current_dir(&built)
            .status()
            .expect("bsdtar");
        assert!(packed.success());
        std::fs::write(built.join("a-1-1-any.pkg.tar.zst.sig"), "old").expect("signature");

        let key = Key::development(&root).expect("key");
        collect(&built, &dir, &key).expect("release");
        let public = root.join("key.gpg");
        std::fs::write(&public, key.public().expect("public half")).expect("keyring");
        for file in [dir.join(archive)].iter().chain(&repo::databases(&dir)) {
            signing::verify(&public, file).expect("a good signature");
        }
        assert!(!dir.join(signing::DEV_KEYRING).exists());
        std::fs::remove_dir_all(&root).expect("cleanup");
    }

    #[test]
    fn uploads_every_file_with_its_signature() {
        let dir = std::env::temp_dir().join(format!("xtask-release-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("folder");
        std::fs::write(dir.join("a-1-1-any.pkg.tar.zst"), "").expect("file");
        let names = assets(&dir).expect("assets").map(|files| {
            let name = |f: &PathBuf| f.strip_prefix(&dir).expect("inside").display().to_string();
            files.iter().map(name).collect::<Vec<_>>()
        });
        std::fs::remove_dir_all(&dir).expect("cleanup");
        assert_eq!(
            names[0],
            ["a-1-1-any.pkg.tar.zst.sig", "a-1-1-any.pkg.tar.zst"]
        );
        assert_eq!(
            names[1],
            [
                "tessos.files.sig",
                "tessos.files",
                "tessos.db.sig",
                "tessos.db"
            ]
        );
    }
}
