//! `cargo xtask iso`: builds the archiso profile in `iso/` into `out/`. It needs no root:
//! `mkarchiso` run by a user works in a user namespace.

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
    for step in plan(root) {
        crate::run(&step)?;
    }
    println!("ISO written to {}", root.join("out").display());
    Ok(())
}

/// The commands of a build. The work directory is removed first because `mkarchiso` skips every
/// stage an earlier, failed build left a stamp for. Its files belong to the user's subordinate
/// ids, so removing them takes the same namespace.
fn plan(root: &Path) -> [Step; 2] {
    let path = |dir: &str| root.join(dir).display().to_string();
    let work = path("work/archiso");
    let (out, profile) = (path("out"), path("iso"));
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
    fn removes_the_work_directory_it_builds_in() {
        let [remove, build] = plan(Path::new("/repo"));
        assert_eq!(
            remove.last().map(String::as_str),
            Some("/repo/work/archiso")
        );
        assert_eq!(
            build.join(" "),
            "mkarchiso -r -w /repo/work/archiso -o /repo/out /repo/iso"
        );
    }
}
