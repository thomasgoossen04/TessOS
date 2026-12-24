//! Finds what a path given on the command line names, and suggests names when there is nothing.

use std::collections::HashSet;

use crate::library::{Export, ItemId, Library, Target};
use crate::parse::Kind;

/// A public name, or a member of one: `ui::TextField`, `ui::TextField::new`.
#[derive(Clone)]
pub(crate) struct Match<'a> {
    pub(crate) path: String,
    pub(crate) export: &'a Export,
    pub(crate) member: Option<ItemId>,
}

impl Match<'_> {
    /// The item itself, unless it comes from a crate outside g1.
    pub(crate) fn id(&self) -> Option<ItemId> {
        self.member.or(match self.export.target {
            Target::Item(id) => Some(id),
            Target::External(_) => None,
        })
    }
}

/// Splits `g1::ui::TextField::new()`, `ui::TextField.new` or `g1_ui::shader!` into names.
pub(crate) fn split(path: &str) -> Vec<String> {
    let path = path.trim_start_matches("#[").replace(['.', '/'], "::");
    let end = path.find(['(', '<', '!', '[', ']']).unwrap_or(path.len());
    let names = path[..end].split("::").filter(|name| !name.is_empty());
    let mut names: Vec<String> = names.map(str::to_string).collect();
    if names.first().is_some_and(|name| name == "g1") {
        names.remove(0);
    }
    if let Some(first) = names.first_mut() {
        for prefix in ["g1_", "g1-"] {
            if let Some(block) = first.strip_prefix(prefix) {
                *first = block.to_string();
            }
        }
    }
    names
}

/// The public items `path` names. Without a block in front, all blocks are searched. When nothing
/// has exactly that path, items and members with its last name are returned.
pub(crate) fn find<'a>(library: &'a Library, path: &str) -> Vec<Match<'a>> {
    let names = split(path);
    let exact = find_exact(library, &names);
    if !exact.is_empty() {
        return exact;
    }
    let (block, rest) = in_block(library, &names);
    let Some(last) = rest.last() else {
        return Vec::new();
    };
    let candidates = || library.exports.iter().filter(|e| in_scope(block, e));
    let mut found: Vec<Match> = candidates()
        .filter(|export| export.path.rsplit("::").next() == Some(last))
        .map(|export| whole(library, export))
        .collect();
    if found.is_empty() && rest.len() == 1 {
        for export in candidates() {
            found.extend(members_named(library, export, last));
        }
    }
    distinct(found)
}

/// The public items with exactly this path.
pub(crate) fn find_exact<'a>(library: &'a Library, names: &[String]) -> Vec<Match<'a>> {
    let (block, rest) = in_block(library, names);
    let Some((last, parents)) = rest.split_last() else {
        return Vec::new();
    };
    let path = rest.join("::");
    let parent = parents.join("::");
    let mut found = Vec::new();
    for export in library.exports.iter().filter(|e| in_scope(block, e)) {
        if export.path == path {
            found.push(whole(library, export));
        } else if export.path == parent {
            found.extend(members_named(library, export, last));
        }
    }
    distinct(found)
}

/// The block that `names` starts with, and the names after it.
fn in_block<'n>(library: &Library, names: &'n [String]) -> (Option<usize>, &'n [String]) {
    match names.first().and_then(|name| library.block(name)) {
        Some(block) => (Some(block), &names[1..]),
        None => (None, names),
    }
}

fn in_scope(block: Option<usize>, export: &Export) -> bool {
    block.is_none_or(|block| block == export.krate)
}

pub(crate) fn whole<'a>(library: &Library, export: &'a Export) -> Match<'a> {
    Match {
        path: library.path_of(export),
        export,
        member: None,
    }
}

/// The members of `export`, with their paths.
pub(crate) fn members<'a>(library: &Library, export: &'a Export) -> Vec<Match<'a>> {
    let Target::Item(id) = export.target else {
        return Vec::new();
    };
    if library.item(id).kind == Kind::Mod {
        return Vec::new();
    }
    let path = library.path_of(export);
    let members = library.members(id).into_iter();
    members
        .map(|member| Match {
            path: format!("{path}::{}", library.item(member).name),
            export,
            member: Some(member),
        })
        .collect()
}

fn members_named<'a>(library: &Library, export: &'a Export, name: &str) -> Vec<Match<'a>> {
    let mut found = members(library, export);
    found.retain(|m| m.member.is_some_and(|id| library.item(id).name == name));
    found
}

/// Keeps the first path to each item, which is the one in its shortest module.
fn distinct(mut found: Vec<Match>) -> Vec<Match> {
    found.sort_by_key(|m| m.path.matches("::").count());
    let mut seen = HashSet::new();
    found.retain(|m| match m.id() {
        Some(id) => seen.insert(id),
        None => true,
    });
    found
}

/// Paths and guide keys that look like `path`, best first.
pub(crate) fn suggest(library: &Library, guides: &[&str], path: &str) -> Vec<String> {
    let names = split(path);
    let Some(last) = names.last() else {
        return Vec::new();
    };
    let wanted = last.to_lowercase();
    let mut scored = Vec::new();
    let mut consider = |candidate: String, name: &str| {
        let name = name.to_lowercase();
        let distance = edit_distance(&wanted, &name);
        let contains = wanted.len() >= 3
            && name.len() >= 3
            && (name.contains(&wanted) || wanted.contains(&name));
        if distance <= wanted.len() / 3 || contains {
            let elsewhere = names.len() > 1 && !candidate.starts_with(&names[0]);
            let member = candidate.matches("::").count() > 1;
            let far = usize::from(elsewhere) * 3 + usize::from(member);
            scored.push((distance + far, candidate));
        }
    };
    for krate in library.blocks() {
        let block = &library.crates[krate].block;
        consider(block.clone(), block);
    }
    for export in &library.exports {
        let name = export.path.rsplit("::").next().unwrap_or("");
        consider(library.path_of(export), name);
        for member in members(library, export) {
            consider(
                member.path.clone(),
                member.path.rsplit("::").next().unwrap_or(""),
            );
        }
    }
    for key in guides {
        consider((*key).to_string(), key.rsplit('/').next().unwrap_or(""));
    }
    scored.sort();
    scored.dedup();
    scored.into_iter().take(6).map(|(_, path)| path).collect()
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let substitute = diagonal + usize::from(x != *y);
            diagonal = row[j + 1];
            row[j + 1] = substitute.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_read_the_way_people_write_them() {
        for path in [
            "ui::TextField::new",
            "g1::ui::TextField::new()",
            "g1_ui::TextField.new",
            "ui/TextField::new<T>",
        ] {
            assert_eq!(split(path), ["ui", "TextField", "new"], "{path}");
        }
        assert_eq!(split("g1::error!"), ["error"]);
        assert_eq!(split("#[get]"), ["get"]);
    }

    #[test]
    fn distance_counts_edits() {
        assert_eq!(edit_distance("textfeild", "textfield"), 2);
        assert_eq!(edit_distance("", "ab"), 2);
    }
}
