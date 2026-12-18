//! `cargo xtask iso`: builds the TessOS repository, then the archiso profile in `iso/` with that
//! repository, into `out/`. It needs no root: `mkarchiso` run by a user works in a user namespace.

use std::path::Path;

use crate::repo;

/// A program and its arguments.
type Step = Vec<String>;

/// Where the live system has its copy of the TessOS repository.
const SHIPPED_REPO: &str = "/usr/share/tessos/repo";

pub(crate) fn build(root: &Path) -> Result<(), String> {
    // mkarchiso needs the parent of its work directory to exist.
    for dir in ["out", "work"] {
        let dir = root.join(dir);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    }
    let [remove, make] = plan(root);
    repo::build(root)?;
    stage(root)?;
    crate::run(&remove)?;
    crate::run(&make)?;
    println!("ISO written to {}", root.join("out").display());
    Ok(())
}

/// Copies the profile to `work/profile` and adds the TessOS repository: the image is built from
/// `out/repo`, and carries a copy that the live system and the installer use.
fn stage(root: &Path) -> Result<(), String> {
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
    let built = root.join("out").join("repo");
    crate::run(&step(&["cp", "-a", &text(&built), &text(&shipped)]))?;

    // A user cannot write to the system's package cache, and pacman would download into /tmp.
    let cache = root.join("work").join("pkg");
    std::fs::create_dir_all(&cache)
        .map_err(|e| format!("can't create {}: {e}", cache.display()))?;
    // A rebuilt package keeps its name, so a cached copy would not match the new repository.
    let stale = step(&["find", &text(&cache), "-name", "tess-*", "-delete"]);
    crate::run(&stale)?;

    let conf = profile.join("pacman.conf");
    let base = std::fs::read_to_string(&conf)
        .map_err(|e| format!("can't read {}: {e}", conf.display()))?;
    let write = |path: &Path, contents: String| {
        std::fs::write(path, contents).map_err(|e| format!("can't write {}: {e}", path.display()))
    };
    let live = profile.join("airootfs/etc/pacman.conf");
    write(&live, with_repo(&base, SHIPPED_REPO))?;
    write(
        &conf,
        with_cache(&with_repo(&base, &text(&built)), &text(&cache)),
    )
}

/// The pacman configuration with the TessOS repository in `dir`, ahead of Arch's.
fn with_repo(conf: &str, dir: &str) -> String {
    let section = format!(
        "[{}]\nSigLevel = Optional TrustAll\nServer = file://{dir}\n\n[core]\n",
        repo::NAME
    );
    conf.replacen("[core]\n", &section, 1)
}

/// The pacman configuration reading the system's package cache and downloading into `cache`.
fn with_cache(conf: &str, cache: &str) -> String {
    let options = format!("[options]\nCacheDir = /var/cache/pacman/pkg/ {cache}/\n");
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
            with_repo("[options]\n[core]\n", "/r"),
            "[options]\n[tessos]\nSigLevel = Optional TrustAll\nServer = file:///r\n\n[core]\n"
        );
    }

    #[test]
    fn downloads_go_to_the_second_cache() {
        assert_eq!(
            with_cache("[options]\nX\n", "/repo/work/pkg"),
            "[options]\nCacheDir = /var/cache/pacman/pkg/ /repo/work/pkg/\nX\n"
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
