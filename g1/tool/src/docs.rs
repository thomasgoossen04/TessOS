//! `g1 docs`: the list of blocks, a block's overview, an item, or a guide page.

use g1::HashMap;

use crate::example;
use crate::find::{Match, find, whole};
use crate::lex::is_ident_char;
use crate::library::{Export, ItemId, Library, Target};
use crate::markdown::{Guides, Page, code_spans, first_sentence};
use crate::output::wrap;
use crate::parse::Kind;

/// Item kinds in the order a block's overview lists them, with their headings.
const GROUPS: [(&str, &[Kind]); 7] = [
    ("Modules", &[Kind::Mod]),
    (
        "Macros",
        &[Kind::Macro, Kind::AttributeMacro, Kind::DeriveMacro],
    ),
    ("Traits", &[Kind::Trait]),
    ("Structs", &[Kind::Struct, Kind::Union]),
    ("Enums", &[Kind::Enum]),
    ("Functions", &[Kind::Fn]),
    (
        "Types and constants",
        &[Kind::Type, Kind::Const, Kind::Static],
    ),
];

/// The answer to `g1 docs <path>`, or `None` when nothing has that name.
pub(crate) fn docs(library: &Library, guides: &Guides, path: Option<&str>) -> Option<String> {
    let Some(path) = path else {
        return Some(blocks(library));
    };
    if let Some(krate) = library.block(&crate::find::split(path).join("::")) {
        return Some(block(library, guides, krate));
    }
    if path.contains('#') || (path.contains('/') && !path.contains("::")) {
        let (key, section) = path.split_once('#').unwrap_or((path, ""));
        if let Some(page) = guides.page(key) {
            return guide(page, section);
        }
    }
    let found = find(library, path);
    match found.as_slice() {
        [] => guide(guides.page(path)?, ""),
        [one] => Some(item(library, guides, one)),
        several if same_name(several) => {
            let pages = several.iter().map(|m| item(library, guides, m));
            Some(pages.collect::<Vec<_>>().join("\n---\n\n"))
        }
        several => {
            let mut out = format!("{} items match `{path}`:\n\n", several.len());
            for m in several {
                out.push_str(&format!(
                    "g1 docs {}{}\n",
                    m.path,
                    note(&purpose(library, m))
                ));
            }
            Some(out)
        }
    }
}

/// Whether these are one name in different namespaces, such as a trait and its derive.
fn same_name(found: &[Match]) -> bool {
    found.len() <= 3 && found.iter().all(|m| m.path == found[0].path)
}

/// Every block, one line each.
pub(crate) fn blocks(library: &Library) -> String {
    let mut out = String::new();
    for krate in library.blocks() {
        let krate = &library.crates[krate];
        out.push_str(&format!("{:9} {}\n", krate.block, krate.description));
    }
    out
}

fn block(library: &Library, guides: &Guides, krate: usize) -> String {
    let this = &library.crates[krate];
    let name = &this.block;
    let mut out = if name == "core" {
        format!(
            "g1 (core {}): always included, at the root of `g1`\n",
            this.version
        )
    } else {
        format!("g1::{name} {}: features = [\"{name}\"]\n", this.version)
    };
    out.push_str(&format!("\n{}\n", clean(&this.items[0].doc)));

    let pages: Vec<&Page> = guides
        .pages
        .iter()
        .filter(|page| page.key.split('/').next() == Some(name))
        .collect();
    if !pages.is_empty() {
        out.push_str("\nGuides:\n");
    }
    for page in pages {
        let summary = note(&page.summary());
        out.push_str(&format!("  g1 docs {}{summary}\n", page.key));
    }
    out.push_str(&exports(library, guides, krate, ""));
    out.push_str(&format!(
        "\nDetails: g1 docs {name}::<Item>. Usage: g1 example {name}. How to work with it: g1 skill {name}\n"
    ));
    out
}

/// The items directly in a block or, with `prefix` as `store::`, in one of its modules.
fn exports(library: &Library, guides: &Guides, krate: usize, prefix: &str) -> String {
    let purposes = guides.purposes(&library.crates[krate].block);
    let here: Vec<&Export> = library
        .exports_of(krate)
        .filter(|export| {
            let name = export.path.strip_prefix(prefix);
            name.is_some_and(|name| !name.is_empty() && !name.contains("::"))
        })
        .collect();
    let mut out = String::new();
    for (heading, kinds) in GROUPS {
        let mut lines = Vec::new();
        for export in &here {
            if let Target::Item(id) = export.target
                && kinds.contains(&library.item(id).kind)
            {
                lines.push(format!("  {}\n", line(library, export, id, &purposes)));
            }
        }
        if !lines.is_empty() {
            lines.sort();
            out.push_str(&format!("\n{heading}:\n{}", lines.concat()));
        }
    }
    let external: Vec<String> = here
        .iter()
        .filter_map(|export| match &export.target {
            Target::External(path) => Some(format!("  {} = {path}\n", export.path)),
            Target::Item(_) => None,
        })
        .collect();
    if !external.is_empty() {
        out.push_str(&format!("\nFrom other crates:\n{}", external.concat()));
    }
    out
}

fn line(
    library: &Library,
    export: &Export,
    id: ItemId,
    purposes: &HashMap<String, String>,
) -> String {
    let item = library.item(id);
    let name = export.path.rsplit("::").next().unwrap_or("");
    let shown = match item.kind {
        Kind::Fn => {
            let line = one_line(&item.decl);
            line.split(" where ").next().unwrap_or(&line).to_string()
        }
        Kind::Macro => format!("{name}!"),
        Kind::AttributeMacro => format!("#[{name}]"),
        Kind::DeriveMacro => format!("#[derive({name})]"),
        _ => name.to_string(),
    };
    let mut summary = first_sentence(&item.doc);
    if summary.is_empty()
        && let Some(purpose) = purposes.get(name)
    {
        summary.clone_from(purpose);
    }
    if let Some(feature) = &export.feature {
        summary = format!("(feature `{feature}`) {summary}");
    }
    format!("{shown}{}", note(&summary))
}

fn note(text: &str) -> String {
    if text.is_empty() {
        String::new()
    } else {
        format!("  // {text}")
    }
}

/// What an item is for, in one sentence.
pub(crate) fn purpose(library: &Library, m: &Match) -> String {
    m.id()
        .map_or(String::new(), |id| first_sentence(&library.item(id).doc))
}

fn one_line(decl: &str) -> String {
    let line = decl.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = line
        .replace("( ", "(")
        .replace(", )", ")")
        .replace(",)", ")");
    line.strip_prefix("pub ").unwrap_or(&line).to_string()
}

fn item(library: &Library, guides: &Guides, m: &Match) -> String {
    let krate = m.export.krate;
    let block = &library.crates[krate].block;
    let name = if block == "core" {
        m.path.strip_prefix("core::").unwrap_or(&m.path)
    } else {
        &m.path
    };
    let Some(id) = m.id() else {
        let Target::External(path) = &m.export.target else {
            return String::new();
        };
        return format!("g1::{name} is `{path}`, re-exported from outside g1\n");
    };
    let item = library.item(id);
    let mut out = format!(
        "g1::{name} ({}) {}\n",
        item.kind.word(),
        library.location(id)
    );
    if let Some(feature) = &m.export.feature {
        out.push_str(&format!("Needs feature `{feature}` of g1-{block}.\n"));
    }
    out.push('\n');
    let doc = clean(&item.doc);
    let last = name.rsplit("::").next().unwrap_or(name);
    if !doc.is_empty() {
        out.push_str(&format!("{doc}\n\n"));
    } else if m.member.is_none()
        && let Some(purpose) = guides.purposes(block).get(last)
    {
        out.push_str(&format!("For: {purpose}\n\n"));
    }
    if item.kind == Kind::Mod {
        let prefix = format!("{}::", m.export.path);
        out.push_str(exports(library, guides, krate, &prefix).trim_start());
        return out;
    }
    if let Some(owner) = m.member.map(|id| ItemId {
        item: library.item(id).parent,
        ..id
    }) {
        out.push_str(&format!("{} {{\n", library.item(owner).decl));
        out.push_str(&format!("{}\n}}\n", indent(&item.decl)));
        return out;
    }
    out.push_str(&declaration(library, id));
    out.push_str(&traits(library, id));
    let mentions = mentions(guides, block, last);
    if !mentions.is_empty() {
        out.push_str(&format!("\nGuides: {}\n", mentions.join(", ")));
    }
    if example::is_used(library, m) {
        out.push_str(&format!("\nExample: g1 example {}\n", m.path));
    }
    out
}

/// The declaration with public members, followed by the inherent methods.
fn declaration(library: &Library, id: ItemId) -> String {
    let item = library.item(id);
    let mut out = item.decl.clone();
    let braces = match item.kind {
        Kind::Struct | Kind::Union => !item.decl.ends_with(';'),
        Kind::Enum | Kind::Trait => true,
        _ => false,
    };
    if braces {
        out.push_str(" {\n");
        out.push_str(&members(library, id, true));
        out.push('}');
    }
    out.push('\n');
    if item.kind == Kind::Trait {
        return out;
    }
    let mut blocks: Vec<(&str, String)> = Vec::new();
    for block in library.impls(id) {
        if !library.item(block).trait_path.is_empty() {
            continue;
        }
        let header = library.item(block).decl.as_str();
        let methods = members(library, block, false);
        match blocks.iter_mut().find(|(known, _)| *known == header) {
            Some((_, known)) => known.push_str(&methods),
            None => blocks.push((header, methods)),
        }
    }
    for (header, methods) in blocks {
        if !methods.is_empty() {
            out.push_str(&format!("\n{header} {{\n{methods}}}\n"));
        }
    }
    out
}

/// The public children of a type, trait or impl, indented; `full` keeps their whole docs.
fn members(library: &Library, id: ItemId, full: bool) -> String {
    let parent = library.item(id);
    let mut out = String::new();
    let mut plain = Vec::new();
    let mut private = false;
    for child in &parent.children {
        let item = &library.crates[id.krate].items[*child];
        if item.hidden || matches!(item.kind, Kind::Use) {
            continue;
        }
        if !item.public && parent.kind != Kind::Trait {
            private = true;
            continue;
        }
        if item.kind == Kind::Variant && item.doc.is_empty() && item.decl == item.name {
            plain.push(item.name.as_str());
            continue;
        }
        out.push_str(&flush(&mut plain));
        let doc = if full && parent.kind != Kind::Trait {
            clean(&item.doc)
        } else {
            first_sentence(&item.doc)
        };
        for line in doc.lines() {
            out.push_str(format!("    /// {line}").trim_end());
            out.push('\n');
        }
        let end = match item.kind {
            Kind::Field | Kind::Variant => ",",
            _ if item.decl.ends_with(';') => "",
            Kind::Fn if parent.kind == Kind::Trait && has_body(library, id, *child) => " { .. }",
            _ => ";",
        };
        let decl = item.decl.strip_prefix("pub ").unwrap_or(&item.decl);
        let decl = if parent.kind == Kind::Impl {
            decl
        } else {
            &item.decl
        };
        let decl = if end == "," {
            decl
        } else {
            decl.trim_end_matches(',')
        };
        out.push_str(&format!("{}{end}\n", indent(decl)));
    }
    out.push_str(&flush(&mut plain));
    if private && matches!(parent.kind, Kind::Struct | Kind::Union) {
        out.push_str("    // and private fields\n");
    }
    out
}

/// Writes undocumented plain variants together on as few lines as possible.
fn flush(plain: &mut Vec<&str>) -> String {
    let lines = wrap(plain, "    ");
    plain.clear();
    lines.iter().map(|line| format!("{line}\n")).collect()
}

fn has_body(library: &Library, id: ItemId, child: usize) -> bool {
    let child = ItemId { item: child, ..id };
    library.source(child).ends_with('}')
}

fn traits(library: &Library, id: ItemId) -> String {
    let item = library.item(id);
    let krate = &library.crates[id.krate];
    if item.kind == Kind::Trait {
        let blocks = library.impls_of_trait(id);
        let names = blocks.iter().map(|i| krate.items[*i].decl.as_str());
        let types: Vec<&str> = names
            .filter_map(|decl| decl.rsplit_once(" for ").map(|(_, name)| name))
            .collect();
        return joined("Implemented by", &types);
    }
    let mut names: Vec<&str> = item.derives.iter().map(String::as_str).collect();
    match item.declared_by {
        Some("error") => {
            names.extend([
                "Debug",
                "Display",
                "std::error::Error",
                "From for each `source`",
            ]);
        }
        Some(_) => names.extend([
            "Clone",
            "Copy",
            "Eq",
            "Hash",
            "Default",
            "the set operations of `g1 docs core/bitflags`",
        ]),
        None => {}
    }
    for block in library.impls(id) {
        let text = library.item(block).trait_text.as_str();
        if !text.is_empty() && !names.contains(&text) {
            names.push(text);
        }
    }
    joined("Implements", &names)
}

fn joined(label: &str, names: &[&str]) -> String {
    if names.is_empty() {
        return String::new();
    }
    let names: Vec<String> = names.iter().map(|name| one_line(name)).collect();
    format!("\n{label}: {}\n", names.join(", "))
}

/// Sections of the block's guides that show or explain `name`, the most relevant first.
fn mentions(guides: &Guides, block: &str, name: &str) -> Vec<String> {
    let mut found = Vec::new();
    for page in &guides.pages {
        if page.key.split('/').next() != Some(block) {
            continue;
        }
        for section in &page.sections {
            let mut fenced = false;
            let mut count = 0;
            for line in &page.lines[section.lines.start..section.own_end] {
                if line.trim_start().starts_with("```") {
                    fenced = !fenced;
                } else if fenced {
                    count += usize::from(has_word(line, name));
                } else {
                    count += code_spans(line).filter(|code| has_word(code, name)).count();
                }
            }
            if has_word(&section.title, name) {
                count += 100;
            }
            if count > 0 {
                let key = if section.level == 1 {
                    page.key.clone()
                } else {
                    format!("{}#{}", page.key, section.slug)
                };
                found.push((count, format!("g1 docs {key}")));
            }
        }
    }
    found.sort_by_key(|(count, _)| std::cmp::Reverse(*count));
    found.into_iter().take(3).map(|(_, key)| key).collect()
}

pub(crate) fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(i, _)| {
        !text[..i].ends_with(is_ident_char) && !text[i + word.len()..].starts_with(is_ident_char)
    })
}

fn guide(page: &Page, section: &str) -> Option<String> {
    let lines = if section.is_empty() {
        0..page.lines.len()
    } else {
        page.section(section)?.lines.clone()
    };
    let mut out = format!("{}:{}\n\n", page.path, lines.start + 1);
    let whole = section.is_empty();
    if whole && page.lines.len() > 60 {
        let slugs = page.sections.iter().filter(|s| s.level == 2);
        let slugs: Vec<String> = slugs.map(|s| format!("#{}", s.slug)).collect();
        out.push_str(&format!("Sections: {}\n\n", slugs.join(" ")));
    }
    out.push_str(&page.lines[lines].join("\n"));
    out.push('\n');
    Some(out)
}

/// The sections a page has, for when the one asked for does not exist.
pub(crate) fn sections(guides: &Guides, path: &str) -> Vec<String> {
    let Some((key, _)) = path.split_once('#') else {
        return Vec::new();
    };
    let sections = guides.page(key).map(|page| (&page.key, &page.sections));
    let Some((key, sections)) = sections else {
        return Vec::new();
    };
    sections
        .iter()
        .map(|section| format!("{key}#{}", section.slug))
        .collect()
}

fn indent(text: &str) -> String {
    let lines = text.lines().map(|line| format!("    {line}"));
    lines.collect::<Vec<_>>().join("\n")
}

/// A doc comment without the blocks that only show what is rejected.
fn clean(doc: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut skipping = false;
    for line in doc.lines() {
        if skipping {
            skipping = !line.starts_with("```");
        } else if line.starts_with("```") && line.contains("compile_fail") {
            skipping = true;
            end_sentence(&mut out);
        } else if !(line.is_empty() && out.last().is_some_and(|last| last.is_empty())) {
            out.push(line.to_string());
        }
    }
    out.join("\n").trim().to_string()
}

/// Turns the colon that introduced a left out block into a period.
fn end_sentence(lines: &mut [String]) {
    let last = lines.iter_mut().rev().find(|line| !line.is_empty());
    if let Some(last) = last
        && last.ends_with(':')
    {
        last.pop();
        last.push('.');
    }
}

/// Every public name of the library with its members, for searching.
pub(crate) fn all_matches(library: &Library) -> Vec<Match<'_>> {
    let mut all = Vec::new();
    for export in &library.exports {
        all.push(whole(library, export));
        all.extend(crate::find::members(library, export));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejected_code_is_left_out() {
        let doc = "Runs.\n\n```\nok();\n```\n\nNot this:\n\n```compile_fail\nbad();\n```\n\nEnd.";
        assert_eq!(clean(doc), "Runs.\n\n```\nok();\n```\n\nNot this.\n\nEnd.");
    }

    #[test]
    fn signatures_fit_on_one_line() {
        let decl = "pub fn run(\n    view: V,\n    options: AppOptions,\n) -> Result<(), Error>";
        assert_eq!(
            one_line(decl),
            "fn run(view: V, options: AppOptions) -> Result<(), Error>"
        );
    }

    #[test]
    fn words_are_whole() {
        assert!(has_word("a TextField.", "TextField"));
        assert!(!has_word("a TextFields", "TextField"));
        assert!(has_word("run_lock and run", "run"));
    }
}
