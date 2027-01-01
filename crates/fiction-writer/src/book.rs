//! A finished book out of saved pages: its chapters as a tree that the PDF and the EPUB are made from.

use crate::{
    art::{self, Figure, Fit},
    layout::Layout,
    numbers::{number, order},
    series::{Library, page_parts},
};
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Node {
    Text(String),
    Tag(Tag, Vec<Node>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Tag {
    /// `p`, `em`, `strong`, `del`, `ul`, `li`, `blockquote`, `code`, `pre`, `br`, `hr` or of a table.
    Plain(&'static str),
    Heading(u8),
    /// A numbered list and its first number.
    Ordered(u32),
    Link(String),
    /// A picture, which holds nothing.
    Picture(Figure),
}

pub(crate) struct Chapter {
    /// The path of its page.
    pub key: String,
    pub number: Option<String>,
    pub title: String,
    /// The picture above its title.
    pub opener: Option<Figure>,
    pub text: Vec<Node>,
}

/// A picture that is in the book.
pub(crate) struct Print {
    pub bytes: Vec<u8>,
    /// `jpg` or `png`.
    pub kind: &'static str,
    /// How many times as wide as it is high.
    pub shape: f32,
}

pub(crate) struct Book {
    pub title: String,
    pub chapters: Vec<Chapter>,
    /// The pictures by their path in the series. One that a page names and that isn't here can't be read.
    pub pictures: BTreeMap<String, Print>,
}

fn guide(series: &str) -> String {
    format!("{series} world guide")
}

/// The books that saved pages make: each story with chapters, and the world and characters.
pub(crate) fn titles(series: &str, pages: &Library) -> Vec<String> {
    let mut titles = Vec::new();
    let mut world = false;
    for (mode, story, _) in pages.keys().filter_map(|key| page_parts(key)) {
        if mode == 0 && titles.last().is_none_or(|last| last != story) {
            titles.push(story.to_owned());
        }
        world |= matches!(mode, 1 | 2);
    }
    if world {
        titles.push(guide(series));
    }
    titles
}

/// The chapter numbers of a story in reading order, each with the name of its first page.
pub(crate) fn numbered<'a>(pages: &'a Library, story: &str) -> Vec<(u32, &'a str)> {
    let mut numbers = pages
        .keys()
        .filter_map(|key| page_parts(key))
        .filter(|(mode, of, _)| *mode == 0 && *of == story)
        .filter_map(|(_, _, name)| Some((number(name)?, name)))
        .collect::<Vec<_>>();
    numbers.sort_by_key(|(number, name)| (*number, *name));
    numbers.dedup_by_key(|(number, _)| *number);
    numbers
}

/// What a book of some chapters is called, such as `Rain - 33 to 41`.
pub(crate) fn part_title(pages: &Library, story: &str, (from, to): (u32, u32)) -> String {
    let numbers = numbered(pages, story);
    let mut within = numbers
        .iter()
        .map(|(number, _)| *number)
        .filter(|number| (from..=to).contains(number));
    let Some(first) = within.next() else {
        return story.to_owned();
    };
    match within.next_back() {
        Some(last) => format!("{story} - {first} to {last}"),
        None => format!("{story} - {first}"),
    }
}

impl Book {
    /// With `only` the book holds the chapters of a story with these numbers, from and to.
    pub(crate) fn new(
        series: &str,
        pages: &Library,
        title: &str,
        only: Option<(u32, u32)>,
        layout: &Layout,
    ) -> Self {
        let mut chapters = Vec::new();
        let mut add = |of: usize, story: &str| {
            let mut pages = pages.iter().collect::<Vec<_>>();
            pages.sort_by_cached_key(|(key, _)| order(key));
            for (key, text) in pages {
                if let Some((mode, in_story, name)) = page_parts(key)
                    && mode == of
                    && in_story == story
                    && only.is_none_or(|(from, to)| {
                        number(name).is_some_and(|n| (from..=to).contains(&n))
                    })
                {
                    chapters.push(chapter(key, name, text, mode == 0, layout));
                }
            }
        };
        add(0, title);
        if title == guide(series) {
            add(1, "");
            add(2, "");
        }
        Self {
            title: only.map_or_else(|| title.to_owned(), |only| part_title(pages, title, only)),
            chapters,
            pictures: BTreeMap::new(),
        }
    }

    /// Reads the pictures of its pages, and says what is wrong with those that can't be shown or that
    /// say nothing to people who can't see them.
    pub(crate) fn load(&mut self, root: &Path) -> Vec<String> {
        let mut notes = Vec::new();
        for chapter in &self.chapters {
            let mut figures = chapter.opener.iter().collect::<Vec<_>>();
            pictures(&chapter.text, &mut figures);
            for figure in figures {
                let Some(key) = figure.key(&chapter.key) else {
                    notes.push(format!(
                        "“{}” shows {}, which isn’t a picture of the series. The book leaves it out.",
                        chapter.title, figure.address
                    ));
                    continue;
                };
                if figure.about.is_empty() {
                    notes.push(format!(
                        "The picture “{}” in “{}” has no description for people who can’t see it.",
                        art::title(&key),
                        chapter.title
                    ));
                }
                if self.pictures.contains_key(&key) {
                    continue;
                }
                match print(root, &key) {
                    Ok(print) => {
                        self.pictures.insert(key, print);
                    }
                    Err(e) => notes.push(format!(
                        "“{}” shows the picture “{}”, which {e}. The book leaves it out.",
                        chapter.title,
                        art::title(&key)
                    )),
                }
            }
        }
        notes
    }
}

fn print(root: &Path, key: &str) -> Result<Print, String> {
    let bytes = art::read(root, key).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "is missing".to_owned(),
        _ => format!("can’t be read: {e}"),
    })?;
    let broken = "is damaged or not a JPEG or PNG";
    let kind = art::kind(&bytes).ok_or(broken)?;
    let image = g1::doc::decode_image(&bytes).map_err(|_| broken)?;
    Ok(Print {
        kind,
        shape: image.width() as f32 / image.height() as f32,
        bytes,
    })
}

fn pictures<'a>(nodes: &'a [Node], found: &mut Vec<&'a Figure>) {
    for node in nodes {
        match node {
            Node::Tag(Tag::Picture(figure), _) => found.push(figure),
            Node::Tag(_, inside) => pictures(inside, found),
            Node::Text(_) => {}
        }
    }
}

/// The pictures on a page.
pub(crate) fn figures(text: &str) -> Vec<Figure> {
    let tree = tree(&g1::doc::markdown(text));
    let mut found = Vec::new();
    pictures(&tree, &mut found);
    found.into_iter().cloned().collect()
}

/// The HTML of a page on the screen, with the captions of its pictures. `shows` tells whether a picture
/// can be shown, or what is wrong with it.
pub(crate) fn formatted(
    text: &str,
    shows: &mut dyn FnMut(&Figure) -> Result<(), String>,
) -> String {
    let html = g1::doc::markdown(text);
    let mut out = String::with_capacity(html.len());
    let mut rest = html.as_str();
    while let Some(at) = rest.find("<img ") {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some((inside, after)) = rest.split_once('>') else {
            break;
        };
        let figure = figure(&inside["<img ".len()..]);
        match shows(&figure) {
            Ok(()) => {
                let size = match figure.fit {
                    Fit::Text => "max-width: 80%",
                    Fit::Page | Fit::Opener => "max-width: 100%",
                };
                // A figure in a paragraph ends it, and what follows has no indent.
                out.push_str(&format!("{inside} style=\"{size}\">"));
                if !figure.caption.is_empty() {
                    out.push_str(&format!(
                        "<br><small><em>{}</em></small>",
                        escape(&figure.caption)
                    ));
                }
            }
            Err(e) => out.push_str(&format!("<strong>{}</strong>", escape(&e))),
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn chapter(key: &str, name: &str, text: &str, numbered: bool, layout: &Layout) -> Chapter {
    let mut text = tree(&g1::doc::markdown(text));
    let opener = text
        .iter()
        .position(|node| matches!(node, Node::Tag(Tag::Picture(f), _) if f.fit == Fit::Opener));
    let opener = opener.and_then(|at| match text.remove(at) {
        Node::Tag(Tag::Picture(figure), _) => Some(figure),
        _ => None,
    });
    if layout.smart_quotes {
        curl(&mut text, &mut None);
    }
    let digits = if numbered {
        name.bytes().take_while(u8::is_ascii_digit).count()
    } else {
        0
    };
    let mut number = (digits > 0).then(|| match name[..digits].trim_start_matches('0') {
        "" => "0".to_owned(),
        number => number.to_owned(),
    });
    let rest = name[digits..].trim_start_matches([' ', '.', '-', '–', '—', '_', ':']);
    let mut title = if matches!(text.first(), Some(Node::Tag(Tag::Heading(1), _))) {
        plain(&text.remove(0)).trim().to_owned()
    } else {
        rest.to_owned()
    };
    if title.to_lowercase().starts_with("chapter") {
        number = None;
    }
    if title.is_empty() {
        title = match number.take() {
            Some(number) if layout.language == "en" => format!("Chapter {number}"),
            Some(number) => number,
            None => name.to_owned(),
        };
    }
    if !layout.chapter_numbers {
        number = None;
    }
    Chapter {
        key: key.to_owned(),
        number,
        title,
        opener,
        text,
    }
}

pub(crate) fn plain(node: &Node) -> String {
    match node {
        Node::Text(text) => text.clone(),
        Node::Tag(Tag::Plain("br"), _) => " ".into(),
        Node::Tag(_, inside) => inside.iter().map(plain).collect(),
    }
}

/// Deeper than any page needs; HTML in a page can nest without end.
const DEEPEST: usize = 48;

/// A picture from the attributes of its tag.
fn figure(attributes: &str) -> Figure {
    let mut parts: [String; 3] = Default::default();
    let mut rest = attributes;
    while let Some((name, after)) = rest.split_once('=') {
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''));
        let (value, after) = match quote {
            Some(quote) => after[1..].split_once(quote).unwrap_or((&after[1..], "")),
            None => after.split_once(char::is_whitespace).unwrap_or((after, "")),
        };
        let name = name.rsplit(char::is_whitespace).next().unwrap_or(name);
        if let Some(at) = ["src", "alt", "title"].iter().position(|n| *n == name) {
            parts[at] = decode(value).trim().to_owned();
        }
        rest = after;
    }
    let [address, about, caption] = parts;
    Figure::new(address, about, caption)
}

fn tag(name: &str, rest: &str) -> Option<Tag> {
    let value = |key: &str| {
        let after = rest.split_once(&format!("{key}="))?.1;
        Some(match after.strip_prefix('"') {
            Some(quoted) => quoted.split('"').next().unwrap_or_default(),
            None => after.split_whitespace().next().unwrap_or_default(),
        })
    };
    Some(match name {
        "p" => Tag::Plain("p"),
        "em" | "i" => Tag::Plain("em"),
        "strong" | "b" => Tag::Plain("strong"),
        "del" | "s" => Tag::Plain("del"),
        "ul" => Tag::Plain("ul"),
        "li" => Tag::Plain("li"),
        "blockquote" => Tag::Plain("blockquote"),
        "code" => Tag::Plain("code"),
        "pre" => Tag::Plain("pre"),
        "br" => Tag::Plain("br"),
        "hr" => Tag::Plain("hr"),
        "table" => Tag::Plain("table"),
        "tr" => Tag::Plain("tr"),
        "th" => Tag::Plain("th"),
        "td" => Tag::Plain("td"),
        "ol" => Tag::Ordered(value("start").and_then(|n| n.parse().ok()).unwrap_or(1)),
        "a" => Tag::Link(decode(value("href").unwrap_or_default())),
        "h1" => Tag::Heading(1),
        "h2" => Tag::Heading(2),
        "h3" => Tag::Heading(3),
        "h4" => Tag::Heading(4),
        "h5" => Tag::Heading(5),
        "h6" => Tag::Heading(6),
        _ => return None,
    })
}

fn is_block(tag: &Tag) -> bool {
    match tag {
        Tag::Plain(name) => {
            matches!(*name, "p" | "ul" | "blockquote" | "pre" | "hr" | "table")
        }
        Tag::Heading(_) | Tag::Ordered(_) | Tag::Picture(_) => true,
        Tag::Link(_) => false,
    }
}

/// Whether a tag ends where a block starts, such as a mark that was never closed.
fn holds_text(tag: &Tag) -> bool {
    match tag {
        Tag::Plain(name) => matches!(*name, "p" | "em" | "strong" | "del" | "code"),
        Tag::Heading(_) | Tag::Link(_) => true,
        Tag::Ordered(_) | Tag::Picture(_) => false,
    }
}

/// The tree of the HTML that `g1::doc::markdown` makes. Tags that a book has no use for stay as they
/// were typed, since a character may well say `<hello>`, and comments are left out.
fn tree(html: &str) -> Vec<Node> {
    let mut stack: Vec<(Tag, Vec<Node>)> = vec![(Tag::Plain("body"), Vec::new())];
    fn put(stack: &mut [(Tag, Vec<Node>)], node: Node) {
        let Some((_, inside)) = stack.last_mut() else {
            return;
        };
        match (inside.last_mut(), node) {
            (Some(Node::Text(before)), Node::Text(more)) => before.push_str(&more),
            (_, node) => inside.push(node),
        }
    }
    fn close(stack: &mut Vec<(Tag, Vec<Node>)>, down_to: usize) {
        while stack.len() > down_to
            && let Some((tag, inside)) = stack.pop()
        {
            put(stack, Node::Tag(tag, inside));
        }
    }
    let mut rest = html;
    while !rest.is_empty() {
        let end = rest
            .char_indices()
            .skip(1)
            .find(|(_, c)| *c == '<')
            .map_or(rest.len(), |(at, _)| at);
        if let Some(comment) = rest.strip_prefix("<!--")
            && let Some((_, after)) = comment.split_once("-->")
        {
            rest = after;
            continue;
        }
        if let Some(inner) = rest.strip_prefix('<')
            && let Some((inner, after)) = inner.split_once('>')
        {
            let closing = inner.starts_with('/');
            let inner = inner.trim_start_matches('/').trim_end_matches('/');
            let (name, attributes) = inner.split_once(char::is_whitespace).unwrap_or((inner, ""));
            let name = name.to_ascii_lowercase();
            if name == "input" {
                rest = after;
                continue;
            }
            let picture = || Tag::Picture(figure(attributes));
            if let Some(tag) = tag(&name, attributes).or_else(|| (name == "img").then(picture)) {
                rest = after;
                let same =
                    |open: &Tag| std::mem::discriminant(open) == std::mem::discriminant(&tag);
                if closing {
                    let open = stack[1..].iter().rposition(|(open, _)| match &tag {
                        Tag::Plain(_) | Tag::Heading(_) => *open == tag,
                        _ => same(open),
                    });
                    if let Some(at) = open {
                        close(&mut stack, at + 1);
                    }
                    continue;
                }
                if is_block(&tag)
                    && let Some(at) = stack.iter().position(|(open, _)| holds_text(open))
                {
                    close(&mut stack, at);
                }
                if matches!(tag, Tag::Plain("br" | "hr") | Tag::Picture(_)) {
                    put(&mut stack, Node::Tag(tag, Vec::new()));
                } else if stack.len() < DEEPEST {
                    stack.push((tag, Vec::new()));
                }
                continue;
            }
        }
        let mut text = decode(&rest[..end]);
        if !stack.iter().any(|(open, _)| *open == Tag::Plain("pre")) {
            text = text.replace('\n', " ");
        }
        put(&mut stack, Node::Text(text));
        rest = &rest[end..];
    }
    close(&mut stack, 1);
    blocks(stack.pop().map_or_else(Vec::new, |(_, inside)| inside))
}

/// Wraps text that is in no paragraph in one, and drops the space between blocks.
fn blocks(nodes: Vec<Node>) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    let mut open = false;
    for node in nodes {
        // What is left of a paragraph around a picture.
        if matches!(&node, Node::Tag(Tag::Plain("p"), inside) if inside.is_empty()) {
            continue;
        }
        let block = matches!(&node, Node::Tag(tag, _) if is_block(tag));
        let blank = matches!(&node, Node::Text(text) if text.trim().is_empty());
        if block {
            open = false;
            out.push(node);
        } else if open && let Some(Node::Tag(_, inside)) = out.last_mut() {
            inside.push(node);
        } else if !blank {
            open = true;
            let node = match node {
                Node::Text(text) => Node::Text(text.trim_start().to_owned()),
                node => node,
            };
            out.push(Node::Tag(Tag::Plain("p"), vec![node]));
        }
    }
    out
}

fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let found = rest[1..].find(';').filter(|end| *end < 10).and_then(|end| {
            let name = &rest[1..=end];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => '\u{a0}',
                "mdash" => '—',
                "ndash" => '–',
                "hellip" => '…',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16),
                        None => number.parse(),
                    };
                    char::from_u32(code.ok()?)?
                }
            };
            Some((c, end + 2))
        });
        let (c, length) = found.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[length..];
    }
    out + rest
}

/// Turns straight quotes, `--` and `...` into those of a printed book. `before` is the last
/// character of the paragraph so far.
fn curl(nodes: &mut [Node], before: &mut Option<char>) {
    for node in nodes {
        match node {
            Node::Tag(Tag::Plain("code" | "pre"), _) => *before = Some('x'),
            Node::Tag(tag, inside) => {
                let own = is_block(tag) || matches!(tag, Tag::Plain("br" | "li" | "td" | "th"));
                if own {
                    *before = None;
                }
                curl(inside, before);
                if own {
                    *before = None;
                }
            }
            Node::Text(text) => {
                let source = text
                    .replace("---", "—")
                    .replace("--", "—")
                    .replace("...", "…");
                let mut out = String::with_capacity(source.len());
                let mut chars = source.chars().peekable();
                while let Some(c) = chars.next() {
                    let opens = before.is_none_or(|b| {
                        b.is_whitespace() || matches!(b, '(' | '[' | '—' | '–' | '“' | '‘')
                    }) && chars.peek().is_none_or(|next| !next.is_whitespace());
                    let year = chars.peek().is_some_and(char::is_ascii_digit);
                    let c = match c {
                        '"' if opens => '“',
                        '"' => '”',
                        '\'' if opens && !year => '‘',
                        '\'' => '’',
                        c => c,
                    };
                    out.push(c);
                    *before = Some(c);
                }
                *text = out;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(source: &str) -> Vec<Node> {
        chapter("World/x.md", "x", source, false, &Layout::default()).text
    }

    #[test]
    fn a_book_can_hold_some_chapters() {
        let pages: Library = ["32", "33 - Rain", "Chapter Forty", "41", "42", "Epilogue"]
            .map(|name| (format!("Stories/Rain/Chapters/{name}.md"), "x".to_owned()))
            .into();
        let book = Book::new("Night", &pages, "Rain", Some((33, 41)), &Layout::default());
        assert_eq!(book.title, "Rain - 33 to 41");
        assert_eq!(book.chapters.len(), 3);
        assert_eq!(part_title(&pages, "Rain", (42, 90)), "Rain - 42");
    }

    #[test]
    fn stories_and_the_world_become_books() {
        let pages: Library = [
            ("Stories/Rain/Chapters/01 The Bar.md", "It rained."),
            ("Stories/Rain/Chapters/02.md", "# Morning\n\nIt poured."),
            ("Stories/Rain/Chapters/03.md", "End."),
            ("Stories/Plan only/Plans/Arc.md", "x"),
            ("World/ABC.md", "Dark"),
            ("Characters/Mara.md", "A boxer"),
        ]
        .map(|(key, text)| (key.to_owned(), text.to_owned()))
        .into();
        assert_eq!(titles("Night", &pages), ["Rain", "Night world guide"]);
        let layout = Layout::default();
        let rain = Book::new("Night", &pages, "Rain", None, &layout);
        let heads = rain
            .chapters
            .iter()
            .map(|c| (c.number.as_deref(), &*c.title))
            .collect::<Vec<_>>();
        assert_eq!(
            heads,
            [
                (Some("1"), "The Bar"),
                (Some("2"), "Morning"),
                (None, "Chapter 3")
            ]
        );
        assert_eq!(rain.chapters[1].text, text("It poured."));
        let world = Book::new("Night", &pages, "Night world guide", None, &layout);
        assert_eq!(world.chapters.len(), 2);
    }

    #[test]
    fn prose_keeps_its_marks_and_gets_curly_quotes() {
        let all = |source: &str| {
            let text = text(source);
            let parts = text.iter().map(|node| plain(node).trim().to_owned());
            parts.collect::<Vec<_>>().join("|")
        };
        assert_eq!(
            all("\"It's *'fine'*,\" she said -- \"no...\"\nOK \\'90s"),
            "“It’s ‘fine’,” she said — “no…” OK ’90s"
        );
        assert_eq!(
            all("a <hello> & b &lt;c <!-- a note --> d"),
            "a <hello> & b <c  d"
        );
        assert_eq!(all("<b>open\n\n***\n\n</i></p>rest"), "open||rest");
        let Node::Tag(Tag::Plain("p"), inside) = &text("a **b** [c](https://d.e/?f&g)")[0] else {
            panic!("a paragraph");
        };
        assert_eq!(
            inside[1],
            Node::Tag(Tag::Plain("strong"), vec![Node::Text("b".into())])
        );
        assert_eq!(
            inside[3],
            Node::Tag(
                Tag::Link("https://d.e/?f&g".into()),
                vec![Node::Text("c".into())]
            )
        );
        text(&"<b>".repeat(100_000));
    }

    #[test]
    fn pictures_stand_between_paragraphs_and_an_opener_above_the_title() {
        let source = "![a](../Pictures/a.jpg#opener)\n\n# One\n\nBefore ![b > c](../Pictures/b.png \"It's <b>\") after.";
        let chapter = chapter("World/x.md", "x", source, false, &Layout::default());
        assert_eq!(chapter.title, "One");
        let opener = chapter.opener.expect("an opener");
        assert_eq!(opener.key("World/x.md").as_deref(), Some("Pictures/a.jpg"));
        let [
            Node::Tag(Tag::Plain("p"), _),
            Node::Tag(Tag::Picture(picture), _),
            Node::Tag(Tag::Plain("p"), after),
        ] = &*chapter.text
        else {
            panic!("{:?}", chapter.text);
        };
        assert_eq!((&*picture.about, &*picture.caption), ("b > c", "It's <b>"));
        assert_eq!(plain(&after[0]).trim(), "after.");

        let html = formatted(source, &mut |figure| match figure.fit {
            Fit::Opener => Err("“a” is missing & gone".into()),
            _ => Ok(()),
        });
        assert!(html.contains("<strong>“a” is missing &amp; gone</strong>"));
        assert!(html.contains("<em>It's &lt;b&gt;</em>"), "{html}");
    }
}
