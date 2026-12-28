//! What a checkout holds: its changed files, their contents before and after, its commits and
//! branches, and the operations on them. Everything here runs git and so belongs on a thread.

use g1::uic::tr;
use g1::uic::trn;
use std::path::{Component, Path, PathBuf};

use g1::doc::{Document, ResourceKind, markdown};
use g1::uic::Diff;

use crate::git::{self, command, git, output};

/// Files and diffs larger than this are not shown.
const LARGEST: usize = 6 << 20;
/// Pictures of a preview may be larger.
const LARGEST_PICTURE: usize = 64 << 20;
/// How many commits the history shows, and how many more each time it is asked for.
pub(crate) const PAGE: usize = 200;

/// A repository as one agent has it: the project's own folder or a worktree.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub(crate) struct Checkout {
    /// The agent that works in it, empty when a project has none.
    pub agent: String,
    /// The name of the project's folder.
    pub folder: String,
    pub path: PathBuf,
    /// The project's own folder, when `path` is a worktree of it.
    pub origin: Option<PathBuf>,
}

/// How a file changed, as git's letters say it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) enum How {
    #[default]
    Modified,
    Added,
    Deleted,
    Renamed,
    Conflict,
}

impl How {
    pub(crate) fn letter(self) -> &'static str {
        match self {
            How::Modified => "M",
            How::Added => "A",
            How::Deleted => "D",
            How::Renamed => "R",
            How::Conflict => "!",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub(crate) struct Change {
    pub path: String,
    /// Its name before, when it was renamed.
    pub from: Option<String>,
    pub how: How,
    /// The lines added and removed. `None` for a file that isn't text.
    pub lines: Option<(usize, usize)>,
    /// Git doesn't know the file.
    pub untracked: bool,
    /// The folder has something that isn't staged for it.
    pub unstaged: bool,
    pub staged: bool,
}

impl Change {
    /// Its names before and after.
    fn paths(&self) -> impl Iterator<Item = &str> {
        self.from.as_deref().into_iter().chain([self.path.as_str()])
    }
}

/// The lines added and removed in all of `changes`.
pub(crate) fn lines(changes: &[Change]) -> (usize, usize) {
    changes
        .iter()
        .filter_map(|change| change.lines)
        .fold((0, 0), |sum, lines| (sum.0 + lines.0, sum.1 + lines.1))
}

/// A checkout as it was when it was read.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct State {
    /// The branch, or `None` when a commit is checked out.
    pub branch: Option<String>,
    /// The commit, empty in a repository without any.
    pub head: String,
    pub upstream: Option<String>,
    /// Commits to push and to pull.
    pub ahead: usize,
    pub behind: usize,
    /// A merge that isn't committed.
    pub merging: bool,
    pub uncommitted: Vec<Change>,
    /// For a worktree: where its branch left the project's.
    pub base: Option<String>,
    /// All changes since `base`, committed or not.
    pub all: Vec<Change>,
    /// Commits the project's folder doesn't have.
    pub unmerged: usize,
    pub remotes: Vec<String>,
}

impl State {
    pub(crate) fn conflicts(&self) -> impl Iterator<Item = &Change> {
        let changes = self.uncommitted.iter();
        changes.filter(|change| change.how == How::Conflict)
    }

    pub(crate) fn place(&self) -> &str {
        match &self.branch {
            Some(branch) => branch,
            None => self.head.get(..8).unwrap_or("no commit"),
        }
    }
}

/// Between which versions a file is compared.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub(crate) struct Span {
    pub before: String,
    /// `None` for the files in the folder.
    pub after: Option<String>,
}

/// What a repository without commits is compared with.
fn nothing(dir: &Path) -> Result<String, String> {
    git(dir, &["hash-object", "-t", "tree", "/dev/null"])
}

impl Span {
    pub(crate) fn uncommitted(dir: &Path, head: &str) -> Result<Span, String> {
        let before = if head.is_empty() {
            nothing(dir)?
        } else {
            head.to_owned()
        };
        Ok(Span {
            before,
            after: None,
        })
    }

    /// What a commit changed. For a merge that is what it brought into its first parent.
    pub(crate) fn commit(dir: &Path, id: &str) -> Result<Span, String> {
        let parent = format!("{id}^1");
        let before = git(dir, &["rev-parse", "--verify", "--quiet", &parent]);
        Ok(Span {
            before: before.or_else(|_| nothing(dir))?,
            after: Some(id.into()),
        })
    }

    fn revisions(&self) -> impl Iterator<Item = &str> {
        [self.before.as_str()]
            .into_iter()
            .chain(self.after.as_deref())
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Reads a checkout.
pub(crate) fn read(checkout: &Checkout) -> Result<State, String> {
    let dir = checkout.path.as_path();
    let status = [
        "status",
        "--porcelain=v2",
        "--branch",
        "-z",
        "--untracked-files=all",
    ];
    let status = text(&output(command(dir, &status), &[])?);
    let mut state = parse_status(&status);
    let merge = git(dir, &["rev-parse", "--git-path", "MERGE_HEAD"])?;
    state.merging = dir.join(merge).exists();
    let remotes = git(dir, &["remote"])?;
    state.remotes = remotes.lines().map(str::to_owned).collect();
    let untracked: Vec<Change> = state
        .uncommitted
        .iter()
        .filter(|change| change.untracked)
        .map(|change| Change {
            lines: count(&dir.join(&change.path)),
            ..change.clone()
        })
        .collect();
    let span = Span::uncommitted(dir, &state.head)?;
    let counted = changes(dir, &span)?;
    for change in &mut state.uncommitted {
        let same = |other: &&Change| other.path == change.path;
        if let Some(known) = untracked.iter().chain(&counted).find(same) {
            change.lines = known.lines;
        }
    }
    if let Some(origin) = &checkout.origin {
        let theirs = git(origin, &["rev-parse", "HEAD"])?;
        let base = git(dir, &["merge-base", "HEAD", &theirs])?;
        let new = git(dir, &["rev-list", "--count", &format!("{theirs}..HEAD")])?;
        state.unmerged = new.parse().unwrap_or(0);
        let span = Span {
            before: base.clone(),
            after: None,
        };
        state.all = changes(dir, &span)?;
        state.all.extend(untracked);
        state.all.sort_by(|a, b| a.path.cmp(&b.path));
        state.base = Some(base);
    }
    Ok(state)
}

/// The lines of a file git doesn't know, all of them added.
fn count(path: &Path) -> Option<(usize, usize)> {
    let info = std::fs::symlink_metadata(path).ok()?;
    if info.is_symlink() {
        return Some((1, 0));
    }
    if !info.is_file() || info.len() > LARGEST as u64 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    (!is_binary(&bytes)).then(|| (text(&bytes).lines().count(), 0))
}

fn is_binary(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(8000)].contains(&0)
}

fn parse_status(status: &str) -> State {
    let mut state = State::default();
    let mut parts = status.split('\0');
    while let Some(line) = parts.next() {
        let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
        if kind == "#" {
            let (key, value) = rest.split_once(' ').unwrap_or((rest, ""));
            match key {
                "branch.oid" if value != "(initial)" => state.head = value.into(),
                "branch.head" if value != "(detached)" => state.branch = Some(value.into()),
                "branch.upstream" => state.upstream = Some(value.into()),
                "branch.ab" => {
                    let mut counts = value.split(' ').map(|n| n[1..].parse().unwrap_or(0));
                    state.ahead = counts.next().unwrap_or(0);
                    state.behind = counts.next().unwrap_or(0);
                }
                _ => {}
            }
            continue;
        }
        let fields = match kind {
            "1" => 8,
            "2" => 9,
            "u" => 10,
            "?" => 1,
            _ => continue,
        };
        let Some(path) = line.splitn(fields + 1, ' ').nth(fields) else {
            continue;
        };
        let mut letters = rest.chars();
        let (staged, unstaged) = (letters.next(), letters.next());
        let is = |letter: char| staged == Some(letter) || unstaged == Some(letter);
        state.uncommitted.push(Change {
            path: path.into(),
            from: (kind == "2").then(|| parts.next().unwrap_or("").into()),
            how: match kind {
                "u" => How::Conflict,
                "?" => How::Added,
                "2" => How::Renamed,
                _ if is('D') => How::Deleted,
                _ if is('A') => How::Added,
                _ => How::Modified,
            },
            lines: None,
            untracked: kind == "?",
            unstaged: kind == "?" || unstaged != Some('.'),
            staged: kind != "?" && staged != Some('.'),
        });
    }
    state.uncommitted.sort_by(|a, b| a.path.cmp(&b.path));
    state
}

/// The files that differ in `span`, without the ones git doesn't know.
pub(crate) fn changes(dir: &Path, span: &Span) -> Result<Vec<Change>, String> {
    let diff = |what: &str| {
        let mut args = vec!["diff", "--no-ext-diff", "-z", "-M", what];
        args.extend(span.revisions());
        args.push("--");
        Ok::<String, String>(text(&output(command(dir, &args), &[])?))
    };
    let names = diff("--name-status")?;
    let mut parts = names.split('\0');
    let mut changes: Vec<Change> = Vec::new();
    while let (Some(kind), Some(path)) = (parts.next(), parts.next()) {
        let mut change = Change {
            path: path.into(),
            how: match kind.chars().next() {
                Some('A' | 'C') => How::Added,
                Some('D') => How::Deleted,
                Some('R') => How::Renamed,
                Some('U') => How::Conflict,
                _ => How::Modified,
            },
            ..Change::default()
        };
        if kind.starts_with(['R', 'C']) {
            let to = parts.next().unwrap_or("").to_owned();
            let from = std::mem::replace(&mut change.path, to);
            change.from = (change.how == How::Renamed).then_some(from);
        }
        // A file in conflict is listed twice.
        if changes.last().is_none_or(|last| last.path != change.path) {
            changes.push(change);
        }
    }
    let numbers = diff("--numstat")?;
    let mut parts = numbers.split('\0');
    while let Some(line) = parts.next() {
        let mut fields = line.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let path = if path.is_empty() {
            parts.nth(1).unwrap_or("")
        } else {
            path
        };
        if let Ok(at) = changes.binary_search_by(|change| change.path.as_str().cmp(path)) {
            changes[at].lines = added.parse().ok().zip(removed.parse().ok());
        } else if let Some(change) = changes.iter_mut().find(|change| change.path == path) {
            change.lines = added.parse().ok().zip(removed.parse().ok());
        }
    }
    changes.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(changes)
}

/// The bytes of a file in one version, `None` when it isn't there.
fn contents(dir: &Path, version: Option<&str>, path: &str, largest: usize) -> Option<Vec<u8>> {
    let Some(version) = version else {
        let path = dir.join(path);
        let info = std::fs::symlink_metadata(&path).ok()?;
        if info.is_symlink() {
            let target = std::fs::read_link(path).ok()?;
            return Some(target.to_string_lossy().into_owned().into_bytes());
        }
        // A pipe or a device could keep the app waiting.
        if !info.is_file() || info.len() > largest as u64 {
            return None;
        }
        return std::fs::read(path).ok();
    };
    let name = format!("{version}:{path}");
    let size: usize = git(dir, &["cat-file", "-s", &name]).ok()?.parse().ok()?;
    if size > largest {
        return None;
    }
    output(command(dir, &["cat-file", "blob", &name]), &[]).ok()
}

pub(crate) fn model(
    dir: &Path,
    span: &Span,
    change: &Change,
    before: bool,
) -> Result<tess_preview::model::Scene, String> {
    let (version, path) = if before {
        (
            Some(span.before.as_str()),
            change.from.as_ref().unwrap_or(&change.path),
        )
    } else {
        (span.after.as_deref(), &change.path)
    };
    crate::model::revision(Path::new(path), version.is_none().then_some(dir), &|file| {
        let failed = || {
            tr!(
                "{file} is too large or can't be read.",
                file = file.display()
            )
        };
        let name = file.to_str().ok_or_else(failed)?;
        if version.is_none()
            && !dir
                .join(file)
                .canonicalize()
                .is_ok_and(|p| p.starts_with(dir))
        {
            return Err(failed());
        }
        contents(
            dir,
            version,
            name,
            tess_preview::model::scene::LARGEST as usize,
        )
        .ok_or_else(failed)
    })
}

/// One version of a file.
pub(crate) enum Side {
    /// The file isn't in this version.
    Missing,
    Text(Diff),
    /// It can't be shown as text, and why.
    Other(String),
}

/// How a file is drawn in a preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    Html,
    Markdown,
    Picture,
}

impl Page {
    pub(crate) fn of(path: &str) -> Option<Page> {
        let end = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
        match end.as_str() {
            "html" | "htm" => Some(Page::Html),
            "md" | "markdown" => Some(Page::Markdown),
            "svg" | "png" | "jpg" | "jpeg" | "gif" | "bmp" => Some(Page::Picture),
            _ => None,
        }
    }
}

/// A changed file, read to be shown.
pub(crate) struct Opened {
    pub diff: Side,
    /// The file before and after.
    pub sides: [Side; 2],
    /// Both as a page, for the kinds that have a preview.
    pub pages: [Option<Document>; 2],
}

/// Reads a changed file of `span`.
pub(crate) fn open(dir: &Path, span: &Span, change: &Change) -> Result<Opened, String> {
    let before = change.from.as_deref().unwrap_or(&change.path);
    let versions = [
        (Some(span.before.as_str()), before),
        (span.after.as_deref(), change.path.as_str()),
    ];
    let there = [change.how != How::Added, change.how != How::Deleted];
    let sides = [0, 1].map(|at| {
        let (version, path) = versions[at];
        if !there[at] {
            return Side::Missing;
        }
        match contents(dir, version, path, LARGEST) {
            None => Side::Other(tr!("This file is too large to show, or it can't be read.")),
            Some(bytes) if is_binary(&bytes) => Side::Other(tr!("This file isn't text.")),
            Some(bytes) => Side::Text(Diff::file(&text(&bytes))),
        }
    });
    let diff = match &sides {
        [Side::Other(why), _] | [_, Side::Other(why)] => Side::Other(why.clone()),
        [_, Side::Text(_)] if change.untracked => {
            let bytes = contents(dir, None, &change.path, LARGEST).unwrap_or_default();
            Side::Text(Diff::parse(&added(&text(&bytes))))
        }
        _ => {
            let mut args = vec!["diff", "--no-ext-diff", "--no-color", "-M"];
            args.extend(span.revisions());
            args.push("--");
            args.extend(change.paths());
            let patch = output(command(dir, &args), &[])?;
            if patch.len() > 2 * LARGEST {
                Side::Other(tr!("These changes are too large to show."))
            } else {
                Side::Text(Diff::parse(&text(&patch)))
            }
        }
    };
    let pages = [0, 1].map(|at| {
        let (version, path) = versions[at];
        page(path, &mut |path, largest| {
            contents(dir, version, path, largest)
        })
        .filter(|_| there[at])
    });
    Ok(Opened { diff, sides, pages })
}

/// The patch of a file git doesn't know.
fn added(file: &str) -> String {
    let count = file.lines().count();
    let lines: String = file.lines().map(|line| format!("+{line}\n")).collect();
    format!("@@ -0,0 +1,{count} @@\n{lines}")
}

/// The file `path` as a page. `read` gets it and the pictures and style sheets it refers to, each by
/// its path from the same folder as `path` and with the most bytes it may have.
pub(crate) fn page(
    path: &str,
    read: &mut dyn FnMut(&str, usize) -> Option<Vec<u8>>,
) -> Option<Document> {
    let source = match Page::of(path)? {
        Page::Picture => {
            let name = Path::new(path).file_name()?.to_str()?;
            let name: String = name.bytes().map(|b| format!("%{b:02x}")).collect();
            format!("<!DOCTYPE html><body><img style=\"max-width: 100%\" src=\"{name}\">")
        }
        Page::Markdown => markdown(&text(&read(path, LARGEST)?)),
        Page::Html => text(&read(path, LARGEST)?),
    };
    let folder = Path::new(path).parent()?.to_owned();
    Some(Document::html_with(&source, &mut |resource| {
        let largest = match resource.kind {
            ResourceKind::Image => LARGEST_PICTURE,
            ResourceKind::Stylesheet => LARGEST,
        };
        read(&inside(&folder, &resource.url)?, largest)
    }))
}

/// The file in the repository that `url` names for a page in `folder`. Addresses that leave the
/// repository or go to the network name none.
pub(crate) fn inside(folder: &Path, url: &str) -> Option<String> {
    let end = url.find(['?', '#']).unwrap_or(url.len());
    let name = decode(&url[..end])?;
    if name.contains([':', '\\', '\0']) || name.starts_with("//") {
        return None;
    }
    let (mut path, name) = match name.strip_prefix('/') {
        Some(name) => (PathBuf::new(), name.to_owned()),
        None => (folder.to_owned(), name),
    };
    for part in Path::new(&name).components() {
        match part {
            Component::Normal(part) if part != ".git" => path.push(part),
            Component::CurDir => {}
            Component::ParentDir if path.pop() => {}
            _ => return None,
        }
    }
    path.into_os_string().into_string().ok()
}

fn decode(url: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut bytes = url.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let digits = [bytes.next()?, bytes.next()?];
            let digits = std::str::from_utf8(&digits).ok()?;
            out.push(u8::from_str_radix(digits, 16).ok()?);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok()
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Commit {
    pub id: String,
    pub subject: String,
    pub body: String,
    pub author: String,
    /// How long ago, in words.
    pub when: String,
    /// The branch on the server doesn't have it.
    pub local: bool,
}

/// The last `count` commits, the latest first.
pub(crate) fn log(dir: &Path, state: &State, count: usize) -> Result<Vec<Commit>, String> {
    if state.head.is_empty() {
        return Ok(Vec::new());
    }
    let limit = format!("-{count}");
    let format = "--format=%H%x1f%s%x1f%b%x1f%an%x1f%ar%x1e";
    let log = git(dir, &["log", &limit, format, &state.head, "--"])?;
    Ok(log
        .split('\x1e')
        .enumerate()
        .filter_map(|(at, commit)| {
            let mut fields = commit
                .trim_start_matches('\n')
                .split('\x1f')
                .map(str::to_owned);
            Some(Commit {
                id: fields.next().filter(|id| !id.is_empty())?,
                subject: fields.next()?,
                body: fields.next()?.trim().to_owned(),
                author: fields.next()?,
                when: fields.next()?,
                local: state.upstream.is_some() && at < state.ahead,
            })
        })
        .collect())
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Branch {
    /// `main`, or `origin/main` when it is on a server.
    pub name: String,
    pub remote: bool,
    /// It is checked out in another folder, where it stays.
    pub elsewhere: bool,
}

/// The branches other than the one that is checked out, the last used first. One on a server is
/// left out when there is one of its name here.
pub(crate) fn branches(dir: &Path) -> Result<Vec<Branch>, String> {
    let format = "--format=%(HEAD)%09%(symref)%09%(worktreepath)%09%(refname)";
    let sort = "--sort=-committerdate";
    let refs = git(
        dir,
        &["for-each-ref", sort, format, "refs/heads", "refs/remotes"],
    )?;
    let mut found: Vec<Branch> = Vec::new();
    let mut own: Vec<&str> = Vec::new();
    for line in refs.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        let [head, symbolic, worktree, name] = fields[..] else {
            continue;
        };
        if let Some(name) = name.strip_prefix("refs/heads/") {
            own.push(name);
            if head != "*" {
                found.push(Branch {
                    name: name.into(),
                    remote: false,
                    elsewhere: !worktree.is_empty(),
                });
            }
        } else if let Some(name) = name.strip_prefix("refs/remotes/")
            && symbolic.is_empty()
        {
            found.push(Branch {
                name: name.into(),
                remote: true,
                elsewhere: false,
            });
        }
    }
    found.retain(|branch| {
        let short = branch.name.split_once('/').map_or("", |(_, name)| name);
        !branch.remote || !own.contains(&short)
    });
    found.sort_by_key(|branch| branch.remote);
    Ok(found)
}

/// Something the owner does to a checkout.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Op {
    Commit {
        files: Vec<Change>,
        summary: String,
        description: String,
    },
    Discard(Vec<Change>),
    /// Says that a file has no conflict any more.
    Resolve(String),
    Switch(Branch),
    Create(String),
    Delete(String),
    Merge(String),
    /// Merges a worktree's branch into the project's folder.
    Deliver,
    /// Merges the project's branch into a worktree.
    Update,
    Abort,
    Fetch,
    Pull,
    Push,
}

impl Op {
    /// What the app says while it runs.
    pub(crate) fn busy(&self) -> String {
        match self {
            Op::Commit { .. } => tr!("Committing…"),
            Op::Discard(_) => tr!("Discarding…"),
            Op::Resolve(_) => tr!("Staging…"),
            Op::Switch(_) | Op::Create(_) => tr!("Switching…"),
            Op::Delete(_) => tr!("Deleting…"),
            Op::Merge(_) | Op::Deliver | Op::Update => tr!("Merging…"),
            Op::Abort => tr!("Going back…"),
            Op::Fetch => tr!("Fetching…"),
            Op::Pull => tr!("Pulling…"),
            Op::Push => tr!("Pushing…"),
        }
    }

    /// Whether it can change the files in the project's own folder under an agent that runs there.
    pub(crate) fn moves_files(&self) -> bool {
        match self {
            Op::Switch(_) | Op::Merge(_) | Op::Deliver | Op::Update | Op::Abort | Op::Pull => true,
            Op::Commit { .. }
            | Op::Discard(_)
            | Op::Resolve(_)
            | Op::Create(_)
            | Op::Delete(_)
            | Op::Fetch
            | Op::Push => false,
        }
    }
}

/// Does `op` and returns what to tell the owner, if anything.
pub(crate) fn apply(checkout: &Checkout, state: &State, op: &Op) -> Result<String, String> {
    let dir = checkout.path.as_path();
    let quiet = |done: Result<String, String>| done.map(|_| String::new());
    match op {
        Op::Commit {
            files,
            summary,
            description,
        } => commit(dir, state, files, summary, description),
        Op::Discard(files) => quiet(discard(dir, state, files).map(|()| String::new())),
        Op::Resolve(path) => quiet(git(dir, &["add", "-A", "--", path])),
        Op::Switch(branch) if branch.remote => {
            quiet(git(dir, &["switch", "--track", &branch.name]))
        }
        Op::Switch(branch) => quiet(git(dir, &["switch", "--no-guess", &branch.name])),
        Op::Create(name) => quiet(git(dir, &["switch", "-c", name])),
        Op::Delete(name) => quiet(git(dir, &["branch", "-D", "--", name])),
        Op::Merge(branch) => git::merge(dir, branch).map(|head| tr!("Now at {head}", head = head)),
        Op::Deliver => {
            let origin = checkout.origin.as_deref();
            let origin = origin.ok_or_else(|| tr!("This is the project's own folder already."))?;
            let branch = state.branch.as_deref().unwrap_or(&state.head);
            if !git::is_clean(dir)? {
                return Err(tr!(
                    "{branch} has changes that aren't committed.",
                    branch = branch
                ));
            }
            git::merge(origin, branch).map(|head| tr!("Now at {head}", head = head))
        }
        Op::Update => {
            let origin = checkout.origin.as_deref();
            let origin = origin.ok_or_else(|| tr!("This is the project's own folder already."))?;
            let from = match git::branch(origin).as_str() {
                "HEAD" | "" => git(origin, &["rev-parse", "HEAD"])?,
                branch => branch.to_owned(),
            };
            git::merge(dir, &from).map(|head| tr!("Now at {head}", head = head))
        }
        Op::Abort => quiet(git(dir, &["merge", "--abort"])),
        Op::Fetch => quiet(git(dir, &["fetch", "--all", "--prune"])),
        Op::Pull => match git(dir, &["pull", "--no-rebase", "--no-edit"]) {
            Ok(_) => Ok(String::new()),
            Err(error) if read(checkout)?.conflicts().next().is_none() => Err(error),
            Err(_) => Err(tr!("What was pulled has conflicts with your commits.")),
        },
        Op::Push => {
            let args = push(state)?;
            quiet(git(dir, &args))
        }
    }
}

/// The arguments that send the branch to the server, to one of its own name the first time.
fn push(state: &State) -> Result<Vec<&str>, String> {
    if state.upstream.is_some() {
        return Ok(vec!["push"]);
    }
    let branch = state
        .branch
        .as_deref()
        .ok_or_else(|| tr!("There is no branch to push."))?;
    let remote = state.remotes.iter().find(|remote| *remote == "origin");
    let remote = remote.or(state.remotes.first());
    let remote = remote.ok_or_else(|| tr!("This repository has no server to push to."))?;
    Ok(vec!["push", "--set-upstream", remote, branch])
}

/// Paths on the standard input, which has room for any number of them.
const FROM_INPUT: [&str; 2] = ["--pathspec-from-file=-", "--pathspec-file-nul"];

fn listed<'a>(files: impl Iterator<Item = &'a Change>) -> Vec<u8> {
    let mut list = Vec::new();
    for path in files.flat_map(Change::paths) {
        list.extend_from_slice(path.as_bytes());
        list.push(0);
    }
    list
}

/// Commits all changes of `files`, and leaves what is staged of others staged.
fn commit(
    dir: &Path,
    state: &State,
    files: &[Change],
    summary: &str,
    description: &str,
) -> Result<String, String> {
    let on_top = |args: &[&'static str], list: &[u8], index: Option<&Path>| {
        if list.is_empty() {
            return Ok(());
        }
        let mut command = command(dir, args);
        command.args(FROM_INPUT);
        if let Some(index) = index {
            command.env("GIT_INDEX_FILE", index);
        }
        output(command, list).map(drop)
    };
    // What is only staged is right in the index already, and may be hidden from git in the folder.
    let wanted = listed(files.iter().filter(|file| file.unstaged));
    let chosen = |change: &&Change| files.iter().any(|file| file.path == change.path);
    let others = state.uncommitted.iter();
    let others = listed(others.filter(|change| change.staged && !chosen(change)));

    let mut message = summary.trim().to_owned();
    if !description.trim().is_empty() {
        message += &format!("\n\n{}", description.trim());
    }
    let mut args = vec!["commit", "--quiet"];
    if message.is_empty() {
        args.push("--no-edit");
    } else {
        args.extend(["--file", "-"]);
    }
    if others.is_empty() {
        on_top(&["add", "-A"], &wanted, None)?;
        output(command(dir, &args), message.as_bytes())?;
        return Ok(String::new());
    }
    if state.merging {
        return Err(tr!("A merge is committed with all of its files."));
    }
    // An index of its own for this commit, without what is staged of the others.
    let index = dir.join(git(dir, &["rev-parse", "--git-path", "index"])?);
    let own = index.with_file_name(format!("tess-code-index-{}", std::process::id()));
    std::fs::copy(&index, &own).map_err(|e| tr!("can't copy the index: {error}", error = e))?;
    let unstage: &[&str] = if state.head.is_empty() {
        &["rm", "--cached", "-r", "--quiet", "--force"]
    } else {
        &["reset", "--quiet"]
    };
    let committed = on_top(unstage, &others, Some(&own))
        .and_then(|()| on_top(&["add", "-A"], &wanted, Some(&own)))
        .and_then(|()| {
            let mut command = command(dir, &args);
            command.env("GIT_INDEX_FILE", &own);
            output(command, message.as_bytes())
        });
    drop(std::fs::remove_file(&own));
    committed?;
    on_top(&["add", "-A"], &wanted, None)?;
    Ok(String::new())
}

/// Puts `files` back as they are in the last commit, which removes the ones that aren't in it.
fn discard(dir: &Path, state: &State, files: &[Change]) -> Result<(), String> {
    let is_new = |file: &Change| {
        state.head.is_empty()
            || git(
                dir,
                &["cat-file", "-e", &format!("{}:{}", state.head, file.path)],
            )
            .is_err()
    };
    let (new, known): (Vec<&Change>, Vec<&Change>) = files.iter().partition(|file| is_new(file));
    let mut back = Vec::new();
    for file in &known {
        back.extend_from_slice(file.path.as_bytes());
        back.push(0);
    }
    for file in &new {
        if let Some(from) = &file.from {
            back.extend_from_slice(from.as_bytes());
            back.push(0);
        }
    }
    let staged: Vec<u8> = new
        .iter()
        .filter(|file| !file.untracked)
        .flat_map(|file| file.path.bytes().chain([0]))
        .collect();
    if !staged.is_empty() {
        let args = ["rm", "--cached", "--quiet", "--force", "--ignore-unmatch"];
        let mut command = command(dir, &args);
        command.args(FROM_INPUT);
        output(command, &staged)?;
    }
    for file in new {
        match std::fs::remove_file(dir.join(&file.path)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(tr!(
                    "can't remove {path}: {error}",
                    path = file.path,
                    error = e
                ));
            }
            _ => {}
        }
    }
    if !back.is_empty() {
        let mut command = command(dir, &["restore", "--source=HEAD", "--staged", "--worktree"]);
        command.args(FROM_INPUT);
        output(command, &back)?;
    }
    Ok(())
}

/// What would be easy to forget when an agent or the app closes.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Unsaved {
    pub agent: String,
    pub folder: String,
    /// Files with changes that aren't committed.
    pub files: usize,
    /// Commits that aren't merged into the project's folder.
    pub commits: usize,
}

impl std::fmt::Display for Unsaved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let files = trn!(self.files as u64, "{n} file", "{n} files");
        let commits = trn!(self.commits as u64, "{n} commit", "{n} commits");
        let folder = &self.folder;
        let text = match (self.files, self.commits) {
            (_, 0) => tr!(
                "{files} in {folder} not committed",
                files = files,
                folder = folder
            ),
            (0, _) => tr!(
                "{commits} in {folder} not merged",
                commits = commits,
                folder = folder
            ),
            _ => tr!(
                "{files} in {folder} not committed and {commits} not merged",
                files = files,
                folder = folder,
                commits = commits
            ),
        };
        f.write_str(&text)
    }
}

/// The checkouts with work that isn't committed or merged.
pub(crate) fn unsaved(checkouts: &[Checkout]) -> Result<Vec<Unsaved>, String> {
    let mut found = Vec::new();
    for checkout in checkouts.iter().filter(|checkout| checkout.path.exists()) {
        let status = ["status", "--porcelain", "-z", "--untracked-files=normal"];
        let status = output(command(&checkout.path, &status), &[])?;
        let commits = match &checkout.origin {
            None => 0,
            Some(origin) => {
                let theirs = git(origin, &["rev-parse", "HEAD"])?;
                let new = ["rev-list", "--count", &format!("{theirs}..HEAD")];
                git(&checkout.path, &new)?.parse().unwrap_or(0)
            }
        };
        let files = parse_short(&text(&status));
        if files + commits > 0 {
            found.push(Unsaved {
                agent: checkout.agent.clone(),
                folder: checkout.folder.clone(),
                files,
                commits,
            });
        }
    }
    Ok(found)
}

/// How many files a short status lists. The old name of a renamed one is a part of its own.
fn parse_short(status: &str) -> usize {
    let mut parts = status.split('\0').filter(|part| !part.is_empty());
    let mut count = 0;
    while let Some(part) = parts.next() {
        count += 1;
        if part[..2.min(part.len())].contains(['R', 'C']) {
            parts.next();
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::{Scratch, commit as commit_file};
    use g1::uic::DiffKind;

    fn here(dir: &Path) -> Checkout {
        Checkout {
            path: dir.into(),
            ..Checkout::default()
        }
    }

    fn write(dir: &Path, file: &str, text: &str) {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        std::fs::write(path, text).expect("write");
    }

    type Shape<'a> = (&'a str, How, Option<(usize, usize)>);

    fn shape(changes: &[Change]) -> Vec<Shape<'_>> {
        let shape = changes.iter().map(|c| (c.path.as_str(), c.how, c.lines));
        shape.collect()
    }

    fn act(checkout: &Checkout, op: Op) -> Result<String, String> {
        apply(checkout, &read(checkout)?, &op)
    }

    fn commit_op(files: &[Change], summary: &str) -> Op {
        Op::Commit {
            files: files.to_vec(),
            summary: summary.into(),
            description: String::new(),
        }
    }

    #[test]
    fn every_kind_of_change_is_read_with_its_lines() {
        let scratch = Scratch::new("status");
        let dir = scratch.repository("app");
        for file in ["a b", "gone", "old"] {
            commit_file(&dir, file, &format!("{file}\ntwo\nthree\nfour\n"));
        }
        write(&dir, "a b", "a b\n2\nthree\nfour\n");
        write(&dir, "new/é", "x\ny\n");
        write(&dir, "bin", "\0");
        std::fs::remove_file(dir.join("gone")).expect("remove");
        git(&dir, &["mv", "old", "renamed"]).expect("mv");
        let state = read(&here(&dir)).expect("state");
        assert_eq!(
            shape(&state.uncommitted),
            [
                ("a b", How::Modified, Some((1, 1))),
                ("bin", How::Added, None),
                ("gone", How::Deleted, Some((0, 4))),
                ("new/é", How::Added, Some((2, 0))),
                ("renamed", How::Renamed, Some((0, 0))),
            ]
        );
        assert_eq!(state.uncommitted[4].from.as_deref(), Some("old"));
        assert_eq!(state.branch.as_deref(), Some("main"));
        assert!(!state.merging && state.remotes.is_empty());
    }

    #[test]
    fn a_repository_without_commits_can_be_read_and_committed_to() {
        let scratch = Scratch::new("unborn");
        let dir = scratch.0.clone();
        git(&dir, &["init", "-q", "-b", "main"]).expect("init");
        git(&dir, &["config", "user.name", "Alex"]).expect("config");
        git(&dir, &["config", "user.email", "alex@example.org"]).expect("config");
        write(&dir, "a", "1\n");
        write(&dir, "b", "1\n");
        git(&dir, &["add", "b"]).expect("add");
        let checkout = here(&dir);
        let state = read(&checkout).expect("state");
        assert_eq!(state.uncommitted.len(), 2);
        act(&checkout, commit_op(&state.uncommitted[..1], "first")).expect("commit");
        let state = read(&checkout).expect("state");
        assert_eq!(shape(&state.uncommitted), [("b", How::Added, Some((1, 0)))]);
        assert_eq!(log(&dir, &state, 9).expect("log")[0].subject, "first");
    }

    #[test]
    fn a_worktree_shows_all_work_since_it_began() {
        let scratch = Scratch::new("since");
        let main = scratch.repository("app");
        let tree = scratch.0.join("tree");
        git::add_worktree(&main, "code/one", &tree).expect("worktree");
        commit_file(&tree, "done", "1\n");
        write(&tree, "draft", "1\n");
        commit_file(&main, "other", "1\n");
        let checkout = Checkout {
            agent: "one".into(),
            folder: "app".into(),
            path: tree.clone(),
            origin: Some(main.clone()),
        };
        let state = read(&checkout).expect("state");
        let names = |changes: &[Change]| changes.iter().map(|c| c.path.clone()).collect::<Vec<_>>();
        assert_eq!(
            names(&state.all),
            ["done", "draft"],
            "not what main did since"
        );
        assert_eq!(names(&state.uncommitted), ["draft"]);
        assert_eq!(state.unmerged, 1);
        let unsaved = unsaved(std::slice::from_ref(&checkout)).expect("unsaved");
        assert_eq!((unsaved[0].files, unsaved[0].commits), (1, 1));

        assert!(
            act(&checkout, Op::Deliver).is_err(),
            "a draft would be left"
        );
        act(&checkout, commit_op(&state.uncommitted, "draft")).expect("commit");
        act(&checkout, Op::Update).expect("update");
        assert!(tree.join("other").exists());
        act(&checkout, Op::Deliver).expect("deliver");
        assert!(main.join("draft").exists());
        assert!(super::unsaved(&[checkout]).expect("unsaved").is_empty());
    }

    #[test]
    fn only_the_chosen_files_are_committed_and_the_rest_stays_staged() {
        let scratch = Scratch::new("choose");
        let dir = scratch.repository("app");
        commit_file(&dir, "gone", "1");
        for file in ["one", "two"] {
            write(&dir, file, "1\n");
        }
        git(&dir, &["add", "two"]).expect("add");
        std::fs::remove_file(dir.join("gone")).expect("remove");
        let checkout = here(&dir);
        let state = read(&checkout).expect("state");
        let [gone, one, _] = &state.uncommitted[..] else {
            panic!("{:?}", state.uncommitted);
        };
        act(&checkout, commit_op(&[gone.clone(), one.clone()], "some")).expect("commit");
        let state = read(&checkout).expect("state");
        assert_eq!(state.uncommitted.len(), 1, "{:?}", state.uncommitted);
        assert!(state.uncommitted[0].path == "two" && state.uncommitted[0].staged);
        let span = Span::commit(&dir, &state.head).expect("span");
        let shown = changes(&dir, &span).expect("changes");
        assert_eq!(
            shape(&shown),
            [
                ("gone", How::Deleted, Some((0, 1))),
                ("one", How::Added, Some((1, 0))),
            ]
        );
    }

    #[test]
    fn a_staged_removal_of_a_file_that_is_hidden_from_git_is_committed_as_one() {
        let scratch = Scratch::new("hidden");
        let dir = scratch.repository("app");
        commit_file(&dir, "AGENTS.md", "rules");
        git(&dir, &["rm", "-q", "--cached", "AGENTS.md"]).expect("rm");
        write(&dir, ".git/info/exclude", "AGENTS.md\n");
        write(&dir, "other", "1");
        git(&dir, &["add", "other"]).expect("add");
        let checkout = here(&dir);
        let state = read(&checkout).expect("state");
        assert_eq!(state.uncommitted[0].how, How::Deleted);
        act(&checkout, commit_op(&state.uncommitted[..1], "move")).expect("commit");
        assert!(git(&dir, &["cat-file", "-e", "HEAD:AGENTS.md"]).is_err());
        assert!(dir.join("AGENTS.md").exists());
        assert_eq!(read(&checkout).expect("state").uncommitted.len(), 1);
    }

    #[test]
    fn discarding_goes_back_to_the_last_commit() {
        let scratch = Scratch::new("discard");
        let dir = scratch.repository("app");
        commit_file(&dir, "old", "one\ntwo\n");
        commit_file(&dir, "gone", "1");
        write(&dir, "readme", "changed");
        write(&dir, "new", "1");
        write(&dir, "staged", "1");
        write(&dir, "keep", "1");
        std::fs::remove_file(dir.join("gone")).expect("remove");
        git(&dir, &["add", "staged"]).expect("add");
        git(&dir, &["mv", "old", "moved"]).expect("mv");
        let checkout = here(&dir);
        let mut files = read(&checkout).expect("state").uncommitted;
        files.retain(|file| file.path != "keep");
        assert_eq!(files.len(), 5, "{files:?}");
        act(&checkout, Op::Discard(files)).expect("discard");
        let left = read(&checkout).expect("state").uncommitted;
        assert_eq!(shape(&left), [("keep", How::Added, Some((1, 0)))]);
        assert_eq!(
            std::fs::read_to_string(dir.join("readme")).expect("readme"),
            "hello"
        );
    }

    #[test]
    fn branches_are_made_switched_and_deleted() {
        let scratch = Scratch::new("branches");
        let dir = scratch.repository("app");
        let checkout = here(&dir);
        act(&checkout, Op::Create("topic/x".into())).expect("create");
        commit_file(&dir, "work", "1");
        let found = branches(&dir).expect("branches");
        assert_eq!(found.len(), 1);
        act(&checkout, Op::Switch(found[0].clone())).expect("switch");
        assert_eq!(read(&checkout).expect("state").place(), "main");
        act(&checkout, Op::Merge("topic/x".into())).expect("merge");
        assert!(dir.join("work").exists());
        act(&checkout, Op::Delete("topic/x".into())).expect("delete");
        assert!(branches(&dir).expect("branches").is_empty());
        git::add_worktree(&dir, "code/one", &scratch.0.join("tree")).expect("worktree");
        assert!(branches(&dir).expect("branches")[0].elsewhere);
        assert!(act(&checkout, Op::Create("--orphan".into())).is_err());
    }

    #[test]
    fn a_conflict_is_listed_and_can_be_left_or_resolved() {
        let scratch = Scratch::new("conflicts");
        let dir = scratch.repository("app");
        let checkout = here(&dir);
        act(&checkout, Op::Create("other".into())).expect("create");
        commit_file(&dir, "readme", "theirs\n");
        git(&dir, &["switch", "-q", "main"]).expect("switch");
        commit_file(&dir, "readme", "mine\n");
        assert!(act(&checkout, Op::Merge("other".into())).is_err());
        let state = read(&checkout).expect("state");
        assert!(state.merging && state.conflicts().count() == 1);
        assert_eq!(state.uncommitted.len(), 1);
        let span = Span::uncommitted(&dir, &state.head).expect("span");
        let opened = open(&dir, &span, &state.uncommitted[0]).expect("open");
        assert!(matches!(opened.diff, Side::Text(diff) if diff.count(DiffKind::Added) > 0));
        act(&checkout, Op::Abort).expect("abort");
        assert!(!read(&checkout).expect("state").merging);

        assert!(act(&checkout, Op::Merge("other".into())).is_err());
        write(&dir, "readme", "both\n");
        act(&checkout, Op::Resolve("readme".into())).expect("resolve");
        let state = read(&checkout).expect("state");
        assert!(state.merging && state.conflicts().next().is_none());
        act(&checkout, commit_op(&state.uncommitted, "")).expect("commit");
        let state = read(&checkout).expect("state");
        assert!(!state.merging && state.uncommitted.is_empty());
    }

    #[test]
    fn commits_come_and_go_with_a_server() {
        let scratch = Scratch::new("server");
        let server = scratch.repository("server");
        let dir = scratch.0.join("app");
        let from = server.to_string_lossy().into_owned();
        git(&scratch.0, &["clone", "-q", &from, "app"]).expect("clone");
        let checkout = here(&dir);
        commit_file(&server, "news", "1");
        act(&checkout, Op::Fetch).expect("fetch");
        let state = read(&checkout).expect("state");
        assert_eq!(
            (state.behind, state.upstream.as_deref()),
            (1, Some("origin/main"))
        );
        act(&checkout, Op::Pull).expect("pull");
        assert!(dir.join("news").exists());

        assert_eq!(push(&state), Ok(vec!["push"]));
        let new = State {
            branch: Some("topic".into()),
            upstream: None,
            ..state
        };
        assert_eq!(
            push(&new),
            Ok(vec!["push", "--set-upstream", "origin", "topic"])
        );
        assert!(push(&State::default()).is_err());
    }

    #[test]
    fn a_file_opens_with_its_diff_both_versions_and_a_preview_of_the_same_version() {
        let scratch = Scratch::new("open");
        let dir = scratch.repository("app");
        commit_file(&dir, "site.css", "p { color: red }");
        commit_file(
            &dir,
            "page.html",
            "<link rel=stylesheet href=site.css><p>old</p>\n",
        );
        std::fs::remove_file(dir.join("site.css")).expect("remove");
        write(
            &dir,
            "page.html",
            "<link rel=stylesheet href=site.css><p>new</p>\n",
        );
        write(&dir, "notes.md", "# Hi\n");
        let state = read(&here(&dir)).expect("state");
        let span = Span::uncommitted(&dir, &state.head).expect("span");
        let [notes, page, _] = &state.uncommitted[..] else {
            panic!("{:?}", state.uncommitted);
        };
        let opened = open(&dir, &span, page).expect("open");
        let Side::Text(diff) = &opened.diff else {
            panic!("no diff");
        };
        assert_eq!(diff.count(DiffKind::Added), 1);
        let missing = |at: usize| opened.pages[at].as_ref().map(|page| page.missing().len());
        assert_eq!((missing(0), missing(1)), (Some(0), Some(1)));

        let opened = open(&dir, &span, notes).expect("open");
        assert!(matches!(opened.sides[0], Side::Missing) && opened.pages[0].is_none());
        assert!(matches!(&opened.diff, Side::Text(diff) if diff.count(DiffKind::Added) == 1));
        assert!(opened.pages[1].is_some());
    }

    #[test]
    fn models_use_the_name_and_buffer_of_each_revision() {
        let scratch = Scratch::new("models");
        let dir = scratch.repository("app");
        let gltf = r#"{"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}],
            "bufferViews":[{"buffer":0,"byteLength":36}],
            "buffers":[{"uri":"data%20file.bin","byteLength":36}]}"#;
        let buffer = |x: f32| {
            let bytes: Vec<_> = [0., 0., 0., x, 0., 0., 0., 1., 0.]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect();
            std::fs::write(dir.join("data file.bin"), bytes).expect("buffer");
            git(&dir, &["add", "data file.bin"]).expect("add");
        };
        buffer(1.);
        commit_file(&dir, "old.gltf", gltf);
        git(&dir, &["mv", "old.gltf", "new.GLTF"]).expect("rename");
        buffer(2.);
        git(&dir, &["commit", "-qm", "resize"]).expect("commit");
        buffer(3.);
        let span = Span::commit(&dir, "HEAD").expect("history");
        let files = changes(&dir, &span).expect("files");
        let file = files
            .iter()
            .find(|f| f.how == How::Renamed)
            .expect("rename");
        let width = |span, before| model(&dir, span, file, before).expect("model").high[0];
        assert_eq!(width(&span, true), 1.);
        assert_eq!(width(&span, false), 2.);
        assert_eq!(width(&Span::default(), false), 3.);
    }

    #[test]
    fn a_page_reaches_only_files_in_the_repository() {
        let at = |url: &str| inside(Path::new("docs/a"), url);
        assert_eq!(at("../b%20c.png?x").as_deref(), Some("docs/b c.png"));
        assert_eq!(at("/logo.svg").as_deref(), Some("logo.svg"));
        for url in [
            "../../../x",
            "https://x/y",
            "//x/y",
            "/../x",
            "%2e%2e/../../x",
            "/.git/config",
        ] {
            assert_eq!(at(url), None, "{url}");
        }
    }
}
