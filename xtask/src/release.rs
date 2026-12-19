//! `cargo xtask release`: builds the repository from committed sources and uploads it to the GitHub
//! release that installed systems update from. Publishing is the human's step.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::repo;

const GITHUB: &str = "thomasgoossen04/TessOS";
/// The tag of the release holding the repository, as in the installer's server address.
const TAG: &str = "repo";

pub(crate) fn publish(root: &Path) -> Result<(), String> {
    // Agents never publish (see AGENTS.md), with the variables the pre-push hook looks for.
    let agent = std::env::vars_os().any(|(name, _)| is_agent(&name.to_string_lossy()));
    if agent {
        return Err("agents may not release; ask the human to run it".into());
    }
    for dir in [root.to_path_buf(), root.join("vendor/g1/")] {
        clean(&dir)?;
    }
    repo::build(root)?;
    let out = root.join("out").join("repo");
    let files = assets(&out)?;
    let exists = Command::new("gh")
        .args(["release", "view", TAG, "--repo", GITHUB])
        .output()
        .map_err(|e| format!("can't run gh: {e}"))?
        .status
        .success();
    let step = |args: &[&str]| args.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    if !exists {
        crate::run(&step(&[
            "gh",
            "release",
            "create",
            TAG,
            "--repo",
            GITHUB,
            "--title",
            "TessOS package repository",
            "--notes",
            "The pacman repository installed systems update from.",
        ]))?;
    }
    let mut upload = step(&[
        "gh",
        "release",
        "upload",
        TAG,
        "--repo",
        GITHUB,
        "--clobber",
    ]);
    upload.extend(files.iter().map(|f| f.display().to_string()));
    crate::run(&upload)
}

fn is_agent(variable: &str) -> bool {
    ["CLAUDE_CODE_", "CODEX_", "ANTIGRAVITY"]
        .iter()
        .any(|prefix| variable.starts_with(prefix))
        || ["AI_AGENT", "CLAUDECODE", "GEMINI_CLI"].contains(&variable)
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

/// The packages first and the database last, so that it never names a package still missing.
fn assets(out: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(out)
        .and_then(|entries| entries.map(|e| e.map(|e| e.path())).collect())
        .map_err(|e| format!("can't list {}: {e}", out.display()))?;
    files.retain(|f| f.to_string_lossy().ends_with(".pkg.tar.zst"));
    files.sort();
    for name in ["files", "db"] {
        files.push(out.join(format!("{}.{name}", repo::NAME)));
    }
    Ok(files)
}
