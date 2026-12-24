//! Moving work between computers: a snapshot of a checkout as a commit, and packs with the objects
//! the other side doesn't have. Nothing here changes the checkout a snapshot is of.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use g1::ipc::Call;

use crate::git::{command, git, output};
use crate::protocol::{CHUNK, Tree};

/// Whether `text` is the id of a commit and nothing git could take for an option or a name.
pub fn is_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether `text` can be one part of a path everywhere.
pub fn is_name(text: &str) -> bool {
    !text.is_empty()
        && text.len() < 200
        && !text.starts_with(['.', '-'])
        && !text.ends_with(['.', ' '])
        && !text.contains(|c: char| c.is_control() || "/\\:*?\"<>|".contains(c))
}

/// A file beside the index of the checkout in `dir`, for one use.
fn beside_index(dir: &Path) -> Result<(PathBuf, PathBuf), String> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let index = dir.join(git(dir, &["rev-parse", "--git-path", "index"])?);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let own = format!("tess-code-snapshot-{}-{count}", std::process::id());
    let own = index.with_file_name(own);
    Ok((index, own))
}

/// The commit of the checkout in `dir` and, when there are changes or new files, a commit on top of
/// it that has them. The same content always gives the same id.
pub fn snapshot(dir: &Path) -> Result<(String, String), String> {
    let head = git(dir, &["rev-parse", "--verify", "HEAD"])
        .map_err(|_| "The repository has no commit yet. Make one first.".to_owned())?;
    let (index, own) = beside_index(dir)?;
    // The copy knows which files are unchanged, so only the others are read.
    drop(std::fs::copy(&index, &own));
    let with_own = |args: &[&str]| {
        let mut command = command(dir, args);
        command.env("GIT_INDEX_FILE", &own);
        output(command, &[]).map(|out| String::from_utf8_lossy(&out).trim().to_owned())
    };
    let tree = with_own(&["add", "-A"]).and_then(|_| with_own(&["write-tree"]));
    drop(std::fs::remove_file(&own));
    let tree = tree?;
    if tree == git(dir, &["rev-parse", "HEAD^{tree}"])? {
        return Ok((head.clone(), head));
    }
    let mut commit = command(
        dir,
        &[
            "commit-tree",
            "--no-gpg-sign",
            &tree,
            "-p",
            &head,
            "-m",
            "Uncommitted work",
        ],
    );
    for who in ["AUTHOR", "COMMITTER"] {
        commit
            .env(format!("GIT_{who}_NAME"), "tess-code")
            .env(format!("GIT_{who}_EMAIL"), "tess-code@localhost")
            .env(format!("GIT_{who}_DATE"), "2000-01-01T00:00:00Z");
    }
    let id = String::from_utf8_lossy(&output(commit, &[])?)
        .trim()
        .to_owned();
    Ok((head, id))
}

/// Which of `commits` the repository in `dir` has.
pub fn known(dir: &Path, commits: &[String]) -> Result<Vec<String>, String> {
    let ids: String = commits
        .iter()
        .filter(|id| is_id(id))
        .map(|id| format!("{id}^{{commit}}\n"))
        .collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let found = output(command(dir, &["cat-file", "--batch-check"]), ids.as_bytes())?;
    Ok(String::from_utf8_lossy(&found)
        .lines()
        .filter_map(|line| line.split_once(" commit "))
        .map(|(id, _)| id.to_owned())
        .collect())
}

/// The commits all branches and other names of a repository point to.
pub fn haves(dir: &Path) -> Result<Vec<String>, String> {
    let all = git(dir, &["for-each-ref", "--format=%(objectname)"])?;
    let mut all: Vec<String> = all.lines().map(str::to_owned).collect();
    all.sort();
    all.dedup();
    Ok(all)
}

fn start(mut command: Command) -> Result<std::process::Child, String> {
    command.spawn().map_err(|e| format!("can't run git: {e}"))
}

/// Sends a pack with `commits` and everything below them that isn't below `have`. Nothing is sent when
/// that is nothing. Leaves the call open for the answer.
pub fn send(dir: &Path, commits: &[String], have: &[String], call: &Call) -> Result<(), String> {
    let lost = |e: g1::ipc::Error| format!("The connection was lost: {e}");
    let have = known(dir, have)?;
    if commits.iter().all(|commit| have.contains(commit)) {
        return call.finish().map_err(lost);
    }
    let mut revisions = String::new();
    for commit in commits {
        revisions += &format!("{commit}\n");
    }
    for commit in &have {
        revisions += &format!("^{commit}\n");
    }
    let mut pack = command(
        dir,
        &[
            "pack-objects",
            "--revs",
            "--thin",
            "--stdout",
            "--delta-base-offset",
            "-q",
        ],
    );
    pack.stdin(Stdio::piped());
    let mut child = start(pack)?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(revisions.as_bytes())
            .map_err(|e| format!("can't write to git: {e}"))?;
    }
    let mut packed = child.stdout.take().ok_or("git has no output")?;
    let mut chunk = vec![0; CHUNK];
    let sent = loop {
        match packed.read(&mut chunk) {
            Ok(0) => break Ok(()),
            Ok(read) => {
                if let Err(e) = call.send(&chunk[..read].to_vec()) {
                    break Err(lost(e));
                }
            }
            Err(e) => break Err(format!("can't read from git: {e}")),
        }
    };
    if sent.is_err() {
        drop(child.kill());
    }
    drop(packed);
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    sent?;
    if !output.status.success() {
        return Err(crate::git::failure(&output));
    }
    call.finish().map_err(lost)
}

/// Takes the pack that [`send`] sends into the repository in `dir`. Its objects are checked.
pub fn receive(dir: &Path, call: &Call) -> Result<(), String> {
    let lost = |e: g1::ipc::Error| format!("The connection was lost: {e}");
    let Some(first) = call.recv::<Vec<u8>>().map_err(lost)? else {
        return Ok(());
    };
    let mut index = command(dir, &["index-pack", "--stdin", "--fix-thin", "--strict"]);
    index.stdin(Stdio::piped());
    let mut child = start(index)?;
    let mut stdin = child.stdin.take().ok_or("git has no input")?;
    let mut next = Some(first);
    let taken = loop {
        let Some(chunk) = next else { break Ok(()) };
        if stdin.write_all(&chunk).is_err() {
            break Ok(());
        }
        next = match call.recv() {
            Ok(next) => next,
            Err(e) => break Err(lost(e)),
        };
    };
    if taken.is_err() {
        drop(child.kill());
    }
    drop(stdin);
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    taken?;
    if output.status.success() {
        Ok(())
    } else {
        Err(crate::git::failure(&output))
    }
}

/// Points `name` at a commit that is in the repository.
pub fn set(dir: &Path, name: &str, commit: &str) -> Result<(), String> {
    let allowed = name.starts_with("refs/") && git(dir, &["check-ref-format", name]).is_ok();
    if !allowed || !is_id(commit) {
        return Err(format!("{name} at {commit} is no name of a commit"));
    }
    git(dir, &["update-ref", name, commit]).map(drop)
}

/// Where the copy of a checkout elsewhere was last, for `agent`.
fn mirrored(agent: &str) -> String {
    format!("refs/tess-code/mirror/{agent}")
}

/// Makes the checkout in `dir`, on `branch`, the same as `tree`: its commit, and what isn't committed
/// as changes. What was changed here since is overwritten.
pub fn mirror(dir: &Path, agent: &str, branch: &str, tree: &Tree) -> Result<(), String> {
    if !is_id(&tree.head) || !is_id(&tree.snapshot) {
        return Err("The other device sent something that is no commit.".into());
    }
    let last = mirrored(agent);
    let old = git(dir, &["rev-parse", "--verify", "--quiet", &last]);
    let old = old.or_else(|_| git(dir, &["rev-parse", "HEAD"]))?;
    // With the last snapshot in the index, git removes the files that are gone.
    git(dir, &["read-tree", &old])?;
    git(dir, &["read-tree", "-u", "--reset", &tree.snapshot])?;
    set(dir, &format!("refs/heads/{branch}"), &tree.head)?;
    git(dir, &["read-tree", &tree.head])?;
    set(dir, &last, &tree.snapshot)?;
    drop(command(dir, &["update-index", "--refresh", "-q"]).output());
    Ok(())
}

/// What the checkout in `dir` was last made the same as.
pub fn mirrored_tree(dir: &Path, agent: &str, folder: &str) -> Tree {
    let id = |name: &str| git(dir, &["rev-parse", "--verify", "--quiet", name]).unwrap_or_default();
    let snapshot = id(&mirrored(agent));
    Tree {
        folder: folder.into(),
        head: if snapshot.is_empty() {
            String::new()
        } else {
            id("HEAD")
        },
        snapshot,
    }
}

/// Forgets what [`mirror`] remembered.
pub fn forget_mirror(dir: &Path, agent: &str) {
    drop(git(dir, &["update-ref", "-d", &mirrored(agent)]));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use g1::ipc::{Conn, pair};

    /// A folder of its own for a test, removed at the end.
    pub(crate) struct Scratch(pub PathBuf);

    impl Scratch {
        pub(crate) fn new(name: &str) -> Scratch {
            let name = format!("tess-code-executor-{name}-{}", std::process::id());
            let dir = std::env::temp_dir().join(name);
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
            std::fs::write(dir.join("readme"), "hello\n").expect("write");
            std::fs::write(dir.join(".gitignore"), "target\n").expect("write");
            commit(&dir);
            dir
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            drop(std::fs::remove_dir_all(&self.0));
        }
    }

    pub(crate) fn commit(dir: &Path) {
        git(dir, &["add", "-A"]).expect("add");
        git(dir, &["commit", "-qm", "work"]).expect("commit");
    }

    pub(crate) fn connected() -> (Conn, Conn) {
        let (a, b) = pair().expect("pair");
        (Conn::from_fd(a).expect("a"), Conn::from_fd(b).expect("b"))
    }

    fn carry(from: &Path, to: &Path, commits: &[String]) {
        let (near, far) = connected();
        let have = haves(to).expect("haves");
        std::thread::scope(|scope| {
            scope.spawn(move || {
                let call = far.next_call().expect("call");
                receive(to, &call).expect("receive");
                call.finish().expect("finish");
            });
            let call = near.open();
            send(from, commits, &have, &call).expect("send");
            assert_eq!(call.recv::<()>().expect("taken"), None);
        });
    }

    #[test]
    fn a_snapshot_has_what_is_not_committed_and_leaves_the_checkout_alone() {
        let scratch = Scratch::new("snapshot");
        let app = scratch.repository("app");
        let (head, same) = snapshot(&app).expect("snapshot");
        assert_eq!(head, same);
        std::fs::write(app.join("readme"), "changed\n").expect("write");
        std::fs::write(app.join("new"), "new\n").expect("write");
        std::fs::create_dir(app.join("target")).expect("dir");
        std::fs::write(app.join("target/x"), "built").expect("write");
        let before = git(&app, &["status", "--porcelain"]).expect("status");
        let (_, first) = snapshot(&app).expect("snapshot");
        assert_eq!(snapshot(&app).expect("snapshot").1, first);
        assert_ne!(first, head);
        assert_eq!(
            git(&app, &["status", "--porcelain"]).expect("status"),
            before
        );
        let names = git(&app, &["ls-tree", "--name-only", &first]).expect("names");
        assert_eq!(names, ".gitignore\nnew\nreadme");
        let left = std::fs::read_dir(app.join(".git")).expect("git dir");
        assert!(
            left.flatten()
                .all(|f| !f.file_name().to_string_lossy().contains("snapshot"))
        );
    }

    #[test]
    fn a_mirror_follows_commits_changes_and_removals() {
        let scratch = Scratch::new("mirror");
        let there = scratch.repository("there");
        let here = scratch.0.join("here");
        let (from, to) = (there.to_string_lossy(), here.to_string_lossy());
        git(&scratch.0, &["clone", "-q", &from, &to]).expect("clone");
        let follow = || {
            let (head, snapshot) = snapshot(&there).expect("snapshot");
            carry(&there, &here, &[head.clone(), snapshot.clone()]);
            let tree = Tree {
                folder: "app".into(),
                head,
                snapshot,
            };
            mirror(&here, "two", "main", &tree).expect("mirror");
            assert_eq!(mirrored_tree(&here, "two", "app"), tree);
            let status = |dir| git(dir, &["status", "--porcelain"]).expect("status");
            assert_eq!(status(&here), status(&there));
            assert_eq!(
                git(&here, &["rev-parse", "HEAD"]),
                git(&there, &["rev-parse", "HEAD"])
            );
        };
        follow();
        std::fs::write(there.join("draft"), "1\n").expect("write");
        std::fs::write(there.join("readme"), "more\n").expect("write");
        follow();
        assert!(here.join("draft").exists());
        std::fs::remove_file(there.join("draft")).expect("remove");
        std::fs::write(there.join("other"), "2\n").expect("write");
        follow();
        assert!(!here.join("draft").exists());
        commit(&there);
        std::fs::remove_file(there.join("readme")).expect("remove");
        follow();
        assert!(here.join("other").exists() && !here.join("readme").exists());
    }

    #[test]
    fn names_and_ids_from_elsewhere_are_checked() {
        assert!(is_name("claude-2") && is_name("naïve app"));
        for bad in ["", "..", ".git", "a/b", "a\\b", "-x", "c:", "a\n", "x."] {
            assert!(!is_name(bad), "{bad:?}");
        }
        assert!(is_id(&"a1".repeat(20)) && !is_id("HEAD") && !is_id(&"g".repeat(40)));
        let scratch = Scratch::new("names");
        let app = scratch.repository("app");
        let head = git(&app, &["rev-parse", "HEAD"]).expect("head");
        assert!(set(&app, "HEAD", &head).is_err());
        assert!(set(&app, "refs/heads/../x", &head).is_err());
        assert!(set(&app, "refs/heads/x", "--help").is_err());
        set(&app, "refs/heads/x", &head).expect("set");
    }
}
