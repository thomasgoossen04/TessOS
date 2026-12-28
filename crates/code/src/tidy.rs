//! What a project takes on the disk that nobody needs: build folders, and worktrees of closed agents.

use g1::uic::tr;
use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::git::{command, git, output};
use crate::project::{Project, Store};

/// How long nothing may have changed in a build folder before it is emptied without being asked.
const IDLE: Duration = Duration::from_mins(10);
/// Where a build folder goes inside git's own folder while it is deleted, so that a build that starts
/// meanwhile gets a new one.
const TRASH: &str = "tess-code-trash";

/// Which build folders are emptied without being asked.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Rules {
    pub names: Vec<String>,
    /// The size a folder may have, or `None` to leave them all alone.
    pub limit: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BuildFolder {
    pub project: String,
    /// The agent whose worktree it is in, or empty for the project's own folder.
    pub agent: String,
    pub checkout: PathBuf,
    pub path: PathBuf,
    pub bytes: u64,
}

/// The worktrees of an agent that was closed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Leftover {
    pub project: String,
    pub agent: String,
    pub bytes: u64,
    /// The work that would be lost with them.
    pub work: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Survey {
    pub build: Vec<BuildFolder>,
    pub leftovers: Vec<Leftover>,
}

impl Survey {
    pub(crate) fn sample() -> Survey {
        let home = Path::new("/home/alex/Dev/garden");
        let build = |agent: &str, bytes| BuildFolder {
            project: "garden".into(),
            agent: agent.into(),
            checkout: home.into(),
            path: home.join("target"),
            bytes,
        };
        let leftover = |agent: &str, bytes, work: &[&str]| Leftover {
            project: "garden".into(),
            agent: agent.into(),
            bytes,
            work: work.iter().map(|&line| line.into()).collect(),
        };
        Survey {
            build: vec![build("", 38_200_000_000), build("codex", 9_400_000_000)],
            leftovers: vec![
                leftover("claude-5", 11_300_000_000, &[]),
                leftover(
                    "claude-6",
                    62_000_000,
                    &["Not merged: 1 commit of code/claude-6"],
                ),
            ],
        }
    }
}

/// Measures the build folders and the worktrees that were left. This can take some seconds.
pub(crate) fn survey(store: &Store, projects: &[Project], names: &[String]) -> Survey {
    let mut found = Survey::default();
    for project in projects {
        let left = store.leftovers(project);
        let mut checkouts: Vec<(String, PathBuf)> = Vec::new();
        for folder in &project.folders {
            checkouts.push((String::new(), folder.path.clone()));
            let agents = project.agents.iter().skip(1).map(|agent| &agent.name);
            for agent in agents {
                let tree = store.worktree(&project.id, agent, folder);
                checkouts.push((agent.clone(), tree));
            }
        }
        for (agent, checkout) in checkouts {
            for path in build_folders(&checkout, names) {
                found.build.push(BuildFolder {
                    project: project.id.clone(),
                    agent: agent.clone(),
                    checkout: checkout.clone(),
                    bytes: measure(&path).0,
                    path,
                });
            }
        }
        for agent in left {
            found.leftovers.push(Leftover {
                project: project.id.clone(),
                bytes: measure(&store.worktrees(&project.id, &agent)).0,
                work: store.unmerged_work(project, &agent),
                agent,
            });
        }
    }
    found
        .build
        .sort_by_key(|folder| std::cmp::Reverse(folder.bytes));
    found
}

/// Removes what `survey` found and nobody needs. Returns a line for each thing that is gone.
pub(crate) fn clean(
    store: &Store,
    projects: &[Project],
    survey: &Survey,
    rules: &Rules,
) -> Vec<String> {
    let mut gone = Vec::new();
    for left in survey.leftovers.iter().filter(|left| left.work.is_empty()) {
        let project = projects.iter().find(|project| project.id == left.project);
        // An agent can have the name again by now.
        let Some(project) = project.filter(|p| p.agents.iter().all(|a| a.name != left.agent))
        else {
            continue;
        };
        if !is_used(&store.worktrees(&project.id, &left.agent))
            && store.remove_worktrees(project, &left.agent).is_empty()
        {
            gone.push(tr!(
                "the worktree of {agent} ({size})",
                agent = left.agent,
                size = size(left.bytes)
            ));
        }
    }
    for folder in &survey.build {
        if rules.limit.is_some_and(|limit| folder.bytes > limit)
            && let Ok(bytes) = empty(folder, &rules.names, IDLE)
        {
            gone.push(format!("{} ({})", folder.path.display(), size(bytes)));
        }
    }
    gone
}

/// Deletes a build folder, unless a program uses it or it changed less than `idle` ago. Returns how
/// large it was.
pub(crate) fn empty(folder: &BuildFolder, names: &[String], idle: Duration) -> Result<u64, String> {
    let path = &folder.path;
    let shown = path.display();
    if !build_folders(&folder.checkout, names).contains(path) {
        return Err(tr!(
            "{folder} isn't a build folder any more.",
            folder = shown
        ));
    }
    let (bytes, changed) = measure(path);
    let since = changed.and_then(|changed| SystemTime::now().duration_since(changed).ok());
    if !idle.is_zero() && since.is_none_or(|since| since < idle) {
        return Err(tr!("{folder} changed a moment ago.", folder = shown));
    }
    if is_used(path) {
        return Err(tr!(
            "A program uses {folder}. Try again when it is done.",
            folder = shown
        ));
    }
    let own = git(&folder.checkout, &["rev-parse", "--absolute-git-dir"])?;
    let trash = Path::new(&own).join(TRASH);
    delete(&trash)?;
    // The checkout and git's folder can be on different file systems.
    let at = std::fs::rename(path, &trash).map_or(path, |()| &trash);
    delete(at)?;
    Ok(bytes)
}

fn delete(dir: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if dir.exists() => Err(tr!(
            "can't delete {path}: {error}",
            path = dir.display(),
            error = e
        )),
        _ => Ok(()),
    }
}

/// The folders in `checkout` with one of `names` that git ignores as a whole.
fn build_folders(checkout: &Path, names: &[String]) -> Vec<PathBuf> {
    if names.is_empty() || !checkout.join(".git").exists() {
        return Vec::new();
    }
    let list = [
        "ls-files",
        "-z",
        "--others",
        "--ignored",
        "--exclude-standard",
        "--directory",
    ];
    let list = output(command(checkout, &list), &[]).unwrap_or_default();
    String::from_utf8_lossy(&list)
        .split('\0')
        .filter_map(|line| line.strip_suffix('/'))
        .map(|line| checkout.join(line))
        .filter(|path| {
            let name = path.file_name().and_then(|name| name.to_str());
            name.is_some_and(|name| names.iter().any(|n| n == name)) && !path.is_symlink()
        })
        .collect()
}

/// What `dir` takes on the disk, and when something in it last changed.
fn measure(dir: &Path) -> (u64, Option<SystemTime>) {
    let mut bytes = 0;
    let mut changed = None;
    // Cargo gives many files two names.
    let mut linked = HashSet::new();
    let mut open = vec![dir.to_owned()];
    while let Some(dir) = open.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(about) = entry.metadata() else {
                continue;
            };
            changed = changed.max(about.modified().ok());
            if about.is_dir() {
                open.push(entry.path());
            } else if about.nlink() == 1 || linked.insert((about.dev(), about.ino())) {
                bytes += about.blocks() * 512;
            }
        }
    }
    (bytes, changed)
}

/// Whether a program of the owner's runs from `dir`, works in it or has a file in it open.
fn is_used(dir: &Path) -> bool {
    let Ok(dir) = dir.canonicalize() else {
        return false;
    };
    let is_inside = |link: PathBuf| std::fs::read_link(link).is_ok_and(|to| to.starts_with(&dir));
    let processes = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    processes.map(|process| process.path()).any(|process| {
        let files = std::fs::read_dir(process.join("fd"));
        let mut files = files.into_iter().flatten().flatten();
        is_inside(process.join("exe"))
            || is_inside(process.join("cwd"))
            || files.any(|file| is_inside(file.path()))
    })
}

pub(crate) fn size(bytes: u64) -> String {
    match bytes {
        1_000_000_000.. => format!("{:.1} GB", bytes as f64 / 1e9),
        _ => format!("{} MB", bytes.div_ceil(1_000_000)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::{Scratch, commit};
    use crate::kind::Kind;
    use crate::project::Agent;

    fn names() -> Vec<String> {
        vec!["target".into(), "docs".into(), "src".into()]
    }

    fn fill(dir: &Path) {
        std::fs::create_dir_all(dir.join("debug")).expect("folder");
        std::fs::write(dir.join("debug/app"), vec![7; 300_000]).expect("file");
        std::fs::hard_link(dir.join("debug/app"), dir.join("again")).expect("link");
    }

    #[test]
    fn only_folders_git_ignores_are_emptied_and_none_that_is_used() {
        let scratch = Scratch::new("tidy");
        let app = scratch.repository("app");
        commit(&app, ".gitignore", "target\n/docs\n");
        for dir in ["target", "docs", "src", "inner/target"] {
            fill(&app.join(dir));
        }
        // Something of `docs` is in the repository, and `src` isn't ignored.
        git(&app, &["add", "-f", "docs/again"]).expect("add");
        let found = build_folders(&app, &names());
        assert_eq!(found, [app.join("inner/target"), app.join("target")]);
        let (bytes, changed) = measure(&found[1]);
        assert!(
            changed.is_some() && (4096..600_000).contains(&bytes),
            "{bytes}"
        );

        let folder = |path: &str| BuildFolder {
            project: "app".into(),
            agent: String::new(),
            checkout: app.clone(),
            path: app.join(path),
            bytes,
        };
        assert!(empty(&folder("src"), &names(), Duration::ZERO).is_err());
        assert!(empty(&folder("docs"), &names(), Duration::ZERO).is_err());
        let recent = empty(&folder("target"), &names(), IDLE);
        assert!(recent.expect_err("recent").contains("a moment ago"));
        let open = std::fs::File::open(app.join("target/debug/app")).expect("open");
        let used = empty(&folder("target"), &names(), Duration::ZERO);
        assert!(used.expect_err("used").contains("A program uses"));
        drop(open);
        assert_eq!(
            empty(&folder("target"), &names(), Duration::ZERO),
            Ok(bytes)
        );
        assert!(!app.join("target").exists() && !app.join(".git").join(TRASH).exists());
        assert!(app.join("src/again").exists() && app.join("docs/debug/app").exists());
    }

    #[test]
    fn worktrees_of_closed_agents_go_once_their_work_is_merged() {
        let scratch = Scratch::new("leftovers");
        let store = Store {
            root: scratch.0.join("data"),
        };
        let app = scratch.repository("app");
        commit(&app, ".gitignore", "target\n");
        let mut project = store.create("", &app).expect("project");
        let agent = |name: &str| Agent {
            name: name.into(),
            kind: Kind::Claude,
            session: "s".into(),
            model: String::new(),
            started: true,
            width: 0.5,
            away: None,
        };
        project.agents = vec![agent("one"), agent("two")];
        for name in ["two", "three", "four"] {
            store.make_worktrees(&project, name).expect("worktrees");
        }
        let tree = |name: &str| store.worktrees(&project.id, name).join("app");
        commit(&tree("three"), "work", "x");
        fill(&tree("four").join("target"));
        fill(&tree("two").join("target"));

        let projects = [project.clone()];
        let look = || survey(&store, &projects, &names());
        let found = look();
        let left: Vec<(&str, usize)> = found
            .leftovers
            .iter()
            .map(|left| (left.agent.as_str(), left.work.len()))
            .collect();
        assert_eq!(left, [("four", 0), ("three", 1)]);
        assert_eq!(found.build.len(), 1);
        assert_eq!(found.build[0].agent, "two");

        let rules = |limit| Rules {
            names: names(),
            limit,
        };
        // The build folder is over the limit but was just written.
        let gone = clean(&store, &projects, &found, &rules(Some(1)));
        assert_eq!(gone.len(), 1, "{gone:?}");
        assert!(tree("two").join("target").exists() && !tree("four").exists());
        let old = SystemTime::now() - IDLE * 2;
        for path in ["debug/app", "debug", "again"] {
            let path = tree("two").join("target").join(path);
            let file = std::fs::File::open(path).expect("open");
            file.set_modified(old).expect("time");
        }
        assert!(clean(&store, &projects, &look(), &rules(None)).is_empty());
        assert_eq!(clean(&store, &projects, &look(), &rules(Some(1))).len(), 1);
        assert!(tree("two").exists() && !tree("two").join("target").exists());

        crate::git::merge(&app, "code/three").expect("merge");
        // Commits that no branch has would be lost as well.
        git(&tree("three"), &["checkout", "-q", "--detach"]).expect("detach");
        commit(&tree("three"), "loose", "x");
        assert!(clean(&store, &projects, &look(), &rules(None)).is_empty());
        store.discard(&project, "three").expect("discarded");
        assert!(look().leftovers.is_empty());
        assert!(!crate::git::has_branch(&app, "code/three"));
    }
}
