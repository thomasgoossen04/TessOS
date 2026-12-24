//! Checks over this repository itself: that the scanner understands every crate, and that the
//! names in guides, skills and READMEs exist.

use std::path::Path;

use crate::find::{find_exact, split};
use crate::lex::is_ident_char;
use crate::library::{Library, Target};
use crate::markdown::{Guides, Page};

/// Paths that a page shows as what not to write.
const COUNTEREXAMPLES: [&str; 1] = ["g1::gpu::resources::buffer::Buffer"];

fn root() -> &'static Path {
    let tool = Path::new(env!("CARGO_MANIFEST_DIR"));
    tool.parent().expect("the tool is in the repository")
}

fn library() -> Library {
    Library::open(root()).expect("the repository is readable")
}

#[test]
fn every_public_name_leads_to_an_item() {
    let library = library();
    let unresolved: Vec<String> = library
        .exports
        .iter()
        .filter(|export| match &export.target {
            Target::External(path) => !["nanoserde", "std::"]
                .iter()
                .any(|known| path.starts_with(known)),
            Target::Item(_) => false,
        })
        .map(|export| library.path_of(export))
        .collect();
    assert_eq!(unresolved, Vec::<String>::new());
    for krate in library.blocks() {
        let this = &library.crates[krate];
        assert!(library.exports_of(krate).count() > 0, "{}", this.block);
        for item in this.items.iter().filter(|item| item.public) {
            for import in &item.imports {
                let name = &import.name;
                let known = library
                    .exports_of(krate)
                    .any(|e| e.path == *name || e.path.ends_with(&format!("::{name}")));
                let internal = item.hidden || item.parent != 0 || import.glob;
                assert!(known || internal, "{}::{name} is not found", this.block);
            }
        }
    }
}

#[test]
fn names_in_guides_and_skills_exist() {
    let library = library();
    let guides = Guides::open(root()).expect("the guides are readable");
    let mut wrong = Vec::new();
    for page in guides.pages.iter().chain(&guides.skills) {
        for (i, line) in page.lines.iter().enumerate() {
            for path in paths(line) {
                if !exists(&library, &path) && !COUNTEREXAMPLES.contains(&path.as_str()) {
                    wrong.push(format!("{}:{}: {path}", page.path, i + 1));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "no such items:\n{}", wrong.join("\n"));
}

/// The commands in the skills and guides that name something must work.
#[test]
fn commands_in_guides_and_skills_work() {
    let library = library();
    let guides = Guides::open(root()).expect("the guides are readable");
    let session: Vec<&str> = include_str!("session.md").lines().collect();
    let pages = guides.pages.iter().chain(&guides.skills);
    let lines = pages.flat_map(|page: &Page| page.lines.iter().map(String::as_str));
    for line in lines.chain(session) {
        for command in crate::markdown::code_spans(line) {
            let command = command.strip_prefix("cargo ").unwrap_or(command);
            let words: Vec<&str> = command.split_whitespace().collect();
            let works = match words.as_slice() {
                [.., path] if path.contains('<') || *path == ".." => true,
                ["g1", "docs", path] => crate::docs::docs(&library, &guides, Some(path)).is_some(),
                ["g1", "src", path] => crate::source::source(&library, path).is_some(),
                ["g1", "example", path] => crate::example::example(&library, path).is_some(),
                ["g1", "skill", name] => guides.skill(name).is_some(),
                _ => true,
            };
            assert!(works, "`{command}` finds nothing");
        }
    }
}

/// The `g1::..` and `g1_<block>::..` paths in a line, with one level of braces taken apart.
fn paths(line: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (start, _) in line.match_indices("g1") {
        if line[..start].ends_with(|c: char| is_ident_char(c) || c == '-') {
            continue;
        }
        let rest = &line[start..];
        let end = rest.find(|c| !is_ident_char(c) && c != ':');
        let path = &rest[..end.unwrap_or(rest.len())];
        let Some(prefix) = path.strip_suffix("::") else {
            if path.contains("::") {
                found.push(path.trim_end_matches(':').to_string());
            }
            continue;
        };
        let after = &rest[path.len()..];
        if let Some(names) = after
            .strip_prefix('{')
            .and_then(|text| text.split('}').next())
            && !names.contains('{')
        {
            let names = names
                .split(',')
                .filter_map(|name| name.split_whitespace().next());
            found.extend(names.map(|name| format!("{prefix}::{name}")));
        }
    }
    found
}

/// Whether the path, or the item it is a member of, is public. Members can come from traits and
/// macros, so only the item is certain.
fn exists(library: &Library, path: &str) -> bool {
    let names = split(path);
    let hidden = names
        .iter()
        .any(|name| name.starts_with("__") || name == "self");
    if hidden || (names.len() == 1 && library.block(&names[0]).is_some()) {
        return true;
    }
    let owner = &names[..names.len().max(2) - 1];
    [names.as_slice(), owner]
        .iter()
        .any(|names| !find_exact(library, names).is_empty())
}
