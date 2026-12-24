//! `g1 example`: code that uses an item, taken from `examples/` and the tests of the crates.

use std::path::{Path, PathBuf};

use crate::docs::has_word;
use crate::find::{Match, find, split};
use crate::library::{Library, SourceFile, list, read, relative};
use crate::parse::{Item, Kind, dedent, parse_file};

/// Functions longer than this are cut down to the lines around each use.
const WHOLE: usize = 50;
/// Lines shown before and after a use in a long function.
const AROUND: usize = 8;
/// Uses printed in full; the others are listed.
const SHOWN: usize = 3;

/// How an item looks in code that uses it.
struct Needle<'a> {
    name: &'a str,
    kind: Option<Kind>,
    block: &'a str,
}

impl<'a> Needle<'a> {
    fn new(library: &'a Library, m: &'a Match) -> Needle<'a> {
        Needle {
            name: m.path.rsplit("::").next().unwrap_or(&m.path),
            kind: m.id().map(|id| library.item(id).kind),
            block: &library.crates[m.export.krate].block,
        }
    }

    fn is_in(&self, text: &str) -> bool {
        let name = self.name;
        match self.kind {
            Some(Kind::Macro) => text.contains(&format!("{name}!")),
            Some(Kind::AttributeMacro) => text.contains(&format!("#[{name}")),
            _ => has_word(text, name),
        }
    }

    /// Whether the file uses the block at all, so that a name from elsewhere is not taken for it.
    fn block_is_in(&self, file: &SourceFile) -> bool {
        let block = self.block;
        block == "core"
            || file.path.starts_with(&format!("examples/{block}/"))
            || file.text.contains(&format!("g1::{block}"))
            || file.text.contains(&format!("g1_{block}"))
    }
}

struct Usage {
    file: usize,
    /// 0-based lines of the function.
    lines: std::ops::Range<usize>,
    name: String,
}

/// The answer to `g1 example <path>`, or `None` when nothing has that name.
pub(crate) fn example(library: &Library, path: &str) -> Option<String> {
    let names = split(path);
    if let [name] = names.as_slice()
        && library.block(name).is_some()
    {
        return Some(overview(library, name));
    }
    let found = find(library, path);
    let first = found.first()?;
    let needle = Needle::new(library, first);
    let name = needle.name;
    let files = files(library, needle.block);
    let usages = usages(&files, &needle);
    if usages.is_empty() {
        return Some(format!(
            "No example or test uses `{name}`. Try: g1 docs {}, g1 search {name}\n",
            first.path
        ));
    }
    let mut out = String::new();
    for usage in usages.iter().take(SHOWN) {
        out.push_str(&excerpt(&files[usage.file], usage, &needle));
        out.push('\n');
    }
    if usages.len() > SHOWN {
        out.push_str("Also used in:\n");
    }
    for usage in usages.iter().skip(SHOWN).take(10) {
        let path = &files[usage.file].path;
        out.push_str(&format!(
            "  {path}:{} {}\n",
            usage.lines.start + 1,
            usage.name
        ));
    }
    Some(out)
}

/// Whether an example or test uses the item.
pub(crate) fn is_used(library: &Library, m: &Match) -> bool {
    let needle = Needle::new(library, m);
    !usages(&files(library, needle.block), &needle).is_empty()
}

/// The example's README and what each of its files holds.
fn overview(library: &Library, block: &str) -> String {
    let folder = library.root.join("examples").join(block);
    let mut out = read(&folder.join("README.md")).unwrap_or_default();
    out.push_str("\nFiles:\n");
    for path in rust_files(&folder) {
        let Ok(text) = read(&path) else {
            continue;
        };
        let (path, lines) = (relative(&library.root, &path), text.lines().count());
        out.push_str(&format!("  {path} ({lines} lines)\n"));
    }
    out.push_str(&format!("\nUses of one item: g1 example {block}::<Item>\n"));
    out
}

/// The files to search: the block's own example, the other examples, then the crates' tests.
fn files(library: &Library, block: &str) -> Vec<SourceFile> {
    let own = library.root.join("examples").join(block);
    let mut paths = rust_files(&own);
    let others = rust_files(&library.root.join("examples"));
    paths.extend(others.into_iter().filter(|path| !path.starts_with(&own)));
    paths.extend(rust_files(
        &library.root.join("crates").join(block).join("tests"),
    ));
    let read = |path: &PathBuf| {
        Some(SourceFile {
            path: relative(&library.root, path),
            text: read(path).ok()?,
        })
    };
    paths.iter().filter_map(read).collect()
}

fn rust_files(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for path in list(folder).unwrap_or_default() {
        if path.is_dir() {
            files.extend(rust_files(&path));
        } else if path.extension().is_some_and(|e| e == "rs") {
            files.push(path);
        }
    }
    files
}

/// The functions that use the item. Each file's shortest comes first, so an answer shows different
/// places before it shows more of the same one.
fn usages(files: &[SourceFile], needle: &Needle) -> Vec<Usage> {
    let mut ranked = Vec::new();
    for (file, source) in files.iter().enumerate() {
        if !needle.is_in(&source.text) || !needle.block_is_in(source) {
            continue;
        }
        let mut items = vec![Item::new(Kind::Mod, "", 0)];
        parse_file(&source.text, 0, 0, &mut items);
        let mut here: Vec<Usage> = items
            .iter()
            .filter(|item| {
                let code = matches!(item.kind, Kind::Fn | Kind::Const | Kind::Static);
                code && needle.is_in(&source.text[item.span.clone()])
            })
            .map(|item| Usage {
                file,
                lines: source.line(item.span.start) - 1..source.line(item.span.end),
                name: item.name.clone(),
            })
            .collect();
        here.sort_by_key(|usage| usage.lines.len());
        ranked.extend(here.into_iter().enumerate());
    }
    ranked.sort_by_key(|(rank, usage)| (*rank, usage.file));
    ranked.into_iter().map(|(_, usage)| usage).collect()
}

fn excerpt(file: &SourceFile, usage: &Usage, needle: &Needle) -> String {
    let lines: Vec<&str> = file.text.lines().collect();
    let mut out = format!("{}:{}\n", file.path, usage.lines.start + 1);
    if usage.lines.len() <= WHOLE {
        let start: usize = file
            .text
            .split_inclusive('\n')
            .take(usage.lines.start)
            .map(str::len)
            .sum();
        let length: usize = lines[usage.lines.clone()].iter().map(|l| l.len() + 1).sum();
        let first = lines[usage.lines.start];
        let start = start + first.len() - first.trim_start().len();
        let end = (start + length).min(file.text.len());
        let end = file.text[..end].rfind('\n').map_or(end, |i| i.max(start));
        out.push_str(&dedent(&file.text, start..end));
        out.push('\n');
        return out;
    }
    let mut keep = vec![false; usage.lines.len()];
    let mut uses = 0;
    for (i, line) in lines[usage.lines.clone()].iter().enumerate() {
        if needle.is_in(line) && uses < 3 {
            uses += 1;
            let end = (i + AROUND + 1).min(keep.len());
            keep[i.saturating_sub(AROUND)..end].fill(true);
        }
    }
    keep[0] = true;
    let mut skipped = false;
    for (line, keep) in lines[usage.lines.clone()].iter().zip(keep) {
        if keep {
            out.push_str(line);
            out.push('\n');
        } else if !skipped {
            out.push_str("    ...\n");
        }
        skipped = !keep;
    }
    out
}
