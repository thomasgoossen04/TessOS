//! `g1 src`: the source of one item, or an outline of a module. Private items can be named too, by
//! the module they are written in: `ui::layout::measure`.

use crate::find::{find_exact, split};
use crate::library::{ItemId, Library};
use crate::markdown::first_sentence;
use crate::parse::Kind;

/// Matches listed when a name is not unique.
const LISTED: usize = 40;

pub(crate) fn source(library: &Library, path: &str) -> Option<String> {
    let names = split(path);
    if let [name] = names.as_slice()
        && let Some(krate) = library.crates.iter().position(|c| c.block == *name)
    {
        return Some(outline(library, ItemId { krate, item: 0 }));
    }
    let mut found: Vec<ItemId> = find_exact(library, &names)
        .iter()
        .filter_map(|m| m.id())
        .collect();
    if found.is_empty() {
        found = internal(library, &names);
    }
    match found.as_slice() {
        [] => None,
        several if several.len() <= 3 => {
            let shown = several.iter().map(|id| show(library, *id));
            Some(shown.collect::<Vec<_>>().join("\n"))
        }
        several => {
            let mut out = format!("{} items match `{path}`:\n\n", several.len());
            for id in several.iter().take(LISTED) {
                out.push_str(&format!(
                    "g1 src {}  // {} {}\n",
                    library.internal_path(*id),
                    library.item(*id).kind.word(),
                    library.location(*id)
                ));
            }
            Some(out)
        }
    }
}

/// Items of any visibility whose path ends with `names`; the block can stand in front.
fn internal(library: &Library, names: &[String]) -> Vec<ItemId> {
    let Some(last) = names.last() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (krate, this) in library.crates.iter().enumerate() {
        let tail = match names {
            [first, rest @ ..] if *first == this.block && !rest.is_empty() => rest,
            _ => names,
        };
        for (item, candidate) in this.items.iter().enumerate() {
            if candidate.name != *last || matches!(candidate.kind, Kind::Impl | Kind::Use) {
                continue;
            }
            let id = ItemId { krate, item };
            let path = library.internal_path(id);
            let in_block = tail.len() < names.len();
            let tail = tail.join("::");
            if path == tail || path.ends_with(&format!("::{tail}")) {
                found.push((!in_block, id));
            }
        }
    }
    let scoped = found.iter().any(|(elsewhere, _)| !elsewhere);
    found.retain(|(elsewhere, _)| !(scoped && *elsewhere));
    found.into_iter().map(|(_, id)| id).collect()
}

fn show(library: &Library, id: ItemId) -> String {
    let item = library.item(id);
    if item.kind == Kind::Mod {
        return outline(library, id);
    }
    let mut out = format!("{}\n", library.location(id));
    let parent = library.item(ItemId {
        item: item.parent,
        ..id
    });
    if matches!(parent.kind, Kind::Impl | Kind::Trait) {
        out.push_str(&format!("in {}\n", parent.decl));
    }
    out.push_str(&format!("\n{}\n", library.source(id)));
    let impls = library.impls(id);
    if !impls.is_empty() {
        out.push_str("\nImpls:\n");
    }
    for block in impls {
        let decl = library.item(block).decl.replace('\n', " ");
        out.push_str(&format!("  {}  {decl}\n", library.location(block)));
    }
    out
}

/// What a module holds, private items included, with the line of each.
fn outline(library: &Library, id: ItemId) -> String {
    let krate = &library.crates[id.krate];
    let item = library.item(id);
    let file = match item.children.first() {
        Some(child) => &krate.files[krate.items[*child].file],
        None => library.file(id),
    };
    let mut out = format!("{} ({} lines)\n", file.path, file.text.lines().count());
    if !item.doc.is_empty() {
        out.push_str(&format!("\n{}\n", item.doc));
    }
    out.push('\n');
    outline_children(library, id, 0, &mut out);
    out.push_str(&format!(
        "\nSource of an item: g1 src {}::<item>\n",
        library.internal_path(id)
    ));
    out
}

fn outline_children(library: &Library, id: ItemId, depth: usize, out: &mut String) {
    for child in &library.item(id).children {
        let child = ItemId { item: *child, ..id };
        let item = library.item(child);
        if item.kind == Kind::Use {
            continue;
        }
        let file = library.file(child);
        let line = file.line(item.start);
        let decl = item.decl.split_whitespace().collect::<Vec<_>>().join(" ");
        let decl = if item.kind == Kind::Macro {
            format!("macro_rules! {}", item.name)
        } else {
            decl
        };
        let pad = "  ".repeat(depth);
        out.push_str(&format!("{line:5}  {pad}{decl}"));
        if item.kind == Kind::Mod {
            let summary = first_sentence(&item.doc);
            if !summary.is_empty() {
                out.push_str(&format!("  // {summary}"));
            }
        }
        out.push('\n');
        if matches!(item.kind, Kind::Impl | Kind::Trait) {
            outline_children(library, child, depth + 1, out);
        }
    }
}
