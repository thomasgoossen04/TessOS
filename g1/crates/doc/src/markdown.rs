//! Markdown to HTML: CommonMark's blocks and inline marks with GitHub's tables, task lists,
//! strikethrough and bare links. HTML in the text is kept. Blocks are read line by line, and those
//! inside a quote or list item by the same code on the lines without its prefix.

use std::fmt::Write;

use g1_core::HashMap;

/// Quotes and lists deeper than this are read as text.
const DEEPEST: usize = 24;

/// Turns Markdown into the HTML of a page, for [`Document::html_with`](crate::Document::html_with).
/// Reads the CommonMark format with GitHub's tables, task lists, strikethrough and bare links.
/// Headings get the `id` that GitHub gives them. HTML in the text stays as it is.
pub fn markdown(source: &str) -> String {
    let lines: Vec<String> = source.lines().map(expand).collect();
    let mut lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let mut writer = Writer {
        links: definitions(&lines),
        ids: HashMap::default(),
        out: String::with_capacity(source.len() * 5 / 4),
    };
    if let Some(end) = front_matter(&lines) {
        writer.code("yaml", &lines[1..end]);
        lines.drain(..=end);
    }
    writer.blocks(&lines, false, 0);
    writer.out
}

/// A line with four spaces for each tab it starts with.
fn expand(line: &str) -> String {
    let text = line.trim_start_matches([' ', '\t']);
    let start = &line[..line.len() - text.len()];
    start.replace('\t', "    ") + text
}

/// The line that ends the settings some programs put above the text.
fn front_matter(lines: &[&str]) -> Option<usize> {
    if lines.first()?.trim_end() != "---" || !lines.get(1)?.contains(':') {
        return None;
    }
    let end = lines[1..]
        .iter()
        .position(|line| line.trim_end() == "---")?;
    Some(end + 1)
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn is_blank(line: &str) -> bool {
    line.trim().is_empty()
}

/// `line` without up to `count` spaces at its start.
fn dedent(line: &str, count: usize) -> &str {
    &line[indent(line).min(count)..]
}

/// The addresses and titles of `[name]: address "title"` lines, by name.
fn definitions(lines: &[&str]) -> HashMap<String, (String, String)> {
    let mut found = HashMap::default();
    let mut open: Option<Fence> = None;
    for line in lines {
        if let Some(fence) = &open {
            if fence.is_closed_by(line) {
                open = None;
            }
        } else if let Some(fence) = Fence::read(line) {
            open = Some(fence);
        } else if let Some((name, link)) = definition(line) {
            found.entry(name).or_insert(link);
        }
    }
    found
}

fn definition(line: &str) -> Option<(String, (String, String))> {
    let (name, rest) = line.trim().strip_prefix('[')?.split_once("]:")?;
    if name.is_empty() || name.starts_with('^') || name.contains(['[', ']']) || indent(line) > 3 {
        return None;
    }
    let (link, rest) = destination(rest.trim_start())?;
    rest.trim().is_empty().then(|| (key(name), link))
}

fn key(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

/// An address and the title after it, and the text that follows them.
fn destination(text: &str) -> Option<((String, String), &str)> {
    let (address, rest) = if let Some(text) = text.strip_prefix('<') {
        text.split_once('>')?
    } else {
        let mut depth = 0i32;
        let end = text.char_indices().find(|&(at, c)| {
            let escaped = text[..at].ends_with('\\');
            match c {
                '(' if !escaped => depth += 1,
                ')' if !escaped => depth -= 1,
                _ => {}
            }
            c.is_whitespace() || !(0..=DEEPEST as i32).contains(&depth)
        });
        text.split_at(end.map_or(text.len(), |(at, _)| at))
    };
    if address.is_empty() && !text.starts_with('<') {
        return None;
    }
    let after = rest.trim_start();
    let close = match after.chars().next() {
        Some(quote @ ('"' | '\'')) => quote,
        Some('(') => ')',
        _ => return Some(((unescape(address), String::new()), after)),
    };
    let inside = &after[1..];
    let (end, _) = inside.match_indices(close).find(|(at, _)| {
        let before = inside[..*at].bytes().rev();
        before.take_while(|byte| *byte == b'\\').count() % 2 == 0
    })?;
    let title = unescape(&inside[..end]);
    Some((
        (unescape(address), title),
        &inside[end + close.len_utf8()..],
    ))
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match chars.peek() {
            Some(next) if c == '\\' && next.is_ascii_punctuation() => {}
            _ => out.push(c),
        }
        if c == '\\' && chars.peek().is_some_and(char::is_ascii_punctuation) {
            out.extend(chars.next());
        }
    }
    out
}

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

/// The start of a block of code between lines of backticks or tildes.
struct Fence {
    mark: char,
    length: usize,
    indent: usize,
    lang: String,
}

impl Fence {
    fn read(line: &str) -> Option<Fence> {
        let text = line.trim_start();
        let mark = text.chars().next().filter(|c| matches!(c, '`' | '~'))?;
        let rest = text.trim_start_matches(mark);
        let length = text.len() - rest.len();
        if length < 3 || indent(line) > 3 || (mark == '`' && rest.contains('`')) {
            return None;
        }
        Some(Fence {
            mark,
            length,
            indent: indent(line),
            lang: rest.split_whitespace().next().unwrap_or("").into(),
        })
    }

    fn is_closed_by(&self, line: &str) -> bool {
        let text = line.trim();
        indent(line) <= 3 && text.len() >= self.length && text.chars().all(|c| c == self.mark)
    }
}

/// The start of a list item.
#[derive(Clone, Copy)]
struct Marker {
    /// `-`, `+`, `*`, `.` or `)`: another one starts another list.
    mark: char,
    number: Option<u32>,
    /// Where its text begins. Lines this far in belong to the item.
    content: usize,
}

impl Marker {
    fn read(line: &str) -> Option<Marker> {
        let start = indent(line);
        let text = &line[start..];
        let digits = text.bytes().take_while(u8::is_ascii_digit).count();
        let mark = text[digits..].chars().next()?;
        let bullet = digits == 0 && matches!(mark, '-' | '+' | '*');
        let ordered = (1..=9).contains(&digits) && matches!(mark, '.' | ')');
        let rest = &text[digits + mark.len_utf8()..];
        if start > 3 || !(bullet || ordered) || !(rest.is_empty() || rest.starts_with(' ')) {
            return None;
        }
        let space = match indent(rest) {
            _ if is_blank(rest) => 1,
            space @ 1..=4 => space,
            _ => 1,
        };
        Some(Marker {
            mark,
            number: text[..digits].parse().ok(),
            content: start + digits + 1 + space,
        })
    }

    fn continues(&self, line: &str) -> bool {
        Marker::read(line).is_some_and(|next| next.mark == self.mark) && !is_rule(line)
    }
}

fn is_rule(line: &str) -> bool {
    let mut marks = line.chars().filter(|c| *c != ' ');
    let Some(first) = marks.next().filter(|c| matches!(c, '-' | '*' | '_')) else {
        return false;
    };
    let mut count = 1;
    let same = marks.all(|c| {
        count += 1;
        c == first
    });
    same && count >= 3 && indent(line) <= 3
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let text = line.trim();
    let rest = text.trim_start_matches('#');
    let level = text.len() - rest.len();
    if !(1..=6).contains(&level) || indent(line) > 3 || !(rest.is_empty() || rest.starts_with(' '))
    {
        return None;
    }
    let bare = rest.trim_end_matches('#');
    let title = if bare.ends_with(' ') { bare } else { rest };
    Some((level, title.trim()))
}

fn is_html(line: &str) -> bool {
    let Some(rest) = line.trim_start().strip_prefix('<') else {
        return false;
    };
    let name = rest.trim_start_matches('/');
    let end = name.find(|c: char| !c.is_ascii_alphanumeric() && c != '-');
    let after = end.map_or("", |end| &name[end..]);
    rest.starts_with("!--")
        || (name.starts_with(|c: char| c.is_ascii_alphabetic())
            && (after.is_empty() || after.starts_with(['>', ' ', '/'])))
}

/// Whether a line ends the paragraph above it.
fn interrupts(line: &str) -> bool {
    let item = Marker::read(line).is_some_and(|marker| {
        marker.number.is_none_or(|number| number == 1)
            && !is_blank(&line[marker.content.min(line.len())..])
    });
    let quote = indent(line) <= 3 && line.trim_start().starts_with('>');
    item || quote
        || heading(line).is_some()
        || is_rule(line)
        || Fence::read(line).is_some()
        || is_html(line)
}

fn cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let mut cells = vec![String::new()];
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        let last = cells.last_mut().expect("there is always a cell");
        match c {
            '\\' if chars.peek() == Some(&'|') => last.extend(chars.next()),
            '\\' => {
                last.push(c);
                last.extend(chars.next());
            }
            '|' => cells.push(String::new()),
            _ => last.push(c),
        }
    }
    if cells.len() > 1 && cells.last().is_some_and(|cell| is_blank(cell)) {
        cells.pop();
    }
    cells
}

/// How the columns of a table are aligned, if `line` is the one below a table's titles.
fn alignments(line: &str) -> Option<Vec<&'static str>> {
    if !line.contains('-') || !line.contains(['|', ':']) {
        return None;
    }
    let align = |cell: &String| {
        let cell = cell.trim();
        let dashes = cell.trim_start_matches(':').trim_end_matches(':');
        if dashes.is_empty() || dashes.contains(|c| c != '-') {
            return None;
        }
        Some(match (cell.starts_with(':'), cell.ends_with(':')) {
            (true, true) => " align=center",
            (false, true) => " align=right",
            (true, false) => " align=left",
            (false, false) => "",
        })
    };
    cells(line).iter().map(align).collect()
}

struct Writer {
    links: HashMap<String, (String, String)>,
    /// How often each heading's id was used.
    ids: HashMap<String, usize>,
    out: String,
}

impl Writer {
    /// Writes the blocks in `lines`. The paragraphs of a `tight` list are only their text.
    fn blocks(&mut self, lines: &[&str], tight: bool, depth: usize) {
        let mut at = 0;
        while at < lines.len() {
            let line = lines[at];
            if is_blank(line) {
                at += 1;
            } else if indent(line) >= 4 {
                at = self.indented(lines, at);
            } else if let Some(fence) = Fence::read(line) {
                let code = &lines[at + 1..];
                let length = code.iter().position(|line| fence.is_closed_by(line));
                let length = length.unwrap_or(code.len());
                let code: Vec<&str> = code[..length]
                    .iter()
                    .map(|l| dedent(l, fence.indent))
                    .collect();
                self.code(&fence.lang, &code);
                at += length + 2;
            } else if let Some((level, title)) = heading(line) {
                self.heading(level, title);
                at += 1;
            } else if is_rule(line) {
                self.out.push_str("<hr>\n");
                at += 1;
            } else if depth < DEEPEST && line.trim_start().starts_with('>') {
                at = self.quote(lines, at, depth);
            } else if let Some(marker) = Marker::read(line).filter(|_| depth < DEEPEST) {
                at = self.list(lines, at, marker, depth);
            } else if is_html(line) {
                at = self.html(lines, at);
            } else if let Some(columns) = lines
                .get(at + 1)
                .and_then(|next| alignments(next))
                .filter(|columns| line.contains('|') && cells(line).len() == columns.len())
            {
                at = self.table(lines, at, &columns);
            } else if definition(line).is_some() {
                at += 1;
            } else {
                at = self.paragraph(lines, at, tight);
            }
        }
    }

    fn code(&mut self, lang: &str, lines: &[&str]) {
        self.out.push_str("<pre><code");
        if !lang.is_empty() {
            self.out.push_str(" class=\"language-");
            escape(lang, &mut self.out);
            self.out.push('"');
        }
        self.out.push('>');
        for line in lines {
            escape(line, &mut self.out);
            self.out.push('\n');
        }
        self.out.push_str("</code></pre>\n");
    }

    fn indented(&mut self, lines: &[&str], at: usize) -> usize {
        let belongs = |line: &&&str| indent(line) >= 4 || is_blank(line);
        let mut end = at + lines[at..].iter().take_while(belongs).count();
        while is_blank(lines[end - 1]) {
            end -= 1;
        }
        let code: Vec<&str> = lines[at..end].iter().map(|line| dedent(line, 4)).collect();
        self.code("", &code);
        end
    }

    fn heading(&mut self, level: usize, title: &str) {
        let text = self.inline(title);
        let mut id: String = plain(&text)
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
            .map(|c| if c == ' ' { '-' } else { c })
            .collect();
        let used = self.ids.entry(id.clone()).or_default();
        *used += 1;
        if *used > 1 {
            let _ = write!(id, "-{}", *used - 1);
        }
        let out = &mut self.out;
        let _ = writeln!(out, "<h{level} id=\"{id}\">{text}</h{level}>");
    }

    fn quote(&mut self, lines: &[&str], at: usize, depth: usize) -> usize {
        let mut inner = Vec::new();
        for line in &lines[at..] {
            let text = line.trim_start();
            match text.strip_prefix('>') {
                Some(text) if indent(line) <= 3 => {
                    inner.push(text.strip_prefix(' ').unwrap_or(text))
                }
                _ if is_blank(line) || interrupts(line) => break,
                _ if inner.last().is_some_and(|last| is_blank(last)) => break,
                _ => inner.push(text),
            }
        }
        self.out.push_str("<blockquote>\n");
        self.blocks(&inner, false, depth + 1);
        self.out.push_str("</blockquote>\n");
        at + inner.len()
    }

    fn list(&mut self, lines: &[&str], mut at: usize, first: Marker, depth: usize) -> usize {
        let mut items: Vec<Vec<&str>> = Vec::new();
        let mut loose = false;
        while at < lines.len() && first.continues(lines[at]) {
            let marker = Marker::read(lines[at]).unwrap_or(first);
            let mut item = vec![&lines[at][marker.content.min(lines[at].len())..]];
            at += 1;
            while at < lines.len() {
                let line = lines[at];
                let after_blank = item.last().is_some_and(|last| is_blank(last));
                if is_blank(line) {
                    item.push("");
                } else if indent(line) >= marker.content {
                    item.push(&line[marker.content..]);
                } else if after_blank || interrupts(line) || Marker::read(line).is_some() {
                    break;
                } else {
                    item.push(line.trim_start());
                }
                at += 1;
            }
            let length = item
                .iter()
                .rposition(|line| !is_blank(line))
                .map_or(0, |last| last + 1);
            let ended_blank = length < item.len();
            item.truncate(length);
            loose |=
                has_gap(&item) || (ended_blank && at < lines.len() && first.continues(lines[at]));
            items.push(item);
        }
        let tag = if first.number.is_some() { "ol" } else { "ul" };
        match first.number {
            Some(number) if number != 1 => {
                let _ = writeln!(self.out, "<ol start={number}>");
            }
            _ => {
                let _ = writeln!(self.out, "<{tag}>");
            }
        }
        for mut item in items {
            let task = item.first().and_then(|text| {
                let done = match text.get(..4)? {
                    "[ ] " => "",
                    "[x] " | "[X] " => " checked",
                    _ => return None,
                };
                Some((done, &text[4..]))
            });
            if let Some((done, text)) = task {
                item[0] = text;
                self.out.push_str("<li style=\"list-style: none\">");
                let _ = write!(self.out, "<input type=checkbox disabled{done}> ");
            } else {
                self.out.push_str("<li>");
            }
            self.blocks(&item, !loose, depth + 1);
            self.out.push_str("</li>\n");
        }
        let _ = writeln!(self.out, "</{tag}>");
        at
    }

    /// Writes HTML as it is, up to a blank line or the end of what keeps its blank lines.
    fn html(&mut self, lines: &[&str], at: usize) -> usize {
        let first = lines[at].trim_start().to_ascii_lowercase();
        let ends = [
            ("<!--", "-->"),
            ("<pre", "</pre>"),
            ("<script", "</script>"),
            ("<style", "</style>"),
        ];
        let end = ends.iter().find(|(start, _)| first.starts_with(start));
        let mut at = at;
        while at < lines.len() && (end.is_some() || !is_blank(lines[at])) {
            self.out.push_str(lines[at]);
            self.out.push('\n');
            at += 1;
            if end.is_some_and(|(_, end)| lines[at - 1].to_ascii_lowercase().contains(end)) {
                break;
            }
        }
        at
    }

    fn table(&mut self, lines: &[&str], at: usize, columns: &[&str]) -> usize {
        self.out.push_str("<table>\n");
        let mut end = at;
        while end < lines.len()
            && !is_blank(lines[end])
            && (end < at + 2 || !interrupts(lines[end]))
        {
            if end != at + 1 {
                let tag = if end == at { "th" } else { "td" };
                let mut cells = cells(lines[end]);
                cells.resize(columns.len(), String::new());
                self.out.push_str("<tr>");
                for (cell, align) in cells.iter().zip(columns) {
                    let text = self.inline(cell.trim());
                    let _ = write!(self.out, "<{tag}{align}>{text}</{tag}>");
                }
                self.out.push_str("</tr>\n");
            }
            end += 1;
        }
        self.out.push_str("</table>\n");
        end
    }

    fn paragraph(&mut self, lines: &[&str], at: usize, tight: bool) -> usize {
        let mut text = String::new();
        let mut end = at;
        while end < lines.len() && !is_blank(lines[end]) {
            let line = lines[end];
            if end > at {
                let underline = line.trim_end();
                let level = match underline.trim_start().chars().next() {
                    Some('=') if underline.trim_start().chars().all(|c| c == '=') => 1,
                    Some('-') if underline.trim_start().chars().all(|c| c == '-') => 2,
                    _ => 0,
                };
                if level > 0 && indent(line) <= 3 {
                    self.heading(level, text.trim());
                    return end + 1;
                }
                if interrupts(line) {
                    break;
                }
                text.push('\n');
            }
            text.push_str(line.trim_start());
            end += 1;
        }
        let html = self.inline(text.trim_end());
        if tight {
            self.out.push_str(&html);
            self.out.push('\n');
        } else {
            let _ = writeln!(self.out, "<p>{html}</p>");
        }
        end
    }

    fn inline(&self, text: &str) -> String {
        let mut inline = Inline {
            text,
            at: 0,
            pieces: Vec::new(),
            marks: Vec::new(),
            brackets: Vec::new(),
            unclosed: Vec::new(),
            links: &self.links,
        };
        inline.read();
        inline.pieces.concat()
    }
}

/// Whether a blank line separates the blocks of a list item. Those in its code don't.
fn has_gap(item: &[&str]) -> bool {
    let mut open: Option<Fence> = None;
    for (at, line) in item.iter().enumerate() {
        match &open {
            Some(fence) if fence.is_closed_by(line) => open = None,
            Some(_) => {}
            None if is_blank(line) => {
                return !item[at..]
                    .iter()
                    .find(|l| !is_blank(l))
                    .is_some_and(|l| indent(l) >= 2);
            }
            None => open = Fence::read(line),
        }
    }
    false
}

/// The text of a piece of HTML without its tags.
fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// Marks such as `**` that emphasis can begin at.
struct Mark {
    piece: usize,
    mark: char,
    count: usize,
    tags: String,
}

struct Bracket {
    piece: usize,
    image: bool,
    /// How many marks there were before it.
    marks: usize,
    /// Where its text starts.
    from: usize,
}

/// Reads the marks inside a paragraph from left to right, and goes back to the piece where
/// emphasis or a link began once its end is found.
struct Inline<'a> {
    text: &'a str,
    at: usize,
    pieces: Vec<String>,
    marks: Vec<Mark>,
    brackets: Vec<Bracket>,
    /// The lengths of backticks known to have no partner in the rest of the text.
    unclosed: Vec<usize>,
    links: &'a HashMap<String, (String, String)>,
}

impl Inline<'_> {
    fn read(&mut self) {
        while let Some(c) = self.text[self.at..].chars().next() {
            let rest = &self.text[self.at..];
            match c {
                '\\' => self.backslash(rest),
                '`' => self.code(rest),
                '*' | '_' | '~' => self.mark(c, rest),
                '!' if rest.starts_with("![") => self.open(2, true),
                '[' => self.open(1, false),
                ']' => self.close(),
                '<' => self.tag(rest),
                '\n' => {
                    let hard = self.text[..self.at].ends_with("  ");
                    self.push(if hard { "<br>\n" } else { "\n" }, 1);
                }
                'h' if self.starts_word() && self.bare_link(rest) => {}
                _ => {
                    let special = |c: char| "\\`*_~![]<\nh".contains(c);
                    let after = c.len_utf8();
                    let end = rest[after..]
                        .find(special)
                        .map_or(rest.len(), |end| end + after);
                    let html = rest[..end].replace('>', "&gt;");
                    self.push(&html, end);
                }
            }
        }
        for mark in std::mem::take(&mut self.marks) {
            self.settle(&mark);
        }
    }

    fn push(&mut self, html: &str, length: usize) {
        self.pieces.push(html.into());
        self.at += length;
    }

    fn starts_word(&self) -> bool {
        !self.text[..self.at].ends_with(|c: char| c.is_alphanumeric())
    }

    fn backslash(&mut self, rest: &str) {
        match rest[1..].chars().next() {
            Some('\n') => self.push("<br>\n", 2),
            Some(c) if c.is_ascii_punctuation() => {
                let mut html = String::new();
                escape(&rest[1..2], &mut html);
                self.push(&html, 2);
            }
            _ => self.push("\\", 1),
        }
    }

    fn code(&mut self, rest: &str) {
        let body = rest.trim_start_matches('`');
        let length = rest.len() - body.len();
        let mut from = 0;
        while !self.unclosed.contains(&length)
            && let Some(found) = body[from..].find('`')
        {
            let start = from + found;
            let after = body[start..].trim_start_matches('`');
            from = body.len() - after.len();
            if from - start == length {
                let text = body[..start].replace('\n', " ");
                let spaced = text.starts_with(' ') && text.ends_with(' ') && !is_blank(&text);
                let text = if spaced {
                    &text[1..text.len() - 1]
                } else {
                    &text
                };
                let mut html = String::from("<code>");
                escape(text, &mut html);
                html.push_str("</code>");
                self.push(&html, length + from);
                return;
            }
        }
        self.unclosed.push(length);
        self.push(&rest[..length], length);
    }

    fn mark(&mut self, mark: char, rest: &str) {
        let after = rest.trim_start_matches(mark);
        let mut count = rest.len() - after.len();
        let length = count;
        let before = self.text[..self.at].chars().next_back().unwrap_or(' ');
        let next = after.chars().next().unwrap_or(' ');
        let is_mark =
            |c: char| c.is_ascii_punctuation() || (!c.is_alphanumeric() && !c.is_whitespace());
        let left =
            !next.is_whitespace() && (!is_mark(next) || before.is_whitespace() || is_mark(before));
        let right =
            !before.is_whitespace() && (!is_mark(before) || next.is_whitespace() || is_mark(next));
        let (opens, closes) = match mark {
            '_' => (
                left && (!right || is_mark(before)),
                right && (!left || is_mark(next)),
            ),
            '~' => (left && count == 2, right && count == 2),
            _ => (left, right),
        };
        let floor = self.brackets.last().map_or(0, |bracket| bracket.marks);
        while closes && count > 0 {
            let open = self.marks[floor..]
                .iter()
                .rposition(|open| open.mark == mark);
            let Some(open) = open.map(|open| open + floor) else {
                break;
            };
            for unused in self.marks.split_off(open + 1) {
                self.settle(&unused);
            }
            let used = count.min(self.marks[open].count).min(2);
            let tag = match (mark, used) {
                ('~', _) => "del",
                (_, 2) => "strong",
                _ => "em",
            };
            let opening = &mut self.marks[open];
            opening.tags.insert_str(0, &format!("<{tag}>"));
            opening.count -= used;
            count -= used;
            self.pieces.push(format!("</{tag}>"));
            if self.marks[open].count == 0
                && let Some(done) = self.marks.pop()
            {
                self.settle(&done);
            }
        }
        if opens && count > 0 {
            self.marks.push(Mark {
                piece: self.pieces.len(),
                mark,
                count,
                tags: String::new(),
            });
        }
        let left_over = mark.to_string().repeat(count);
        self.push(&left_over, length);
    }

    /// Writes what is left of marks and the tags that begin there.
    fn settle(&mut self, mark: &Mark) {
        self.pieces[mark.piece] = mark.mark.to_string().repeat(mark.count) + &mark.tags;
    }

    fn open(&mut self, length: usize, image: bool) {
        self.brackets.push(Bracket {
            piece: self.pieces.len(),
            image,
            marks: self.marks.len(),
            from: self.at + length,
        });
        self.push(if image { "![" } else { "[" }, length);
    }

    fn close(&mut self) {
        let Some(open) = self.brackets.pop() else {
            return self.push("]", 1);
        };
        let Some(((address, title), length)) = self.target(&self.text[open.from..self.at]) else {
            return self.push("]", 1);
        };
        for unused in self.marks.split_off(open.marks) {
            self.settle(&unused);
        }
        let mut html = String::new();
        let (tag, attribute) = if open.image {
            ("img", "src")
        } else {
            ("a", "href")
        };
        let _ = write!(html, "<{tag} {attribute}=\"");
        escape(&address, &mut html);
        html.push('"');
        if !title.is_empty() {
            html.push_str(" title=\"");
            escape(&title, &mut html);
            html.push('"');
        }
        if open.image {
            let alt = plain(&self.pieces[open.piece + 1..].concat());
            self.pieces.truncate(open.piece);
            let _ = write!(html, " alt=\"{}\">", alt.replace('"', "&quot;"));
            self.push(&html, 1 + length);
        } else {
            html.push('>');
            self.pieces[open.piece] = html;
            self.push("</a>", 1 + length);
            self.brackets.retain(|bracket| bracket.image);
        }
    }

    /// Where the link that ends here goes, and the length of what says so after the `]`.
    fn target(&self, name: &str) -> Option<((String, String), usize)> {
        let rest = &self.text[self.at + 1..];
        if let Some(inside) = rest.strip_prefix('(') {
            let trimmed = inside.trim_start();
            if let Some(after) = trimmed.strip_prefix(')') {
                return Some((<_>::default(), rest.len() - after.len()));
            }
            if let Some((link, after)) = destination(trimmed)
                && let Some(after) = after.trim_start().strip_prefix(')')
            {
                return Some((link, rest.len() - after.len()));
            }
        }
        let named = rest.strip_prefix('[').and_then(|rest| rest.split_once(']'));
        let (name, length) = match named {
            Some(("", _)) => (name, 2),
            Some((name, _)) => (name, name.len() + 2),
            None => (name, 0),
        };
        if self.links.is_empty() || name.len() > 1000 {
            return None;
        }
        Some((self.links.get(&key(name))?.clone(), length))
    }

    fn tag(&mut self, rest: &str) {
        let limit = rest
            .char_indices()
            .nth(4000)
            .map_or(rest.len(), |(at, _)| at);
        let Some(end) = rest[..limit].find('>') else {
            return self.push("&lt;", 1);
        };
        let inside = &rest[1..end];
        let address = !inside.contains(char::is_whitespace)
            && (inside.contains("://") || inside.starts_with("mailto:"));
        if address {
            self.link(inside, end + 1);
        } else if inside.contains('@') && !inside.contains(['/', ' ', '=']) {
            let mut text = String::new();
            escape(inside, &mut text);
            self.push(&format!("<a href=\"mailto:{text}\">{text}</a>"), end + 1);
        } else if inside.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!')) {
            self.push(&rest[..=end], end + 1);
        } else {
            self.push("&lt;", 1);
        }
    }

    fn link(&mut self, address: &str, length: usize) {
        let mut text = String::new();
        escape(address, &mut text);
        self.push(&format!("<a href=\"{text}\">{text}</a>"), length);
    }

    fn bare_link(&mut self, rest: &str) -> bool {
        let inside = self.brackets.iter().any(|bracket| !bracket.image);
        if inside || !(rest.starts_with("http://") || rest.starts_with("https://")) {
            return false;
        }
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '<' | '`' | '|'));
        let mut address = &rest[..end.unwrap_or(rest.len())];
        loop {
            let open = address.matches('(').count() < address.matches(')').count();
            let shorter = address
                .trim_end_matches(['.', ',', ';', ':', '!', '?', '"', '\'', '*', '_', '~', ']']);
            let shorter = match shorter.strip_suffix(')') {
                Some(shorter) if open => shorter,
                _ => shorter,
            };
            if shorter == address {
                break;
            }
            address = shorter;
        }
        self.link(address, address.len());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(cases: &[(&str, &str)]) {
        for (source, html) in cases {
            assert_eq!(markdown(source).replace('\n', ""), *html, "{source}");
        }
    }

    #[test]
    fn marks_in_a_line() {
        check(&[
            (
                "a *b* **c** ***d***",
                "<p>a <em>b</em> <strong>c</strong> <em><strong>d</strong></em></p>",
            ),
            ("snake_case_name _x_", "<p>snake_case_name <em>x</em></p>"),
            ("2 * 3 * 4 **a", "<p>2 * 3 * 4 **a</p>"),
            ("*a _b* c_", "<p><em>a _b</em> c_</p>"),
            ("~~old~~ ~1", "<p><del>old</del> ~1</p>"),
            (
                "`a <b> *c*` ``x ` y``",
                "<p><code>a &lt;b&gt; *c*</code> <code>x ` y</code></p>",
            ),
            ("\\*a\\* `b", "<p>*a* `b</p>"),
            ("a  \nb\\\nc", "<p>a  <br>b<br>c</p>"),
            ("1 < 2 > 1 <b>x</b>", "<p>1 &lt; 2 &gt; 1 <b>x</b></p>"),
        ]);
    }

    #[test]
    fn links_and_images() {
        check(&[
            (
                "[a *b*](x.md \"T\")",
                "<p><a href=\"x.md\" title=\"T\">a <em>b</em></a></p>",
            ),
            ("[a](b(c)) [d]", "<p><a href=\"b(c)\">a</a> [d]</p>"),
            ("![a *b*](i.png)", "<p><img src=\"i.png\" alt=\"a b\"></p>"),
            (
                "![a](i.png \"b \\\"c\\\" \\\\\")",
                "<p><img src=\"i.png\" title=\"b &quot;c&quot; \\\" alt=\"a\"></p>",
            ),
            (
                "[![i](a.svg)](b)",
                "<p><a href=\"b\"><img src=\"a.svg\" alt=\"i\"></a></p>",
            ),
            (
                "[Home], [x][home]\n\n[home]: https://a.b",
                "<p><a href=\"https://a.b\">Home</a>, <a href=\"https://a.b\">x</a></p>",
            ),
            (
                "(https://a.b/c_d).",
                "<p>(<a href=\"https://a.b/c_d\">https://a.b/c_d</a>).</p>",
            ),
            (
                "<https://a.b>",
                "<p><a href=\"https://a.b\">https://a.b</a></p>",
            ),
        ]);
    }

    #[test]
    fn blocks() {
        check(&[
            (
                "# A b!\n## A b",
                "<h1 id=\"a-b\">A b!</h1><h2 id=\"a-b-1\">A b</h2>",
            ),
            (
                "Title\n=====\ntext\n***",
                "<h1 id=\"title\">Title</h1><p>text</p><hr>",
            ),
            (
                "```rs\na < b\n\n# c\n```\nd",
                "<pre><code class=\"language-rs\">a &lt; b# c</code></pre><p>d</p>",
            ),
            (
                "    code\n\ntext",
                "<pre><code>code</code></pre><p>text</p>",
            ),
            (
                "> a\nb\n> - c\n\nd",
                "<blockquote><p>ab</p><ul><li>c</li></ul></blockquote><p>d</p>",
            ),
            (
                "<p align=center>\n<b>x</b>\n</p>\n\ny",
                "<p align=center><b>x</b></p><p>y</p>",
            ),
            (
                "---\nname: a\n---\nb",
                "<pre><code class=\"language-yaml\">name: a</code></pre><p>b</p>",
            ),
        ]);
    }

    #[test]
    fn lists() {
        check(&[
            (
                "- a\n  more\n- b\n  1. c\n  2. d\n\nend",
                "<ul><li>amore</li><li>b<ol><li>c</li><li>d</li></ol></li></ul><p>end</p>",
            ),
            (
                "3. a\n\n4. b",
                "<ol start=3><li><p>a</p></li><li><p>b</p></li></ol>",
            ),
            (
                "- [x] done",
                "<ul><li style=\"list-style: none\"><input type=checkbox disabled checked> done</li></ul>",
            ),
            (
                "- a\n\n  ```\n  b\n  ```\n* c",
                "<ul><li><p>a</p><pre><code>b</code></pre></li></ul><ul><li>c</li></ul>",
            ),
            ("in 1986.\n1986. x", "<p>in 1986.1986. x</p>"),
        ]);
    }

    #[test]
    fn tables() {
        check(&[(
            "| a | b |\n|---|:-:|\n| `x\\|y` | *z* |\n| 1 |\n\nend",
            "<table><tr><th>a</th><th align=center>b</th></tr><tr><td><code>x|y</code></td><td align=center><em>z</em></td></tr><tr><td>1</td><td align=center></td></tr></table><p>end</p>",
        )]);
    }

    #[test]
    fn hostile_text_is_read_quickly() {
        let mut rng = g1_core::Rng::new(7);
        let parts = [
            "*", "_", "~~", "`", "[", "]", "(", ")", "!", "<", ">", "\n", "\n\n", "- ", "> ",
            "1. ", "|", "---", "#", " ", "    ", "é", "\\", "http://", ":", "=", "```\n", "<!--",
            "a",
        ];
        for _ in 0..3000 {
            let count = rng.range(1..60);
            let text: String = (0..count)
                .map(|_| parts[rng.range(0..parts.len())])
                .collect();
            markdown(&text);
        }
        for part in [
            "*a ", "a* ", "[", "[a](", "`", "` ``", "> ", "- ", "<", "**_", "| ",
        ] {
            let started = std::time::Instant::now();
            markdown(&part.repeat(20_000));
            assert!(started.elapsed().as_secs() < 5, "{part}");
        }
    }
}
