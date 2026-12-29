//! Books as EPUB 3 files. The reading app chooses the font, its size and the colors, so one file
//! serves a light and a dark screen.

use crate::{
    book::{Book, Node, Tag},
    layout::Layout,
};
use std::fmt::Write;

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' | '\t' => out.push(c),
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

fn body(nodes: &[Node], layout: &Layout, out: &mut String) {
    for node in nodes {
        let (open, name, inside) = match node {
            Node::Text(text) => {
                out.push_str(&escape(text));
                continue;
            }
            Node::Tag(Tag::Plain("br"), _) => {
                out.push_str("<br/>");
                continue;
            }
            Node::Tag(Tag::Plain("hr"), _) => {
                let text = match layout.scene_break.trim() {
                    "" => "\u{a0}".into(),
                    text => escape(text),
                };
                let _ = writeln!(out, "<p class=\"scene\">{text}</p>");
                continue;
            }
            Node::Tag(Tag::Plain(name), inside) => (String::new(), (*name).to_owned(), inside),
            Node::Tag(Tag::Heading(level), inside) => {
                (String::new(), format!("h{}", (*level).max(2)), inside)
            }
            Node::Tag(Tag::Ordered(start), inside) => {
                (format!(" start=\"{start}\""), "ol".into(), inside)
            }
            Node::Tag(Tag::Link(address), inside) if address.starts_with("http") => {
                (format!(" href=\"{}\"", escape(address)), "a".into(), inside)
            }
            Node::Tag(Tag::Link(_), inside) => {
                body(inside, layout, out);
                continue;
            }
        };
        let _ = write!(out, "<{name}{open}>");
        body(inside, layout, out);
        let _ = write!(out, "</{name}>");
        if matches!(&*name, "p" | "ul" | "ol" | "blockquote" | "table") || name.starts_with('h') {
            out.push('\n');
        }
    }
}

fn page(title: &str, layout: &Layout, body: &str) -> String {
    let lang = &layout.language;
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n\
         <html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{lang}\" xml:lang=\"{lang}\">\n\
         <head><title>{}</title><link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/></head>\n\
         <body>\n{body}</body>\n</html>\n",
        escape(title)
    )
}

fn style(l: &Layout) -> String {
    let align = if l.heading_align == 0 {
        "center"
    } else {
        "left"
    };
    format!(
        "body {{ line-height: {}; text-align: {}; -epub-hyphens: {hyphens}; hyphens: {hyphens}; widows: 2; orphans: 2; }}\n\
         p {{ margin: 0 0 {}em; text-indent: {}em; }}\n\
         h1 + p, h2 + p, h3 + p, .scene + p, li p, blockquote p {{ text-indent: 0; }}\n\
         h1, h2, h3, h4, h5, h6 {{ text-align: left; font-weight: {weight}; line-height: 1.25; -epub-hyphens: none; hyphens: none; break-after: avoid; }}\n\
         h1 {{ text-align: {align}; font-size: {}em; margin: {}em 0 1.2em; }}\n\
         .number {{ text-align: {align}; text-indent: 0; margin: 2em 0 0; }}\n\
         .number + h1 {{ margin-top: 0.4em; }}\n\
         .scene {{ text-align: center; text-indent: 0; margin: 1.2em 0; }}\n\
         .title {{ text-align: center; margin-top: 30%; }}\n\
         .author {{ text-align: center; text-indent: 0; }}\n",
        l.line_spacing,
        if l.justify { "justify" } else { "left" },
        l.paragraph_gap,
        l.indent,
        l.heading_size,
        if l.heading_space > 0. { 2 } else { 0 },
        hyphens = if l.hyphenate { "auto" } else { "manual" },
        weight = if l.heading_bold { "bold" } else { "normal" },
    )
}

/// `2026-12-27T12:00:00Z`, by Howard Hinnant's `civil_from_days`.
fn date(seconds: u64) -> String {
    let days = seconds / 86400 + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + u64::from(month <= 2);
    let (h, m, s) = (seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}Z")
}

/// A name for the book that stays the same, so a reading app replaces the older export.
fn id(series: &str, title: &str) -> String {
    let hash = |seed: u64| {
        let bytes = series.bytes().chain([0]).chain(title.bytes());
        bytes.fold(0xcbf2_9ce4_8422_2325 ^ seed, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
    };
    let (a, b) = (hash(0), hash(0x9e37_79b9_7f4a_7c15));
    format!(
        "urn:uuid:{:08x}-{:04x}-8{:03x}-a{:03x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xffff,
        a & 0xfff,
        b >> 52,
        b & 0xffff_ffff_ffff
    )
}

pub(crate) fn epub(series: &str, book: &Book, layout: &Layout, now: u64) -> Vec<u8> {
    let title = escape(&book.title);
    let mut files = Vec::new();
    if layout.title_page {
        let mut text = format!("<h1 class=\"title\">{title}</h1>\n");
        if !layout.author.is_empty() {
            let _ = writeln!(text, "<p class=\"author\">{}</p>", escape(&layout.author));
        }
        files.push(("title".to_owned(), page(&book.title, layout, &text)));
    }
    let mut list = String::new();
    for (at, chapter) in book.chapters.iter().enumerate() {
        let mut text = String::new();
        if let Some(number) = &chapter.number {
            let _ = writeln!(text, "<p class=\"number\">{}</p>", escape(number));
        }
        let head = escape(&chapter.title);
        let _ = writeln!(text, "<h1>{head}</h1>");
        body(&chapter.text, layout, &mut text);
        let name = format!("chapter-{:03}", at + 1);
        let _ = writeln!(list, "<li><a href=\"{name}.xhtml\">{head}</a></li>");
        files.push((name, page(&chapter.title, layout, &text)));
    }
    let nav = page(
        &book.title,
        layout,
        &format!(
            "<nav epub:type=\"toc\" id=\"toc\">\n<h1>{title}</h1>\n<ol>\n{list}</ol>\n</nav>\n"
        ),
    );
    let (mut items, mut spine) = (String::new(), String::new());
    for (name, _) in &files {
        let _ = writeln!(
            items,
            "<item id=\"{name}\" href=\"{name}.xhtml\" media-type=\"application/xhtml+xml\"/>"
        );
        let _ = writeln!(spine, "<itemref idref=\"{name}\"/>");
        if name == "title" && layout.contents {
            spine.push_str("<itemref idref=\"nav\"/>\n");
        }
    }
    if layout.contents && !layout.title_page {
        spine.insert_str(0, "<itemref idref=\"nav\"/>\n");
    }
    let author = if layout.author.is_empty() {
        String::new()
    } else {
        format!("<dc:creator>{}</dc:creator>\n", escape(&layout.author))
    };
    let package = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"id\">\n\
         <metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n\
         <dc:identifier id=\"id\">{}</dc:identifier>\n<dc:title>{title}</dc:title>\n\
         <dc:language>{}</dc:language>\n{author}<meta property=\"dcterms:modified\">{}</meta>\n</metadata>\n\
         <manifest>\n<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n\
         <item id=\"style\" href=\"style.css\" media-type=\"text/css\"/>\n{items}</manifest>\n\
         <spine>\n{spine}</spine>\n</package>\n",
        id(series, &book.title),
        layout.language,
        date(now),
    );
    let container = "<?xml version=\"1.0\"?>\n\
        <container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\n\
        <rootfiles><rootfile full-path=\"book/book.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles>\n\
        </container>\n";
    // A reading app knows the file by its first entry, which must be this.
    let mut all = vec![
        ("mimetype".to_owned(), "application/epub+zip".to_owned()),
        ("META-INF/container.xml".into(), container.into()),
        ("book/book.opf".into(), package),
        ("book/nav.xhtml".into(), nav),
        ("book/style.css".into(), style(layout)),
    ];
    all.extend(
        files
            .into_iter()
            .map(|(name, text)| (format!("book/{name}.xhtml"), text)),
    );
    zip(&all)
}

fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

/// A ZIP file that holds its files as they are, which text of the size of a book can afford.
fn zip(files: &[(String, String)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut list = Vec::new();
    for (name, text) in files {
        let at = out.len() as u32;
        let size = (text.len() as u32).to_le_bytes();
        // Version 2.0, names in UTF-8, stored, and the first day the format knows.
        let mut entry = vec![20, 0, 0, 8, 0, 0, 0, 0, 0x21, 0];
        entry.extend(crc(text.as_bytes()).to_le_bytes());
        entry.extend(size);
        entry.extend(size);
        entry.extend((name.len() as u16).to_le_bytes());
        entry.extend([0, 0]);
        out.extend(b"PK\x03\x04");
        out.extend(&entry);
        out.extend(name.bytes());
        out.extend(text.bytes());
        list.extend(b"PK\x01\x02\x14\x00");
        list.extend(&entry);
        list.extend([0; 10]);
        list.extend(at.to_le_bytes());
        list.extend(name.bytes());
    }
    let (at, count) = (out.len() as u32, (files.len() as u16).to_le_bytes());
    let size = list.len() as u32;
    out.extend(list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(count);
    out.extend(count);
    out.extend(size.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_epub_is_a_zip_that_starts_with_its_type() {
        let layout = Layout {
            author: "A & B".into(),
            ..Layout::default()
        };
        let book = Book::new("Night", &crate::pdf::tests::sample(), "Rain", None, &layout);
        let made = epub("Night", &book, &layout, 1_798_372_800);
        assert_eq!(&made[30..58], b"mimetypeapplication/epub+zip");
        let text = String::from_utf8_lossy(&made);
        for part in [
            "<dc:creator>A &amp; B</dc:creator>",
            "2026-12-27T12:00:00Z",
            "<p class=\"number\">1</p>\n<h1>The Bar</h1>",
            "<ol start=\"3\">",
            "<p class=\"scene\">* * *</p>",
            "<a href=\"chapter-002.xhtml\">Chapter 2</a>",
        ] {
            assert!(text.contains(part), "{part} is missing");
        }
        assert_eq!(crc(b"123456789"), 0xcbf4_3926);
        assert_eq!(date(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(id("Night", "Rain").len(), 45);
        assert_ne!(id("Night", "Rain"), id("NightR", "ain"));
    }
}
