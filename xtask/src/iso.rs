//! `cargo xtask iso`: builds the archiso profile in `iso/` into `out/`. Only `mkarchiso` and the
//! removal of its root-owned work directory run as root, through `sudo`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A program and its arguments.
type Step = Vec<String>;

pub(crate) fn build(root: &Path) -> Result<(), String> {
    let work = root.join("work").join("archiso");
    let mounts = std::fs::read_to_string("/proc/mounts")
        .map_err(|e| format!("can't read /proc/mounts: {e}"))?;
    if let Some(mount) = mount_below(&mounts, &work) {
        return Err(format!(
            "{mount} is still mounted; unmount it and try again"
        ));
    }
    // out/ is created here so that it belongs to the user, not to root.
    let out = root.join("out");
    std::fs::create_dir_all(&out).map_err(|e| format!("can't create {}: {e}", out.display()))?;
    for step in plan(root, is_root()?) {
        crate::run(&step)?;
    }
    println!("ISO written to {}", out.display());
    Ok(())
}

/// The commands of a build. The work directory is removed first because `mkarchiso` skips every
/// stage an earlier, failed build left a stamp for.
fn plan(root: &Path, is_root: bool) -> Vec<Step> {
    let path = |parts: &[&str]| -> String {
        let path: PathBuf = parts
            .iter()
            .fold(root.to_path_buf(), |p, part| p.join(part));
        path.display().to_string()
    };
    let work = path(&["work", "archiso"]);
    let out = path(&["out"]);
    let profile = path(&["iso"]);
    let steps: [&[&str]; 2] = [
        &["rm", "-rf", "--one-file-system", "--", &work],
        &["mkarchiso", "-v", "-r", "-w", &work, "-o", &out, &profile],
    ];
    steps
        .iter()
        .map(|step| {
            let sudo = (!is_root).then_some("sudo");
            sudo.iter()
                .chain(step.iter())
                .map(|s| s.to_string())
                .collect()
        })
        .collect()
}

/// The first mount point at or below `dir` in the text of `/proc/mounts`.
fn mount_below<'a>(mounts: &'a str, dir: &Path) -> Option<&'a str> {
    mounts
        .lines()
        .filter_map(|line| line.split(' ').nth(1))
        .find(|mount| Path::new(mount).starts_with(dir))
}

fn is_root() -> Result<bool, String> {
    let out = Command::new("id")
        .arg("-u")
        .output()
        .map_err(|e| format!("can't run id: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).trim() == "0")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_user_needs_sudo() {
        let user = plan(Path::new("/repo"), false);
        assert!(user.iter().all(|step| step[0] == "sudo"));
        assert_eq!(
            plan(Path::new("/repo"), true)[1].join(" "),
            "mkarchiso -v -r -w /repo/work/archiso -o /repo/out /repo/iso"
        );
    }

    #[test]
    fn finds_mounts_left_in_the_work_directory() {
        let mounts = "proc /proc proc rw 0 0\nudev /repo/work/archiso/x/dev devtmpfs rw 0 0\n";
        let dir = Path::new("/repo/work/archiso");
        assert_eq!(mount_below(mounts, dir), Some("/repo/work/archiso/x/dev"));
        assert_eq!(mount_below(mounts, Path::new("/repo/work/arch")), None);
    }
}
