//! Repo tooling for TessOS, run as `cargo xtask <command>`. Plain std, no dependencies.
//!
//! - `check`     everything: fmt, clippy, tests, the dependency audit, the version and skill checks,
//!   and g1's own check when `g1/` changed since the last push
//! - `deps`      only the dependency audit
//! - `versions`  only the check that changed crates have a new version
//! - `skills`    only the check that every app has its skill
//! - `translations`  extract all translatable UI strings into `translations/en.json` (`--check` verifies it)
//! - `repo`      build the packages in `pkg/` into the pacman repository `out/repo`
//! - `local`     build the named packages that changed into `out/local`, for `install_local.sh`;
//!   `--all` builds them whether they changed or not
//! - `dev`       build packages into `out/repo` and serve them over HTTP for the VM
//! - `iso`       build the live ISO into `out/` (needs no root); `--thin` also writes the thin ISO
//!   for `tess-creator`, `--release` signs the packages with the release key (for the human)
//! - `key`       make the release key, or with `--nightly` the nightly one (for the human, once)
//! - `release`   build, sign and publish a release or with `--nightly` a nightly build on GitHub
//!   (for the workflows and the human)
//! - `vm`        boot the VM in QEMU (keeps disk by default; `--fresh` wipes it, `--gpu` passes
//!   the card through, `--two-monitors` adds a monitor)

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod dev;
mod gpu;
mod iso;
mod local;
mod release;
mod repo;
mod signing;
mod thin;
mod translations;
mod vm;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use release::Channel;

/// Crates that are never allowed, even when listed in `deps.allow`, except in the section of the one
/// member whose dependencies need them.
const FORBIDDEN: [&str; 3] = ["syn", "quote", "proc-macro2"];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let root = workspace_root();
    let ok = match args.as_slice() {
        ["check"] => check(&root),
        ["deps"] => report("dependency audit", audit_deps(&root)),
        ["versions"] => report("version check", audit_versions(&root)),
        ["skills"] => report("skill check", audit_skills(&root)),
        ["translations"] => succeeded(translations::update(&root)),
        ["translations", "--check"] => report("translations check", translations::check(&root)),
        ["repo"] => succeeded(repo::build(&root)),
        ["repo", "--clean"] => succeeded(repo::build_clean(&root)),
        ["local", names @ ..] if !names.is_empty() => succeeded(local::build(&root, names)),
        ["dev", extra @ ..] => succeeded(dev::run(&root, extra)),
        ["iso"] => succeeded(iso::command(&root, Channel::Development, false)),
        ["iso", "--thin"] => succeeded(iso::command(&root, Channel::Development, true)),
        ["iso", "--release"] => succeeded(iso::command(&root, Channel::Stable, false)),
        ["key"] => succeeded(signing::create(&root, Channel::Stable)),
        ["key", "--nightly"] => succeeded(signing::create(&root, Channel::Nightly)),
        ["release", options @ ..] => succeeded(release::publish(&root, options)),
        ["vm", extra @ ..] => succeeded(vm::boot(&root, extra)),
        _ => {
            eprintln!(
                "usage: cargo xtask check | deps | versions | skills | translations [--check] | repo [--clean] | local [--all] <package>... | dev [--pkg <name>...] [--clean] [--port <port>] [--no-build] | iso [--thin | --release] | key [--nightly] | release [--nightly] [--key-from-stdin] [--creators <folder>] | vm [--fresh] [--gpu | --two-monitors | qemu args]"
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

fn check(root: &Path) -> bool {
    let mut failed = Vec::new();
    let mut step = |name: &str, ok: bool| {
        if !ok {
            failed.push(name.to_string());
        }
    };

    step("fmt", cargo(root, &["fmt", "--check"]));
    step(
        "clippy",
        cargo(
            root,
            &[
                "clippy",
                "--workspace",
                "--all-targets",
                "--all-features",
                "--quiet",
                "--",
                "-D",
                "warnings",
            ],
        ),
    );
    step(
        "test",
        cargo(root, &["test", "--workspace", "--all-features", "--quiet"]),
    );
    step(
        "dependency audit",
        report("dependency audit", audit_deps(root)),
    );
    step(
        "version check",
        report("version check", audit_versions(root)),
    );
    step("skill check", report("skill check", audit_skills(root)));
    step(
        "translations check",
        report("translations check", translations::check(root)),
    );
    if g1_changed(root) {
        step("g1", cargo(&root.join("g1"), &["xtask", "check"]));
    }

    println!();
    if failed.is_empty() {
        println!("xtask check: all passed");
        true
    } else {
        println!("xtask check: FAILED: {}", failed.join(", "));
        false
    }
}

/// Whether `g1/` differs from the last pushed commit, untracked files included. A branch without an
/// upstream, such as an agent's worktree, is compared with `origin/main`, and without that either
/// g1 counts as changed.
fn g1_changed(root: &Path) -> bool {
    let changed = ["@{upstream}", "origin/main"]
        .iter()
        .find_map(|base| git(root, &["diff", "--name-only", base, "--", "g1"]));
    let new = git(root, &["ls-files", "--others", "--exclude-standard", "g1"]);
    [changed, new]
        .iter()
        .any(|files| files.as_ref().is_none_or(|files| !files.trim().is_empty()))
}

/// Prints the error of a command, and says whether it succeeded.
fn succeeded(result: Result<(), String>) -> bool {
    result.inspect_err(|e| eprintln!("error: {e}")).is_ok()
}

/// Runs a program with its arguments, attached to the terminal.
fn run(command: &[String]) -> Result<(), String> {
    let (program, args) = command.split_first().ok_or("empty command")?;
    let status = Command::new(program)
        .args(args)
        .status()
        .map_err(|e| format!("can't run {program}: {e}"))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| format!("`{}` failed: {status}", command.join(" ")))
}

/// Agents never publish or hold the release key (see AGENTS.md). They are known by the variables the
/// pre-push hook looks for.
fn refuse_agents(what: &str) -> Result<(), String> {
    if std::env::vars_os().any(|(name, _)| is_agent(&name.to_string_lossy())) {
        return Err(format!("agents may not {what}; ask the human to run it"));
    }
    Ok(())
}

fn is_agent(variable: &str) -> bool {
    ["CLAUDE_CODE_", "CODEX_", "ANTIGRAVITY"]
        .iter()
        .any(|prefix| variable.starts_with(prefix))
        || ["AI_AGENT", "CLAUDECODE", "GEMINI_CLI"].contains(&variable)
}

/// Prints the outcome of a check that returns its problems, and says whether it passed.
fn report(name: &str, problems: Vec<String>) -> bool {
    println!("== {name}");
    for p in &problems {
        eprintln!("error: {p}");
    }
    problems.is_empty()
}

/// Checks that every external crate in the tree is in `deps.allow` or g1's own `deps.allow`, that no
/// entry of TessOS's list is unused, and that member manifests only take dependencies from
/// `[workspace.dependencies]`.
fn audit_deps(root: &Path) -> Vec<String> {
    let mut problems = audit_manifests(root);
    let found = || -> Result<Vec<String>, String> {
        let ours = read_allowlist(&root.join("deps.allow"))?;
        let mut general = read_allowlist(&root.join("g1").join("deps.allow"))?
            .remove("")
            .unwrap_or_default();
        let shared = ours.get("").cloned().unwrap_or_default();
        general.extend(shared.iter().cloned());

        let members: Vec<&String> = ours.keys().filter(|name| !name.is_empty()).collect();
        let mut rest = vec!["--workspace"];
        for member in &members {
            rest.extend(["--exclude", member.as_str()]);
        }
        let none = BTreeSet::new();
        let tree = external_crates(root, &rest)?;
        let mut problems = refused(&tree, &general, &none);
        let mut used = tree;
        for member in members {
            let own = &ours[member];
            let tree = external_crates(root, &["--package", member])?;
            problems.extend(refused(&tree, &general, own));
            problems.extend(unused(own, &tree));
            used.extend(tree);
        }
        problems.extend(unused(&shared, &used));
        Ok(problems)
    };
    match found() {
        Ok(found) => problems.extend(found),
        Err(e) => return vec![e],
    }
    problems
}

/// What of `tree` neither `general` nor `own`, the section of the member it belongs to, allows.
fn refused(
    tree: &BTreeSet<String>,
    general: &BTreeSet<String>,
    own: &BTreeSet<String>,
) -> Vec<String> {
    tree.iter()
        .filter(|name| !own.contains(*name))
        .filter_map(|name| {
            if FORBIDDEN.contains(&name.as_str()) {
                Some(format!("`{name}` is forbidden (see the using-g1 skill)"))
            } else if !general.contains(name) {
                Some(format!(
                    "`{name}` is not in deps.allow (see the adding-a-dependency skill)"
                ))
            } else {
                None
            }
        })
        .collect()
}

fn unused(list: &BTreeSet<String>, tree: &BTreeSet<String>) -> Vec<String> {
    list.difference(tree)
        .map(|name| format!("`{name}` is in deps.allow but no longer used; remove it"))
        .collect()
}

/// Names of every package in the dependency tree that comes from a registry or git, not a path
/// (the workspace and g1 are path packages), for the members that `members` selects.
fn external_crates(root: &Path, members: &[&str]) -> Result<BTreeSet<String>, String> {
    let out = Command::new(cargo_bin())
        .arg("tree")
        .args(members)
        .args([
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
    let mut names = BTreeSet::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let Some(name) = line.split_whitespace().next() else {
            continue;
        };
        if !line.contains(" (/") {
            names.insert(name.to_string());
        }
    }
    Ok(names)
}

/// The crates a list allows: under `""` for everyone, and those after a line `[member]` for that
/// member alone.
fn read_allowlist(path: &Path) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
    Ok(parse_allowlist(&text))
}

fn parse_allowlist(text: &str) -> BTreeMap<String, BTreeSet<String>> {
    let mut lists = BTreeMap::from([(String::new(), BTreeSet::new())]);
    let mut section = String::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.to_string();
            lists.entry(section.clone()).or_default();
        } else if !line.is_empty() {
            lists
                .entry(section.clone())
                .or_default()
                .insert(line.to_string());
        }
    }
    lists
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

/// Every crate whose `src/` or `Cargo.toml` differs from the last pushed commit (`@{upstream}`,
/// working tree included) must have a different version than it had there. Skipped when the
/// branch has no upstream yet.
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
        let Some(old) = git(root, &["show", &format!("@{{upstream}}:{rel}/Cargo.toml")]) else {
            continue;
        };
        let new = std::fs::read_to_string(&manifest).unwrap_or_default();
        if package_field(&old, "version") == package_field(&new, "version") {
            problems.push(format!(
                "{rel} changed since the last push but its version did not (see the versioning skill)"
            ));
        }
    }
    problems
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

/// Every app `tess-<app>` has a skill in `.agents/skills/tess-<app>/SKILL.md` whose front matter
/// names it, and a docs folder `docs/<app>/index.md`.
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
        let Some(app) = name.strip_prefix("tess-") else {
            continue;
        };
        let skill = root
            .join(".agents")
            .join("skills")
            .join(&name)
            .join("SKILL.md");
        match std::fs::read_to_string(&skill) {
            Ok(text) => {
                if !text
                    .lines()
                    .any(|line| line.trim() == format!("name: {name}"))
                {
                    problems.push(format!(
                        ".agents/skills/{name}/SKILL.md must start with front matter containing `name: {name}`"
                    ));
                }
            }
            Err(_) => problems.push(format!(
                "{name} has no skill: write .agents/skills/{name}/SKILL.md (see the new-app skill)"
            )),
        }
        if !root.join("docs").join(app).join("index.md").exists() {
            problems.push(format!(
                "{name} has no docs: write docs/{app}/index.md (see the writing-docs skill)"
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
    let mut manifests = vec![root.join("xtask").join("Cargo.toml")];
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_allows_crates_to_one_member_only() {
        let mut lists = parse_allowlist("libc # C\n\n[tess-x]\nsyn  # macros\nbig\n");
        let own = lists.remove("tess-x").expect("a section");
        let general = lists.remove("").expect("the shared list");
        let tree: BTreeSet<String> = ["libc", "syn", "big"].map(String::from).into();
        assert!(refused(&tree, &general, &own).is_empty());
        let elsewhere = refused(&tree, &general, &BTreeSet::new());
        assert_eq!(elsewhere.len(), 2);
        assert!(elsewhere.iter().any(|e| e.contains("`syn` is forbidden")));
        assert_eq!(unused(&own, &["big".to_string()].into()).len(), 1);
    }
}
