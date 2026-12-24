//! Reads the items of a Rust file: names, visibility, doc comments, signatures and positions.
//! Function bodies are skipped, and anything unknown is stepped over one token at a time.
//! `error!` and `bitflags!` hold ordinary declarations, so their contents are read as items.

use std::ops::Range;

use crate::lex::{Token, TokenKind, tokenize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    Mod,
    Struct,
    Enum,
    Union,
    Trait,
    Type,
    Fn,
    Macro,
    AttributeMacro,
    DeriveMacro,
    Const,
    Static,
    Field,
    Variant,
    Impl,
    Use,
}

impl Kind {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Kind::Mod => "mod",
            Kind::Struct => "struct",
            Kind::Enum => "enum",
            Kind::Union => "union",
            Kind::Trait => "trait",
            Kind::Type => "type",
            Kind::Fn => "fn",
            Kind::Macro => "macro",
            Kind::AttributeMacro => "attribute",
            Kind::DeriveMacro => "derive",
            Kind::Const => "const",
            Kind::Static => "static",
            Kind::Field => "field",
            Kind::Variant => "variant",
            Kind::Impl => "impl",
            Kind::Use => "use",
        }
    }

    pub(crate) fn is_type(self) -> bool {
        matches!(
            self,
            Kind::Struct | Kind::Enum | Kind::Union | Kind::Trait | Kind::Type
        )
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Import {
    pub(crate) path: Vec<String>,
    /// The name it has here; empty for a glob.
    pub(crate) name: String,
    pub(crate) glob: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub(crate) kind: Kind,
    pub(crate) name: String,
    /// `pub` without a restriction, or part of something that has no visibility of its own.
    pub(crate) public: bool,
    pub(crate) hidden: bool,
    pub(crate) exported_macro: bool,
    pub(crate) doc: String,
    /// The signature without a body; for types and traits, the part before the braces.
    pub(crate) decl: String,
    pub(crate) derives: Vec<String>,
    /// The Cargo feature a `#[cfg(feature = "..")]` on the item asks for.
    pub(crate) feature: Option<String>,
    /// Which of g1's macros declared the item: `error` or `bitflags`.
    pub(crate) declared_by: Option<&'static str>,
    pub(crate) file: usize,
    /// Bytes of the whole item, from its first doc comment or attribute.
    pub(crate) span: Range<usize>,
    /// Byte where the declaration itself starts.
    pub(crate) start: usize,
    pub(crate) parent: usize,
    pub(crate) children: Vec<usize>,
    /// `mod name;`, whose items are in another file.
    pub(crate) external: bool,
    pub(crate) imports: Vec<Import>,
    /// For an impl: the path of the type, and the trait's path and text.
    pub(crate) self_path: Vec<String>,
    pub(crate) trait_path: Vec<String>,
    pub(crate) trait_text: String,
}

impl Item {
    pub(crate) fn new(kind: Kind, name: &str, file: usize) -> Item {
        Item {
            kind,
            name: name.to_string(),
            public: false,
            hidden: false,
            exported_macro: false,
            doc: String::new(),
            decl: String::new(),
            derives: Vec::new(),
            feature: None,
            declared_by: None,
            file,
            span: 0..0,
            start: 0,
            parent: 0,
            children: Vec::new(),
            external: false,
            imports: Vec::new(),
            self_path: Vec::new(),
            trait_path: Vec::new(),
            trait_text: String::new(),
        }
    }
}

/// Adds the items of `text` to `items` as children of `parent`, and the file's `//!` comment as the
/// parent's doc.
pub(crate) fn parse_file(text: &str, file: usize, parent: usize, items: &mut Vec<Item>) {
    let tokens = tokenize(text);
    let end = tokens.len();
    let mut parser = Parser {
        text,
        tokens,
        file,
        items,
        declared_by: None,
    };
    parser.items(0..end, parent);
}

/// What stands before an item: its doc comments, attributes and visibility.
#[derive(Default)]
struct Prefix {
    doc: Vec<String>,
    derives: Vec<String>,
    feature: Option<String>,
    hidden: bool,
    test: bool,
    exported_macro: bool,
    public: bool,
    proc_macro: Option<(Kind, Option<String>)>,
}

struct Parser<'a> {
    text: &'a str,
    tokens: Vec<Token>,
    file: usize,
    items: &'a mut Vec<Item>,
    declared_by: Option<&'static str>,
}

impl Parser<'_> {
    fn word(&self, i: usize) -> &str {
        self.tokens
            .get(i)
            .map_or("", |token| &self.text[token.start..token.end])
    }

    fn kind(&self, i: usize) -> Option<TokenKind> {
        self.tokens.get(i).map(|token| token.kind)
    }

    /// The token after `i`, or after the group that `i` opens.
    fn after(&self, i: usize) -> usize {
        match self.tokens.get(i) {
            Some(token) if token.kind == TokenKind::Open => token.close + 1,
            _ => i + 1,
        }
    }

    /// The index of the first token in `words` outside any group, or `end`.
    fn find(&self, mut i: usize, end: usize, words: &[&str]) -> usize {
        while i < end && !words.contains(&self.word(i)) {
            i = self.after(i);
        }
        i.min(end)
    }

    /// Skips `<...>` when `i` is at one.
    fn skip_generics(&self, mut i: usize, end: usize) -> usize {
        if self.word(i) != "<" {
            return i;
        }
        let mut depth = 0;
        while i < end {
            match self.word(i) {
                "<" => depth += 1,
                ">" if !self.is_arrow(i) => {
                    depth -= 1;
                    if depth == 0 {
                        return i + 1;
                    }
                }
                _ => {}
            }
            i = self.after(i);
        }
        end
    }

    /// Whether the `>` at `i` is the end of `->` or `=>`.
    fn is_arrow(&self, i: usize) -> bool {
        i > 0
            && matches!(self.word(i - 1), "-" | "=")
            && self.tokens[i - 1].end == self.tokens[i].start
    }

    /// Source from token `from` up to token `to`, with the first line's indentation removed.
    fn source(&self, from: usize, to: usize) -> String {
        if from >= to {
            return String::new();
        }
        dedent(self.text, self.tokens[from].start..self.tokens[to - 1].end)
    }

    fn push(&mut self, parent: usize, item: Item) -> usize {
        let id = self.items.len();
        self.items.push(Item { parent, ..item });
        self.items[parent].children.push(id);
        id
    }

    fn items(&mut self, range: Range<usize>, parent: usize) {
        let mut i = range.start;
        while i < range.end {
            i = self.item(i, range.end, parent).max(i + 1);
        }
    }

    /// Reads one item at `first` and returns the index after it.
    fn item(&mut self, first: usize, end: usize, parent: usize) -> usize {
        let (mut prefix, at) = self.prefix(first, end, parent);
        let mut i = self.after_visibility(at);
        while matches!(
            self.word(i),
            "const" | "async" | "unsafe" | "extern" | "default" | "safe"
        ) {
            let next = if self.word(i) == "extern" && self.kind(i + 1) == Some(TokenKind::Literal) {
                i + 2
            } else {
                i + 1
            };
            if !matches!(
                self.word(next),
                "const" | "async" | "unsafe" | "extern" | "fn" | "impl" | "trait" | "mod" | "safe"
            ) {
                break;
            }
            i = next;
        }
        let name = self.word(i + 1).trim_start_matches("r#").to_string();
        let start = self.tokens.get(at).map_or(self.text.len(), |t| t.start);
        let mut item = Item::new(Kind::Fn, &name, self.file);
        item.start = start;
        item.declared_by = self.declared_by;
        let next = match self.word(i) {
            "fn" => {
                if let Some((kind, derive)) = prefix.proc_macro.take() {
                    item.kind = kind;
                    item.name = derive.unwrap_or(name);
                }
                let stop = self.find(i, end, &["{", ";"]);
                item.decl = match item.kind {
                    Kind::Macro => format!("{}!", item.name),
                    Kind::AttributeMacro => format!("#[{}]", item.name),
                    Kind::DeriveMacro => format!("#[derive({})]", item.name),
                    _ => self.source(at, stop),
                };
                self.after(stop)
            }
            "struct" | "union" => {
                item.kind = if self.word(i) == "struct" {
                    Kind::Struct
                } else {
                    Kind::Union
                };
                let after_name = self.skip_generics(i + 2, end);
                if self.word(after_name) == "(" {
                    let stop = self.find(after_name, end, &[";"]);
                    item.decl = format!("{};", self.source(at, stop));
                    stop + 1
                } else {
                    let stop = self.find(after_name, end, &["{", ";"]);
                    item.decl = self.source(at, stop);
                    if self.word(stop) == ";" {
                        item.decl.push(';');
                    }
                    self.finish(
                        item,
                        prefix,
                        first,
                        self.after(stop),
                        parent,
                        |parser, id| {
                            parser.fields(stop, id);
                        },
                    );
                    return self.after(stop);
                }
            }
            "enum" => {
                item.kind = Kind::Enum;
                let stop = self.find(i, end, &["{", ";"]);
                item.decl = self.source(at, stop);
                self.finish(
                    item,
                    prefix,
                    first,
                    self.after(stop),
                    parent,
                    |parser, id| {
                        parser.variants(stop, id);
                    },
                );
                return self.after(stop);
            }
            word @ ("trait" | "mod" | "impl") => {
                item.kind = match word {
                    "trait" => Kind::Trait,
                    "mod" => Kind::Mod,
                    _ => Kind::Impl,
                };
                let stop = self.find(i, end, &["{", ";"]);
                item.decl = self.source(at, stop);
                if item.kind == Kind::Impl {
                    self.impl_header(i + 1, stop, &mut item);
                }
                item.external = item.kind == Kind::Mod && self.word(stop) == ";";
                let body = stop + 1..self.after(stop).saturating_sub(1);
                self.finish(
                    item,
                    prefix,
                    first,
                    self.after(stop),
                    parent,
                    |parser, id| {
                        parser.items(body, id);
                    },
                );
                return self.after(stop);
            }
            word @ ("const" | "static" | "type") => {
                item.kind = match word {
                    "const" => Kind::Const,
                    "static" => Kind::Static,
                    _ => Kind::Type,
                };
                if self.word(i + 1) == "mut" {
                    item.name = self.word(i + 2).to_string();
                }
                let stop = self.find(i, end, &[";"]);
                item.decl = self.source(at, stop);
                if item.kind != Kind::Type && (item.decl.contains('\n') || item.decl.len() > 120) {
                    item.decl = self.source(at, self.find(i, stop, &["="]));
                }
                stop + 1
            }
            "use" => {
                let stop = self.find(i, end, &[";"]);
                item.kind = Kind::Use;
                item.name = String::new();
                self.imports(i + 1, stop, &[], &mut item.imports);
                stop + 1
            }
            "macro_rules" => {
                item.kind = Kind::Macro;
                item.name = self.word(i + 2).to_string();
                item.exported_macro = prefix.exported_macro;
                prefix.public = prefix.exported_macro;
                item.decl = self.macro_patterns(i + 3, &item.name);
                self.after(i + 3)
            }
            _ => return self.other(i, end, parent),
        };
        self.finish(item, prefix, first, next, parent, |_, _| {});
        next
    }

    fn finish(
        &mut self,
        mut item: Item,
        prefix: Prefix,
        first: usize,
        next: usize,
        parent: usize,
        children: impl FnOnce(&mut Self, usize),
    ) {
        if prefix.test {
            return;
        }
        let last = next.min(self.tokens.len()).saturating_sub(1);
        item.span = self.tokens[first].start..self.tokens[last].end;
        item.public = prefix.public || item.declared_by == Some("bitflags");
        item.hidden = prefix.hidden;
        item.doc = clean_doc(&prefix.doc);
        item.derives = prefix.derives;
        item.feature = prefix.feature;
        let id = self.push(parent, item);
        children(self, id);
    }

    /// Reads docs, attributes and visibility from `i`, and returns the index after them.
    fn prefix(&mut self, mut i: usize, end: usize, parent: usize) -> (Prefix, usize) {
        let mut prefix = Prefix::default();
        while i < end {
            match self.kind(i) {
                Some(TokenKind::Doc) => {
                    prefix.doc.push(self.word(i).to_string());
                    i += 1;
                }
                Some(TokenKind::InnerDoc) => {
                    let line = clean_doc(&[self.word(i).to_string()]);
                    let doc = &mut self.items[parent].doc;
                    if !doc.is_empty() {
                        doc.push('\n');
                    }
                    doc.push_str(&line);
                    i += 1;
                }
                _ if self.word(i) == "#" => {
                    let inner = self.word(i + 1) == "!";
                    let open = i + 1 + usize::from(inner);
                    if self.word(open) != "[" {
                        break;
                    }
                    if !inner {
                        self.attribute(open, &mut prefix);
                    }
                    i = self.after(open);
                }
                _ => break,
            }
        }
        prefix.public = self.word(i) == "pub" && self.word(i + 1) != "(";
        (prefix, i)
    }

    fn after_visibility(&self, i: usize) -> usize {
        match (self.word(i), self.word(i + 1)) {
            ("pub", "(") => self.after(i + 1),
            ("pub", _) => i + 1,
            _ => i,
        }
    }

    fn attribute(&self, open: usize, prefix: &mut Prefix) {
        let close = self.tokens[open].close;
        let words: Vec<&str> = (open + 1..close).map(|i| self.word(i)).collect();
        match words.as_slice() {
            ["doc", "(", "hidden", ..] => prefix.hidden = true,
            ["test"] | ["cfg", "(", "test" | "doctest", ")"] => prefix.test = true,
            ["cfg", "(", "feature", "=", name, ")"] => {
                prefix.feature = Some(name.trim_matches('"').to_string());
            }
            ["macro_export", ..] => prefix.exported_macro = true,
            ["proc_macro"] => prefix.proc_macro = Some((Kind::Macro, None)),
            ["proc_macro_attribute"] => prefix.proc_macro = Some((Kind::AttributeMacro, None)),
            ["proc_macro_derive", "(", name, ..] => {
                prefix.proc_macro = Some((Kind::DeriveMacro, Some((*name).to_string())));
            }
            ["derive", "(", names @ .., ")"] => {
                let names = names.split(|word| *word == ",");
                let names = names.filter_map(|path| path.last());
                prefix.derives.extend(names.map(ToString::to_string));
            }
            _ => {}
        }
    }

    fn fields(&mut self, open: usize, parent: usize) {
        self.members(open, parent, Kind::Field);
    }

    fn variants(&mut self, open: usize, parent: usize) {
        self.members(open, parent, Kind::Variant);
    }

    /// Reads the comma separated fields or variants of the group at `open`.
    fn members(&mut self, open: usize, parent: usize, kind: Kind) {
        if self.word(open) != "{" {
            return;
        }
        if self.declared_by == Some("bitflags") {
            return self.items(open + 1..self.tokens[open].close, parent);
        }
        let end = self.tokens[open].close;
        let mut i = open + 1;
        while i < end {
            let (mut prefix, at) = self.prefix(i, end, parent);
            let stop = self.member_end(at, end);
            if at < stop {
                let name = self
                    .word(self.after_visibility(at))
                    .trim_start_matches("r#")
                    .to_string();
                let mut item = Item::new(kind, &name, self.file);
                item.start = self.tokens[at].start;
                item.decl = self.source(at, stop);
                prefix.public |= kind == Kind::Variant;
                self.finish(item, prefix, i, stop, parent, |_, _| {});
            }
            i = stop.max(i) + 1;
        }
    }

    /// The comma that ends a member, not counting those between `<` and `>`.
    fn member_end(&self, mut i: usize, end: usize) -> usize {
        let mut depth = 0i32;
        while i < end {
            match self.word(i) {
                "<" => depth += 1,
                ">" if !self.is_arrow(i) => depth -= 1,
                "," if depth <= 0 => return i,
                _ => {}
            }
            i = self.after(i);
        }
        end
    }

    fn impl_header(&self, i: usize, stop: usize, item: &mut Item) {
        let start = self.skip_generics(i, stop);
        let mut split = None;
        let mut at = start;
        while at < stop {
            match self.word(at) {
                "for" if self.word(at + 1) != "<" => {
                    split = Some(at);
                    break;
                }
                "where" => break,
                "<" => at = self.skip_generics(at, stop),
                _ => at = self.after(at),
            }
        }
        let self_start = split.map_or(start, |at| at + 1);
        item.self_path = self.path(self_start, stop);
        item.name = item.self_path.last().cloned().unwrap_or_default();
        if let Some(at) = split {
            item.trait_path = self.path(start, at);
            item.trait_text = self.source(start, at);
        }
    }

    /// The path at `i`, past references and without generic arguments.
    fn path(&self, mut i: usize, end: usize) -> Vec<String> {
        while i < end
            && (matches!(self.word(i), "&" | "mut" | "dyn" | "!" | "*" | ":")
                || self.kind(i) == Some(TokenKind::Lifetime))
        {
            i += 1;
        }
        let mut path = Vec::new();
        while i < end && self.kind(i) == Some(TokenKind::Ident) {
            path.push(self.word(i).to_string());
            if self.word(i + 1) != ":" || self.word(i + 2) != ":" {
                break;
            }
            i += 3;
        }
        path
    }

    /// Reads one `use` tree from `i` to `end`; `base` is the path in front of it.
    fn imports(&self, i: usize, end: usize, base: &[String], out: &mut Vec<Import>) {
        let mut path = base.to_vec();
        let mut i = i;
        while i < end {
            match self.word(i) {
                ":" => i += 1,
                "*" => {
                    out.push(Import {
                        path,
                        name: String::new(),
                        glob: true,
                    });
                    return;
                }
                "{" => {
                    let close = self.tokens[i].close;
                    let mut start = i + 1;
                    while start < close {
                        let stop = self.find(start, close, &[","]);
                        if start < stop {
                            self.imports(start, stop, &path, out);
                        }
                        start = stop + 1;
                    }
                    return;
                }
                "as" => {
                    out.push(Import {
                        path,
                        name: self.word(i + 1).to_string(),
                        glob: false,
                    });
                    return;
                }
                "self" if !path.is_empty() => i += 1,
                word => {
                    path.push(word.trim_start_matches("r#").to_string());
                    i += 1;
                }
            }
        }
        let name = path.last().cloned().unwrap_or_default();
        out.push(Import {
            path,
            name,
            glob: false,
        });
    }

    /// The patterns a `macro_rules!` accepts, one per line, without internal `@` rules. One that
    /// takes any tokens, to hand them to a proc macro, says nothing and is shown as `..`.
    fn macro_patterns(&self, open: usize, name: &str) -> String {
        let Some(token) = self.tokens.get(open) else {
            return String::new();
        };
        let mut patterns = Vec::new();
        let mut i = open + 1;
        while i < token.close {
            let next = self.after(i);
            if self.kind(i) == Some(TokenKind::Open) && self.word(i + 1) != "@" {
                let pattern = self.source(i, next);
                let any = pattern == "($($tokens:tt)*)";
                let pattern = if any { "{ .. }" } else { &pattern };
                patterns.push(format!("{name}! {pattern}"));
            }
            i = self.find(next, token.close, &[";"]) + 1;
        }
        patterns.join("\n")
    }

    /// A macro call at item position, or something to step over.
    fn other(&mut self, i: usize, end: usize, parent: usize) -> usize {
        if self.word(i) == "extern" {
            return self.after(self.find(i, end, &["{", ";"]));
        }
        if self.kind(i) != Some(TokenKind::Ident) {
            return self.after(i);
        }
        let mut last = i;
        while self.word(last + 1) == ":" && self.word(last + 2) == ":" {
            last += 3;
        }
        if self.word(last + 1) != "!" || self.kind(last + 2) != Some(TokenKind::Open) {
            return self.after(i);
        }
        let open = last + 2;
        let declared_by = match self.word(last) {
            "error" => Some("error"),
            "bitflags" => Some("bitflags"),
            _ => None,
        };
        if declared_by.is_some() {
            self.declared_by = declared_by;
            self.items(open + 1..self.tokens[open].close, parent);
            self.declared_by = None;
        }
        self.after(open)
    }
}

/// `text[range]` with the indentation of its first line removed from the others.
pub(crate) fn dedent(text: &str, range: Range<usize>) -> String {
    let line_start = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let indent = text[line_start..range.start]
        .chars()
        .take_while(|c| *c == ' ')
        .count();
    let mut out = String::new();
    for (i, line) in text[range].lines().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let spaces = line.chars().take_while(|c| *c == ' ').count();
        out.push_str(if i == 0 {
            line
        } else {
            &line[spaces.min(indent)..]
        });
    }
    out.trim_end().to_string()
}

fn clean_doc(comments: &[String]) -> String {
    let mut lines = Vec::new();
    for comment in comments {
        if let Some(line) = comment
            .strip_prefix("///")
            .or_else(|| comment.strip_prefix("//!"))
        {
            lines.push(
                line.strip_prefix(' ')
                    .unwrap_or(line)
                    .trim_end()
                    .to_string(),
            );
            continue;
        }
        let body = comment.trim_start_matches(['/', '*', '!']);
        for line in body.trim_end_matches(['/', '*']).lines() {
            let line = line.trim_start().trim_start_matches('*');
            lines.push(
                line.strip_prefix(' ')
                    .unwrap_or(line)
                    .trim_end()
                    .to_string(),
            );
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Vec<Item> {
        let mut items = vec![Item::new(Kind::Mod, "root", 0)];
        parse_file(text, 0, 0, &mut items);
        items
    }

    fn named<'a>(items: &'a [Item], name: &str) -> &'a Item {
        items
            .iter()
            .find(|item| item.name == name)
            .unwrap_or_else(|| panic!("no item {name}"))
    }

    #[test]
    fn a_function_has_its_signature_and_docs() {
        let items = parse(
            "//! File.\n\n/// Adds.\n#[must_use]\npub const fn add(a: [u8; 2], f: impl Fn(u8) -> u8) -> u8 { fn inner() {} 1 }\nfn private() {}",
        );
        let add = named(&items, "add");
        assert_eq!(
            add.decl,
            "pub const fn add(a: [u8; 2], f: impl Fn(u8) -> u8) -> u8"
        );
        assert_eq!(add.doc, "Adds.");
        assert!(add.public);
        assert!(!named(&items, "private").public);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].doc, "File.");
    }

    #[test]
    fn fields_know_their_visibility() {
        let items = parse(
            "pub struct A<T: Fn() -> u8> where T: Copy {\n    /// Map.\n    pub map: HashMap<u8, T>,\n    pub(crate) inner: u8,\n    own: u8,\n}\npub struct B(pub u8, u8);",
        );
        let a = named(&items, "A");
        assert_eq!(a.children.len(), 3);
        assert_eq!(named(&items, "map").decl, "pub map: HashMap<u8, T>");
        assert_eq!(named(&items, "map").doc, "Map.");
        assert!(named(&items, "map").public);
        assert!(!named(&items, "inner").public);
        assert!(!named(&items, "own").public);
        assert_eq!(named(&items, "B").decl, "pub struct B(pub u8, u8);");
    }

    #[test]
    fn an_impl_names_its_type_and_trait() {
        let items = parse(
            "impl<'a, T> From<Vec<T>> for super::Text<'a> where T: Copy { fn from(v: Vec<T>) -> Self { x } }\nimpl Text<'_> { pub fn len(&self) -> usize { 0 } }",
        );
        let from = &items[1];
        assert_eq!(from.trait_text, "From<Vec<T>>");
        assert_eq!(from.self_path, ["super", "Text"]);
        assert_eq!(items[3].self_path, ["Text"]);
        assert!(items[3].trait_path.is_empty());
        assert_eq!(named(&items, "len").parent, 3);
    }

    #[test]
    fn imports_are_flattened() {
        let items = parse("pub use a::{self, b::C, d as e, f::*};");
        let imports: Vec<_> = items[1]
            .imports
            .iter()
            .map(|i| format!("{} {} {}", i.path.join("::"), i.name, i.glob))
            .collect();
        assert_eq!(
            imports,
            ["a a false", "a::b::C C false", "a::d e false", "a::f  true"]
        );
    }

    #[test]
    fn declarations_in_g1_macros_are_items() {
        let items = parse(
            "//! File.\n\ng1_core::error! {\n    pub enum Error {\n        /// Bad.\n        Io { source: std::io::Error } => \"io, {source}\",\n        Closed => \"closed\",\n    }\n}\ncrate::bitflags! { pub struct Flags: u8 { const A = 1; const B = 2; } }",
        );
        let error = named(&items, "Error");
        assert_eq!(error.declared_by, Some("error"));
        assert_eq!(error.children.len(), 2);
        assert_eq!(named(&items, "Io").doc, "Bad.");
        assert_eq!(named(&items, "Flags").children.len(), 2);
    }

    #[test]
    fn tests_are_left_out_and_macros_keep_their_patterns() {
        let items = parse(
            "#[cfg(test)]\nmod tests { fn t() {} }\n#[macro_export]\nmacro_rules! two { ($a:expr) => { $a }; (@in $b:tt) => { 1 }; }\n#[proc_macro_derive(Model, attributes(x))]\npub fn derive_model(i: TokenStream) -> TokenStream { i }",
        );
        assert_eq!(items.len(), 3);
        assert_eq!(items[1].decl, "two! ($a:expr)");
        assert!(items[1].public);
        assert_eq!(items[2].name, "Model");
        assert_eq!(items[2].kind, Kind::DeriveMacro);
    }
}
