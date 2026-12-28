//! The git commands behind worktrees and merges. What the Changes view does is in `work.rs`.

use g1::uic::tr;
use g1::uic::trn;
use std::path::Path;

pub(crate) use tess_code_executor::git::{command, git, output};

/// Whether `dir` is the top folder of a repository. A folder further down is an error, because a
/// worktree is always of the whole repository.
pub(crate) fn is_repository(dir: &Path) -> Result<bool, String> {
    let Ok(top) = git(dir, &["rev-parse", "--show-toplevel"]) else {
        return Ok(false);
    };
    if Path::new(&top).canonicalize().ok() == dir.canonicalize().ok() {
        Ok(true)
    } else {
        Err(tr!(
            "{folder} is inside the repository {top}. Add that folder.",
            folder = dir.display(),
            top = top
        ))
    }
}

pub(crate) fn branch(dir: &Path) -> String {
    git(dir, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default()
}

pub(crate) fn has_branch(dir: &Path, branch: &str) -> bool {
    let name = format!("refs/heads/{branch}");
    git(dir, &["show-ref", "--verify", "--quiet", &name]).is_ok()
}

pub(crate) fn is_clean(dir: &Path) -> Result<bool, String> {
    Ok(git(dir, &["status", "--porcelain"])?.is_empty())
}

/// How many commits `branch` has that the checkout in `dir` doesn't.
pub(crate) fn unmerged(dir: &Path, branch: &str) -> Result<usize, String> {
    git(
        dir,
        &["rev-list", "--count", &format!("HEAD..refs/heads/{branch}")],
    )?
    .parse()
    .map_err(|_| "git counted no commits".to_owned())
}

pub(crate) fn add_worktree(dir: &Path, branch: &str, to: &Path) -> Result<(), String> {
    git(
        dir,
        &[
            "worktree",
            "add",
            "-b",
            branch,
            &to.to_string_lossy(),
            "HEAD",
        ],
    )
    .map(drop)
}

/// The work that would be lost with the worktree `at` and its branch, or an error if that isn't known.
pub(crate) fn unmerged_work(dir: &Path, branch: &str, at: &Path) -> Result<Option<String>, String> {
    let count = |commits: usize, of: &str| {
        Some(trn!(
            commits as u64,
            "Not merged: {n} commit of {of}",
            "Not merged: {n} commits of {of}",
            of = of
        ))
    };
    if at.exists() {
        if !is_clean(at)? {
            return Ok(Some(tr!(
                "Not committed: changes in {folder}",
                folder = at.display()
            )));
        }
        let head = git(at, &["rev-parse", "HEAD"])?;
        let loose = [
            "rev-list",
            "--count",
            &head,
            "--not",
            "--branches",
            "--remotes",
            "--tags",
        ];
        // Its own HEAD doesn't count, so this asks the other checkout.
        let loose = git(dir, &loose)?.parse().unwrap_or(1);
        if loose > 0 {
            return Ok(count(loose, &tr!("no branch")));
        }
    }
    if has_branch(dir, branch) {
        let commits = unmerged(dir, branch)?;
        if commits > 0 {
            return Ok(count(commits, branch));
        }
    }
    Ok(None)
}

/// Removes the worktree `at` and its branch if nothing in them would be lost. Otherwise says why it
/// leaves them.
pub(crate) fn remove_worktree(dir: &Path, branch: &str, at: &Path) -> Result<(), String> {
    if let Some(work) = unmerged_work(dir, branch, at)? {
        return Err(work);
    }
    if at.exists() {
        git(dir, &["worktree", "remove", &at.to_string_lossy()])?;
    }
    if has_branch(dir, branch) {
        // `-d` compares with the upstream branch where there is one, not with the checkout.
        git(dir, &["branch", "-D", branch])?;
    }
    Ok(())
}

/// Merges `branch` into the checkout in `dir`. A conflict stays in the checkout to be resolved.
pub(crate) fn merge(dir: &Path, branch: &str) -> Result<String, String> {
    match git(dir, &["merge", "--no-edit", branch]) {
        Ok(_) => git(dir, &["log", "-1", "--format=%h %s"]),
        Err(error) => {
            let conflicts = git(dir, &["diff", "--name-only", "--diff-filter=U"])?;
            Err(if conflicts.is_empty() {
                error
            } else {
                format!(
                    "The merge of {branch} in {} has conflicts. Resolve and commit them, or run \
                     `git merge --abort`:\n{conflicts}",
                    dir.display()
                )
            })
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A folder of its own for a test, removed at the end.
    pub(crate) struct Scratch(pub PathBuf);

    impl Scratch {
        pub(crate) fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("tess-code-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("scratch");
            Scratch(dir.canonicalize().expect("scratch path"))
        }

        pub(crate) fn repository(&self, name: &str) -> PathBuf {
            let dir = self.0.join(name);
            std::fs::create_dir_all(&dir).expect("repository");
            for args in [
                &["init", "-q", "-b", "main"][..],
                &["config", "user.name", "Alex"],
                &["config", "user.email", "alex@example.org"],
                &["config", "commit.gpgsign", "false"],
            ] {
                git(&dir, args).expect("git");
            }
            commit(&dir, "readme", "hello");
            dir
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            drop(std::fs::remove_dir_all(&self.0));
        }
    }

    pub(crate) fn commit(dir: &Path, file: &str, text: &str) {
        std::fs::write(dir.join(file), text).expect("write");
        git(dir, &["add", "--", file]).expect("add");
        git(dir, &["commit", "-qm", file]).expect("commit");
    }

    #[test]
    fn work_is_only_removed_once_it_is_merged() {
        let scratch = Scratch::new("git");
        let main = scratch.repository("app");
        let tree = scratch.0.join("trees/one/app");
        add_worktree(&main, "code/one", &tree).expect("worktree");
        std::fs::write(tree.join("draft"), "x").expect("write");
        assert!(remove_worktree(&main, "code/one", &tree).is_err());
        commit(&tree, "draft", "x");
        assert!(remove_worktree(&main, "code/one", &tree).is_err());
        assert!(tree.exists() && has_branch(&main, "code/one"));
        merge(&main, "code/one").expect("merge");
        assert!(main.join("draft").exists());
        remove_worktree(&main, "code/one", &tree).expect("remove");
        assert!(!tree.exists() && !has_branch(&main, "code/one"));
    }

    #[test]
    fn a_conflict_names_the_files() {
        let scratch = Scratch::new("conflict");
        let main = scratch.repository("app");
        let tree = scratch.0.join("tree");
        add_worktree(&main, "code/one", &tree).expect("worktree");
        commit(&main, "readme", "mine");
        commit(&tree, "readme", "theirs");
        let error = merge(&main, "code/one").expect_err("conflict");
        assert!(
            error.contains("conflicts") && error.ends_with("readme"),
            "{error}"
        );
    }

    #[test]
    fn only_the_top_of_a_repository_is_one() {
        let scratch = Scratch::new("top");
        let main = scratch.repository("app");
        std::fs::create_dir(main.join("src")).expect("dir");
        assert_eq!(is_repository(&main), Ok(true));
        assert!(is_repository(&main.join("src")).is_err());
        assert_eq!(is_repository(&scratch.0), Ok(false));
    }
}
