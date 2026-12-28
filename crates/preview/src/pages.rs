//! Turns files into documents of `g1-doc`: web pages, Markdown, notebooks, tables, books, sound and
//! the lists of what is in an archive.

use std::path::Path;
use std::process::Command;

use g1::doc::{Document, Look, Resource, ResourceKind, markdown};
use g1::llm::JsonValue;
use g1::uic::{tr, trn};

use crate::content::{Content, Preview, clock, size_text, text_of};
use crate::kind::{Kind, Office};
use crate::office::{self, place, table};
use crate::picture;
use crate::tools::{Input, run, unpack};
use crate::xml::{Piece, attribute, escape, pieces};

/// The largest picture and style sheet of a book or document that are read.
const PICTURE: usize = 64 << 20;
const SHEET: usize = 4 << 20;
/// How many files of an archive are listed.
const LISTED: usize = 2000;

/// The look of tables, which use the whole width.
const TABLES: &str = "<style>
    body { margin: 0; font: 13px/1.4 system-ui; background: #fff; color: #222 }
    table { border-collapse: collapse } p { margin: 0 }
    h3, .about { margin: 14px 12px 8px; color: #777; font-size: 13px }
    td, th { border: 1px solid #d8d8dc; padding: 4px 9px; text-align: left; vertical-align: top }
    th { background: #f0f0f3 } .n { text-align: right }
    @media (prefers-color-scheme: dark) {
        body { background: #17181c; color: #dcdce0 } td, th { border-color: #34363d }
        th { background: #24262c } h3, .about { color: #999 }
    }</style>";

fn shown(document: Document, look: Look) -> Preview {
    Preview {
        content: Content::Document(Box::new(document), look),
        page: 0,
        pages: 1,
        about: String::new(),
    }
}

fn sheet(table: &str, about: &str) -> Preview {
    let note = if about.is_empty() {
        String::new()
    } else {
        format!("<p class=about>{}</p>", escape(about))
    };
    shown(
        Document::html(&format!("{TABLES}{note}{table}")),
        Look::Page,
    )
}

pub(crate) fn html(path: &Path) -> Result<Preview, String> {
    let document = Document::open(path).map_err(|e| e.to_string())?;
    Ok(shown(document, Look::Page))
}

pub(crate) fn drawing(path: &Path) -> Result<Preview, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let source = "<!DOCTYPE html><body style=\"margin:0\"><img src=a.svg style=\"max-width:100%\">";
    let document = Document::html_with(source, &mut |_| Some(bytes.clone()));
    if document.missing().is_empty() {
        Ok(shown(document, Look::Page))
    } else {
        Err(tr!("It isn't a drawing that can be read."))
    }
}

pub(crate) fn markdown_page(path: &Path) -> Result<Preview, String> {
    // It is Markdown only by its name.
    let document = Document::open(path).map_err(|e| e.to_string())?;
    Ok(shown(document, Look::Reader))
}

/// The cells of a table in text, where quotes can hold what else ends a cell.
fn split(source: &str, by: char, most: usize) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted || cell.is_empty() => quoted = !quoted,
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
                if rows.len() >= most {
                    return rows;
                }
            }
            '\r' if !quoted => {}
            c if c == by && !quoted => row.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

pub(crate) fn table_page(path: &Path, by: char) -> Result<Preview, String> {
    let source = text_of(path)?;
    let source = source.trim_start_matches('\u{feff}');
    let first = source.lines().next().unwrap_or_default();
    // Where the comma is for decimals, a semicolon stands between the cells.
    let is_semicolon = by == ',' && first.matches(';').count() > first.matches(',').count();
    let rows = split(source, if is_semicolon { ';' } else { by }, 1001);
    let about = if rows.len() > 1000 {
        tr!("The first 1000 rows")
    } else {
        String::new()
    };
    Ok(sheet(&table(&rows, true), &about))
}

fn joined(value: Option<&JsonValue>) -> String {
    match value {
        Some(JsonValue::Array(lines)) => lines.iter().filter_map(JsonValue::as_str).collect(),
        Some(value) => value.as_str().unwrap_or_default().to_owned(),
        None => String::new(),
    }
}

pub(crate) fn notebook(path: &Path) -> Result<Preview, String> {
    let book = JsonValue::parse(&text_of(path)?).map_err(|e| e.to_string())?;
    let mut out = String::new();
    let cells = book.get("cells").map(JsonValue::items).unwrap_or_default();
    for cell in cells {
        let source = joined(cell.get("source"));
        if cell.get("cell_type").and_then(JsonValue::as_str) == Some("markdown") {
            out += &markdown(&source);
            continue;
        }
        out += &format!("<pre><code>{}</code></pre>", escape(&source));
        for output in cell
            .get("outputs")
            .map(JsonValue::items)
            .unwrap_or_default()
        {
            let data = output.get("data");
            let picture = joined(data.and_then(|data| data.get("image/png")));
            let text = match output.get("text") {
                Some(text) => joined(Some(text)),
                None => joined(data.and_then(|data| data.get("text/plain"))),
            };
            if !picture.is_empty() {
                let picture = picture.replace('\n', "");
                out += &format!("<img src=\"data:image/png;base64,{}\">", escape(&picture));
            } else if !text.is_empty() {
                out += &format!("<blockquote><pre>{}</pre></blockquote>", escape(&text));
            }
        }
    }
    Ok(shown(Document::html(&out), Look::Reader))
}

/// Gives a document in an archive what it refers to, from the folder it is in.
fn from_archive<'a>(
    path: &'a Path,
    folder: &'a str,
) -> impl FnMut(&Resource) -> Option<Vec<u8>> + 'a {
    let mut left = 80;
    move |resource| {
        if left == 0 || resource.url.contains(':') {
            return None;
        }
        left -= 1;
        let limit = match resource.kind {
            ResourceKind::Image => PICTURE,
            ResourceKind::Stylesheet => SHEET,
        };
        unpack(path, &place(folder, &decoded(&resource.url)), limit)
    }
}

/// An address without its `%20` and the like.
pub fn decoded(url: &str) -> String {
    let mut out = Vec::new();
    let mut rest = url.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let code = after.get(..2).filter(|_| *first == b'%');
        let code = code.and_then(|code| std::str::from_utf8(code).ok());
        match code.and_then(|code| u8::from_str_radix(code, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                rest = &after[2..];
            }
            None => {
                out.push(*first);
                rest = after;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn office_page(path: &Path, kind: Office, page: usize) -> Result<Preview, String> {
    let made = office::read(path, kind, page)
        .ok_or_else(|| tr!("It isn't a document that can be read."))?;
    let source = if made.is_sheet {
        format!("{TABLES}{}", made.html)
    } else {
        made.html
    };
    let document = Document::html_with(&source, &mut from_archive(path, ""));
    let look = if made.is_sheet {
        Look::Page
    } else {
        Look::Reader
    };
    Ok(Preview {
        page,
        pages: made.pages,
        about: made.title,
        ..shown(document, look)
    })
}

/// An e-book: its chapters in the order they are read, and its cover.
pub(crate) struct Book {
    pub chapters: Vec<String>,
    pub cover: Option<String>,
}

pub(crate) fn book(path: &Path) -> Option<Book> {
    let part = |name: &str| {
        let bytes = unpack(path, name, SHEET)?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    };
    let container = part("META-INF/container.xml")?;
    let package = pieces(&container)
        .into_iter()
        .find_map(|piece| match piece {
            Piece::Open("rootfile", with) => attribute(with, "full-path"),
            _ => None,
        })?;
    let folder = package.rsplit_once('/').map_or("", |(folder, _)| folder);
    let source = part(&package)?;
    let (mut items, mut order) = (Vec::new(), Vec::new());
    let (mut cover, mut cover_id) = (None, None);
    for piece in pieces(&source) {
        let Piece::Open(name, with) = piece else {
            continue;
        };
        match name {
            "item" => {
                if let (Some(id), Some(to)) = (attribute(with, "id"), attribute(with, "href")) {
                    let to = place(folder, &decoded(&to));
                    if attribute(with, "properties").is_some_and(|p| p.contains("cover-image")) {
                        cover = Some(to.clone());
                    }
                    items.push((id, to));
                }
            }
            "itemref" => order.extend(attribute(with, "idref")),
            "meta" if attribute(with, "name").as_deref() == Some("cover") => {
                cover_id = attribute(with, "content");
            }
            _ => {}
        }
    }
    let find = |id: &String| {
        let item = items.iter().find(|(of, _)| of == id)?;
        Some(item.1.clone())
    };
    Some(Book {
        chapters: order.iter().filter_map(find).collect(),
        cover: cover.or_else(|| find(&cover_id?)),
    })
}

/// The page that a link on a page of a book leads to.
pub fn linked(path: &Path, page: usize, link: &str) -> Option<usize> {
    let chapters = book(path)?.chapters;
    let from = chapters.get(page)?;
    let folder = from.rsplit_once('/').map_or("", |(folder, _)| folder);
    let to = place(folder, &decoded(link));
    chapters.iter().position(|chapter| *chapter == to)
}

/// XHTML as HTML: there, only some elements can be closed where they open.
fn closed(source: &str) -> String {
    const EMPTY: [&str; 14] = [
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source",
        "track", "wbr", "image",
    ];
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(at) = rest.find("/>") {
        let (before, after) = rest.split_at(at);
        let name = before.rfind('<').map(|start| {
            let name = before[start + 1..].split(|c: char| c.is_whitespace());
            name.into_iter().next().unwrap_or_default()
        });
        out += before;
        match name {
            Some(name) if !name.is_empty() && !EMPTY.contains(&name) => {
                out += &format!("></{name}>");
            }
            _ => out += "/>",
        }
        rest = &after[2..];
    }
    out + rest
}

pub(crate) fn chapter(path: &Path, page: usize) -> Result<Preview, String> {
    let book = book(path).ok_or_else(|| tr!("It isn't a book that can be read."))?;
    let name = book
        .chapters
        .get(page)
        .ok_or_else(|| tr!("It has no such chapter."))?;
    let bytes = unpack(path, name, 16 << 20).ok_or_else(|| tr!("This chapter can't be read."))?;
    let folder = name.rsplit_once('/').map_or("", |(folder, _)| folder);
    let source = closed(&String::from_utf8_lossy(&bytes));
    let document = Document::html_with(&source, &mut from_archive(path, folder));
    Ok(Preview {
        page,
        pages: book.chapters.len(),
        ..shown(document, Look::Reader)
    })
}

pub(crate) fn sound(path: &Path) -> Result<Preview, String> {
    let about = picture::about(path);
    let get = |key: &str| {
        let found = about.iter().find(|(of, _)| of == key);
        found.map(|(_, value)| value.as_str())
    };
    let wave = picture::wave(path, 1200, 260);
    if wave.is_none() && get("duration").is_none() {
        return Err(tr!("It isn't a sound that can be read."));
    }
    let cover = picture::cover(path, 600);
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut source = String::new();
    if cover.is_some() {
        source += "<p><img src=cover width=300></p>";
    }
    source += &format!("<h1>{}</h1>", escape(get("title").unwrap_or(&name)));
    for key in ["artist", "album", "date", "genre"] {
        if let Some(value) = get(key) {
            source += &format!("<p>{}</p>", escape(value));
        }
    }
    if wave.is_some() {
        source += "<p><img src=wave></p>";
    }
    let document = Document::html_with(&source, &mut |resource| match resource.url.as_str() {
        "cover" => cover.clone(),
        _ => wave.clone(),
    });
    let length = get("duration").and_then(|d| d.parse().ok());
    Ok(Preview {
        about: length.map(clock).unwrap_or_default(),
        ..shown(document, Look::Reader)
    })
}

/// A line of `bsdtar -tv`: the size, the date and the name.
fn listed(line: &str) -> Option<Vec<String>> {
    let mut rest = line;
    let mut words = Vec::new();
    for _ in 0..8 {
        let (word, after) = rest.trim_start().split_once(' ')?;
        words.push(word);
        rest = after;
    }
    let size = words[4].parse::<u64>();
    let is_folder = line.starts_with('d');
    let size = size.ok().filter(|_| !is_folder).map(size_text);
    Some(vec![
        rest.into(),
        size.unwrap_or_default(),
        words[5..].join(" "),
    ])
}

pub(crate) fn archive(path: &Path) -> Result<Preview, String> {
    let mut command = Command::new("bsdtar");
    command.args(["-tvf", "-"]).env("LC_ALL", "C.UTF-8");
    let list = run(&mut command, Input::File(path), 32 << 20).ok_or_else(|| {
        tr!("It can't be listed. It may need a password, or hold one file without a name.")
    })?;
    let list = String::from_utf8_lossy(&list);
    let count = list.lines().count();
    let mut rows = vec![vec![tr!("Name"), tr!("Size"), tr!("Changed")]];
    let mut out = String::new();
    // A table shows a thousand rows.
    for lines in list.lines().take(LISTED).collect::<Vec<_>>().chunks(999) {
        rows.truncate(1);
        rows.extend(lines.iter().filter_map(|line| listed(line)));
        out += &table(&rows, true);
    }
    let about = if count > LISTED {
        tr!(
            "The first {listed} of {total} files and folders",
            listed = LISTED,
            total = count
        )
    } else {
        trn!(count as u64, "{n} file or folder", "{n} files and folders")
    };
    Ok(sheet(&out, &about))
}

/// The pictures of a comic, in the order of their names.
pub(crate) fn comic_pages(path: &Path) -> Vec<String> {
    let mut names = crate::tools::members(path).unwrap_or_default();
    names.retain(|name| {
        let file = name.rsplit('/').next().unwrap_or_default();
        matches!(Kind::of(file), Some(Kind::Picture(_))) && !name.starts_with("__MACOSX")
    });
    names.sort_by_cached_key(|name| in_order(name));
    names
}

/// Sorts names with the numbers in them by their value, so that 10 comes after 9.
pub fn in_order(name: &str) -> String {
    let mut out = String::new();
    let mut digits = String::new();
    for c in name.to_lowercase().chars().chain(['\0']) {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            out += &format!("{digits:0>12}");
            digits.clear();
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_can_be_quoted() {
        let rows = split("a,\"b, \"\"c\"\"\n d\",\r\n1,2", ',', 9);
        assert_eq!(rows, [vec!["a", "b, \"c\"\n d", ""], vec!["1", "2"]]);
        assert_eq!(split("a\nb\nc", ',', 2).len(), 2);
    }

    #[test]
    fn elements_are_closed_as_html_needs_it() {
        assert_eq!(
            closed("<title/><br/><a id='x'/>b / > <img src='a' />"),
            "<title></title><br/><a id='x'></a>b / > <img src='a' />"
        );
    }

    #[test]
    fn a_listed_file_has_its_size_and_name() {
        let line = "-rw-r--r--  0 1000   1000     2048 Dec 26 13:20 b [1] x.txt";
        let row = listed(line).expect("a file");
        assert_eq!(row, ["b [1] x.txt", &size_text(2048), "Dec 26 13:20"]);
        assert!(listed("nothing").is_none());
    }

    #[test]
    fn numbers_in_names_sort_by_value() {
        let mut names = ["p10.png", "P9.png", "p1.png"];
        names.sort_by_key(|name| in_order(name));
        assert_eq!(names, ["p1.png", "P9.png", "p10.png"]);
    }
}
