//! `cargo xtask iso`: builds the archiso profile in `iso/`, with `tess-installer` added, into
//! `out/`. It needs no root: `mkarchiso` run by a user works in a user namespace.

use std::path::Path;

/// A program and its arguments.
type Step = Vec<String>;

pub(crate) fn build(root: &Path) -> Result<(), String> {
    // mkarchiso needs the parent of its work directory to exist.
    for dir in ["out", "work"] {
        let dir = root.join(dir);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    }
    let [remove, make] = plan(root);
    stage(root)?;
    crate::run(&remove)?;
    crate::run(&make)?;
    println!("ISO written to {}", root.join("out").display());
    Ok(())
}

/// Copies the profile to `work/profile` and adds the release build of `tess-installer`.
fn stage(root: &Path) -> Result<(), String> {
    let cargo = crate::cargo_bin();
    let manifest = root.join("Cargo.toml").display().to_string();
    let target = root.join("target");
    let profile = root.join("work").join("profile");
    let bin = profile.join("airootfs/usr/local/bin");
    let text = |path: &Path| path.display().to_string();
    let step = |args: &[&str]| args.iter().map(|s| s.to_string()).collect::<Step>();
    crate::run(&step(&[
        &cargo,
        "build",
        "--release",
        "--package",
        "tess-installer",
        "--manifest-path",
        &manifest,
        "--target-dir",
        &text(&target),
    ]))?;
    crate::run(&step(&["rm", "-rf", "--", &text(&profile)]))?;
    crate::run(&step(&[
        "cp",
        "-a",
        &text(&root.join("iso")),
        &text(&profile),
    ]))?;
    std::fs::create_dir_all(&bin).map_err(|e| format!("can't create {}: {e}", bin.display()))?;
    let built = target.join("release/tess-installer");
    crate::run(&step(&["cp", &text(&built), &text(&bin)]))?;

    // A user cannot write to the system's package cache, and pacman would download into /tmp.
    let cache = root.join("work").join("pkg");
    std::fs::create_dir_all(&cache)
        .map_err(|e| format!("can't create {}: {e}", cache.display()))?;
    let conf = profile.join("pacman.conf");
    let old = std::fs::read_to_string(&conf)
        .map_err(|e| format!("can't read {}: {e}", conf.display()))?;
    std::fs::write(&conf, with_cache(&old, &text(&cache)))
        .map_err(|e| format!("can't write {}: {e}", conf.display()))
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
