//! Tokens and the tree builder. Unclosed and misnested tags are repaired: end tags that HTML lets
//! a page leave out are implied, formatting that crosses a block goes on inside the next one, and
//! content that can't be in a table moves in front of it.

use super::entities::decode;
use super::{BODY, Dom, Element, HEAD, HTML, Kind, NONE, NodeId};

/// Elements deeper than this become siblings, which bounds the recursion of everything after.
const MAX_DEPTH: usize = 160;
const MAX_REOPENED: usize = 8;

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "frame", "hr", "img", "input", "keygen", "link", "meta",
    "param", "source", "track", "wbr",
];
const RAW: &[&str] = &["script", "style", "xmp", "iframe", "noembed", "noframes"];
const HEAD_ONLY: &[&str] = &[
    "base", "link", "meta", "script", "style", "title", "template",
];
const FORMATTING: &[&str] = &[
    "a", "b", "big", "code", "em", "font", "i", "nobr", "s", "small", "strike", "strong", "tt", "u",
];
const CLOSES_P: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "center",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dd",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "hr",
    "li",
    "main",
    "menu",
    "nav",
    "ol",
    "p",
    "pre",
    "search",
    "section",
    "summary",
    "table",
    "ul",
    "xmp",
];
const TABLE_PARTS: &[&str] = &[
    "caption", "colgroup", "col", "tbody", "thead", "tfoot", "tr", "td", "th",
];
/// Nothing inside one of these can close what is outside of it.
const SCOPES: &[&str] = &[
    "table", "td", "th", "caption", "template", "button", "object",
];

fn is(list: &[&str], tag: &str) -> bool {
    list.contains(&tag)
}

pub(crate) fn parse(source: &str) -> Dom {
    let mut dom = Dom::default();
    for tag in ["html", "head", "body"] {
        let id = dom.add(Kind::Element(Element {
            tag: tag.to_owned(),
            attributes: Vec::new(),
        }));
        if id != HTML {
            dom.insert(HTML, NONE, id);
        }
    }
    let mut builder = Builder {
        dom,
        stack: vec![BODY],
        reopen: Vec::new(),
        in_body: false,
        foreign: 0,
        after_pre: false,
    };
    builder.run(source);
    let mut dom = builder.dom;
    dom.quirks = !has_doctype(source);
    dom
}

/// Whether the page starts with a document type, after white space and comments.
fn has_doctype(source: &str) -> bool {
    let mut rest = source.trim_start();
    loop {
        let end = match rest {
            _ if rest.starts_with("<!--") => "-->",
            _ if rest.starts_with("<?") => ">",
            _ => break,
        };
        let Some((_, after)) = rest.split_once(end) else {
            break;
        };
        rest = after.trim_start();
    }
    let start = rest.get(.."<!doctype".len());
    start.is_some_and(|s| s.eq_ignore_ascii_case("<!doctype"))
}

struct Builder {
    dom: Dom,
    /// The open elements, from `<body>` in.
    stack: Vec<NodeId>,
    /// Formatting elements closed by the end of a block, opened again before the next content.
    reopen: Vec<NodeId>,
    in_body: bool,
    /// Depth inside `<svg>` or `<math>`, whose tags follow XML's rules.
    foreign: usize,
    after_pre: bool,
}

impl Builder {
    fn run(&mut self, source: &str) {
        let mut rest = source;
        while !rest.is_empty() {
            let at = rest.find('<').unwrap_or(rest.len());
            if at > 0 {
                self.text(&decode(&rest[..at], false));
                rest = &rest[at..];
                continue;
            }
            rest = self.markup(rest);
        }
    }

    /// Handles what starts with the `<` at the start of `rest` and returns what follows it.
    fn markup<'a>(&mut self, rest: &'a str) -> &'a str {
        let after = |end: &str| rest.find(end).map_or("", |at| &rest[at + end.len()..]);
        match rest.as_bytes().get(1) {
            Some(b'!') if rest.starts_with("<!--") => {
                if let Some(rest) = rest.strip_prefix("<!-->") {
                    return rest;
                }
                return rest[4..]
                    .find("-->")
                    .map_or("", |at| &rest[4 + at + "-->".len()..]);
            }
            Some(b'!') if rest.starts_with("<![CDATA[") && self.foreign > 0 => {
                let end = rest.find("]]>").unwrap_or(rest.len());
                self.text(&rest[9..end]);
                return after("]]>");
            }
            Some(b'!' | b'?') => return after(">"),
            Some(b'/') if rest[2..].starts_with(|c: char| c.is_ascii_alphabetic()) => {
                let (tag, rest) = tag_name(&rest[2..]);
                let (_, _, rest) = attributes(rest);
                self.end(&tag);
                return rest;
            }
            Some(b'/') => return after(">"),
            Some(c) if c.is_ascii_alphabetic() => {}
            _ => {
                self.text("<");
                return &rest[1..];
            }
        }
        let (tag, rest) = tag_name(&rest[1..]);
        let (attributes, closed, rest) = attributes(rest);
        let raw = self.foreign == 0 && is(RAW, &tag);
        let escapable = self.foreign == 0 && matches!(tag.as_str(), "title" | "textarea");
        self.start(
            Element {
                tag: tag.clone(),
                attributes,
            },
            closed,
        );
        if !raw && !escapable {
            return rest;
        }
        let (content, rest) = raw_text(rest, &tag);
        let content = content.strip_prefix('\n').unwrap_or(content);
        let parent = self.dom.nodes.len() as NodeId - 1;
        let text = if escapable {
            decode(content, false)
        } else {
            content.to_owned()
        };
        let id = self.dom.add(Kind::Text(text));
        self.dom.insert(parent, NONE, id);
        rest
    }

    fn current(&self) -> NodeId {
        self.stack.last().copied().unwrap_or(BODY)
    }

    fn current_tag(&self) -> &str {
        self.dom.tag(self.current())
    }

    /// Where the next node goes: the current element, or in front of the table that can't hold it.
    fn place(&self, fits_table: bool) -> (NodeId, NodeId) {
        let current = self.current();
        let in_table = matches!(
            self.current_tag(),
            "table" | "tbody" | "thead" | "tfoot" | "tr"
        );
        if fits_table || !in_table {
            return (current, NONE);
        }
        let table = self
            .stack
            .iter()
            .rev()
            .find(|&&id| self.dom.tag(id) == "table");
        table.map_or((current, NONE), |&table| {
            (self.dom.node(table).parent, table)
        })
    }

    fn text(&mut self, text: &str) {
        let text = match std::mem::take(&mut self.after_pre) {
            true => text
                .strip_prefix("\r\n")
                .or(text.strip_prefix('\n'))
                .unwrap_or(text),
            false => text,
        };
        let blank = text.trim_ascii().is_empty();
        if text.is_empty() || (blank && !self.in_body) {
            return;
        }
        self.in_body = true;
        if !blank {
            self.reopen_formatting();
        }
        let (parent, before) = self.place(blank);
        let last = match before {
            NONE => self.dom.node(parent).last,
            _ => self.dom.node(before).previous,
        };
        if last != NONE
            && let Kind::Text(existing) = &mut self.dom.nodes[last as usize].kind
        {
            existing.push_str(text);
            return;
        }
        let id = self.dom.add(Kind::Text(text.to_owned()));
        self.dom.insert(parent, before, id);
    }

    fn start(&mut self, element: Element, closed: bool) {
        let tag = element.tag.clone();
        self.after_pre = false;
        match tag.as_str() {
            "html" => return self.merge(HTML, element),
            "body" => {
                self.in_body = true;
                return self.merge(BODY, element);
            }
            "head" => return,
            _ => {}
        }
        if self.foreign > 0 || matches!(tag.as_str(), "svg" | "math") {
            self.reopen_formatting();
            let id = self.append(element, false);
            if !closed && self.push(id) {
                self.foreign += 1;
            }
            return;
        }
        if !self.in_body && is(HEAD_ONLY, &tag) {
            let id = self.dom.add(Kind::Element(element));
            self.dom.insert(HEAD, NONE, id);
            if tag == "template" {
                self.in_body = true;
                self.push(id);
            }
            return;
        }
        self.in_body = true;
        self.close_implied(&tag);
        let part = is(TABLE_PARTS, &tag);
        if part {
            self.add_missing_parts(&tag);
        } else if !is(CLOSES_P, &tag) && !is(HEAD_ONLY, &tag) {
            self.reopen_formatting();
        }
        let hidden = element
            .attribute("type")
            .is_some_and(|t| t.eq_ignore_ascii_case("hidden"));
        let id = self.append(element, part || is(HEAD_ONLY, &tag) || hidden);
        if !is(VOID, &tag) && !is(RAW, &tag) && !matches!(tag.as_str(), "title" | "textarea") {
            self.push(id);
            self.after_pre = matches!(tag.as_str(), "pre" | "listing");
        }
    }

    fn append(&mut self, element: Element, fits_table: bool) -> NodeId {
        let (parent, before) = self.place(fits_table);
        let id = self.dom.add(Kind::Element(element));
        self.dom.insert(parent, before, id);
        id
    }

    fn push(&mut self, id: NodeId) -> bool {
        let fits = self.stack.len() < MAX_DEPTH;
        if fits {
            self.stack.push(id);
        }
        fits
    }

    fn merge(&mut self, into: NodeId, from: Element) {
        if let Kind::Element(element) = &mut self.dom.nodes[into as usize].kind {
            for (name, value) in from.attributes {
                if element.attribute(&name).is_none() {
                    element.attributes.push((name, value));
                }
            }
        }
    }

    /// Closes the elements that end where `tag` starts.
    fn close_implied(&mut self, tag: &str) {
        if is(CLOSES_P, tag) {
            self.close(&["p"], SCOPES);
        }
        match tag {
            "li" => self.close(&["li"], &["ul", "ol", "menu", "table", "td", "th"]),
            "dt" | "dd" => self.close(&["dt", "dd"], &["dl", "table", "td", "th"]),
            "option" | "optgroup" => self.close(&["option"], &["select"]),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                if matches!(self.current_tag(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
                    self.pop();
                }
            }
            "a" | "button" | "nobr" => {
                self.close(&[tag], SCOPES);
                self.reopen.retain(|&id| self.dom.tag(id) != tag);
            }
            "td" | "th" => self.close(&["td", "th", "caption"], &["tr", "table"]),
            "tr" => self.close(&["tr", "caption", "colgroup"], &["table"]),
            "tbody" | "thead" | "tfoot" | "caption" | "colgroup" => self.close(
                &["tbody", "thead", "tfoot", "caption", "colgroup"],
                &["table"],
            ),
            _ => {}
        }
    }

    /// Opens the `<tbody>` and `<tr>` a page may leave out.
    fn add_missing_parts(&mut self, tag: &str) {
        let implied = |tag: &str| Element {
            tag: tag.to_owned(),
            attributes: Vec::new(),
        };
        if matches!(tag, "tr" | "td" | "th") && self.current_tag() == "table" {
            let id = self.append(implied("tbody"), true);
            self.push(id);
        }
        if matches!(tag, "td" | "th") && matches!(self.current_tag(), "tbody" | "thead" | "tfoot") {
            let id = self.append(implied("tr"), true);
            self.push(id);
        }
    }

    /// Closes up to and including the innermost of `tags`, unless one of `barriers` is further in.
    fn close(&mut self, tags: &[&str], barriers: &[&str]) {
        for i in (1..self.stack.len()).rev() {
            let tag = self.dom.tag(self.stack[i]);
            if is(tags, tag) {
                while self.stack.len() > i {
                    self.pop();
                }
                return;
            }
            if is(barriers, tag) {
                return;
            }
        }
    }

    /// Closes the current element before its own end tag.
    fn pop(&mut self) {
        let Some(id) = self.stack.pop() else { return };
        let tag = self.dom.tag(id);
        if matches!(tag, "td" | "th" | "table" | "caption") {
            self.reopen.clear();
        } else if is(FORMATTING, tag) && self.reopen.len() < MAX_REOPENED {
            self.reopen.insert(0, id);
        }
    }

    fn reopen_formatting(&mut self) {
        for id in std::mem::take(&mut self.reopen) {
            if let Some(element) = self.dom.element(id).cloned() {
                let id = self.append(element, false);
                self.push(id);
            }
        }
    }

    fn end(&mut self, tag: &str) {
        self.after_pre = false;
        if self.foreign > 0 {
            if let Some(i) = self.stack.iter().rposition(|&id| self.dom.tag(id) == tag) {
                self.foreign = self.foreign.saturating_sub(self.stack.len() - i);
                self.stack.truncate(i.max(1));
            }
            return;
        }
        match tag {
            "body" | "html" | "head" => return,
            "br" => {
                return self.start(
                    Element {
                        tag: "br".into(),
                        attributes: Vec::new(),
                    },
                    false,
                );
            }
            _ => {}
        }
        if let Some(at) = self.reopen.iter().rposition(|&id| self.dom.tag(id) == tag) {
            self.reopen.remove(at);
            return;
        }
        let heading = |t: &str| matches!(t, "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
        for i in (1..self.stack.len()).rev() {
            let open = self.dom.tag(self.stack[i]);
            if open == tag || (heading(open) && heading(tag)) {
                while self.stack.len() > i + 1 {
                    self.pop();
                }
                self.stack.pop();
                if is(SCOPES, tag) {
                    self.reopen.clear();
                }
                return;
            }
            if is(SCOPES, open) && !is(TABLE_PARTS, tag) && tag != "table" {
                break;
            }
            if open == "table" && tag != "table" {
                break;
            }
        }
        if tag == "p" {
            let id = self.append(
                Element {
                    tag: "p".into(),
                    attributes: Vec::new(),
                },
                false,
            );
            debug_assert_ne!(id, NONE);
        }
    }
}

fn tag_name(rest: &str) -> (String, &str) {
    let end = rest
        .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
        .unwrap_or(rest.len());
    (rest[..end].to_ascii_lowercase(), &rest[end..])
}

/// The attributes at the start of `rest`, whether the tag closes itself, and what follows its `>`.
fn attributes(mut rest: &str) -> (Vec<(String, String)>, bool, &str) {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut closed = false;
    loop {
        rest = rest.trim_ascii_start();
        if rest.is_empty() {
            return (out, closed, rest);
        }
        if let Some(after) = rest.strip_prefix('>') {
            return (out, closed, after);
        }
        if let Some(after) = rest.strip_prefix('/') {
            closed = true;
            rest = after;
            continue;
        }
        closed = false;
        let skip = rest.chars().next().map_or(0, char::len_utf8);
        let end = rest[skip..]
            .find(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>' | '='))
            .map_or(rest.len(), |at| at + skip);
        let name = rest[..end].to_ascii_lowercase();
        rest = &rest[end..];
        let mut value = "";
        if let Some(after) = rest.trim_ascii_start().strip_prefix('=') {
            (value, rest) = attribute_value(after.trim_ascii_start());
        }
        if !out.iter().any(|(n, _)| *n == name) {
            out.push((name, decode(value, true)));
        }
    }
}

fn attribute_value(rest: &str) -> (&str, &str) {
    for quote in ['"', '\''] {
        if let Some(inner) = rest.strip_prefix(quote) {
            let end = inner.find(quote).unwrap_or(inner.len());
            return (&inner[..end], inner.get(end + 1..).unwrap_or(""));
        }
    }
    let end = rest
        .find(|c: char| c.is_ascii_whitespace() || c == '>')
        .unwrap_or(rest.len());
    (&rest[..end], &rest[end..])
}

/// Splits `rest` at the end tag of the raw element `tag`.
fn raw_text<'a>(rest: &'a str, tag: &str) -> (&'a str, &'a str) {
    let mut from = 0;
    while let Some(at) = rest[from..].find("</") {
        let start = from + at;
        let name = start + 2..start + 2 + tag.len();
        let ends = rest
            .as_bytes()
            .get(name.end)
            .is_none_or(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/'));
        if ends && rest.get(name).is_some_and(|n| n.eq_ignore_ascii_case(tag)) {
            let after = rest[start..]
                .find('>')
                .map_or("", |end| &rest[start + end + 1..]);
            return (&rest[..start], after);
        }
        from = start + 2;
    }
    (rest, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The body written back as nested tags, for comparing structure.
    fn outline(source: &str) -> String {
        fn write(dom: &Dom, id: NodeId, out: &mut String) {
            match &dom.node(id).kind {
                Kind::Text(text) => out.push_str(text),
                Kind::Element(element) => {
                    out.push_str(&format!("<{}>", element.tag));
                    for child in dom.children(id) {
                        write(dom, child, out);
                    }
                    out.push_str(&format!("</{}>", element.tag));
                }
            }
        }
        let dom = parse(source);
        let mut out = String::new();
        for child in dom.children(BODY) {
            write(&dom, child, &mut out);
        }
        out
    }

    #[test]
    fn implies_the_end_tags_html_leaves_out() {
        assert_eq!(
            outline("<p>a<p>b<div>c</div>"),
            "<p>a</p><p>b</p><div>c</div>"
        );
        assert_eq!(
            outline("<ul><li>a<ul><li>b</ul><li>c</ul>"),
            "<ul><li>a<ul><li>b</li></ul></li><li>c</li></ul>"
        );
        assert_eq!(
            outline("<dl><dt>a<dd>b<dt>c</dl>"),
            "<dl><dt>a</dt><dd>b</dd><dt>c</dt></dl>"
        );
    }

    #[test]
    fn completes_tables() {
        assert_eq!(
            outline("<table><tr><td>a<td>b<tr><td>c</table>"),
            "<table><tbody><tr><td>a</td><td>b</td></tr><tr><td>c</td></tr></tbody></table>"
        );
        assert_eq!(
            outline("<table>stray<tr><td>a</td></tr></table>"),
            "stray<table><tbody><tr><td>a</td></tr></tbody></table>"
        );
    }

    #[test]
    fn carries_formatting_over_blocks() {
        assert_eq!(
            outline("<p><b>a<p>b</b>c"),
            "<p><b>a</b></p><p><b>b</b>c</p>"
        );
        assert_eq!(outline("<b>a<i>b</b>c</i>d"), "<b>a<i>b</i></b><i>c</i>d");
    }

    #[test]
    fn keeps_scripts_and_styles_as_text() {
        let dom = parse("<style>a > b { }</style><script>if (a < b) '</p>'</script>hi");
        let texts: Vec<String> = dom.children(HEAD).map(|id| dom.text(id)).collect();
        assert_eq!(texts, ["a > b { }", "if (a < b) '</p>'"]);
        assert_eq!(dom.text(BODY), "hi");
    }

    #[test]
    fn reads_attributes_in_every_form() {
        let dom =
            parse("<a HREF=x.html title='a \"b\"' data-n = \"1 &amp; 2\" checked id=q/>t</a>");
        let id = dom.node(BODY).first;
        let a = dom.element(id).expect("the link");
        assert_eq!(a.attribute("href"), Some("x.html"));
        assert_eq!(a.attribute("title"), Some("a \"b\""));
        assert_eq!(a.attribute("data-n"), Some("1 & 2"));
        assert_eq!(a.attribute("checked"), Some(""));
        assert_eq!(a.attribute("id"), Some("q/"));
    }

    #[test]
    fn survives_anything() {
        for source in [
            "",
            "<",
            "</",
            "<!",
            "<!--",
            "<a",
            "<a b",
            "<a b=",
            "<a b='",
            "</a",
            "a<b",
            "<é>",
            "<a é=\"ü",
            "</p>",
            "</div></td>",
            "<table><table><td><table>",
            "<svg><p></svg>",
            "<svg/><p>a",
            "&",
            "<![CDATA[",
            "<title>x",
            "<textarea>\n</b>",
            "<select><option>a<option>b",
            "</br>",
            "<!-->x",
        ] {
            parse(source);
        }
        let deep = "<div>".repeat(5000) + "x" + &"</div>".repeat(5000);
        assert_eq!(parse(&deep).text(BODY), "x");
    }
}
