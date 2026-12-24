//! The git commands behind worktrees and merges. What the Changes view does is in `work.rs`.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

/// How git runs everywhere here. It never asks in a terminal, and reading the state of a checkout
/// takes no lock, which would make the commands of the agent in it fail.
pub(crate) fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .arg("--literal-pathspecs")
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_EDITOR", "true")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// What the command writes, or its error.
pub(crate) fn output(mut command: Command, input: &[u8]) -> Result<Vec<u8>, String> {
    if !input.is_empty() {
        command.stdin(Stdio::piped());
    }
    let mut child = command.spawn().map_err(|e| format!("can't run git: {e}"))?;
    let output: Output = std::thread::scope(|scope| {
        if let Some(mut stdin) = child.stdin.take() {
            scope.spawn(move || drop(stdin.write_all(input)));
        }
        child.wait_with_output()
    })
    .map_err(|e| format!("can't run git: {e}"))?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let said = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    Err(match (error.is_empty(), said.is_empty()) {
        (false, _) => error,
        (true, false) => said,
        (true, true) => format!("git ended with an error ({})", output.status),
    })
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let written = output(command(dir, args), &[])?;
    Ok(String::from_utf8_lossy(&written).trim_end().to_owned())
}

/// Whether `dir` is the top folder of a repository. A folder further down is an error, because a
/// worktree is always of the whole repository.
pub(crate) fn is_repository(dir: &Path) -> Result<bool, String> {
    let Ok(top) = git(dir, &["rev-parse", "--show-toplevel"]) else {
        return Ok(false);
    };
    if Path::new(&top).canonicalize().ok() == dir.canonicalize().ok() {
        Ok(true)
    } else {
        Err(format!(
            "{} is inside the repository {top}. Add that folder.",
            dir.display()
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

/// Removes the worktree `at` and its branch if nothing in them would be lost. Otherwise says why it
/// leaves them.
pub(crate) fn remove_worktree(dir: &Path, branch: &str, at: &Path) -> Result<(), String> {
    if at.exists() {
        if !is_clean(at)? {
            return Err(format!(
                "{} has changes that aren't committed",
                at.display()
            ));
        }
        let commits = unmerged(dir, branch)?;
        if commits > 0 {
            return Err(format!("{commits} commits of {branch} aren't merged"));
        }
        git(dir, &["worktree", "remove", &at.to_string_lossy()])?;
    }
    if has_branch(dir, branch) && unmerged(dir, branch)? == 0 {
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
