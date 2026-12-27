//! How a finished book looks. The owner sets it on the book page and the agent in `Layout.txt`.

use std::fmt::Write;

#[derive(Clone, PartialEq)]
pub(crate) struct Layout {
    pub author: String,
    pub language: String,
    pub page_width: f32,
    pub page_height: f32,
    pub margin_top: f32,
    pub margin_bottom: f32,
    pub margin_inside: f32,
    pub margin_outside: f32,
    pub mirrored: bool,
    pub font: String,
    pub size: f32,
    pub line_spacing: f32,
    pub indent: f32,
    pub paragraph_gap: f32,
    pub justify: bool,
    pub hyphenate: bool,
    pub smart_quotes: bool,
    pub heading_font: String,
    pub heading_size: f32,
    pub heading_bold: bool,
    pub heading_align: usize,
    pub heading_space: f32,
    pub chapter_start: usize,
    pub chapter_numbers: bool,
    pub scene_break: String,
    pub page_numbers: usize,
    pub running_title: bool,
    pub title_page: bool,
    pub contents: bool,
    pub light_paper: String,
    pub light_ink: String,
    pub dark_paper: String,
    pub dark_ink: String,
}

/// The font that typst brings along.
pub(crate) const FONT: &str = "Libertinus Serif";

impl Default for Layout {
    fn default() -> Self {
        Self {
            author: String::new(),
            language: "en".into(),
            page_width: 148.,
            page_height: 210.,
            margin_top: 20.,
            margin_bottom: 22.,
            margin_inside: 21.,
            margin_outside: 17.,
            mirrored: false,
            font: FONT.into(),
            size: 11.,
            line_spacing: 1.4,
            indent: 1.5,
            paragraph_gap: 0.,
            justify: true,
            hyphenate: true,
            smart_quotes: true,
            heading_font: FONT.into(),
            heading_size: 1.8,
            heading_bold: false,
            heading_align: 0,
            heading_space: 30.,
            chapter_start: 0,
            chapter_numbers: true,
            scene_break: "* * *".into(),
            page_numbers: 1,
            running_title: true,
            title_page: true,
            contents: true,
            light_paper: "#ffffff".into(),
            light_ink: "#111111".into(),
            dark_paper: "#16161a".into(),
            dark_ink: "#d8d4cc".into(),
        }
    }
}

pub(crate) enum Slot<'a> {
    /// The value, its range, step and unit.
    Number(&'a mut f32, f32, f32, f32, &'static str),
    Switch(&'a mut bool),
    Choice(&'a mut usize, &'static [&'static str]),
    Font(&'a mut String),
    Color(&'a mut String),
    Language(&'a mut String),
    Text(&'a mut String),
}

pub(crate) struct Setting<'a> {
    pub key: &'static str,
    pub label: &'static str,
    /// The heading it is under.
    pub group: &'static str,
    pub slot: Slot<'a>,
}

pub(crate) const HEADING_ALIGN: [&str; 2] = ["center", "left"];
pub(crate) const CHAPTER_START: [&str; 3] = ["new page", "right page", "same page"];
pub(crate) const PAGE_NUMBERS: [&str; 3] = ["none", "center", "outside"];

/// Paper sizes in millimeters.
pub(crate) const PAPERS: [(&str, f32, f32); 6] = [
    ("A5", 148., 210.),
    ("Novel, 6 × 9 in", 152.4, 228.6),
    ("Paperback, 129 × 198 mm", 129., 198.),
    ("Pocket, 110 × 178 mm", 110., 178.),
    ("A4", 210., 297.),
    ("US Letter", 215.9, 279.4),
];

pub(crate) fn is_color(text: &str) -> bool {
    text.strip_prefix('#')
        .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub(crate) fn is_language(text: &str) -> bool {
    (2..=3).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_lowercase())
}

fn shown(number: f32) -> String {
    format!("{}", (f64::from(number) * 100.).round() / 100.)
}

impl Layout {
    /// Every setting, in the order of the page and the file.
    pub(crate) fn settings(&mut self) -> Vec<Setting<'_>> {
        use Slot::{Choice, Color, Font, Language, Number, Switch, Text};
        let mut all = Vec::new();
        let mut add = |group, key, label, slot| {
            all.push(Setting {
                key,
                label,
                group,
                slot,
            });
        };
        let book = "Book";
        add(book, "author", "Author", Text(&mut self.author));
        add(
            book,
            "language",
            "Language code",
            Language(&mut self.language),
        );
        add(
            book,
            "title_page",
            "Title page",
            Switch(&mut self.title_page),
        );
        add(
            book,
            "contents",
            "Table of contents",
            Switch(&mut self.contents),
        );
        let page = "Page";
        let mm = "mm";
        add(
            page,
            "page_width",
            "Width",
            Number(&mut self.page_width, 80., 300., 0.1, mm),
        );
        add(
            page,
            "page_height",
            "Height",
            Number(&mut self.page_height, 100., 430., 0.1, mm),
        );
        let margins = "Margins";
        add(
            margins,
            "margin_top",
            "Top",
            Number(&mut self.margin_top, 5., 60., 0.5, mm),
        );
        add(
            margins,
            "margin_bottom",
            "Bottom",
            Number(&mut self.margin_bottom, 5., 60., 0.5, mm),
        );
        add(
            margins,
            "margin_inside",
            "Inside, or left",
            Number(&mut self.margin_inside, 5., 60., 0.5, mm),
        );
        add(
            margins,
            "margin_outside",
            "Outside, or right",
            Number(&mut self.margin_outside, 5., 60., 0.5, mm),
        );
        add(
            margins,
            "mirrored",
            "Mirror for two-sided print",
            Switch(&mut self.mirrored),
        );
        let text = "Text";
        add(text, "font", "Font", Font(&mut self.font));
        add(
            text,
            "size",
            "Size",
            Number(&mut self.size, 6., 24., 0.25, "pt"),
        );
        add(
            text,
            "line_spacing",
            "Line spacing",
            Number(&mut self.line_spacing, 1., 2.5, 0.05, "×"),
        );
        add(
            text,
            "indent",
            "First line indent",
            Number(&mut self.indent, 0., 4., 0.1, "em"),
        );
        add(
            text,
            "paragraph_gap",
            "Space between paragraphs",
            Number(&mut self.paragraph_gap, 0., 2., 0.1, "em"),
        );
        add(
            text,
            "justify",
            "Justify both edges",
            Switch(&mut self.justify),
        );
        add(
            text,
            "hyphenate",
            "Hyphenate words",
            Switch(&mut self.hyphenate),
        );
        add(
            text,
            "smart_quotes",
            "Curly quotes and dashes",
            Switch(&mut self.smart_quotes),
        );
        let chapters = "Chapters";
        add(
            chapters,
            "heading_font",
            "Heading font",
            Font(&mut self.heading_font),
        );
        add(
            chapters,
            "heading_size",
            "Heading size",
            Number(&mut self.heading_size, 1., 4., 0.1, "×"),
        );
        add(
            chapters,
            "heading_bold",
            "Bold headings",
            Switch(&mut self.heading_bold),
        );
        add(
            chapters,
            "heading_align",
            "Headings",
            Choice(&mut self.heading_align, &HEADING_ALIGN),
        );
        add(
            chapters,
            "heading_space",
            "Space above headings",
            Number(&mut self.heading_space, 0., 100., 1., mm),
        );
        add(
            chapters,
            "chapter_start",
            "Chapters start on",
            Choice(&mut self.chapter_start, &CHAPTER_START),
        );
        add(
            chapters,
            "chapter_numbers",
            "Number above the title",
            Switch(&mut self.chapter_numbers),
        );
        add(
            chapters,
            "scene_break",
            "Scene break",
            Text(&mut self.scene_break),
        );
        let edges = "Top and bottom of the page";
        add(
            edges,
            "page_numbers",
            "Page numbers",
            Choice(&mut self.page_numbers, &PAGE_NUMBERS),
        );
        add(
            edges,
            "running_title",
            "Book title at the top",
            Switch(&mut self.running_title),
        );
        let colors = "Colors";
        add(
            colors,
            "light_paper",
            "Light paper",
            Color(&mut self.light_paper),
        );
        add(
            colors,
            "light_ink",
            "Light text",
            Color(&mut self.light_ink),
        );
        add(
            colors,
            "dark_paper",
            "Dark paper",
            Color(&mut self.dark_paper),
        );
        add(colors, "dark_ink", "Dark text", Color(&mut self.dark_ink));
        all
    }

    /// The settings as a file that says what each may be.
    pub(crate) fn write(&self) -> String {
        let mut out = String::from(
            "# How the exported book looks. One `name = value` on each line.\n\
             # The EPUB takes over what a reading app leaves to the book: spacing, indents and headings.\n",
        );
        let mut group = "";
        for setting in self.clone().settings() {
            if setting.group != group {
                group = setting.group;
                let _ = write!(out, "\n# {group}\n");
            }
            let (value, may) = match setting.slot {
                Slot::Number(v, min, max, _, unit) => (
                    shown(*v),
                    format!("{} to {} {unit}", shown(min), shown(max)),
                ),
                Slot::Switch(on) => ((if *on { "yes" } else { "no" }).into(), "yes or no".into()),
                Slot::Choice(at, names) => (names[*at].into(), names.join(", ")),
                Slot::Font(name) => (name.clone(), "a name from Fonts.txt".into()),
                Slot::Color(color) => (color.clone(), "#rrggbb".into()),
                Slot::Language(code) => (code.clone(), "such as en, nl or de".into()),
                Slot::Text(text) => (text.clone(), "any text".into()),
            };
            let _ = write!(
                out,
                "# {}: {may}\n{} = {value}\n",
                setting.label, setting.key
            );
        }
        out
    }

    /// Reads what [`write`](Self::write) made and others changed. A setting that is left out has
    /// its default. The error names every line that is wrong.
    pub(crate) fn read(text: &str) -> Result<Self, String> {
        let mut layout = Self::default();
        let mut wrong = Vec::new();
        for (at, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let result = line
                .split_once('=')
                .ok_or_else(|| "write `name = value`".to_owned())
                .and_then(|(key, value)| layout.set(key.trim(), value.trim()));
            if let Err(e) = result {
                wrong.push(format!("line {}: {e}", at + 1));
            }
        }
        if wrong.is_empty()
            && let Err(e) = layout.fits()
        {
            wrong.push(e);
        }
        if wrong.is_empty() {
            Ok(layout)
        } else {
            Err(wrong.join("\n"))
        }
    }

    fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        let Some(setting) = self.settings().into_iter().find(|s| s.key == key) else {
            return Err(format!("there is no setting `{key}`"));
        };
        let bad = |may: &str| Err(format!("{key} must be {may}, not `{value}`"));
        match setting.slot {
            Slot::Number(v, min, max, _, unit) => match value.trim_end_matches(unit).trim().parse()
            {
                Ok(number) if (min..=max).contains(&number) => *v = number,
                _ => return bad(&format!("{} to {} {unit}", shown(min), shown(max))),
            },
            Slot::Switch(on) => match value {
                "yes" | "true" | "on" => *on = true,
                "no" | "false" | "off" => *on = false,
                _ => return bad("yes or no"),
            },
            Slot::Choice(at, names) => match names.iter().position(|name| *name == value) {
                Some(found) => *at = found,
                None => return bad(&format!("one of: {}", names.join(", "))),
            },
            Slot::Color(color) if is_color(value) => *color = value.to_ascii_lowercase(),
            Slot::Color(_) => return bad("a color such as #16161a"),
            Slot::Language(code) if is_language(value) => *code = value.into(),
            Slot::Language(_) => return bad("a code such as en"),
            Slot::Font(name) if !value.is_empty() => *name = value.into(),
            Slot::Font(_) => return bad("the name of a font"),
            Slot::Text(text) => *text = value.into(),
        }
        Ok(())
    }

    /// Whether the margins leave room for text.
    pub(crate) fn fits(&self) -> Result<(), String> {
        let width = self.page_width - self.margin_inside - self.margin_outside;
        let height = self.page_height - self.margin_top - self.margin_bottom;
        if width < 30. || height < 40. {
            return Err("the margins leave less than 30 × 40 mm for the text".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_survives_its_file_and_mistakes_are_named() {
        let layout = Layout {
            author: "A = B".into(),
            size: 12.25,
            chapter_start: 1,
            dark_paper: "#000000".into(),
            ..Layout::default()
        };
        assert!(Layout::read(&layout.write()).is_ok_and(|read| read == layout));
        assert!(Layout::read("size = 12 pt").is_ok_and(|read| read.size == 12.));
        let wrong = Layout::read("size = 90\nfoo = 1\n\ndark_ink = red\njustify").err();
        let wrong = wrong.expect("mistakes");
        for part in [
            "line 1: size",
            "line 2: there is no",
            "line 4: dark_ink",
            "line 5",
        ] {
            assert!(wrong.contains(part), "{wrong}");
        }
        assert!(Layout::read("size = NaN").is_err());
        let tight = "page_width = 80\nmargin_inside = 30\nmargin_outside = 30";
        assert!(Layout::read(tight).is_err());
    }
}
