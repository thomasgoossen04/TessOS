//! Documents of Word, Excel, PowerPoint and LibreOffice as HTML: their texts, tables and pictures,
//! without the layout of their pages.

use std::collections::HashMap;
use std::path::Path;

use crate::kind::Office;
use crate::tools::unpack;
use crate::xml::{Piece, attribute, escape, pieces};

/// The largest part that is read, and the most HTML that is made of one.
const LARGEST: usize = 96 << 20;
const MOST: usize = 3 << 20;
const ROWS: usize = 1000;
const COLUMNS: usize = 60;

/// One page of a document. Pictures are named by their place in the archive.
#[derive(Debug, Default)]
pub(crate) struct Made {
    pub html: String,
    pub is_sheet: bool,
    pub pages: usize,
    pub title: String,
}

fn part(path: &Path, name: &str) -> Option<String> {
    let bytes = unpack(path, name, LARGEST)?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The parts that a part refers to by a number, as places in the archive.
fn links(path: &Path, name: &str) -> HashMap<String, String> {
    let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
    let source = part(path, &format!("{folder}/_rels/{file}.rels")).unwrap_or_default();
    let mut links = HashMap::new();
    for piece in pieces(&source) {
        if let Piece::Open("Relationship", with) = piece
            && let (Some(id), Some(to)) = (attribute(with, "Id"), attribute(with, "Target"))
        {
            links.insert(id, place(folder, &to));
        }
    }
    links
}

/// Where `to` leads from a folder of the archive.
pub(crate) fn place(folder: &str, to: &str) -> String {
    let to = to.split(['#', '?']).next().unwrap_or(to);
    if let Some(to) = to.strip_prefix('/') {
        return to.into();
    }
    let mut parts: Vec<&str> = folder.split('/').filter(|p| !p.is_empty()).collect();
    for part in to.split('/') {
        match part {
            ".." => drop(parts.pop()),
            "." | "" => {}
            part => parts.push(part),
        }
    }
    parts.join("/")
}

pub(crate) fn read(path: &Path, kind: Office, page: usize) -> Option<Made> {
    match kind {
        Office::Docx => {
            let name = "word/document.xml";
            let styles = headings(&part(path, "word/styles.xml").unwrap_or_default());
            let html = text(&part(path, name)?, &links(path, name), &styles);
            Some(Made {
                html,
                pages: 1,
                ..Made::default()
            })
        }
        Office::Pptx => {
            let name = "ppt/presentation.xml";
            let slides = listed(path, name, "sldId");
            let slide = &slides.get(page)?.1;
            Some(Made {
                html: text(&part(path, slide)?, &links(path, slide), &HashMap::new()),
                pages: slides.len(),
                ..Made::default()
            })
        }
        Office::Xlsx => {
            let sheets = listed(path, "xl/workbook.xml", "sheet");
            let (title, sheet) = sheets.get(page)?;
            let strings = strings(&part(path, "xl/sharedStrings.xml").unwrap_or_default());
            let dates = dates(&part(path, "xl/styles.xml").unwrap_or_default());
            Some(Made {
                html: table(&cells(&part(path, sheet)?, &strings, &dates), false),
                is_sheet: true,
                pages: sheets.len(),
                title: title.clone(),
            })
        }
        Office::Open => {
            let source = part(path, "content.xml")?;
            Some(Made {
                is_sheet: source.contains("<office:spreadsheet"),
                html: open_text(&source),
                pages: 1,
                ..Made::default()
            })
        }
    }
}

/// The names and places of the slides or sheets, in their order.
fn listed(path: &Path, name: &str, element: &str) -> Vec<(String, String)> {
    let links = links(path, name);
    let source = part(path, name).unwrap_or_default();
    let all = pieces(&source).into_iter().filter_map(|piece| match piece {
        Piece::Open(of, with) if of == element => {
            let to = links.get(&attribute(with, "r:id")?)?;
            Some((attribute(with, "name").unwrap_or_default(), to.clone()))
        }
        _ => None,
    });
    all.collect()
}

/// The styles of Word that are headings, whose ids are in the language it was written in.
fn headings(source: &str) -> HashMap<String, usize> {
    let mut found = HashMap::new();
    let mut id = String::new();
    for piece in pieces(source) {
        match piece {
            Piece::Open("style", with) => id = attribute(with, "styleId").unwrap_or_default(),
            Piece::Open("name", with) => {
                let name = attribute(with, "val").unwrap_or_default().to_lowercase();
                let level = match name.strip_prefix("heading ") {
                    Some(level) => level.parse().ok(),
                    None => (name == "title").then_some(1),
                };
                if let Some(level) = level {
                    found.insert(id.clone(), level);
                }
            }
            _ => {}
        }
    }
    found
}

/// A paragraph that is being read.
#[derive(Default)]
struct Paragraph {
    html: String,
    level: usize,
    is_item: bool,
}

/// The text of a Word document or a slide.
fn text(
    source: &str,
    links: &HashMap<String, String>,
    headings: &HashMap<String, usize>,
) -> String {
    let mut out = String::new();
    // A text box has paragraphs inside of a paragraph.
    let mut open: Vec<Paragraph> = Vec::new();
    let (mut in_run, mut in_text, mut in_list, mut is_title) = (false, false, false, false);
    let (mut bold, mut italic) = (false, false);
    let mut skipped = 0;
    for piece in pieces(source) {
        if out.len() > MOST {
            break;
        }
        match piece {
            // Holds the same as what is before it, for old programs.
            Piece::Open("Fallback", _) => skipped += 1,
            Piece::Close("Fallback") => skipped -= 1,
            _ if skipped > 0 => {}
            Piece::Open("ph", with) => {
                let kind = attribute(with, "type").unwrap_or_default();
                is_title = ["title", "ctrTitle"].contains(&kind.as_str());
            }
            Piece::Close("sp") => is_title = false,
            Piece::Open("p", _) => open.push(Paragraph {
                level: usize::from(is_title),
                ..Paragraph::default()
            }),
            Piece::Open("pStyle", with) => {
                let id = attribute(with, "val").unwrap_or_default();
                if let (Some(p), Some(level)) = (open.last_mut(), headings.get(&id)) {
                    p.level = *level;
                }
            }
            Piece::Open("numPr", _) => {
                if let Some(p) = open.last_mut() {
                    p.is_item = true;
                }
            }
            Piece::Open("r", _) => (in_run, bold, italic) = (true, false, false),
            Piece::Close("r") => in_run = false,
            Piece::Open("rPr", with) if in_run => {
                let is_on = |name| attribute(with, name).is_some_and(|v| v == "1");
                (bold, italic) = (is_on("b"), is_on("i"));
            }
            Piece::Open(which @ ("b" | "i"), with) if in_run => {
                let off = attribute(with, "val").is_some_and(|v| ["0", "false"].contains(&&*v));
                if which == "b" {
                    bold = !off;
                } else {
                    italic = !off;
                }
            }
            Piece::Open("t", _) => in_text = true,
            Piece::Close("t") => in_text = false,
            Piece::Text(text) if in_text => {
                if let Some(p) = open.last_mut() {
                    let mut text = escape(&text);
                    if bold {
                        text = format!("<b>{text}</b>");
                    }
                    if italic {
                        text = format!("<i>{text}</i>");
                    }
                    p.html += &text;
                }
            }
            Piece::Open(which @ ("br" | "tab"), _) if in_run || which == "br" => {
                if let Some(p) = open.last_mut() {
                    p.html += if which == "br" { "<br>" } else { "&emsp;" };
                }
            }
            Piece::Open("blip", with) => {
                let to = attribute(with, "r:embed").and_then(|id| links.get(&id));
                if let Some(to) = to {
                    let image = format!("<img src=\"{}\">", escape(to));
                    match open.last_mut() {
                        Some(p) => p.html += &image,
                        None => out += &image,
                    }
                }
            }
            Piece::Close("p") => {
                let Some(p) = open.pop() else { continue };
                if p.html.is_empty() {
                    continue;
                }
                if p.is_item != in_list {
                    out += if p.is_item { "<ul>" } else { "</ul>" };
                    in_list = p.is_item;
                }
                let tag = match (p.is_item, p.level) {
                    (true, _) => "li".to_owned(),
                    (_, 0) => "p".to_owned(),
                    (_, level) => format!("h{}", level.min(6)),
                };
                out += &format!("<{tag}>{}</{tag}>", p.html);
            }
            Piece::Open(which @ ("tbl" | "tr" | "tc"), _) => {
                if std::mem::take(&mut in_list) {
                    out += "</ul>";
                }
                out += match which {
                    "tbl" => "<table>",
                    "tr" => "<tr>",
                    _ => "<td>",
                };
            }
            Piece::Close(which @ ("tbl" | "tr" | "tc")) => {
                if std::mem::take(&mut in_list) {
                    out += "</ul>";
                }
                out += match which {
                    "tbl" => "</table>",
                    "tr" => "</tr>",
                    _ => "</td>",
                };
            }
            _ => {}
        }
    }
    out
}

/// The text of a LibreOffice document, with each sheet or slide under its name.
fn open_text(source: &str) -> String {
    let mut out = String::new();
    let (mut depth, mut skipped, mut rows) = (0, 0, 0);
    // Empty cells wait for one with something in it.
    let mut waiting = 0;
    let mut heading = Vec::new();
    for piece in pieces(source) {
        if out.len() > MOST {
            break;
        }
        match piece {
            Piece::Open("annotation" | "tracked-changes" | "notes", _) => skipped += 1,
            Piece::Close("annotation" | "tracked-changes" | "notes") => skipped -= 1,
            _ if skipped > 0 => {}
            Piece::Open("table" | "page", with) => {
                rows = 0;
                if let Some(name) = attribute(with, "name") {
                    out += &format!("<h3>{}</h3>", escape(&name));
                }
                if with.contains("table:") {
                    out += "<table>";
                }
            }
            Piece::Close("table") => out += "</table>",
            Piece::Open("table-row", _) => {
                rows += 1;
                waiting = 0;
                out += "<tr>";
            }
            Piece::Close("table-row") => out += "</tr>",
            Piece::Open("table-cell" | "covered-table-cell", with) if rows <= ROWS => {
                let times = attribute(with, "number-columns-repeated");
                let times: usize = times.and_then(|n| n.parse().ok()).unwrap_or(1);
                waiting = (waiting + times.min(COLUMNS)).min(COLUMNS);
            }
            Piece::Open("h", with) => {
                let level = attribute(with, "outline-level").and_then(|l| l.parse().ok());
                let level = level.unwrap_or(1usize).clamp(1, 6);
                heading.push(level);
                depth += 1;
                out += &format!("<h{level}>");
            }
            Piece::Close("h") => {
                depth -= 1;
                out += &format!("</h{}>", heading.pop().unwrap_or(1));
            }
            Piece::Open("p", _) => {
                if rows > ROWS {
                    continue;
                }
                out += &"<td>".repeat(std::mem::take(&mut waiting));
                out += "<p>";
                depth += 1;
            }
            Piece::Close("p") if depth > 0 => {
                depth -= 1;
                out += "</p>";
            }
            Piece::Open("list", _) => out += "<ul>",
            Piece::Close("list") => out += "</ul>",
            Piece::Open("list-item", _) => out += "<li>",
            Piece::Close("list-item") => out += "</li>",
            Piece::Open("image", with) => {
                if let Some(to) = attribute(with, "href") {
                    out += &format!("<img src=\"{}\">", escape(&place("", &to)));
                }
            }
            Piece::Open("s", _) if depth > 0 => out.push(' '),
            Piece::Open("tab", _) if depth > 0 => out += "&emsp;",
            Piece::Open("line-break", _) if depth > 0 => out += "<br>",
            Piece::Text(text) if depth > 0 => out += &escape(&text),
            _ => {}
        }
    }
    out
}

/// The texts that the cells of a workbook share.
fn strings(source: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    let (mut in_text, mut skipped) = (false, false);
    for piece in pieces(source) {
        match piece {
            Piece::Open("si", _) => all.push(String::new()),
            // How it is pronounced.
            Piece::Open("rPh", _) => skipped = true,
            Piece::Close("rPh") => skipped = false,
            Piece::Open("t", _) => in_text = !skipped,
            Piece::Close("t") => in_text = false,
            Piece::Text(text) if in_text => {
                if let Some(last) = all.last_mut() {
                    *last += &text;
                }
            }
            _ => {}
        }
    }
    all
}

/// For each style of a cell, whether its number is a date.
fn dates(source: &str) -> Vec<bool> {
    let mut own = Vec::new();
    let mut styles = Vec::new();
    let mut in_cells = false;
    for piece in pieces(source) {
        match piece {
            Piece::Open("numFmt", with) => {
                let code = attribute(with, "formatCode").unwrap_or_default();
                let code = code.to_lowercase();
                if code.contains("yy") || code.contains("d/m") || code.contains("m/d") {
                    own.extend(attribute(with, "numFmtId"));
                }
            }
            Piece::Open("cellXfs", _) => in_cells = true,
            Piece::Close("cellXfs") => in_cells = false,
            Piece::Open("xf", with) if in_cells => {
                let id = attribute(with, "numFmtId").unwrap_or_default();
                let known = id.parse().is_ok_and(|id: u32| matches!(id, 14..=17 | 22));
                styles.push(known || own.contains(&id));
            }
            _ => {}
        }
    }
    styles
}

/// A day as Excel counts them, from the end of 1899.
fn date(serial: f64) -> String {
    // Counted from March of year 0, so that leap days come last in a year.
    let days = serial.floor() as i64 + 693_899;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let of_month = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{of_month:02}")
}

/// The column that a place such as `AB12` is in, counted from 0.
fn column(place: &str) -> usize {
    let letters = place.bytes().take_while(u8::is_ascii_alphabetic).take(4);
    let number = letters.fold(0, |n, b| {
        n * 26 + usize::from(b.to_ascii_uppercase() - b'A') + 1
    });
    number.saturating_sub(1)
}

fn cells(source: &str, strings: &[String], dates: &[bool]) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let (mut at, mut kind, mut is_date) = (0, String::new(), false);
    let mut in_value = false;
    for piece in pieces(source) {
        match piece {
            Piece::Open("row", _) if rows.len() >= ROWS => break,
            Piece::Open("row", _) => rows.push(Vec::new()),
            Piece::Open("c", with) => {
                let row = rows.last().map_or(0, Vec::len);
                at = attribute(with, "r").map_or(row, |place| column(&place));
                kind = attribute(with, "t").unwrap_or_default();
                let style = attribute(with, "s").and_then(|s| s.parse::<usize>().ok());
                is_date = style.is_some_and(|s| dates.get(s) == Some(&true));
            }
            Piece::Open("v" | "t", _) => in_value = true,
            Piece::Close("v" | "t") => in_value = false,
            Piece::Text(text) if in_value && at < COLUMNS => {
                let value = match (kind.as_str(), text.parse::<f64>()) {
                    ("s", Ok(n)) => strings.get(n as usize).cloned().unwrap_or_default(),
                    ("b", _) => if text == "1" { "TRUE" } else { "FALSE" }.into(),
                    // Sums such as 0.1 + 0.2 are kept with all of their digits.
                    ("" | "n", Ok(n)) if is_date => date(n),
                    ("" | "n", Ok(n)) => format!("{}", (n * 1e9).round() / 1e9),
                    _ => text,
                };
                if let Some(row) = rows.last_mut() {
                    if row.len() <= at {
                        row.resize(at + 1, String::new());
                    }
                    row[at] += &value;
                }
            }
            _ => {}
        }
    }
    rows
}

/// Rows as an HTML table; the first can name the columns.
pub(crate) fn table(rows: &[Vec<String>], has_names: bool) -> String {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0).min(COLUMNS);
    let mut out = String::from("<table>");
    for (at, row) in rows.iter().take(ROWS).enumerate() {
        let tag = if at == 0 && has_names { "th" } else { "td" };
        out += "<tr>";
        for cell in 0..width {
            let text = row.get(cell).map_or("", String::as_str);
            let short: String = text.chars().take(300).collect();
            let is_number = tag == "td" && short.trim().parse::<f64>().is_ok();
            let class = if is_number { " class=n" } else { "" };
            out += &format!("<{tag}{class}>{}</{tag}>", escape(&short));
        }
        out += "</tr>";
    }
    out + "</table>"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_document_becomes_html() {
        let styles = headings(r#"<w:style w:styleId="Kop1"><w:name w:val="heading 1"/></w:style>"#);
        let links = HashMap::from([("rId4".to_owned(), "word/media/a.png".to_owned())]);
        let source = r#"<w:body><w:p><w:pPr><w:pStyle w:val="Kop1"/></w:pPr><w:r><w:t>Plan</w:t></w:r></w:p>
            <w:p><w:r><w:rPr><w:b/></w:rPr><w:t>A &lt; B</w:t></w:r><w:r><w:t> c</w:t></w:r></w:p>
            <w:p><w:pPr><w:numPr/></w:pPr><w:r><w:t>one</w:t></w:r></w:p>
            <w:tbl><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            <w:p><w:r><a:blip r:embed="rId4"/></w:r></w:p></w:body>"#;
        assert_eq!(
            text(source, &links, &styles),
            "<h1>Plan</h1><p><b>A &lt; B</b> c</p><ul><li>one</li></ul>\
             <table><tr><td><p>x</p></td></tr></table><p><img src=\"word/media/a.png\"></p>"
        );
    }

    #[test]
    fn a_sheet_has_its_cells_in_their_places() {
        let shared = strings("<sst><si><t>Na</t><rPh><t>x</t></rPh><t>me</t></si></sst>");
        let dates = dates(r#"<cellXfs><xf numFmtId="0"/><xf numFmtId="14"/></cellXfs>"#);
        let source = r#"<row><c r="B1" t="s"><v>0</v></c></row>
            <row><c r="A2"><v>0.30000000000000004</v></c><c r="C2" s="1"><v>45292</v></c></row>"#;
        let rows = cells(source, &shared, &dates);
        assert_eq!(rows, [vec!["", "Name"], vec!["0.3", "", "2024-01-01"]]);
        assert_eq!((column("A1"), column("AB12")), (0, 27));
        assert_eq!(
            (date(60.0), date(36_585.0)),
            ("1900-02-28".into(), "2000-02-29".into())
        );
    }

    #[test]
    fn a_libreoffice_document_becomes_html() {
        let source = r#"<text:h text:outline-level="2">A</text:h><text:p>b<text:s/>c</text:p>
            <table:table table:name="T"><table:table-row>
            <table:table-cell table:number-columns-repeated="2"/><table:table-cell><text:p>x</text:p></table:table-cell>
            <table:table-cell table:number-columns-repeated="16000"/></table:table-row></table:table>"#;
        assert_eq!(
            open_text(source),
            "<h2>A</h2><p>b c</p><h3>T</h3><table><tr><td><td><td><p>x</p></tr></table>"
        );
        assert_eq!(place("OEBPS/text", "../img/a.png#x"), "OEBPS/img/a.png");
    }
}
