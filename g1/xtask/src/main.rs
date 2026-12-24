//! Repo tooling for g1, run as `cargo xtask <command>`. Plain std, no dependencies.
//!
//! - `check`          everything: fmt, clippy, tests, the other platforms, the dependency audit
//! - `check --quick`  fmt, clippy, tests and the dependency audit for the host only
//! - `deps`           only the dependency audit
//! - `versions`       only the check that changed crates have a new version
//! - `skills`         only the check that every building block has its skill
//! - `web <example>` builds an example for the browser and serves it (`--no-serve`: only builds)
//! - `timings`        a clean build of the whole workspace, timed, with cargo's HTML report

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod web;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

/// Every target g1 must build for. The host is checked by the normal steps, the others with
/// `cargo clippy --target` (type-checking only, so no linker or SDK is needed).
const PLATFORM_TARGETS: [&str; 3] = [
    "x86_64-unknown-linux-gnu",
    "x86_64-pc-windows-msvc",
    "aarch64-apple-darwin",
];

/// What is type-checked for the browser: the blocks that work there and an example of them.
const WEB_PACKAGES: [&str; 5] = ["g1-core", "g1-gpu", "g1-ui", "g1-uic", "example-uic"];

/// Crates that are never allowed, even when listed in `deps.allow`.
const FORBIDDEN: [&str; 3] = ["syn", "quote", "proc-macro2"];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let root = workspace_root();
    let ok = match args.as_slice() {
        ["check"] => check(&root, false),
        ["check", "--quick"] => check(&root, true),
        ["deps"] => report("dependency audit", audit_deps(&root)),
        ["versions"] => report("version check", audit_versions(&root)),
        ["skills"] => report("skill check", audit_skills(&root)),
        ["timings"] => timings(&root),
        ["web", example] => web::build(&root, example).is_some_and(|dir| web::serve(&dir)),
        ["web", example, "--no-serve"] => web::build(&root, example).is_some(),
        _ => {
            eprintln!(
                "usage: cargo xtask check [--quick] | deps | versions | skills | timings | web <example> [--no-serve]"
            );
            false
        }
    };
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn check(root: &Path, quick: bool) -> bool {
    let mut failed = Vec::new();
    let mut step = |name: &str, ok: bool| {
        if !ok {
            failed.push(name.to_string());
        }
    };

    step("fmt", cargo(root, &["fmt", "--all", "--check"]));
    step("clippy", cargo(root, &clippy_args(None)));
    step(
        "test",
        cargo(root, &["test", "--workspace", "--all-features", "--quiet"]),
    );
    if !quick {
        let host = host_target();
        let installed = installed_targets();
        for target in PLATFORM_TARGETS {
            if Some(target) == host.as_deref() {
                continue;
            }
            let name = format!("clippy {target}");
            if !installed.contains(target) {
                eprintln!(
                    "error: target {target} is not installed; run `rustup target add {target}`"
                );
                step(&name, false);
                continue;
            }
            step(&name, cargo(root, &clippy_args(Some(target))));
        }
        if installed.contains(web::WEB_TARGET) {
            step("clippy web", cargo(root, &web_clippy_args()));
        } else {
            eprintln!(
                "error: target {0} is not installed; run `rustup target add {0}`",
                web::WEB_TARGET
            );
            step("clippy web", false);
        }
    }
    step(
        "dependency audit",
        report("dependency audit", audit_deps(root)),
    );
    step(
        "version check",
        report("version check", audit_versions(root)),
    );
    step("skill check", report("skill check", audit_skills(root)));

    println!();
    if failed.is_empty() {
        println!(
            "xtask check{}: all passed",
            if quick { " --quick" } else { "" }
        );
        true
    } else {
        println!("xtask check: FAILED: {}", failed.join(", "));
        false
    }
}

fn clippy_args(target: Option<&str>) -> Vec<&str> {
    let mut args = vec!["clippy", "--workspace", "--all-targets", "--all-features"];
    if let Some(target) = target {
        args.extend(["--target", target]);
    }
    args.extend(["--quiet", "--", "-D", "warnings"]);
    args
}

/// Only the blocks that work in a web page are built for it, with the features of `g1-ui`.
fn web_clippy_args() -> Vec<&'static str> {
    let mut args = vec!["clippy", "--target", web::WEB_TARGET];
    for package in WEB_PACKAGES {
        args.extend(["--package", package]);
    }
    args.extend(["--features", "g1-ui/dialog"]);
    args.extend(["--quiet", "--", "-D", "warnings"]);
    args
}

fn timings(root: &Path) -> bool {
    let dir = root.join("target").join("xtask-timings");
    if dir.exists() && std::fs::remove_dir_all(&dir).is_err() {
        eprintln!("error: can't clear {}", dir.display());
        return false;
    }
    let start = Instant::now();
    let ok = Command::new(cargo_bin())
        .args(["build", "--workspace", "--all-features", "--timings"])
        .env("CARGO_TARGET_DIR", &dir)
        .current_dir(root)
        .status()
        .is_ok_and(|s| s.success());
    println!(
        "clean build: {:.1}s; report: {}",
        start.elapsed().as_secs_f64(),
        dir.join("cargo-timings")
            .join("cargo-timing.html")
            .display()
    );
    ok
}

/// Prints the outcome of a check that returns its problems, and says whether it passed.
fn report(name: &str, problems: Vec<String>) -> bool {
    println!("== {name}");
    for p in &problems {
        eprintln!("error: {p}");
    }
    problems.is_empty()
}

/// Checks that every external crate in the tree (all platforms, all features) is in `deps.allow`,
/// that no allowed entry is unused, and that member manifests only take dependencies from
/// `[workspace.dependencies]`.
fn audit_deps(root: &Path) -> Vec<String> {
    let mut problems = audit_manifests(root);
    let allowed = match read_allowlist(root) {
        Ok(allowed) => allowed,
        Err(e) => return vec![e],
    };
    let tree = match external_crates(root) {
        Ok(tree) => tree,
        Err(e) => return vec![e],
    };
    for name in &tree {
        if FORBIDDEN.contains(&name.as_str()) {
            problems.push(format!(
                "`{name}` is forbidden in g1 (see the writing-macros skill)"
            ));
        } else if !allowed.contains(name) {
            problems.push(format!(
                "`{name}` is not in deps.allow (see the adding-a-dependency skill)"
            ));
        }
    }
    for name in allowed.difference(&tree) {
        problems.push(format!(
            "`{name}` is in deps.allow but no longer used; remove it"
        ));
    }
    problems
}

/// Names of every non-workspace package in the dependency tree.
fn external_crates(root: &Path) -> Result<BTreeSet<String>, String> {
    let out = Command::new(cargo_bin())
        .args([
            "tree",
            "--workspace",
            "--all-features",
            "--target",
            "all",
            "--edges",
            "normal,build,dev",
            "--prefix",
            "none",
            "--format",
            "{p}",
        ])
        .current_dir(root)
        .output()
        .map_err(|e| format!("can't run cargo tree: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "cargo tree failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let root_marker = format!("({}", root.display());
    let mut names = BTreeSet::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let Some(name) = line.split_whitespace().next() else {
            continue;
        };
        if !line.contains(&root_marker) {
            names.insert(name.to_string());
        }
    }
    Ok(names)
}

fn read_allowlist(root: &Path) -> Result<BTreeSet<String>, String> {
    let path = root.join("deps.allow");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("can't read {}: {e}", path.display()))?;
    let mut names = BTreeSet::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if !line.is_empty() {
            names.insert(line.to_string());
        }
    }
    Ok(names)
}

/// Member manifests must write every dependency as `name = { workspace = true, ... }` (or
/// `name.workspace = true`), so `[workspace.dependencies]` stays the one list of what is used.
fn audit_manifests(root: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    for manifest in member_manifests(root) {
        let Ok(text) = std::fs::read_to_string(&manifest) else {
            problems.push(format!("can't read {}", manifest.display()));
            continue;
        };
        let shown = manifest.strip_prefix(root).unwrap_or(&manifest).display();
        let mut in_deps = false;
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.starts_with('[') {
                let header = line.trim_matches(|c| c == '[' || c == ']');
                in_deps = header.ends_with("dependencies");
                if header.contains("dependencies.") {
                    problems.push(format!(
                        "{shown}:{}: write `name = {{ workspace = true }}` instead of a [..dependencies.name] table",
                        i + 1
                    ));
                }
                continue;
            }
            if !in_deps || line.is_empty() || line.starts_with('#') {
                continue;
            }
            let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
            if !compact.contains("workspace=true") {
                problems.push(format!(
                    "{shown}:{}: take dependencies from [workspace.dependencies] (`{{ workspace = true }}`)",
                    i + 1
                ));
            }
        }
    }
    problems
}

/// Every versioned crate whose `src/` or `Cargo.toml` differs from the last pushed commit
/// (`@{upstream}`, working tree included) must have a different version than it had there.
/// Skipped when the branch has no upstream yet.
fn audit_versions(root: &Path) -> Vec<String> {
    if git(root, &["rev-parse", "--verify", "--quiet", "@{upstream}"]).is_none() {
        println!("no upstream branch yet; skipping");
        return Vec::new();
    }
    let mut problems = Vec::new();
    for manifest in member_manifests(root) {
        let Some(dir) = manifest.parent() else {
            continue;
        };
        let Ok(rel) = dir.strip_prefix(root) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        if rel == "xtask" {
            continue;
        }
        let changed = git(
            root,
            &[
                "diff",
                "--name-only",
                "@{upstream}",
                "--",
                &format!("{rel}/src"),
                &format!("{rel}/Cargo.toml"),
            ],
        )
        .is_some_and(|out| !out.trim().is_empty());
        if !changed {
            continue;
        }
        let Some(old) = git(
            root,
            &["show", &format!("@{{upstream}}:./{rel}/Cargo.toml")],
        ) else {
            continue;
        };
        let new = std::fs::read_to_string(&manifest).unwrap_or_default();
        if package_version(&old) == package_version(&new) {
            problems.push(format!(
                "{rel} changed since the last push but its version did not (see the versioning skill)"
            ));
        }
    }
    problems
}

/// The `version = "..."` of the `[package]` section of a manifest.
fn package_version(manifest: &str) -> Option<String> {
    package_field(manifest, "version")
}

/// A `key = "..."` of the `[package]` section of a manifest.
fn package_field(manifest: &str, key: &str) -> Option<String> {
    let mut in_package = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if in_package && let Some(rest) = line.strip_prefix(key) {
            let Some(value) = rest.trim_start().strip_prefix('=') else {
                continue;
            };
            return Some(value.trim().trim_matches('"').to_string());
        }
    }
    None
}

/// Every building block `g1-<block>` has a skill in `.agents/skills/g1-<block>/SKILL.md` whose
/// front matter names it. The umbrella `g1` and the `-macros` crates are covered by their block's
/// skill.
fn audit_skills(root: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    for manifest in member_manifests(root) {
        let Some(name) = std::fs::read_to_string(&manifest)
            .ok()
            .and_then(|text| package_field(&text, "name"))
        else {
            problems.push(format!(
                "can't read the package name in {}",
                manifest.display()
            ));
            continue;
        };
        if !name.starts_with("g1-") || name.ends_with("-macros") {
            continue;
        }
        let skill = root
            .join(".agents")
            .join("skills")
            .join(&name)
            .join("SKILL.md");
        let Ok(text) = std::fs::read_to_string(&skill) else {
            problems.push(format!(
                "{name} has no skill: write .agents/skills/{name}/SKILL.md (see the writing-docs skill)"
            ));
            continue;
        };
        if !text
            .lines()
            .any(|line| line.trim() == format!("name: {name}"))
        {
            problems.push(format!(
                ".agents/skills/{name}/SKILL.md must start with front matter containing `name: {name}`"
            ));
        }
    }
    problems
}

/// Runs git and returns its stdout, or `None` if it failed.
fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn member_manifests(root: &Path) -> Vec<PathBuf> {
    let mut manifests = vec![
        root.join("tool").join("Cargo.toml"),
        root.join("xtask").join("Cargo.toml"),
    ];
    if let Ok(entries) = std::fs::read_dir(root.join("crates")) {
        for entry in entries.flatten() {
            let manifest = entry.path().join("Cargo.toml");
            if manifest.exists() {
                manifests.push(manifest);
            }
        }
    }
    manifests.sort();
    manifests
}

fn cargo(root: &Path, args: &[&str]) -> bool {
    println!("== cargo {}", args.join(" "));
    Command::new(cargo_bin())
        .args(args)
        .current_dir(root)
        .status()
        .is_ok_and(|s| s.success())
}

fn cargo_bin() -> String {
    std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string())
}

fn workspace_root() -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    dir.parent().unwrap_or(dir).to_path_buf()
}

fn host_target() -> Option<String> {
    let out = Command::new("rustc").arg("-vV").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.lines()
        .find_map(|l| l.strip_prefix("host: "))
        .map(str::to_string)
}

fn installed_targets() -> BTreeSet<String> {
    let Ok(out) = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
    else {
        return BTreeSet::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .collect()
}
