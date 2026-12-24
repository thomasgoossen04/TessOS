//! Visiting every entry below a directory, parents before their contents, names in order.

use std::fs;
use std::path::{Path, PathBuf};

use crate::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Dir,
    /// A symbolic link that was not followed, or leads nowhere.
    Symlink,
    /// A socket, pipe or device.
    Other,
}

impl EntryKind {
    pub(crate) fn of(kind: fs::FileType) -> EntryKind {
        if kind.is_symlink() {
            EntryKind::Symlink
        } else if kind.is_dir() {
            EntryKind::Dir
        } else if kind.is_file() {
            EntryKind::File
        } else {
            EntryKind::Other
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The walked directory joined with the way to the entry.
    pub path: PathBuf,
    pub kind: EntryKind,
    /// `1` for what lies directly in the walked directory.
    pub depth: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WalkOptions {
    /// The greatest `depth` to visit; `None` for all.
    pub max_depth: Option<usize>,
    /// Treats a link as what it points to. A link back to a directory being walked is not entered.
    pub follow_links: bool,
}

/// The entries below a directory, read as the iteration goes. An error is about one directory or
/// entry; the walk goes on after it.
#[derive(Debug)]
pub struct Walk {
    options: WalkOptions,
    /// The directory to read before the next entry, and its depth.
    enter: Option<(PathBuf, usize)>,
    /// What remains of each directory on the way down, last first.
    levels: Vec<Level>,
}

#[derive(Debug)]
struct Level {
    /// The directory with links resolved, when links are followed.
    real: Option<PathBuf>,
    entries: Vec<Result<Entry, (PathBuf, std::io::Error)>>,
}

/// Every entry below `root`, without following links. `root` itself is left out.
pub fn walk(root: impl Into<PathBuf>) -> Walk {
    walk_with(root, WalkOptions::default())
}

pub fn walk_with(root: impl Into<PathBuf>, options: WalkOptions) -> Walk {
    Walk {
        options,
        enter: (options.max_depth != Some(0)).then(|| (root.into(), 0)),
        levels: Vec::new(),
    }
}

impl Walk {
    /// After a directory was returned: leaves out what is in it.
    pub fn skip_dir(&mut self) {
        self.enter = None;
    }

    fn read(&mut self, dir: &Path, depth: usize) -> Result<(), Error> {
        let fail = |cause| Error::io(dir, cause);
        let real = match self.options.follow_links {
            true => Some(fs::canonicalize(dir).map_err(fail)?),
            false => None,
        };
        if real.is_some() && self.levels.iter().any(|level| level.real == real) {
            return Ok(());
        }
        let mut found: Vec<_> = fs::read_dir(dir)
            .map_err(fail)?
            .collect::<Result<_, _>>()
            .map_err(fail)?;
        found.sort_by_key(|entry| std::cmp::Reverse(entry.file_name()));
        let entries = found
            .into_iter()
            .map(|found| {
                let path = found.path();
                let kind = found.file_type().map_err(|e| (path.clone(), e))?;
                let mut kind = EntryKind::of(kind);
                if kind == EntryKind::Symlink
                    && self.options.follow_links
                    && let Ok(target) = fs::metadata(&path)
                {
                    kind = EntryKind::of(target.file_type());
                }
                let depth = depth + 1;
                Ok(Entry { path, kind, depth })
            })
            .collect();
        self.levels.push(Level { real, entries });
        Ok(())
    }
}

impl Iterator for Walk {
    type Item = Result<Entry, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some((dir, depth)) = self.enter.take()
            && let Err(error) = self.read(&dir, depth)
        {
            return Some(Err(error));
        }
        loop {
            let level = self.levels.last_mut()?;
            let Some(next) = level.entries.pop() else {
                self.levels.pop();
                continue;
            };
            let entry = match next {
                Ok(entry) => entry,
                Err((path, cause)) => return Some(Err(Error::io(&path, cause))),
            };
            let deeper = self.options.max_depth.is_none_or(|max| entry.depth < max);
            if entry.kind == EntryKind::Dir && deeper {
                self.enter = Some((entry.path.clone(), entry.depth));
            }
            return Some(Ok(entry));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temp::Temp;

    fn tree(name: &str) -> Temp {
        let temp = Temp::new(name);
        temp.write("b.txt", "");
        temp.write("a/inner/deep.txt", "");
        temp.write("a/one.txt", "");
        temp
    }

    fn names(temp: &Temp, walk: Walk) -> Vec<String> {
        walk.map(|entry| {
            let path = entry.expect("readable").path;
            let inside = path.strip_prefix(&temp.0).expect("below the root");
            let parts: Vec<_> = inside.iter().map(|p| p.to_string_lossy()).collect();
            parts.join("/")
        })
        .collect()
    }

    #[test]
    fn parents_come_first_and_names_are_in_order() {
        let temp = tree("walk");
        let all = ["a", "a/inner", "a/inner/deep.txt", "a/one.txt", "b.txt"];
        assert_eq!(names(&temp, walk(&temp.0)), all);
    }

    #[test]
    fn depth_and_skipping_prune_the_walk() {
        let temp = tree("walk-prune");
        let shallow = WalkOptions {
            max_depth: Some(1),
            ..WalkOptions::default()
        };
        assert_eq!(names(&temp, walk_with(&temp.0, shallow)), ["a", "b.txt"]);

        let mut walker = walk(&temp.0);
        let first = walker.next().expect("has entries").expect("readable");
        assert_eq!((first.kind, first.depth), (EntryKind::Dir, 1));
        walker.skip_dir();
        assert_eq!(names(&temp, walker), ["b.txt"]);
    }

    #[test]
    fn a_missing_root_is_one_error() {
        let results: Vec<_> = walk("/no/such/directory").collect();
        assert!(matches!(results.as_slice(), [Err(_)]));
    }

    #[test]
    #[cfg(unix)]
    fn links_are_followed_only_when_asked_and_never_in_a_circle() {
        let temp = tree("walk-links");
        std::os::unix::fs::symlink(&temp.0, temp.0.join("a/up")).expect("links");
        assert!(walk(&temp.0).any(|e| e.expect("readable").kind == EntryKind::Symlink));
        let follow = WalkOptions {
            follow_links: true,
            ..WalkOptions::default()
        };
        let followed = names(&temp, walk_with(&temp.0, follow));
        assert!(followed.contains(&"a/up".to_owned()), "{followed:?}");
        assert_eq!(followed.len(), 6);
    }
}
