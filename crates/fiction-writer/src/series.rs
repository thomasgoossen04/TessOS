//! A series owns one repository. Only the director's accepted page enters history.

use crate::{
    agents::Scratch,
    art,
    groups::{self, Groups},
    links, numbers,
};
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
/// The file that lists the pages of the prelude, one on each line.
const PRELUDE: &str = "Prelude.txt";
/// The file with the groups of the sidebar.
const GROUPS: &str = "Groups.txt";

pub(crate) fn name(value: &str) -> io::Result<&str> {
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
    Ok(git_raw(root, args, Duration::from_secs(60))?.trim().into())
}

/// Runs git and returns all it prints.
fn git_raw(root: &Path, args: &[&str], timeout: Duration) -> io::Result<String> {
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
            timeout: Some(timeout),
            ..Default::default()
        },
    )
    .map_err(io::Error::other)?;
    if !output.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Puts two changes of a text together, or returns nothing when they conflict.
pub(crate) fn merge(base: &str, ours: &str, theirs: &str) -> Option<String> {
    let dir = Scratch::new().ok()?;
    for (name, text) in [("base", base), ("ours", ours), ("theirs", theirs)] {
        fs::write(dir.0.join(name), text).ok()?;
    }
    let args = ["merge-file", "-p", "-q", "ours", "base", "theirs"];
    git_raw(&dir.0, &args, Duration::from_secs(60)).ok()
}

use crate::Draft;
pub(crate) struct Series {
    pub drafts: BTreeMap<String, Draft>,
    pub root: PathBuf,
    pub pages: Library,
    /// The paths of the pictures and 3D models.
    pub art: BTreeSet<String>,
    /// The pages that the writer gets before every brief, in the order they are read in.
    pub prelude: Vec<String>,
    pub groups: Groups,
    /// The text that `groups` comes from.
    pub grouping: String,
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
        let pages = read_pages(&root)?;
        let art = read_art(&root)?;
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
        let prelude = read_prelude(&root)?;
        let grouping = read_groups(&root)?;
        Ok(Self {
            drafts,
            root,
            pages,
            art,
            prelude,
            groups: Groups::read(&grouping).0,
            grouping,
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
        self.write(key, text)?;
        self.remember(key, None)
    }

    /// Saves a page that someone else wrote. Unsaved text of the owner stays, with the changes in it
    /// where both fit together. Returns whether they don't.
    pub(crate) fn accept(&mut self, key: &str, text: &str) -> io::Result<bool> {
        let old = self.pages.get(key).cloned().unwrap_or_default();
        let mut draft = self.drafts.get(key).cloned();
        self.write(key, text)?;
        let mut apart = false;
        if let Some(draft) = &mut draft {
            if draft.text == old {
                text.clone_into(&mut draft.text);
            } else if draft.text != text {
                match merge(&old, &draft.text, text) {
                    Some(both) => draft.text = both,
                    None => apart = true,
                }
            }
        }
        self.remember(
            key,
            draft.filter(|d| d.text != text || !d.direction.is_empty()),
        )?;
        Ok(apart)
    }

    fn write(&mut self, key: &str, text: &str) -> io::Result<()> {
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
        self.commit(&format!("Revise {key}"), &[key])
    }

    /// Saves pictures and models in one commit. Ones that are there already are only replaced when the
    /// owner wants that, and stay in the history.
    pub(crate) fn save_art(&mut self, files: &[(&str, &[u8])], replace: bool) -> io::Result<()> {
        let keys = files.iter().map(|(key, _)| *key).collect::<Vec<_>>();
        for (key, bytes) in files {
            if !art::valid(key) || bytes.is_empty() || bytes.len() as u64 > art::LARGEST {
                return Err(io::Error::other(
                    "It isn’t a picture or model of up to 64 MB.",
                ));
            }
            let mut folder = self.root.clone();
            for part in art::folder(key).split('/') {
                folder.push(part);
                directory(&folder)?;
            }
            match self.root.join(key).symlink_metadata() {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Ok(meta) if meta.is_file() && replace => {}
                Ok(meta) if meta.is_file() => {
                    return Err(io::Error::other(format!(
                        "The series already has “{}”. Choose another name.",
                        art::title(key)
                    )));
                }
                Ok(_) => return Err(io::Error::other("Cannot replace this file.")),
                Err(e) => return Err(e),
            }
        }
        // What a replaced picture was made from goes, unless it is replaced too.
        let left = keys.iter().flat_map(|key| art::sources_of(key));
        let left = left.filter(|file| self.art.contains(file) && !keys.contains(&&**file));
        let left = left.collect::<Vec<_>>();
        let old = keys.iter().copied().filter(|key| self.art.contains(*key));
        let old = old.chain(left.iter().map(String::as_str));
        self.record(&old.collect::<Vec<_>>())?;
        for (key, bytes) in files {
            write_atomic(self.root.join(key), bytes).map_err(io::Error::other)?;
            self.art.insert((*key).to_owned());
        }
        for file in &left {
            fs::remove_file(self.root.join(file))?;
            self.art.remove(file);
        }
        let mut keys = keys;
        keys.extend(left.iter().map(String::as_str));
        self.git_on(&["add"], &keys)?;
        let names = keys
            .iter()
            .map(|key| art::title(key))
            .collect::<BTreeSet<_>>();
        let names = names.into_iter().collect::<Vec<_>>().join(", ");
        self.commit(&format!("Save the art of {names}"), &keys)
    }

    /// The deletes and renames with the pictures' and pages' own models.
    fn with_models(
        &self,
        deletes: &[String],
        renames: &[(String, String)],
    ) -> (Vec<String>, Vec<(String, String)>) {
        let own = |key: &String| {
            let own = art::companions(key).into_iter();
            own.filter(|file| self.art.contains(file))
                .collect::<Vec<_>>()
        };
        let (mut deletes, mut renames) = (deletes.to_vec(), renames.to_vec());
        deletes.extend(deletes.iter().flat_map(own).collect::<Vec<_>>());
        let models = renames
            .iter()
            .flat_map(|(old, new)| art::companions(old).into_iter().zip(art::companions(new)))
            .filter(|(old, _)| self.art.contains(old));
        renames.extend(models.collect::<Vec<_>>());
        (deletes, renames)
    }

    /// Puts a saved page in the prelude, or takes it out.
    pub(crate) fn set_prelude(&mut self, key: &str, on: bool) -> io::Result<()> {
        if on && !self.pages.contains_key(key) {
            return Err(io::Error::other("Save the page to the series first."));
        }
        if read_prelude(&self.root)? != self.prelude {
            return Err(io::Error::other(
                "The prelude changed outside the app. Reopen the series first.",
            ));
        }
        let mut next = self.prelude.clone();
        next.retain(|kept| kept != key);
        if on {
            next.push(key.into());
            next.sort_by_cached_key(|key| numbers::order(key));
        }
        write_atomic(self.root.join(PRELUDE), prelude_file(&next).as_bytes())
            .map_err(io::Error::other)?;
        self.git_on(&["add"], &[PRELUDE])?;
        self.commit("Change the prelude", &[PRELUDE])?;
        self.prelude = next;
        Ok(())
    }

    /// The saved pages, and the ones that have only unsaved text.
    fn names(&self) -> Vec<&str> {
        self.keys().into_iter().map(String::as_str).collect()
    }

    /// Takes over the groups of the sidebar that the agent wrote. Returns what to tell it, or nothing
    /// when they are the same. Groups with mistakes are not used.
    pub(crate) fn set_groups(&mut self, text: &str) -> io::Result<Option<String>> {
        let text = groups::plain(text);
        if text == self.grouping {
            return Ok(None);
        }
        let (groups, mut problems) = Groups::read(&text);
        problems.extend(groups.problems(&self.names()));
        if !problems.is_empty() {
            return Err(io::Error::other(problems.join("\n")));
        }
        if read_groups(&self.root)? != self.grouping {
            return Err(io::Error::other(
                "The groups changed outside the app. Reopen the series first.",
            ));
        }
        write_atomic(self.root.join(GROUPS), text.as_bytes()).map_err(io::Error::other)?;
        self.git_on(&["add"], &[GROUPS])?;
        self.commit("Change the groups", &[GROUPS])?;
        let said = groups.summary(&self.names());
        self.groups = groups;
        self.grouping = text;
        Ok(Some(said))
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
            if !(valid_key(key) || art::valid(key)) || !from.insert(key) {
                return Err(io::Error::other(format!("Cannot change {key} like this.")));
            }
        }
        let mut to = BTreeSet::new();
        for (old, new) in renames {
            let folder = |key: &str| key.rsplit_once('/').map(|(folder, _)| folder.to_owned());
            let end = |key: &str| key.rsplit_once('.').map(|(_, end)| end.to_owned());
            let same = match old.ends_with(".md") {
                true => valid_key(new),
                false => art::valid(new) && end(old) == end(new),
            };
            if !same || folder(old) != folder(new) {
                return Err(io::Error::other(format!("Cannot rename {old} to {new}.")));
            }
            let free = !self.has(new) && self.root.join(new).symlink_metadata().is_err();
            if !to.insert(new) || !(free || deletes.contains(new)) {
                let what = if new.ends_with(".md") {
                    "page"
                } else {
                    "picture or model"
                };
                return Err(io::Error::other(format!(
                    "There is already a {what} named “{}” here.",
                    art::title(new)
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
                && if *key == PRELUDE {
                    read_prelude(&self.root)? == self.prelude
                } else if *key == GROUPS {
                    read_groups(&self.root)? == self.grouping
                } else if art::valid(key) {
                    // The history keeps whatever it holds.
                    true
                } else {
                    fs::read_to_string(&path).ok().as_ref() == self.pages.get(*key)
                };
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
        let (deletes, renames) = &self.with_models(deletes, renames);
        self.check(deletes, renames)?;
        let mut pages = self.pages.clone();
        let mut drafts = self.drafts.clone();
        for key in deletes {
            pages.remove(key);
            drafts.remove(key);
        }
        let mut art = self.art.clone();
        art.retain(|key| !deletes.contains(key));
        let mut moves = Vec::new();
        for (old, new) in renames {
            if art.remove(old) {
                art.insert(new.clone());
                moves.push((&**old, &**new));
            }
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
            .filter(|key| self.pages.contains_key(*key) || self.art.contains(*key))
            .collect::<Vec<_>>();
        let mut edits = edited
            .iter()
            .map(|key| (&**key, &*pages[key]))
            .collect::<Vec<_>>();
        let mut prelude = self
            .prelude
            .iter()
            .filter(|key| !deletes.contains(key))
            .map(|key| {
                let renamed = renames.iter().find(|(old, _)| old == key);
                renamed.map_or(key, |(_, new)| new).clone()
            })
            .collect::<Vec<_>>();
        prelude.sort_by_cached_key(|key| numbers::order(key));
        let listed = prelude_file(&prelude);
        if prelude != self.prelude {
            edits.push((PRELUDE, &listed));
        }
        let names: Vec<&str> = pages.keys().chain(drafts.keys()).map(|k| &**k).collect();
        let grouping = groups::follow(&self.grouping, deletes, renames, &names);
        if grouping != self.grouping {
            edits.push((GROUPS, &grouping));
        }
        self.change_files(&gone, &moves, &edits)?;
        self.pages = pages;
        self.art = art;
        self.prelude = prelude;
        self.groups = Groups::read(&grouping).0;
        self.grouping = grouping;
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

/// What other devices saved, once `sync` has fetched it.
const THEIRS: &str = "refs/remotes/origin/main";
/// How long a transfer of a whole series may take, which can hold many pictures.
const TRANSFER: Duration = Duration::from_secs(1200);
/// What the name of a picture or model ends with that two devices changed.
pub(crate) const OTHER: &str = " - other version";

impl Series {
    /// Brings in what other devices saved. A page with changes that conflict gets the text of the
    /// other device, and the one from here becomes its unsaved text. A picture or model from here gets
    /// another name then. Returns the pages whose unsaved text was written for another version than the
    /// one that is saved, and the pictures and models with another name.
    pub(crate) fn pull(&mut self) -> io::Result<BTreeSet<String>> {
        let born = git(&self.root, &["rev-parse", "-q", "--verify", "HEAD"]).is_ok();
        if born && git(&self.root, &["merge-base", "HEAD", THEIRS]).is_err() {
            return Err(io::Error::other(
                "That repository holds another series. Use an empty one here, or import it from the list of series.",
            ));
        }
        let merge = [
            "-c",
            "merge.directoryRenames=false",
            "merge",
            "--ff",
            "-m",
            "Bring in pages from another device",
            THEIRS,
        ];
        let (mut ours, mut beside) = (Library::new(), Vec::new());
        if let Err(e) = git(&self.root, &merge) {
            if git(&self.root, &["rev-parse", "-q", "--verify", "MERGE_HEAD"]).is_err() {
                return Err(e);
            }
            (ours, beside) = match self.settle() {
                Ok(settled) => settled,
                Err(e) => {
                    git(&self.root, &["merge", "--abort"])?;
                    return Err(e);
                }
            };
        }
        let pages = read_pages(&self.root)?;
        let mut drafts = self.drafts.clone();
        let mut both = BTreeSet::new();
        for (key, draft) in &mut drafts {
            let (old, new) = (self.pages.get(key), pages.get(key));
            if old == new || new == Some(&draft.text) {
                continue;
            }
            if old.map_or("", String::as_str) == draft.text && !ours.contains_key(key) {
                draft.text = new.cloned().unwrap_or_default();
            } else {
                both.insert(key.clone());
            }
        }
        for (key, text) in ours {
            if pages.get(&key) != Some(&text) {
                both.insert(key.clone());
                drafts.entry(key).or_insert(Draft {
                    text,
                    direction: String::new(),
                });
            }
        }
        both.extend(beside);
        self.art = read_art(&self.root)?;
        self.pages = pages;
        self.prelude = read_prelude(&self.root)?;
        self.grouping = read_groups(&self.root)?;
        self.groups = Groups::read(&self.grouping).0;
        self.keep_drafts(drafts)?;
        Ok(both)
    }

    /// Finishes a merge that stopped at pages both sides changed, and returns the texts from here
    /// that the other device's replaced, and the new names of the pictures and models from here. A page
    /// that only one side deleted stays.
    fn settle(&self) -> io::Result<(Library, Vec<String>)> {
        let list = git_raw(
            &self.root,
            &["ls-files", "-u", "-z"],
            Duration::from_secs(60),
        )?;
        let mut stages: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for line in list.split_terminator('\0') {
            if let Some((entry, path)) = line.split_once('\t')
                && let Some((_, stage)) = entry.rsplit_once(' ')
            {
                stages.entry(path).or_default().insert(stage);
            }
        }
        let mut ours = Library::new();
        let mut beside = Vec::new();
        for (path, stages) in stages {
            let (here, there) = (stages.contains("2"), stages.contains("3"));
            if !here && !there {
                self.git_on(&["rm", "-q", "--cached", "--ignore-unmatch"], &[path])?;
                continue;
            }
            if here && there && valid_key(path) {
                let from = format!(":2:{path}");
                let text = git_raw(&self.root, &["show", &from], Duration::from_secs(60))?;
                ours.insert(path.to_owned(), text);
            } else if here && there && art::valid(path) {
                let (stem, end) = path.rsplit_once('.').unwrap_or((path, ""));
                let free = |to: &String| self.root.join(to).symlink_metadata().is_err();
                let other = (1..)
                    .map(|n| match n {
                        1 => format!("{stem}{OTHER}.{end}"),
                        n => format!("{stem}{OTHER} {n}.{end}"),
                    })
                    .find(free)
                    .ok_or_else(|| io::Error::other("No name is free."))?;
                self.git_on(&["checkout", "-q", "--ours"], &[path])?;
                fs::rename(self.root.join(path), self.root.join(&other))?;
                self.git_on(&["add"], &[&other])?;
                beside.push(other);
            }
            let side = if there { "--theirs" } else { "--ours" };
            self.git_on(&["checkout", "-q", side], &[path])?;
            self.git_on(&["add"], &[path])?;
        }
        git(&self.root, &["commit", "--no-edit"])?;
        Ok((ours, beside))
    }
}

/// The name a repository's address suggests for its series.
pub(crate) fn name_in(url: &str) -> &str {
    let url = url.trim().trim_end_matches('/');
    let last = url.rsplit(['/', ':']).next().unwrap_or_default();
    last.strip_suffix(".git").unwrap_or(last)
}

/// Checks what an import needs before anything is downloaded.
pub(crate) fn importable(home: &Path, series: &str, url: &str) -> io::Result<()> {
    address(url)?;
    if home.join(name(series)?).symlink_metadata().is_ok() {
        return Err(io::Error::other(format!(
            "There is already a folder named “{series}” in {}. Choose another name.",
            home.display()
        )));
    }
    Ok(())
}

/// Makes a series on this device out of the repository another one is backed up to.
pub(crate) fn import(home: &Path, series: &str, url: &str) -> io::Result<()> {
    let root = home.join(name(series)?);
    directory(home)?;
    let part = home.join(format!(".import-{}", std::process::id()));
    fs::create_dir(&part)?;
    let run = || {
        git_raw(
            home,
            &[
                "clone",
                "-q",
                "--no-tags",
                "--",
                url,
                &part.to_string_lossy(),
            ],
            TRANSFER,
        )?;
        let nothing =
            || io::Error::other("This repository has no pages of a series on its main branch.");
        git(&part, &["rev-parse", "-q", "--verify", THEIRS]).map_err(|_| nothing())?;
        git(&part, &["checkout", "-q", "-B", "main", THEIRS])?;
        if read_pages(&part)?.is_empty() {
            return Err(nothing());
        }
        fs::write(part.join(".git/fiction-writer"), "1")?;
        if root.symlink_metadata().is_ok() {
            return Err(io::Error::other(format!(
                "There is already a folder named “{series}”."
            )));
        }
        fs::rename(&part, &root)
    };
    let result = run();
    if result.is_err() {
        let _ = fs::remove_dir_all(&part);
    }
    result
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

fn address(url: &str) -> io::Result<()> {
    if !["https://", "ssh://", "git@"]
        .iter()
        .any(|prefix| url.starts_with(prefix))
        || url.chars().any(char::is_whitespace)
    {
        return Err(io::Error::other("Use an HTTPS or SSH repository address."));
    }
    Ok(())
}

pub(crate) fn connect(root: &Path, url: &str) -> io::Result<()> {
    address(url)?;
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

/// Fetches what other devices saved, and sends the pages from here if there is nothing to bring in
/// first. Returns whether there is, which `Series::pull` does.
pub(crate) fn sync(root: &Path) -> io::Result<bool> {
    let fetch = [
        "fetch",
        "-q",
        "--prune",
        "--no-tags",
        "origin",
        "+refs/heads/*:refs/remotes/origin/*",
    ];
    git_raw(root, &fetch, TRANSFER)?;
    let at = |name: &str| git(root, &["rev-parse", "-q", "--verify", name]).ok();
    let (here, there) = (at("refs/heads/main"), at(THEIRS));
    if here == there {
        return Ok(false);
    }
    if there.is_some()
        && git(
            root,
            &["merge-base", "--is-ancestor", THEIRS, "refs/heads/main"],
        )
        .is_err()
    {
        return Ok(true);
    }
    let push = ["push", "origin", "refs/heads/main:refs/heads/main"];
    git_raw(root, &push, TRANSFER)?;
    Ok(false)
}

fn prelude_file(keys: &[String]) -> String {
    keys.iter().map(|key| format!("{key}\n")).collect()
}

fn read_prelude(root: &Path) -> io::Result<Vec<String>> {
    let path = root.join(PRELUDE);
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => Ok(fs::read_to_string(path)?
            .lines()
            .filter(|key| valid_key(key))
            .map(str::to_owned)
            .collect()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Ok(_) => Err(io::Error::other("Prelude.txt is not a file.")),
        Err(e) => Err(e),
    }
}

fn read_groups(root: &Path) -> io::Result<String> {
    let path = root.join(GROUPS);
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => Ok(groups::plain(&fs::read_to_string(path)?)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Ok(_) => Err(io::Error::other("Groups.txt is not a file.")),
        Err(e) => Err(e),
    }
}

fn read_art(root: &Path) -> io::Result<BTreeSet<String>> {
    let mut found = BTreeSet::new();
    for folder in ["Pictures", "Models/World", "Models/Characters"] {
        let mut path = root.to_owned();
        let real = folder.split('/').all(|part| {
            path.push(part);
            path.symlink_metadata().is_ok_and(|m| m.is_dir())
        });
        if !real {
            continue;
        }
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let key = format!("{folder}/{}", entry.file_name().to_string_lossy());
            if entry.file_type()?.is_file() && art::valid(&key) {
                found.insert(key);
            }
        }
    }
    Ok(found)
}

fn read_pages(root: &Path) -> io::Result<Library> {
    let mut pages = Library::new();
    for dir in ["World", "Characters", "Plans", "Stories"] {
        directory(&root.join(dir))?;
        collect(root, dir, &mut pages)?;
    }
    Ok(pages)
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
