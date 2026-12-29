//! Books as PDF pages, set by the typst program. Everything from a page goes in as a string, so its
//! text can't run as typst code.

use crate::{
    agents::Scratch,
    book::{Book, Node, Tag},
    layout::{FONT, Layout},
};
use std::{fmt::Write, fs, io, path::PathBuf, process::Command, time::Duration};

pub(crate) fn typst() -> Option<PathBuf> {
    tess_code::find_program("typst")
}

fn string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("    "),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn body(nodes: &[Node], out: &mut String) {
    for node in nodes {
        match node {
            Node::Text(text) => {
                let _ = write!(out, "#{}", string(text));
            }
            Node::Tag(tag, inside) => element(tag, inside, out),
        }
    }
}

/// A call with one content block for each child that is `item`.
fn items(call: &str, item: &[&str], nodes: &[Node], out: &mut String) {
    let _ = write!(out, "\n#{call}");
    for node in nodes {
        if let Node::Tag(Tag::Plain(name), inside) = node
            && item.contains(name)
        {
            out.push('[');
            body(inside, out);
            out.push(']');
        }
    }
    out.push('\n');
}

fn element(tag: &Tag, inside: &[Node], out: &mut String) {
    let mut wrap = |before: &str, after: &str| {
        out.push_str(before);
        body(inside, out);
        out.push_str(after);
    };
    match tag {
        Tag::Plain("p") => wrap("\n\n", "\n\n"),
        Tag::Plain("em") => wrap("#emph[", "]"),
        Tag::Plain("strong") => wrap("#strong[", "]"),
        Tag::Plain("del") => wrap("#strike[", "]"),
        Tag::Plain("blockquote") => wrap("\n#quote(block: true)[", "]\n"),
        Tag::Plain("br") => out.push_str("#linebreak()"),
        Tag::Plain("hr") => out.push_str("\n#scene\n"),
        Tag::Plain(name @ ("code" | "pre")) => {
            let text = crate::book::plain(&Node::Tag(tag.clone(), inside.to_vec()));
            let _ = write!(
                out,
                "#raw(block: {}, {})",
                *name == "pre",
                string(text.trim_end())
            );
        }
        Tag::Plain("ul") => items("list()", &["li"], inside, out),
        Tag::Ordered(start) => items(&format!("enum(start: {start})"), &["li"], inside, out),
        Tag::Plain("table") => {
            let cells = |node: &Node| match node {
                Node::Tag(Tag::Plain("tr"), cells) => cells.clone(),
                _ => Vec::new(),
            };
            let columns = inside.iter().map(|row| cells(row).len()).max();
            let all = inside.iter().flat_map(cells).collect::<Vec<_>>();
            let call = format!("table(columns: {})", columns.unwrap_or(1).max(1));
            items(&call, &["td", "th"], &all, out);
        }
        Tag::Heading(level) => wrap(
            &format!("\n#heading(level: {}, outlined: false)[", (*level).max(2)),
            "]\n",
        ),
        Tag::Link(address) if address.starts_with("http") => {
            wrap(&format!("#link({})[", string(address)), "]");
        }
        Tag::Link(_) | Tag::Plain(_) => wrap("", ""),
    }
}

fn source(book: &Book, layout: &Layout, dark: bool) -> String {
    let l = layout;
    let (paper, ink) = if dark {
        (&l.dark_paper, &l.dark_ink)
    } else {
        (&l.light_paper, &l.light_ink)
    };
    let (left, right) = if l.mirrored {
        ("inside", "outside")
    } else {
        ("left", "right")
    };
    let title = string(&book.title);
    let fonts = |name: &str| format!("({}, {})", string(name), string(FONT));
    let mut out = format!(
        "#set document(title: {title}, author: {})\n\
         #let opens() = query(heading.where(level: 1)).any(h => h.location().page() == here().page())\n\
         #set page(width: {}mm, height: {}mm, fill: rgb({}), \
         margin: (top: {}mm, bottom: {}mm, {left}: {}mm, {right}: {}mm)",
        string(&l.author),
        l.page_width,
        l.page_height,
        string(paper),
        l.margin_top,
        l.margin_bottom,
        l.margin_inside,
        l.margin_outside,
    );
    if l.running_title {
        let _ = write!(
            out,
            ", header: context if not opens() {{ align(center, text(0.8em, {title})) }}"
        );
    }
    let number = "text(0.85em, counter(page).display(\"1\"))";
    match l.page_numbers {
        0 => {}
        1 => {
            let _ = write!(out, ", footer: context align(center, {number})");
        }
        _ => {
            let side = if l.mirrored {
                "if calc.odd(here().page()) { right } else { left }"
            } else {
                "right"
            };
            let _ = write!(out, ", footer: context align({side}, {number})");
        }
    }
    let align = if l.heading_align == 0 {
        "center"
    } else {
        "left"
    };
    let weight = if l.heading_bold { "bold" } else { "regular" };
    // The edges make a line exactly as high as the font size, and the leading adds the rest.
    let _ = write!(
        out,
        ")\n#set text(font: {}, size: {}pt, lang: {}, hyphenate: {}, fill: rgb({}), top-edge: 0.8em, bottom-edge: -0.2em)\n\
         #set par(leading: {leading}em, spacing: {}em, first-line-indent: {}em, justify: {})\n\
         #set table(stroke: 0.5pt + rgb({}))\n\
         #show selector.or(list, enum, table): set block(above: 1em, below: 1em)\n\
         #show heading: set text(font: {}, weight: \"{weight}\", hyphenate: false)\n\
         #show heading: set par(justify: false, first-line-indent: 0em)\n\
         #show heading.where(level: 1): it => block(width: 100%, below: 2.2em, align({align}, text({}em, it.body)))\n\
         #show heading.where(level: 2): it => block(above: 1.6em, below: 0.8em, text(1.05em, it.body))\n\
         #let scene = block(width: 100%, above: 1.4em, below: 1.4em, align(center, {}))\n",
        fonts(&l.font),
        l.size,
        string(&l.language),
        l.hyphenate,
        string(ink),
        l.line_spacing - 1. + l.paragraph_gap,
        l.indent,
        l.justify,
        string(ink),
        fonts(&l.heading_font),
        // Headings of the second level are 1.4 times and of the others 1.2 times the text already.
        l.heading_size / 1.4,
        string(&l.scene_break),
        leading = l.line_spacing - 1.,
    );
    if l.title_page {
        let _ = writeln!(
            out,
            "#page(header: none, footer: none, align(center + horizon)[#set par(justify: false)\n\
             #text(font: {}, 2.4em, hyphenate: false)[#{title}]\n#v(1.5em)\n#{}])",
            fonts(&l.heading_font),
            string(&l.author)
        );
    }
    if l.contents {
        out.push_str("#page(header: none, footer: none, outline(depth: 1))\n");
    }
    let start = |weak: bool| {
        if l.chapter_start == 1 {
            format!("#pagebreak(weak: {weak}, to: \"odd\")\n")
        } else {
            format!("#pagebreak(weak: {weak})\n")
        }
    };
    if l.mirrored {
        out.push_str("#pagebreak(weak: true, to: \"odd\")\n");
    }
    for (at, chapter) in book.chapters.iter().enumerate() {
        if at == 0 {
            out.push_str(&start(true));
            out.push_str("#counter(page).update(1)\n");
        } else if l.chapter_start == 2 {
            out.push_str("#v(3em, weak: true)\n");
        } else {
            out.push_str(&start(true));
        }
        if at == 0 || l.chapter_start != 2 {
            let _ = writeln!(out, "#v({}mm)", l.heading_space);
        }
        if let Some(number) = &chapter.number {
            let _ = writeln!(
                out,
                "#block(width: 100%, below: 0.8em, sticky: true, align({align}, text(font: {}, 1.1em, {})))",
                fonts(&l.heading_font),
                string(number)
            );
        }
        let _ = write!(out, "#heading(level: 1)[#{}]\n\n", string(&chapter.title));
        body(&chapter.text, &mut out);
    }
    out
}

/// What typst made, and what it warned about.
type Made = (Vec<u8>, Vec<String>);

fn run(scratch: &Scratch, args: &[&str]) -> io::Result<Made> {
    let program =
        typst().ok_or_else(|| io::Error::other("Install typst to make PDFs and previews."))?;
    let mut command = Command::new(program);
    command.current_dir(&scratch.0).args(args);
    let output = g1::proc::capture(
        command,
        g1::proc::Options {
            timeout: Some(Duration::from_secs(120)),
            ..Default::default()
        },
    )
    .map_err(io::Error::other)?;
    let said = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        let error = said.lines().find(|line| line.starts_with("error"));
        return Err(io::Error::other(format!(
            "typst can’t make this book: {}",
            error.unwrap_or("it stopped")
        )));
    }
    let mut warnings = said
        .lines()
        .filter_map(|line| line.strip_prefix("warning: "))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    warnings.sort();
    warnings.dedup();
    Ok((output.stdout, warnings))
}

pub(crate) fn pdf(book: &Book, layout: &Layout, dark: bool) -> io::Result<Made> {
    let scratch = Scratch::new()?;
    fs::write(scratch.0.join("book.typ"), source(book, layout, dark))?;
    run(&scratch, &["compile", "--format", "pdf", "book.typ", "-"])
}

pub(crate) struct Pages {
    /// PNG files by page number.
    pub pages: Vec<(usize, Vec<u8>)>,
    /// How many pages the book has.
    pub total: usize,
    pub warnings: Vec<String>,
}

/// Draws `count` pages from `first`, or the last page when the book is shorter.
pub(crate) fn pages(
    book: &Book,
    layout: &Layout,
    dark: bool,
    first: usize,
    count: usize,
) -> io::Result<Pages> {
    let scratch = Scratch::new()?;
    fs::write(scratch.0.join("book.typ"), source(book, layout, dark))?;
    // About 1100 pixels high, whatever the paper.
    let sharp = (1100. / (layout.page_height / 25.4)).round().to_string();
    let draw = |first: usize, last: usize| -> io::Result<Pages> {
        let range = format!("{first}-{last}");
        let (_, warnings) = run(
            &scratch,
            &[
                "compile",
                "--ppi",
                &sharp,
                "--pages",
                &range,
                "book.typ",
                "p-{p}-{t}.png",
            ],
        )?;
        let mut made = Pages {
            pages: Vec::new(),
            total: 0,
            warnings,
        };
        for entry in fs::read_dir(&scratch.0)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some((page, total)) = name
                .strip_prefix("p-")
                .and_then(|name| name.strip_suffix(".png")?.split_once('-'))
                && let (Ok(page), Ok(total)) = (page.parse(), total.parse())
            {
                made.total = total;
                if (first..=last).contains(&page) {
                    made.pages.push((page, fs::read(entry.path())?));
                }
            }
        }
        made.pages.sort_by_key(|(page, _)| *page);
        Ok(made)
    };
    let first = first.max(1);
    let last = first + count.max(1) - 1;
    let made = draw(first, last)?;
    if !made.pages.is_empty() {
        return Ok(made);
    }
    let total = draw(1, 1)?.total.max(1);
    draw(total, total)
}

/// The fonts typst can use.
pub(crate) fn fonts() -> io::Result<Vec<String>> {
    let (names, _) = run(&Scratch::new()?, &["fonts"])?;
    Ok(String::from_utf8_lossy(&names)
        .lines()
        .map(str::to_owned)
        .collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::series::Library;

    pub(crate) fn sample() -> Library {
        let long = "“Rain,” she said, *again*. It fell on the extraordinary city. ".repeat(60);
        [
            (
                "Stories/Rain/Chapters/01 The Bar.md".to_owned(),
                format!(
                    "{long}\n\n***\n\n{long}\n\n> quoted #panic() \\\\ \"x\"\n\n- a\n- b\n\n3. c\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n`code` [site](https://a.b) ~~x~~\n\n## Later\n\n{long}"
                ),
            ),
            ("Stories/Rain/Chapters/02.md".to_owned(), long),
        ]
        .into()
    }

    #[test]
    fn typst_sets_every_kind_of_page_in_every_layout() -> io::Result<()> {
        if typst().is_none() {
            return Ok(());
        }
        let layouts = [
            Layout::default(),
            Layout {
                author: "A \"quoted\" #name".into(),
                mirrored: true,
                chapter_start: 1,
                page_numbers: 2,
                heading_align: 1,
                heading_bold: true,
                ..Layout::default()
            },
            Layout {
                chapter_start: 2,
                page_numbers: 0,
                running_title: false,
                title_page: false,
                contents: false,
                justify: false,
                scene_break: String::new(),
                ..Layout::default()
            },
        ];
        for layout in layouts {
            let book = Book::new("Night", &sample(), "Rain", None, &layout);
            for dark in [false, true] {
                let (pdf, warnings) = pdf(&book, &layout, dark)?;
                assert!(
                    pdf.starts_with(b"%PDF-") && warnings.is_empty(),
                    "{warnings:?}"
                );
            }
            let some = pages(&book, &layout, true, 2, 2)?;
            let numbers = some.pages.iter().map(|(page, _)| *page).collect::<Vec<_>>();
            assert_eq!(numbers, [2, 3]);
            let past = pages(&book, &layout, false, 900, 2)?;
            assert_eq!(past.pages[0].0, some.total);
            assert!(g1::doc::decode_image(&past.pages[0].1).is_ok());
        }
        let layout = Layout {
            font: "No such font".into(),
            ..Layout::default()
        };
        let book = Book::new("Night", &sample(), "Rain", None, &layout);
        let (_, warnings) = pdf(&book, &layout, false)?;
        assert!(warnings[0].contains("no such font"), "{warnings:?}");
        Ok(())
    }
}
