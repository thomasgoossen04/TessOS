//! `cargo xtask iso`: builds the TessOS repository, then the archiso profile in `iso/` with that
//! repository, into `out/`. It needs no root: `mkarchiso` run by a user works in a user namespace.

use std::path::Path;

use crate::{release, repo, signing};

#[path = "../../crates/installer/src/packages.rs"]
mod packages;

/// A program and its arguments.
type Step = Vec<String>;

/// The trust in the signatures of the TessOS repository: a system requires them, while the build reads
/// the packages it has just made and knows none of the keys.
const REQUIRED: &str = "Required";
const UNCHECKED: &str = "Never";

/// Where the live system has its copy of the TessOS repository.
const SHIPPED_REPO: &str = "/usr/share/tessos/repo";

/// Builds the ISO with packages signed by the development key, or the release key for a `release`.
pub(crate) fn build(root: &Path, release: bool) -> Result<(), String> {
    // mkarchiso needs the parent of its work directory to exist.
    for dir in ["out", "work"] {
        let dir = root.join(dir);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    }
    let [remove, make] = plan(root);
    let built = if release {
        release::prepare(root)?
    } else {
        repo::build(root)?;
        root.join("out").join("repo")
    };
    stage(root, &built)?;
    crate::run(&remove)?;
    crate::run(&make)?;
    println!("ISO written to {}", root.join("out").display());
    Ok(())
}

/// Copies the profile to `work/profile` and adds the TessOS repository: the image is built from
/// `built`, and carries a copy that the live system and the installer use.
fn stage(root: &Path, built: &Path) -> Result<(), String> {
    let profile = root.join("work").join("profile");
    let shipped = profile.join("airootfs").join(&SHIPPED_REPO[1..]);
    let text = |path: &Path| path.display().to_string();
    let step = |args: &[&str]| args.iter().map(|s| s.to_string()).collect::<Step>();
    let parent = shipped
        .parent()
        .ok_or("the repository path has no parent")?;
    crate::run(&step(&["rm", "-rf", "--", &text(&profile)]))?;
    crate::run(&step(&[
        "cp",
        "-a",
        &text(&root.join("iso")),
        &text(&profile),
    ]))?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("can't create {}: {e}", parent.display()))?;
    crate::run(&step(&["cp", "-a", &text(built), &text(&shipped)]))?;
    trust_development_key(built, &profile)?;

    // A user cannot write to the system's package cache, and pacman would download into /tmp.
    let cache = root.join("work").join("pkg");
    std::fs::create_dir_all(&cache)
        .map_err(|e| format!("can't create {}: {e}", cache.display()))?;
    // A rebuilt package keeps its name, so a cached copy would not match the new repository.
    for package in repo::packages(built)? {
        let cached = cache.join(package.file_name().ok_or("missing archive name")?);
        for file in [signing::signature(&cached), cached] {
            match std::fs::remove_file(&file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(format!("can't remove {}: {e}", file.display()));
                }
                _ => {}
            }
        }
    }

    let conf = profile.join("pacman.conf");
    let base = std::fs::read_to_string(&conf)
        .map_err(|e| format!("can't read {}: {e}", conf.display()))?;
    let write = |path: &Path, contents: String| {
        std::fs::write(path, contents).map_err(|e| format!("can't write {}: {e}", path.display()))
    };
    let live = profile.join("airootfs/etc/pacman.conf");
    write(&live, with_repo(&base, SHIPPED_REPO, REQUIRED))?;
    let online = with_cache(&with_repo(&base, &text(built), UNCHECKED), &text(&cache));
    write(&conf, online)?;
    let sources = profile.join("sources.conf");
    let local = format!("{} {}", text(&cache), text(built));
    write(
        &sources,
        with_multilib(&with_cache(
            &with_repo(&base, &text(built), UNCHECKED),
            &local,
        )),
    )?;
    let install = profile.join("airootfs/etc/tessos/install.conf");
    write(&install, offline_config(&base))?;
    bundle(&profile, &sources, &cache)
}

/// Lets the live system trust the development key, if `built` is signed with it. The installed system
/// gets its trust from the live one. `tessos-keyring` ships only the release key.
fn trust_development_key(built: &Path, profile: &Path) -> Result<(), String> {
    if !built.join(signing::DEV_KEYRING).is_file() {
        return Ok(());
    }
    let keyrings = profile.join("airootfs/usr/share/pacman/keyrings");
    std::fs::create_dir_all(&keyrings)
        .map_err(|e| format!("can't create {}: {e}", keyrings.display()))?;
    for name in [signing::DEV_KEYRING, signing::DEV_TRUSTED] {
        std::fs::copy(built.join(name), keyrings.join(name))
            .map_err(|e| format!("can't copy {name}: {e}"))?;
    }
    Ok(())
}

fn with_multilib(conf: &str) -> String {
    format!("{conf}\n[multilib]\nInclude = /etc/pacman.d/mirrorlist\n")
}

fn offline_config(base: &str) -> String {
    with_multilib(&with_repo(base, SHIPPED_REPO, REQUIRED)).replace(
        "Include = /etc/pacman.d/mirrorlist",
        "Server = file:///usr/share/tessos/arch",
    )
}

/// Resolve against an empty system. Keep Arch's databases with the matching archives so
/// pacstrap can check their signatures and the installed system inherits the sync databases.
fn bundle(profile: &Path, sources: &Path, cache: &Path) -> Result<(), String> {
    use packages::{Gpu, PACKAGES, SERVER, SIGNED};
    let db = profile.join("db");
    let arch = profile.join("airootfs/usr/share/tessos/arch");
    for dir in [&db, &arch] {
        std::fs::create_dir_all(dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    }
    let mut args = vec![
        "--config",
        sources.to_str().ok_or("invalid profile path")?,
        "--dbpath",
        db.to_str().ok_or("invalid database path")?,
        "--logfile",
        "/dev/null",
        "--noconfirm",
    ];
    args.extend_from_slice(PACKAGES);
    args.extend_from_slice(SERVER);
    args.extend_from_slice(SIGNED);
    for gpu in Gpu::ALL {
        args.extend_from_slice(gpu.packages());
    }
    let status = std::process::Command::new("unshare")
        .args([
            "--map-root-user",
            "--",
            "pacman",
            "-Syw",
            "--disable-sandbox",
        ])
        .args(&args)
        .status()
        .map_err(|e| format!("can't fetch installation packages: {e}"))?;
    if !status.success() {
        return Err(format!("fetching installation packages failed: {status}"));
    }
    let list = std::process::Command::new("pacman")
        .args(["-Sp", "--print-format", "%r/%f"])
        .args(&args)
        .output()
        .map_err(|e| format!("can't list installation packages: {e}"))?;
    if !list.status.success() {
        return Err(String::from_utf8_lossy(&list.stderr).into_owned());
    }
    let copy = |path: &Path| {
        let name = path.file_name().ok_or("missing archive name")?;
        std::fs::copy(path, arch.join(name))
            .map_err(|e| format!("can't copy {}: {e}", path.display()))
    };
    for name in ["core.db", "extra.db", "multilib.db"] {
        copy(&db.join("sync").join(name))?;
    }
    for line in String::from_utf8(list.stdout)
        .map_err(|e| e.to_string())?
        .lines()
    {
        let (repo, name) = line
            .split_once('/')
            .ok_or_else(|| format!("unexpected package: {line}"))?;
        if repo == repo::NAME {
            continue;
        }
        if name.contains('/') || !name.ends_with(".pkg.tar.zst") {
            return Err(format!("unexpected archive: {name}"));
        }
        for file in [name.to_string(), format!("{name}.sig")] {
            let path = [cache, Path::new("/var/cache/pacman/pkg")]
                .iter()
                .map(|dir| dir.join(&file))
                .find(|path| path.is_file())
                .ok_or_else(|| format!("missing {file} in the package caches"))?;
            copy(&path)?;
        }
    }
    Ok(())
}

/// The pacman configuration with the TessOS repository in `dir`, ahead of Arch's.
fn with_repo(conf: &str, dir: &str, signatures: &str) -> String {
    let section = format!(
        "[{}]\nSigLevel = {signatures}\nServer = file://{dir}\n\n[core]\n",
        repo::NAME
    );
    conf.replacen("[core]\n", &section, 1)
}

/// The pacman configuration reading the system's package cache and downloading into `cache`.
fn with_cache(conf: &str, cache: &str) -> String {
    let options = format!("[options]\nCacheDir = {cache} /var/cache/pacman/pkg/\n");
    conf.replacen("[options]\n", &options, 1)
}

/// The commands of a build. The work directory is removed first because `mkarchiso` skips every
/// stage an earlier, failed build left a stamp for. Its files belong to the user's subordinate
/// ids, so removing them takes the same namespace.
fn plan(root: &Path) -> [Step; 2] {
    let path = |dir: &str| root.join(dir).display().to_string();
    let work = path("work/archiso");
    let (out, profile) = (path("out"), path("work/profile"));
    let step = |args: &[&str]| args.iter().map(|s| s.to_string()).collect();
    [
        step(&[
            "unshare",
            "--map-auto",
            "--map-root-user",
            "--",
            "rm",
            "-rf",
            "--",
            &work,
        ]),
        step(&["mkarchiso", "-r", "-w", &work, "-o", &out, &profile]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_repository_comes_before_core() {
        assert_eq!(
            with_repo("[options]\n[core]\n", "/r", REQUIRED),
            "[options]\n[tessos]\nSigLevel = Required\nServer = file:///r\n\n[core]\n"
        );
    }

    #[test]
    fn installation_uses_only_local_servers_and_requires_signatures() {
        let config = offline_config(include_str!("../../iso/pacman.conf"));
        assert!(!config.contains("Include"));
        assert!(config.contains("SigLevel = Required DatabaseOptional"));
        assert!(
            config.contains(
                "[tessos]\nSigLevel = Required\nServer = file:///usr/share/tessos/repo\n"
            )
        );
        for repo in ["core", "extra", "multilib"] {
            assert!(config.contains(&format!("[{repo}]\nServer = file:///usr/share/tessos/arch")));
        }
        assert!(
            config
                .lines()
                .filter(|line| line.starts_with("Server"))
                .all(|line| line.starts_with("Server = file:///"))
        );
    }

    #[test]
    fn the_build_cache_comes_first() {
        assert_eq!(
            with_cache("[options]\nX\n", "/repo/work/pkg"),
            "[options]\nCacheDir = /repo/work/pkg /var/cache/pacman/pkg/\nX\n"
        );
    }

    #[test]
    fn removes_the_work_directory_it_builds_in() {
        let [remove, build] = plan(Path::new("/repo"));
        assert_eq!(
            remove.last().map(String::as_str),
            Some("/repo/work/archiso")
        );
        assert_eq!(
            build.join(" "),
            "mkarchiso -r -w /repo/work/archiso -o /repo/out /repo/work/profile"
        );
    }
}
