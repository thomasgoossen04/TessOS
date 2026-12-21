//! Finding files by name below a folder, as the owner types.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use g1::fs::EntryKind;

use crate::entry::{Entry, Kind};
use crate::paths;

/// Folders whose contents are made by programs, which a search and the index leave out.
pub(crate) const MADE: [&str; 9] = [
    "node_modules",
    "target",
    "__pycache__",
    ".git",
    ".cache",
    ".venv",
    "venv",
    ".cargo",
    ".rustup",
];
/// The most files shown.
pub(crate) const MOST: usize = 500;

/// How well `lower` fits the words of a query; lower is better, none when a word is missing.
/// `*.pdf` and `.pdf` ask for an ending, a kind such as `image` for files of it.
pub(crate) fn fit(words: &[String], entry_name: &str, kind: Kind) -> Option<u32> {
    let mut score = 0;
    for word in words {
        if let Some(wanted) = word.strip_prefix("type:") {
            if !kind.label().to_lowercase().starts_with(wanted) {
                return None;
            }
            continue;
        }
        if let Some(ending) = word.strip_prefix('*') {
            if !entry_name.ends_with(ending) {
                return None;
            }
            continue;
        }
        let at = entry_name.find(word.as_str())?;
        let starts_word = entry_name[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        score += match (at, starts_word) {
            (0, _) if entry_name.len() == word.len() => 0,
            (0, _) => 1,
            (_, true) => 2,
            _ => 4,
        };
    }
    Some(score)
}

pub(crate) fn words(query: &str) -> Vec<String> {
    query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

/// Walks `root` and hands over the best matches so far, last of all with `true`.
pub(crate) fn by_name(
    root: &Path,
    query: &str,
    hidden: bool,
    stop: &AtomicBool,
    mut found: impl FnMut(Vec<Entry>, bool),
) {
    let words = words(query);
    let mut best: Vec<(u32, usize, PathBuf)> = Vec::new();
    let mut told = std::time::Instant::now();
    let mut new = false;
    let mut walk = g1::fs::walk(root);
    while let Some(entry) = walk.next() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(entry) = entry else { continue };
        let name = entry.path.file_name().unwrap_or_default().to_string_lossy();
        let dir = entry.kind == EntryKind::Dir;
        if name.starts_with('.') && !hidden || dir && MADE.contains(&&*name) {
            if dir {
                walk.skip_dir();
            }
            continue;
        }
        let kind = if dir { Kind::Folder } else { Kind::of(&name) };
        if let Some(score) = fit(&words, &name.to_lowercase(), kind) {
            best.push((score, entry.depth, entry.path));
            new = true;
            if best.len() > MOST * 4 {
                best.sort();
                best.truncate(MOST);
            }
        }
        if new && told.elapsed().as_millis() > 150 {
            found(read(&mut best, root), false);
            told = std::time::Instant::now();
            new = false;
        }
    }
    found(read(&mut best, root), true);
}

fn read(best: &mut Vec<(u32, usize, PathBuf)>, root: &Path) -> Vec<Entry> {
    best.sort();
    best.truncate(MOST);
    best.iter()
        .filter_map(|(_, _, path)| with_place(path, root))
        .collect()
}

/// An entry that says in which folder it is, from `root` on when it is below it.
pub(crate) fn with_place(path: &Path, root: &Path) -> Option<Entry> {
    let mut entry = Entry::read(path).ok()?;
    let parent = path.parent()?;
    entry.note = match parent.strip_prefix(root) {
        Ok(rest) if rest.as_os_str().is_empty() => String::new(),
        Ok(rest) => rest.display().to_string(),
        Err(_) => paths::short(parent),
    };
    Some(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn better_fits_come_first() {
        let fit = |query: &str, name: &str| fit(&words(query), name, Kind::of(name));
        assert!(fit("tax", "tax") < fit("tax", "tax 2024.pdf"));
        assert!(fit("tax", "tax 2024.pdf") < fit("tax", "my-tax.pdf"));
        assert!(fit("tax", "my-tax.pdf") < fit("tax", "syntax.rs"));
        assert_eq!(fit("tax 2023", "tax 2024.pdf"), None);
        assert!(fit("tax *.pdf", "tax.pdf").is_some());
        assert!(fit("*.pdf", "tax.pdf.txt").is_none());
        assert!(fit("type:image", "a.png").is_some());
        assert!(fit("type:image", "a.txt").is_none());
    }

    #[test]
    fn walks_past_what_programs_make() {
        let dir = std::env::temp_dir().join(format!("tess-files-find-{}", std::process::id()));
        for sub in ["notes/old", "node_modules/x", ".secret"] {
            std::fs::create_dir_all(dir.join(sub)).expect("folder");
            std::fs::write(dir.join(sub).join("Budget.md"), "1").expect("file");
        }
        let stop = AtomicBool::new(false);
        let search = |hidden| {
            let mut last = Vec::new();
            by_name(&dir, "budget", hidden, &stop, |found, _| last = found);
            last
        };
        let found = search(false);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].note, "notes/old");
        assert_eq!(search(true).len(), 2);
        std::fs::remove_dir_all(dir).expect("clean up");
    }
}
