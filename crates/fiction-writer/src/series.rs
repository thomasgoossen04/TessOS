//! A series owns one repository. Only the director's accepted page enters history.

use crate::{links, numbers};
use g1::fs::{FileLock, write_atomic};
use g1::llm::{DeJson, SerJson};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

pub(crate) type Library = BTreeMap<String, String>;
pub(crate) const MODES: [&str; 4] = ["Chapter", "World", "Character", "Plan"];

fn name(value: &str) -> io::Result<&str> {
    if value.is_empty()
        || value.starts_with(['.', '-'])
        || value.trim() != value
        || value.len() > 200
        || value.chars().any(|c| c.is_control() || "/\\".contains(c))
    {
        return Err(io::Error::other(
            "Use a title without slashes, leading dots, dashes or surrounding spaces.",
        ));
    }
    Ok(value)
}

pub(crate) fn page(mode: usize, book: &str, title: &str) -> io::Result<String> {
    let title = name(title)?;
    name(&format!("{title}.md"))?;
    let folder = match mode {
        0 => format!("Stories/{}/Chapters", name(book)?),
        1 => "World".into(),
        2 => "Characters".into(),
        _ if book.is_empty() => "Plans".into(),
        _ => format!("Stories/{}/Plans", name(book)?),
    };
    Ok(format!("{folder}/{title}.md"))
}

/// The mode, story (empty for pages of the whole series) and title of a page.
pub(crate) fn page_parts(key: &str) -> Option<(usize, &str, &str)> {
    let (folder, file) = key.rsplit_once('/')?;
    let title = file.strip_suffix(".md")?;
    let (mode, story) = match folder {
        "World" => (1, ""),
        "Characters" => (2, ""),
        "Plans" => (3, ""),
        _ => {
            let (story, kind) = folder.strip_prefix("Stories/")?.split_once('/')?;
            match kind {
                "Chapters" => (0, story),
                "Plans" => (3, story),
                _ => return None,
            }
        }
    };
    Some((mode, story, title))
}

/// What a page is, in words.
pub(crate) fn place(mode: usize, story: &str) -> String {
    match (mode, story) {
        (1, _) => "World, shared by every story".into(),
        (2, _) => "Character, shared by every story".into(),
        (3, "") => "Plan of the whole series".into(),
        (3, _) => format!("Plan of {story}"),
        _ => format!("Chapter of {story}"),
    }
}

pub(crate) fn valid_key(key: &str) -> bool {
    let parts = key.split('/').collect::<Vec<_>>();
    matches!(
        parts.as_slice(),
        ["World" | "Characters" | "Plans", _] | ["Stories", _, "Plans" | "Chapters", _]
    ) && key.ends_with(".md")
        && parts.iter().all(|part| name(part).is_ok())
}

pub(crate) fn directory(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && path.symlink_metadata()?.is_dir() => {
            Ok(())
        }
        result => result,
    }
}

fn git(root: &Path, args: &[&str]) -> io::Result<String> {
    let mut command = Command::new("git");
    command
        .current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "--literal-pathspecs",
            "-c",
            "user.name=Fiction Writer",
            "-c",
            "user.email=writer@localhost",
        ])
        .args(args);
    let output = g1::proc::capture(
        command,
        g1::proc::Options {
            timeout: Some(Duration::from_secs(60)),
            ..Default::default()
        },
    )
    .map_err(io::Error::other)?;
    if !output.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().into())
}

use crate::Draft;
pub(crate) struct Series {
    pub drafts: BTreeMap<String, Draft>,
    pub root: PathBuf,
    pub pages: Library,
    _lock: FileLock,
}

impl Series {
    pub(crate) fn open(home: &Path, series: &str) -> io::Result<Self> {
        let root = home.join(name(series)?);
        directory(home)?;
        let marker = root.join(".git/fiction-writer");
        match fs::create_dir(&root) {
            Ok(()) => {
                git(&root, &["init", "-b", "main"])?;
                fs::write(&marker, "1")?;
            }
            Err(e)
                if e.kind() == io::ErrorKind::AlreadyExists
                    && root.symlink_metadata()?.is_dir()
                    && root.join(".git").symlink_metadata()?.is_dir()
                    && marker.is_file() => {}
            Err(e) => return Err(e),
        }
        let lock = FileLock::try_exclusive(root.join(".git/writer.lock"))
            .map_err(io::Error::other)?
            .ok_or_else(|| io::Error::other("This series is already open."))?;
        let mut pages = Library::new();
        for dir in ["World", "Characters", "Plans", "Stories"] {
            directory(&root.join(dir))?;
            collect(&root, dir, &mut pages)?;
        }
        let drafts = match fs::read_to_string(root.join(".git/drafts.json")) {
            Ok(data) => BTreeMap::<String, Draft>::deserialize_json(&data)
                .map_err(|e| io::Error::other(e.to_string()))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e),
        };
        for key in drafts.keys() {
            if !valid_key(key) {
                return Err(io::Error::other("Invalid recovery page."));
            }
        }
        Ok(Self {
            drafts,
            root,
            pages,
            _lock: lock,
        })
    }

    pub(crate) fn remember(&mut self, key: &str, draft: Option<Draft>) -> io::Result<()> {
        if key.is_empty() || self.drafts.get(key) == draft.as_ref() {
            return Ok(());
        }
        let mut next = self.drafts.clone();
        if let Some(value) = draft {
            next.insert(key.into(), value);
        } else {
            next.remove(key);
        }
        self.keep_drafts(next)
    }

    fn keep_drafts(&mut self, next: BTreeMap<String, Draft>) -> io::Result<()> {
        write_atomic(
            self.root.join(".git/drafts.json"),
            next.serialize_json().as_bytes(),
        )
        .map_err(io::Error::other)?;
        self.drafts = next;
        Ok(())
    }

    pub(crate) fn save(&mut self, key: &str, text: &str) -> io::Result<()> {
        if !valid_key(key) {
            return Err(io::Error::other("Invalid page path."));
        }
        if text.trim().is_empty() {
            return Err(io::Error::other("The draft is empty."));
        }
        let mut path = self.root.clone();
        let mut parts = key.split('/').peekable();
        while let Some(part) = parts.next() {
            path.push(name(part)?);
            if parts.peek().is_some() {
                directory(&path)?;
            }
        }
        let existing = match path.symlink_metadata() {
            Ok(meta) if meta.is_file() => Some(fs::read_to_string(&path)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            _ => return Err(io::Error::other("Cannot replace this file.")),
        };
        if existing.as_ref() != self.pages.get(key) {
            return Err(io::Error::other(
                "File changed outside the app. Reopen the series before saving.",
            ));
        }
        write_atomic(&path, text.as_bytes()).map_err(io::Error::other)?;
        self.pages.insert(key.into(), text.into());
        self.git_on(&["add"], &[key])?;
        self.commit(&format!("Revise {key}"), &[key])?;
        self.remember(key, None)
    }

    fn git_on(&self, args: &[&str], keys: &[&str]) -> io::Result<String> {
        git(&self.root, &[args, &["--"], keys].concat())
    }

    /// Commits the staged changes of these pages, if there are any.
    fn commit(&self, message: &str, keys: &[&str]) -> io::Result<()> {
        if !self
            .git_on(&["diff", "--cached", "--name-only"], keys)?
            .is_empty()
        {
            self.git_on(&["commit", "--only", "-m", message], keys)?;
        }
        Ok(())
    }

    pub(crate) fn has(&self, key: &str) -> bool {
        self.pages.contains_key(key) || self.drafts.contains_key(key)
    }

    /// The saved and unsaved pages, in the order they are read in.
    pub(crate) fn keys(&self) -> Vec<&String> {
        let mut keys = self
            .pages
            .keys()
            .chain(
                self.drafts
                    .keys()
                    .filter(|key| !self.pages.contains_key(*key)),
            )
            .collect::<Vec<_>>();
        keys.sort_by_cached_key(|key| numbers::order(key));
        keys
    }

    /// Whether every page to rename gets a name of its own that nothing has.
    fn check(&self, deletes: &[String], renames: &[(String, String)]) -> io::Result<()> {
        let mut from = BTreeSet::new();
        for key in deletes.iter().chain(renames.iter().map(|(old, _)| old)) {
            if !valid_key(key) || !from.insert(key) {
                return Err(io::Error::other(format!("Cannot change {key} like this.")));
            }
        }
        let mut to = BTreeSet::new();
        for (old, new) in renames {
            let folder = |key: &str| key.rsplit_once('/').map(|(folder, _)| folder.to_owned());
            if !valid_key(new) || folder(old) != folder(new) {
                return Err(io::Error::other(format!("Cannot rename {old} to {new}.")));
            }
            let free = !self.has(new) && self.root.join(new).symlink_metadata().is_err();
            if !to.insert(new) || !(free || deletes.contains(new)) {
                let title = page_parts(new).map_or(&**new, |(_, _, title)| title);
                return Err(io::Error::other(format!(
                    "There is already a page named “{title}” here."
                )));
            }
        }
        Ok(())
    }

    /// Puts what these files hold in the history, so that it can be found there after a change.
    fn record(&self, keys: &[&str]) -> io::Result<()> {
        for key in keys {
            let path = self.root.join(key);
            let same = path.symlink_metadata().is_ok_and(|m| m.is_file())
                && fs::read_to_string(&path).ok().as_ref() == self.pages.get(*key);
            if !same {
                return Err(io::Error::other(format!(
                    "{key} changed outside the app. Reopen the series first."
                )));
            }
        }
        if keys.is_empty() {
            return Ok(());
        }
        self.git_on(&["add"], keys)?;
        self.commit("Keep pages as they are", keys)
    }

    /// Deletes and renames pages with their unsaved text, and updates the references to renamed ones.
    /// The files change in one commit, or not at all.
    pub(crate) fn change(
        &mut self,
        deletes: &[String],
        renames: &[(String, String)],
    ) -> io::Result<()> {
        self.check(deletes, renames)?;
        let mut pages = self.pages.clone();
        let mut drafts = self.drafts.clone();
        for key in deletes {
            pages.remove(key);
            drafts.remove(key);
        }
        let mut moves = Vec::new();
        for (old, new) in renames {
            if let Some(text) = pages.remove(old) {
                pages.insert(new.clone(), text);
                moves.push((&**old, &**new));
            }
            if let Some(draft) = drafts.remove(old) {
                drafts.insert(new.clone(), draft);
            }
        }
        let mut edited = Vec::new();
        for (key, text) in &mut pages {
            if let Some(followed) = links::follow(text, key, renames) {
                *text = followed;
                edited.push(key.clone());
            }
        }
        for (key, draft) in &mut drafts {
            for text in [&mut draft.text, &mut draft.direction] {
                if let Some(followed) = links::follow(text, key, renames) {
                    *text = followed;
                }
            }
        }
        let gone = deletes
            .iter()
            .map(String::as_str)
            .filter(|key| self.pages.contains_key(*key))
            .collect::<Vec<_>>();
        let edits = edited
            .iter()
            .map(|key| (&**key, &*pages[key]))
            .collect::<Vec<_>>();
        self.change_files(&gone, &moves, &edits)?;
        self.pages = pages;
        self.keep_drafts(drafts)
    }

    fn change_files(
        &self,
        gone: &[&str],
        moves: &[(&str, &str)],
        edits: &[(&str, &str)],
    ) -> io::Result<()> {
        let made = moves.iter().map(|(_, new)| *new).collect::<Vec<_>>();
        let mut before = gone.to_vec();
        before.extend(moves.iter().map(|(old, _)| *old));
        before.extend(
            edits
                .iter()
                .map(|(key, _)| *key)
                .filter(|key| !made.contains(key)),
        );
        if before.is_empty() {
            return Ok(());
        }
        self.record(&before)?;
        let message = match (gone, moves) {
            ([key], []) => format!("Delete {key}"),
            ([], [(old, new)]) => format!("Rename {old} to {new}"),
            (_, []) => format!("Delete {} pages", gone.len()),
            ([], _) => format!("Rename {} pages", moves.len()),
            _ => format!("Rename {} and delete {} pages", moves.len(), gone.len()),
        };
        let run = || {
            if !gone.is_empty() {
                self.git_on(&["rm", "-q"], gone)?;
            }
            for (old, new) in moves {
                self.git_on(&["mv"], &[old, new])?;
            }
            for (key, text) in edits {
                write_atomic(self.root.join(key), text.as_bytes()).map_err(io::Error::other)?;
                self.git_on(&["add"], &[key])?;
            }
            let mut all = [&*before, &*made].concat();
            all.sort_unstable();
            all.dedup();
            self.commit(&message, &all)
        };
        run().map_err(|e| match self.put_back(&before, &made) {
            Ok(()) => e,
            Err(back) => io::Error::other(format!(
                "{e}. Some files could not be put back: {back}. They are in the series history."
            )),
        })
    }

    /// Undoes a change of files that stopped halfway. The history has what was in `before`.
    fn put_back(&self, before: &[&str], made: &[&str]) -> io::Result<()> {
        for key in made.iter().filter(|key| !before.contains(key)) {
            self.git_on(&["rm", "-q", "--cached", "--ignore-unmatch"], &[key])?;
            match fs::remove_file(self.root.join(key)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        self.git_on(
            &["restore", "--source=HEAD", "--staged", "--worktree"],
            before,
        )?;
        Ok(())
    }
}

/// Moves a series and the folder of its chat away with `put`, the series first.
pub(crate) fn delete(
    home: &Path,
    store: &Path,
    series: &str,
    put: impl Fn(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let root = home.join(name(series)?);
    if !root.symlink_metadata()?.is_dir() || !root.join(".git/fiction-writer").is_file() {
        return Err(io::Error::other("This folder is not a series."));
    }
    let _lock = FileLock::try_exclusive(root.join(".git/writer.lock"))
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other("This series is open in another window."))?;
    put(&root)?;
    let chat = store.join(series);
    if chat.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        put(&chat).map_err(|e| {
            io::Error::other(format!(
                "The series is in the trash, but {} is not: {e}",
                chat.display()
            ))
        })?;
    }
    Ok(())
}

/// Moves a folder to the desktop's trash.
pub(crate) fn trash(path: &Path) -> io::Result<()> {
    let mut command = Command::new("gio");
    command.args(["trash", "--"]).arg(path);
    let output = g1::proc::capture(
        command,
        g1::proc::Options {
            timeout: Some(Duration::from_secs(30)),
            ..Default::default()
        },
    )
    .map_err(io::Error::other)?;
    if !output.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    Ok(())
}

pub(crate) fn connect(root: &Path, url: &str) -> io::Result<()> {
    if !["https://", "ssh://", "git@"]
        .iter()
        .any(|prefix| url.starts_with(prefix))
        || url.chars().any(char::is_whitespace)
    {
        return Err(io::Error::other("Use an HTTPS or SSH repository address."));
    }
    let set: &[&str] = if origin(root).is_some() {
        &["remote", "set-url", "origin", url]
    } else {
        &["remote", "add", "origin", url]
    };
    git(root, set)?;
    Ok(())
}

/// The address the series is backed up to.
pub(crate) fn origin(root: &Path) -> Option<String> {
    git(root, &["remote", "get-url", "origin"]).ok()
}

pub(crate) fn sync(root: &Path) -> io::Result<()> {
    git(root, &["push", "origin", "refs/heads/main:refs/heads/main"])?;
    Ok(())
}

fn collect(root: &Path, folder: &str, pages: &mut Library) -> io::Result<()> {
    for entry in fs::read_dir(root.join(folder))? {
        let entry = entry?;
        let Ok(file) = entry.file_name().into_string() else {
            continue;
        };
        if name(&file).is_err() {
            continue;
        }
        let key = format!("{folder}/{file}");
        let kind = entry.file_type()?;
        if kind.is_dir() && folder == "Stories" {
            for sub in ["Chapters", "Plans"] {
                let nested = format!("{key}/{sub}");
                if root
                    .join(&nested)
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_dir())
                {
                    collect(root, &nested, pages)?;
                }
            }
        } else if kind.is_file() && file.ends_with(".md") && folder != "Stories" {
            pages.insert(key, fs::read_to_string(entry.path())?);
        }
    }
    Ok(())
}
