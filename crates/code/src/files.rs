//! The files that tell agents about a repository, kept out of it. A store has them as they would be
//! at the top of the repository; each checkout gets links to them that git doesn't see.

use std::io::ErrorKind;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

use g1::uic::tr;
use tess_code_executor::protocol::File as Sent;

use crate::git::git;

/// What agents read from the top of a repository.
const KNOWN: [&str; 11] = [
    "AGENTS.md",
    "AGENTS.override.md",
    "CLAUDE.md",
    "CLAUDE.local.md",
    "GEMINI.md",
    ".agents",
    ".claude",
    ".codex",
    ".gemini",
    ".opencode",
    ".mcp.json",
];

/// Names for the same file: when the store has only one of a pair, the other is linked to it too, so
/// that every agent finds it.
const SAME: [(&str, &str); 5] = [
    ("AGENTS.md", "CLAUDE.md"),
    ("AGENTS.md", "GEMINI.md"),
    ("CLAUDE.md", "AGENTS.md"),
    (".agents", ".claude"),
    (".claude", ".agents"),
];

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

/// The links a checkout gets: the name in it and what in the store it points to.
fn wanted(store: &Path) -> Vec<(String, PathBuf)> {
    let mut links: Vec<(String, PathBuf)> = names(store)
        .into_iter()
        .map(|name| (name.clone(), store.join(name)))
        .collect();
    for (from, to) in SAME {
        if exists(&store.join(from)) && !links.iter().any(|(name, _)| name == to) {
            links.push((to.into(), store.join(from)));
        }
    }
    links
}

/// Links `target` at `name` in the checkout. A folder that is there already gets links inside it.
/// Adds what it linked to `linked` and what is in the way to `blocked`.
fn link_one(
    checkout: &Path,
    name: &str,
    target: &Path,
    store: &Path,
    linked: &mut Vec<String>,
    blocked: &mut Vec<String>,
) -> Result<(), String> {
    let at = checkout.join(name);
    let failed =
        |e: std::io::Error| tr!("can't link {path}: {error}", path = at.display(), error = e);
    match at.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => symlink(target, &at).map_err(failed)?,
        Err(e) => return Err(failed(e)),
        Ok(found) if found.is_symlink() => {
            let old = std::fs::read_link(&at).map_err(failed)?;
            if !old.starts_with(store) {
                blocked.push(name.into());
                return Ok(());
            }
            if old != target {
                std::fs::remove_file(&at).map_err(failed)?;
                symlink(target, &at).map_err(failed)?;
            }
        }
        Ok(found) if found.is_dir() && target.is_dir() => {
            for inner in names(target) {
                let name = format!("{name}/{inner}");
                link_one(checkout, &name, &target.join(inner), store, linked, blocked)?;
            }
            return Ok(());
        }
        Ok(_) => {
            blocked.push(name.into());
            return Ok(());
        }
    }
    linked.push(name.into());
    Ok(())
}

/// Removes the links into `store` from `dir` and the known folders in it.
fn unlink(dir: &Path, store: &Path, keep: &[String]) -> Result<(), String> {
    let mut folders = vec![String::new()];
    while let Some(folder) = folders.pop() {
        for name in names(&dir.join(&folder)) {
            let name = format!("{folder}{name}");
            let path = dir.join(&name);
            let Ok(kind) = path.symlink_metadata() else {
                continue;
            };
            if kind.is_symlink() {
                let ours = std::fs::read_link(&path).is_ok_and(|to| to.starts_with(store));
                if ours && !keep.contains(&name) {
                    std::fs::remove_file(&path).map_err(|e| {
                        tr!(
                            "can't remove {path}: {error}",
                            path = path.display(),
                            error = e
                        )
                    })?;
                }
            } else if kind.is_dir() && KNOWN.iter().any(|known| name.starts_with(known)) {
                folders.push(format!("{name}/"));
            }
        }
    }
    Ok(())
}

/// The `info/exclude` of a repository with the block of `owner` replaced by `names`.
fn excluding(old: &str, owner: &str, names: &[String]) -> String {
    let (start, end) = (
        format!("# tess-code {owner}"),
        format!("# end tess-code {owner}"),
    );
    let mut text = String::new();
    let mut inside = false;
    for line in old.lines() {
        if line == start {
            inside = true;
        } else if line == end {
            inside = false;
        } else if !inside {
            text += line;
            text.push('\n');
        }
    }
    if !names.is_empty() {
        text += &format!("{start}\n");
        for name in names {
            text.push('/');
            for c in name.chars() {
                if "\\*?[ ".contains(c) {
                    text.push('\\');
                }
                text.push(c);
            }
            text.push('\n');
        }
        text += &format!("{end}\n");
    }
    text
}

/// Writes which of the links git skips, for all worktrees of the repository of `checkout`.
fn exclude(checkout: &Path, owner: &str, names: &[String]) -> Result<(), String> {
    let path = git(checkout, &["rev-parse", "--git-path", "info/exclude"])?;
    let path = checkout.join(path);
    let old = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        Err(e) => {
            return Err(tr!(
                "can't read {path}: {error}",
                path = path.display(),
                error = e
            ));
        }
    };
    let new = excluding(&old, owner, names);
    if new == old {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    g1::fs::write_atomic(&path, new.as_bytes()).map_err(|e| {
        tr!(
            "can't write {path}: {error}",
            path = path.display(),
            error = e
        )
    })
}

/// Gives the checkouts of one repository the links to everything in `store` and removes those to what
/// is gone. Returns the names that aren't linked in the first because it has a file of its own there.
pub(crate) fn link(
    checkouts: &[PathBuf],
    store: &Path,
    owner: &str,
) -> Result<Vec<String>, String> {
    let mut first = None;
    let mut all: Vec<String> = Vec::new();
    for checkout in checkouts {
        let (mut linked, mut blocked) = (Vec::new(), Vec::new());
        for (name, target) in wanted(store) {
            link_one(checkout, &name, &target, store, &mut linked, &mut blocked)?;
        }
        unlink(checkout, store, &linked)?;
        first.get_or_insert(blocked);
        all.extend(linked);
    }
    all.sort();
    all.dedup();
    // The checkouts share one exclude file, and it has no effect where a name is a tracked file.
    if let Some(checkout) = checkouts.first().filter(|dir| dir.join(".git").exists()) {
        exclude(checkout, owner, &all)?;
    }
    Ok(first.unwrap_or_default())
}

/// The files in `store` as a checkout on another device gets them, for the project's folder `folder`.
pub(crate) fn copies(store: &Path, folder: &str) -> Result<Vec<Sent>, String> {
    /// A message to a device holds no more, with the rest that is in it.
    const MOST: usize = 12 << 20;
    let mut files = Vec::new();
    let mut size = 0;
    let mut left = wanted(store);
    while let Some((name, path)) = left.pop() {
        let failed = |e: std::io::Error| {
            tr!(
                "can't read {path}: {error}",
                path = path.display(),
                error = e
            )
        };
        let found = path.metadata().map_err(failed)?;
        if found.is_dir() {
            // Links in there could lead round in circles.
            let inner = names(&path).into_iter().map(|inner| path.join(inner));
            let inner = inner.filter(|path| !path.is_symlink() || path.is_file());
            left.extend(inner.filter_map(|path| {
                let last = path.file_name()?.to_str()?;
                Some((format!("{name}/{last}"), path.clone()))
            }));
            continue;
        }
        size += found.len() as usize;
        if size > MOST {
            return Err(tr!(
                "The files for agents of {folder} are too large to send.",
                folder = folder
            ));
        }
        files.push(Sent {
            folder: folder.into(),
            path: name,
            bytes: std::fs::read(&path).map_err(failed)?,
            executable: found.permissions().mode() & 0o100 != 0,
        });
    }
    Ok(files)
}

/// The files for agents that are in the checkout itself.
pub(crate) fn found(checkout: &Path, store: &Path) -> Vec<String> {
    KNOWN
        .iter()
        .filter(|name| {
            let path = checkout.join(name);
            match std::fs::read_link(&path) {
                Ok(to) => !to.starts_with(store),
                Err(_) => exists(&path),
            }
        })
        .map(|name| (*name).to_owned())
        .collect()
}

fn move_to(from: &Path, to: &Path) -> Result<(), String> {
    if exists(to) {
        return Err(tr!("{path} is in the way", path = to.display()));
    }
    // `mv` also moves between file systems.
    let output = Command::new("mv")
        .args(["--no-target-directory", "--"])
        .args([from, to])
        .output()
        .map_err(|e| tr!("can't run mv: {error}", error = e))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// Moves the files for agents from the checkout to the store. The ones git tracks become staged
/// deletions; the names of those are returned.
pub(crate) fn adopt(checkout: &Path, store: &Path) -> Result<Vec<String>, String> {
    let names = found(checkout, store);
    for name in &names {
        if exists(&store.join(name)) {
            return Err(tr!(
                "The app has a {name} already. Merge the two by hand.",
                name = name
            ));
        }
        if checkout.join(name).join("worktrees").exists() {
            return Err(tr!(
                "{name} has worktrees in it. Remove those first.",
                name = name
            ));
        }
    }
    std::fs::create_dir_all(store).map_err(|e| {
        tr!(
            "can't make {path}: {error}",
            path = store.display(),
            error = e
        )
    })?;
    let mut tracked = Vec::new();
    for name in names {
        let in_git = git(checkout, &["ls-files", "--", &name]).is_ok_and(|out| !out.is_empty());
        move_to(&checkout.join(&name), &store.join(&name))?;
        if in_git {
            git(checkout, &["rm", "-r", "--cached", "--quiet", "--", &name])?;
            tracked.push(name);
        }
    }
    Ok(tracked)
}

/// Takes the links out of the checkout and puts the files themselves back.
pub(crate) fn restore(checkout: &Path, store: &Path, owner: &str) -> Result<(), String> {
    unlink(checkout, store, &[])?;
    if checkout.join(".git").exists() {
        exclude(checkout, owner, &[])?;
    }
    for name in names(store) {
        move_to(&store.join(&name), &checkout.join(&name))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::is_clean;
    use crate::git::tests::{Scratch, commit};

    #[test]
    fn links_serve_the_files_and_git_does_not_see_them() {
        let scratch = Scratch::new("files");
        let app = scratch.repository("app");
        let store = scratch.0.join("store");
        std::fs::create_dir_all(store.join(".agents/skills/build")).expect("store");
        std::fs::write(store.join("AGENTS.md"), "rules").expect("store");
        assert_eq!(
            link(std::slice::from_ref(&app), &store, "p"),
            Ok(Vec::new())
        );
        for name in ["AGENTS.md", "CLAUDE.md", "GEMINI.md"] {
            assert_eq!(
                std::fs::read_to_string(app.join(name)).expect(name),
                "rules"
            );
        }
        assert!(app.join(".claude/skills/build").is_dir());
        assert_eq!(is_clean(&app), Ok(true));
        assert!(found(&app, &store).is_empty());

        std::fs::write(app.join("CLAUDE.md"), "new rules").expect("edit");
        let stored = std::fs::read_to_string(store.join("AGENTS.md")).expect("stored");
        assert_eq!(stored, "new rules");

        std::fs::remove_file(store.join("AGENTS.md")).expect("remove");
        link(std::slice::from_ref(&app), &store, "p").expect("link again");
        assert!(!exists(&app.join("CLAUDE.md")) && exists(&app.join(".claude")));
    }

    #[test]
    fn a_tracked_file_wins_and_folders_are_shared() {
        let scratch = Scratch::new("tracked");
        let app = scratch.repository("app");
        let store = scratch.0.join("store");
        commit(&app, "AGENTS.md", "upstream");
        std::fs::create_dir_all(app.join(".claude")).expect("dir");
        commit(&app, ".claude/settings.json", "{}");
        std::fs::create_dir_all(store.join(".claude/skills")).expect("store");
        std::fs::write(store.join("AGENTS.md"), "mine").expect("store");
        assert_eq!(
            link(std::slice::from_ref(&app), &store, "p"),
            Ok(vec!["AGENTS.md".into()])
        );
        assert_eq!(
            std::fs::read_to_string(app.join("AGENTS.md")).expect("kept"),
            "upstream"
        );
        assert!(app.join(".claude/skills").is_dir());
        assert_eq!(is_clean(&app), Ok(true));
    }

    #[test]
    fn files_move_out_and_back() {
        let scratch = Scratch::new("adopt");
        let app = scratch.repository("app");
        let store = scratch.0.join("store");
        commit(&app, "AGENTS.md", "rules");
        symlink("AGENTS.md", app.join("CLAUDE.md")).expect("link");
        assert_eq!(found(&app, &store), ["AGENTS.md", "CLAUDE.md"]);
        assert_eq!(adopt(&app, &store), Ok(vec!["AGENTS.md".into()]));
        link(std::slice::from_ref(&app), &store, "p").expect("link");
        assert_eq!(
            std::fs::read_to_string(app.join("CLAUDE.md")).expect("served"),
            "rules"
        );
        assert_eq!(
            git(&app, &["status", "--porcelain"]).expect("status"),
            "D  AGENTS.md"
        );
        restore(&app, &store, "p").expect("restore");
        assert!(!app.join("AGENTS.md").is_symlink());
        assert_eq!(names(&store), [""; 0]);
        let exclude = std::fs::read_to_string(app.join(".git/info/exclude")).unwrap_or_default();
        assert!(!exclude.contains("tess-code"));
    }

    #[test]
    fn projects_have_their_own_lines_in_exclude() {
        let one = excluding("*.log\n", "a", &["AGENTS.md".into()]);
        let two = excluding(&one, "b", &["x y".into()]);
        assert!(two.contains("/x\\ y\n"));
        assert_eq!(excluding(&two, "b", &[]), one);
        assert_eq!(excluding(&one, "a", &[]), "*.log\n");
    }

    #[test]
    fn copies_have_every_file_under_all_its_names() {
        let scratch = Scratch::new("copies");
        let store = scratch.0.join("store");
        std::fs::create_dir_all(store.join(".agents/skills")).expect("store");
        std::fs::write(store.join("AGENTS.md"), "rules").expect("write");
        std::fs::write(store.join(".agents/skills/x"), "skill").expect("write");
        symlink("..", store.join(".agents/skills/round")).expect("link");
        let mut paths: Vec<String> = copies(&store, "app")
            .expect("copies")
            .into_iter()
            .map(|file| file.path)
            .collect();
        paths.sort();
        let names = [
            ".agents/skills/x",
            ".claude/skills/x",
            "AGENTS.md",
            "CLAUDE.md",
            "GEMINI.md",
        ];
        assert_eq!(paths, names);
    }
}
