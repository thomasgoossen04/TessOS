//! The owner's copy of the shipped source: a git repository whose `upstream` branch holds each
//! shipped release as a commit and whose `local` branch holds the owner's edits on top of it.

use std::path::PathBuf;
use std::process::Command;

/// Paths that building leaves in the copy, which are no edits of the owner's.
const EXCLUDE: &str = "/target\n/pkg/*/src\n/pkg/*/pkg\nPKGBUILD.fork\n*.pkg.tar.zst\n";

/// Where the edits of before the last `reset` stay.
const BACKUP: &str = "refs/tess/before-reset";

pub(crate) struct Source {
    /// The source as the installed `tess-source` package holds it.
    pub(crate) shipped: PathBuf,
    /// The owner's repository.
    pub(crate) dir: PathBuf,
}

/// How a rebase ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Rebase {
    Done,
    /// It stopped at these files, which both sides changed.
    Conflict(Vec<String>),
}

impl Source {
    /// Brings the shipped release into the repository, making it first if there is none, and
    /// replays the owner's edits on it.
    pub(crate) fn sync(&self) -> Result<Rebase, String> {
        if self.rebasing() {
            return Err(
                "an update is stopped at a conflict: resolve it and run `tess continue`, or run \
                 `tess keep`"
                    .into(),
            );
        }
        if !self.shipped.is_dir() {
            return Err(format!(
                "there is no shipped source in {}: install tess-source",
                self.shipped.display()
            ));
        }
        if self.git(&["rev-parse", "--verify", "-q", "local"]).is_err() {
            self.create()?;
        }
        self.commit_edits()?;
        self.import()?;
        match self.git(&["rebase", "upstream", "local"]) {
            Ok(_) => Ok(Rebase::Done),
            Err(e) if self.rebasing() => self.stopped(e),
            Err(e) => Err(e),
        }
    }

    /// Goes on with a rebase whose conflicts are resolved in the files.
    pub(crate) fn resume(&self) -> Result<Rebase, String> {
        if !self.rebasing() {
            return Err("no update is stopped at a conflict".into());
        }
        let marked = self.marked()?;
        if !marked.is_empty() {
            return Ok(Rebase::Conflict(marked));
        }
        self.git(&["add", "-A"])?;
        match self.git(&["rebase", "--continue"]) {
            Ok(_) => Ok(Rebase::Done),
            Err(e) if self.rebasing() => self.stopped(e),
            Err(e) => Err(e),
        }
    }

    /// Gives up a stopped rebase: the source is as it was before the update.
    pub(crate) fn abort(&self) -> Result<(), String> {
        if self.rebasing() {
            self.git(&["rebase", "--abort"])?;
        }
        Ok(())
    }

    pub(crate) fn rebasing(&self) -> bool {
        let git = self.dir.join(".git");
        git.join("rebase-merge").exists() || git.join("rebase-apply").exists()
    }

    /// Returns `paths` to the shipped release, or everything when `all` is set. The edits it drops
    /// stay reachable as `refs/tess/before-reset`.
    pub(crate) fn reset(&self, paths: &[String], all: bool) -> Result<(), String> {
        if self.git(&["rev-parse", "--verify", "-q", "local"]).is_err() {
            return Ok(());
        }
        self.abort()?;
        self.commit_edits()?;
        self.git(&["update-ref", BACKUP, "local"])?;
        if all {
            self.git(&["reset", "-q", "--hard", "upstream"])?;
            return Ok(());
        }
        // One commit of what is kept, so that no later rebase replays an edit that was dropped.
        let base = self.git(&["merge-base", "local", "upstream"])?;
        self.git(&["reset", "-q", "--soft", &base])?;
        for path in paths {
            self.git(&["rm", "-r", "-q", "-f", "--ignore-unmatch", "--", path])?;
            if self
                .git(&["cat-file", "-e", &format!("upstream:{path}")])
                .is_ok()
            {
                self.git(&["checkout", "-q", "upstream", "--", path])?;
            }
        }
        self.commit_staged()
    }

    fn create(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| format!("can't create {}: {e}", self.dir.display()))?;
        self.git(&["init", "-q", "-b", "upstream"])?;
        let exclude = self.dir.join(".git/info/exclude");
        std::fs::create_dir_all(self.dir.join(".git/info"))
            .and_then(|()| std::fs::write(&exclude, EXCLUDE))
            .map_err(|e| format!("can't write {}: {e}", exclude.display()))?;
        self.import()?;
        self.git(&["checkout", "-q", "-f", "-b", "local", "upstream"])?;
        Ok(())
    }

    /// Commits the shipped tree on `upstream` without touching the files of the owner's copy.
    fn import(&self) -> Result<(), String> {
        let index = self.dir.join(".git/tess-index");
        let _ = std::fs::remove_file(&index);
        let mut add = self.command(&["add", "-A", "-f", "."]);
        add.env("GIT_INDEX_FILE", &index)
            .env("GIT_WORK_TREE", &self.shipped)
            .current_dir(&self.shipped);
        output(add)?;
        let mut write = self.command(&["write-tree"]);
        write.env("GIT_INDEX_FILE", &index);
        let tree = output(write)?;
        let parent = self
            .git(&["rev-parse", "--verify", "-q", "refs/heads/upstream"])
            .ok();
        if let Some(parent) = &parent
            && self.git(&["rev-parse", &format!("{parent}^{{tree}}")])? == tree
        {
            return Ok(());
        }
        let release = std::fs::read_to_string(self.shipped.join(".tessos-release"))
            .unwrap_or_default()
            .replace('\n', " ");
        let message = format!("shipped {}", release.trim());
        let mut args = vec!["commit-tree", &tree, "-m", &message];
        if let Some(parent) = &parent {
            args.extend(["-p", parent]);
        }
        let commit = self.git(&args)?;
        self.git(&["update-ref", "refs/heads/upstream", &commit])?;
        Ok(())
    }

    fn commit_edits(&self) -> Result<(), String> {
        self.git(&["add", "-A"])?;
        self.commit_staged()
    }

    fn commit_staged(&self) -> Result<(), String> {
        if self.git(&["diff", "--cached", "--quiet"]).is_err() {
            self.git(&["commit", "-q", "-m", "local changes"])?;
        }
        Ok(())
    }

    /// The conflict a rebase stopped at, or `error` if it stopped for another reason.
    fn stopped(&self, error: String) -> Result<Rebase, String> {
        let files = self.git(&["diff", "--name-only", "--diff-filter=U"])?;
        if files.is_empty() {
            return Err(error);
        }
        Ok(Rebase::Conflict(files.lines().map(String::from).collect()))
    }

    /// The unmerged files that still hold conflict markers.
    fn marked(&self) -> Result<Vec<String>, String> {
        let files = self.git(&["diff", "--name-only", "--diff-filter=U"])?;
        let marked = |file: &&str| {
            std::fs::read(self.dir.join(file)).is_ok_and(|text| {
                text.split(|b| *b == b'\n')
                    .any(|line| line.starts_with(b"<<<<<<< ") || line.starts_with(b">>>>>>> "))
            })
        };
        Ok(files.lines().filter(marked).map(String::from).collect())
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut git = Command::new("git");
        for setting in [
            "user.name=TessOS",
            "user.email=tess@localhost",
            "commit.gpgsign=false",
            "core.hooksPath=/dev/null",
            "core.editor=true",
        ] {
            git.args(["-c", setting]);
        }
        git.args(args)
            .current_dir(&self.dir)
            .env("GIT_DIR", self.dir.join(".git"))
            .env("GIT_WORK_TREE", &self.dir)
            .env("GIT_EDITOR", "true");
        git
    }

    fn git(&self, args: &[&str]) -> Result<String, String> {
        output(self.command(args))
    }
}

/// Runs a command and returns what it printed.
fn output(mut command: Command) -> Result<String, String> {
    let out = command
        .output()
        .map_err(|e| format!("can't run git: {e}"))?;
    if !out.status.success() {
        let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
        return Err(format!(
            "`git {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    struct Temp(PathBuf);

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn write(root: &Path, file: &str, text: &str) {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        std::fs::write(path, text).expect("write");
    }

    fn read(root: &Path, file: &str) -> String {
        std::fs::read_to_string(root.join(file)).expect("read")
    }

    fn source(name: &str) -> (Temp, Source) {
        let dir = std::env::temp_dir().join(format!("tess-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let source = Source {
            shipped: dir.join("shipped"),
            dir: dir.join("owner"),
        };
        write(&source.shipped, "crates/a/main.rs", "one\ntwo\nthree\n");
        write(&source.shipped, "crates/b/main.rs", "b\n");
        write(&source.shipped, ".gitignore", "/target\n");
        (Temp(dir), source)
    }

    #[test]
    fn an_update_keeps_the_owners_edit() {
        let (_temp, source) = source("keeps");
        assert_eq!(source.sync(), Ok(Rebase::Done));
        write(&source.dir, "crates/a/main.rs", "mine\ntwo\nthree\n");
        write(&source.shipped, "crates/a/main.rs", "one\ntwo\ntheirs\n");
        write(&source.shipped, "crates/c/new.rs", "c\n");
        assert_eq!(source.sync(), Ok(Rebase::Done));
        assert_eq!(read(&source.dir, "crates/a/main.rs"), "mine\ntwo\ntheirs\n");
        assert_eq!(read(&source.dir, "crates/c/new.rs"), "c\n");
    }

    #[test]
    fn a_file_the_release_drops_is_gone() {
        let (_temp, source) = source("drops");
        source.sync().expect("sync");
        std::fs::remove_file(source.shipped.join("crates/b/main.rs")).expect("remove");
        assert_eq!(source.sync(), Ok(Rebase::Done));
        assert!(!source.dir.join("crates/b/main.rs").exists());
    }

    #[test]
    fn a_conflict_waits_until_the_markers_are_gone() {
        let (_temp, source) = source("conflict");
        source.sync().expect("sync");
        write(&source.dir, "crates/a/main.rs", "mine\n");
        write(&source.shipped, "crates/a/main.rs", "theirs\n");
        let conflict = Ok(Rebase::Conflict(vec!["crates/a/main.rs".into()]));
        assert_eq!(source.sync(), conflict);
        assert!(source.sync().is_err());
        assert_eq!(source.resume(), conflict);
        write(&source.dir, "crates/a/main.rs", "both\n");
        assert_eq!(source.resume(), Ok(Rebase::Done));
        assert_eq!(read(&source.dir, "crates/a/main.rs"), "both\n");
        assert_eq!(source.sync(), Ok(Rebase::Done));
    }

    #[test]
    fn a_conflict_can_be_settled_for_the_release() {
        let (_temp, source) = source("theirs");
        source.sync().expect("sync");
        write(&source.dir, "crates/a/main.rs", "mine\n");
        write(&source.shipped, "crates/a/main.rs", "theirs\n");
        assert!(matches!(source.sync(), Ok(Rebase::Conflict(_))));
        write(&source.dir, "crates/a/main.rs", "theirs\n");
        assert_eq!(source.resume(), Ok(Rebase::Done));
        assert_eq!(source.sync(), Ok(Rebase::Done));
    }

    #[test]
    fn giving_up_keeps_the_old_fork() {
        let (_temp, source) = source("abort");
        source.sync().expect("sync");
        write(&source.dir, "crates/a/main.rs", "mine\n");
        write(&source.shipped, "crates/a/main.rs", "theirs\n");
        assert!(matches!(source.sync(), Ok(Rebase::Conflict(_))));
        source.abort().expect("abort");
        assert_eq!(read(&source.dir, "crates/a/main.rs"), "mine\n");
    }

    #[test]
    fn a_reset_drops_one_apps_edits_for_good() {
        let (_temp, source) = source("reset");
        source.sync().expect("sync");
        write(&source.dir, "crates/a/main.rs", "mine\n");
        write(&source.dir, "crates/a/extra.rs", "extra\n");
        write(&source.dir, "crates/b/main.rs", "my b\n");
        write(&source.shipped, "crates/a/main.rs", "theirs\n");
        assert!(matches!(source.sync(), Ok(Rebase::Conflict(_))));
        source.reset(&["crates/a".into()], false).expect("reset");
        assert_eq!(source.sync(), Ok(Rebase::Done));
        assert_eq!(read(&source.dir, "crates/a/main.rs"), "theirs\n");
        assert!(!source.dir.join("crates/a/extra.rs").exists());
        assert_eq!(read(&source.dir, "crates/b/main.rs"), "my b\n");
    }

    #[test]
    fn resetting_the_last_fork_returns_everything() {
        let (_temp, source) = source("all");
        source.sync().expect("sync");
        write(&source.dir, "crates/b/main.rs", "my b\n");
        source.reset(&["crates/a".into()], true).expect("reset");
        assert_eq!(read(&source.dir, "crates/b/main.rs"), "b\n");
        assert_eq!(
            source.git(&["show", &format!("{BACKUP}:crates/b/main.rs")]),
            Ok("my b".into())
        );
    }
}
