//! Fonts and text measurement. Fonts live in a process-wide registry for the life of the program,
//! so a `Font` is a plain index that layout, painting and renderers all resolve the same way. Text
//! is laid out one character per glyph with the fonts' advances (no shaping or kerning), broken into
//! lines at spaces.

use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

use g1_core::{HashMap, Mutex};

use crate::{Error, Point};

pub(crate) mod raster;
pub(crate) mod ttf;

use ttf::Face;

/// A font in the registry. `Font::REGULAR` and `Font::MEDIUM` are Inter, built in; `Font::load`
/// adds more.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Font(u32);

impl Font {
    pub const REGULAR: Font = Font(0);
    pub const MEDIUM: Font = Font(1);

    /// Adds a TrueType font (`.ttf` with `glyf` outlines) to the registry. Loaded fonts stay for
    /// the rest of the program.
    pub fn load(bytes: Vec<u8>) -> Result<Font, Error> {
        let data: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        let face = Face::parse(data).ok_or(Error::Font)?;
        let mut faces = registry().write().unwrap_or_else(|e| e.into_inner());
        faces.push(Box::leak(Box::new(face)));
        Ok(Font(faces.len() as u32 - 1))
    }

    /// Horizontal advance of a single character at `size` logical pixels.
    pub fn advance(self, size: f32, c: char) -> f32 {
        Sized::new(self, size).advance(c)
    }

    /// The glyph the font has for `c`, as `DrawCommand::Glyph` takes it; `None` when it has none.
    pub fn glyph(self, c: char) -> Option<u16> {
        let glyph = face(self).glyph_index(c);
        (glyph != 0 && !invisible(c)).then_some(glyph)
    }

    /// The font and glyph used by labels, including fallback. Missing and invisible
    /// characters return None.
    pub fn resolve_glyph(self, c: char) -> Option<(Font, u16)> {
        let glyph = Sized::new(self, 1.0).glyph(c)?;
        (glyph.id != 0).then_some((glyph.font, glyph.id))
    }

    /// The shape of `glyph` at a font size of 1 as quadratic curves: start, control point and end,
    /// with the pen at 0, 0 on the baseline and y down. A curve that doesn't start where the one
    /// before it ended begins the next closed contour.
    pub fn outline(self, glyph: u16) -> Vec<[Point; 3]> {
        let face = face(self);
        let mut outline = ttf::Outline::default();
        face.outline(glyph, &mut outline);
        let scale = 1.0 / face.units_per_em;
        let place = |p: &ttf::OutlinePoint| raster::P {
            x: p.x * scale,
            y: -p.y * scale,
        };
        let mut out = Vec::new();
        raster::curves(&outline, &place, &mut |from, control, to| {
            let control = control.unwrap_or(raster::P {
                x: (from.x + to.x) / 2.0,
                y: (from.y + to.y) / 2.0,
            });
            out.push([from, control, to].map(|p| Point::new(p.x, p.y)));
        });
        out
    }

    /// Distance from the baseline to the top and to the bottom of a line at `size`.
    pub fn line_metrics(self, size: f32) -> (f32, f32) {
        let sized = Sized::new(self, size);
        (sized.ascent(), sized.descent())
    }

    /// Single-line width of `text` at `size` logical pixels.
    pub fn measure_width(self, size: f32, text: &str) -> f32 {
        Sized::new(self, size).width(text)
    }

    /// Looks up the first matching TrueType system font from `families`, caching the result. A font
    /// file is loaded once, however many lists of families lead to it.
    pub fn load_system(families: &[&str], bold: bool, italic: bool) -> Option<Font> {
        #[derive(Default)]
        struct FontCache {
            lookups: HashMap<(String, bool, bool), Option<Font>>,
            files: HashMap<PathBuf, Option<Font>>,
        }
        static CACHE: OnceLock<Mutex<FontCache>> = OnceLock::new();
        let key = (families.join(","), bold, italic);
        let mut cache = CACHE.get_or_init(Mutex::default).lock();
        if let Some(&hit) = cache.lookups.get(&key) {
            return hit;
        }
        let font = crate::sys::find_system_font(families, bold, italic).and_then(|path| {
            *cache
                .files
                .entry(path)
                .or_insert_with_key(|path| Font::load(std::fs::read(path).ok()?).ok())
        });
        cache.lookups.insert(key, font);
        font
    }
}

fn registry() -> &'static RwLock<Vec<&'static Face>> {
    static FACES: OnceLock<RwLock<Vec<&'static Face>>> = OnceLock::new();
    FACES.get_or_init(|| {
        let builtin = |data: &'static [u8]| -> &'static Face {
            Box::leak(Box::new(
                Face::parse(data).expect("the built-in fonts are valid"),
            ))
        };
        RwLock::new(vec![
            builtin(include_bytes!("../../assets/Inter-Regular.ttf")),
            builtin(include_bytes!("../../assets/Inter-Medium.ttf")),
        ])
    })
}

pub(crate) fn face(font: Font) -> &'static Face {
    let faces = registry().read().unwrap_or_else(|e| e.into_inner());
    faces.get(font.0 as usize).copied().unwrap_or(faces[0])
}

fn invisible(c: char) -> bool {
    matches!(c, '\u{200d}' | '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}')
}

fn fallback(primary: Font, c: char) -> Option<(Font, &'static Face, u16)> {
    const FAMILIES: [&str; 10] = [
        "Noto Sans Symbols 2",
        "Noto Sans Symbols",
        "Segoe UI Symbol",
        "DejaVu Sans",
        "Noto Sans Mono",
        "Noto Emoji",
        "Segoe UI Emoji",
        "Symbola",
        "Apple Symbols",
        "Arial Unicode MS",
    ];
    type CachedFace = OnceLock<Option<(Font, &'static Face)>>;
    static FONTS: [CachedFace; FAMILIES.len()] = [const { OnceLock::new() }; FAMILIES.len()];

    if primary != Font::REGULAR {
        let regular = face(Font::REGULAR);
        let id = regular.glyph_index(c);
        if id != 0 {
            return Some((Font::REGULAR, regular, id));
        }
    }
    for (family, cache) in FAMILIES.into_iter().zip(&FONTS) {
        let Some((font, face)) = *cache.get_or_init(|| {
            let font = Font::load_system(&[family], false, false)?;
            Some((font, face(font)))
        }) else {
            continue;
        };
        let id = face.glyph_index(c);
        if id != 0 {
            return Some((font, face, id));
        }
    }
    None
}

pub(crate) struct Glyph {
    pub(crate) font: Font,
    pub(crate) id: u16,
    pub(crate) advance: f32,
}

/// A font at a size in logical pixels.
#[derive(Clone, Copy)]
pub(crate) struct Sized {
    font: Font,
    size: f32,
    face: &'static Face,
    scale: f32,
}

/// One laid-out line: a byte range of the text and its width, trailing spaces left out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TextLine {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) width: f32,
}

impl Sized {
    pub(crate) fn new(font: Font, size: f32) -> Sized {
        let face = face(font);
        Sized {
            font,
            size,
            face,
            scale: size / face.units_per_em,
        }
    }

    pub(crate) fn ascent(&self) -> f32 {
        self.face.ascender * self.scale
    }

    pub(crate) fn descent(&self) -> f32 {
        -self.face.descender * self.scale
    }

    pub(crate) fn glyph(&self, c: char) -> Option<Glyph> {
        if invisible(c) {
            return None;
        }
        let id = self.face.glyph_index(c);
        if id == 0
            && let Some((font, face, id)) = fallback(self.font, c)
        {
            return Some(Glyph {
                font,
                id,
                advance: face.advance(id) * (self.size / face.units_per_em),
            });
        }
        Some(Glyph {
            font: self.font,
            id,
            advance: self.face.advance(id) * self.scale,
        })
    }

    pub(crate) fn advance(&self, c: char) -> f32 {
        self.glyph(c).map_or(0.0, |glyph| glyph.advance)
    }

    pub(crate) fn width(&self, text: &str) -> f32 {
        text.chars().map(|c| self.advance(c)).sum()
    }

    /// The width of the widest line when broken only at newlines.
    pub(crate) fn measure(&self, text: &str) -> f32 {
        text.split('\n')
            .map(|line| self.width(line))
            .fold(0.0, f32::max)
    }

    /// Breaks `text` at newlines and, with `max_width`, at spaces (or anywhere in a word too long
    /// for a line of its own).
    pub(crate) fn lines(&self, text: &str, max_width: Option<f32>) -> Vec<TextLine> {
        let mut out = Vec::new();
        let mut start = 0;
        for paragraph in text.split('\n') {
            match max_width {
                Some(max) => self.break_paragraph(paragraph, start, max, &mut out),
                None => out.push(self.line(text, start, start + paragraph.len())),
            }
            start += paragraph.len() + 1;
        }
        out
    }

    fn line(&self, text: &str, start: usize, end: usize) -> TextLine {
        let trimmed = text[start..end].trim_end_matches(' ');
        TextLine {
            start,
            end: start + trimmed.len(),
            width: self.width(trimmed),
        }
    }

    fn break_paragraph(&self, paragraph: &str, offset: usize, max: f32, out: &mut Vec<TextLine>) {
        let mut line_start = 0;
        let mut width = 0.0;
        let mut after_space: Option<usize> = None;
        for (i, c) in paragraph.char_indices() {
            let w = self.advance(c);
            if c != ' ' && w > 0.0 && width > 0.0 && width + w > max {
                let cut = after_space.filter(|&b| b > line_start).unwrap_or(i);
                let line = self.line(paragraph, line_start, cut);
                out.push(TextLine {
                    start: offset + line.start,
                    end: offset + line.end,
                    width: line.width,
                });
                line_start = cut;
                after_space = None;
                width = self.width(&paragraph[line_start..i]);
            }
            width += w;
            if c == ' ' {
                after_space = Some(i + 1);
            }
        }
        let line = self.line(paragraph, line_start, paragraph.len());
        out.push(TextLine {
            start: offset + line.start,
            end: offset + line.end,
            width: line.width,
        });
    }

    /// `text` shortened with an ellipsis so it fits in `max_width`.
    pub(crate) fn truncate(&self, text: &str, max_width: f32) -> String {
        if self.width(text) <= max_width {
            return text.to_owned();
        }
        let budget = max_width - self.advance('…');
        let mut width = 0.0;
        let mut end = 0;
        for (i, c) in text.char_indices() {
            width += self.advance(c);
            if width > budget {
                break;
            }
            end = i + c.len_utf8();
        }
        format!("{}…", text[..end].trim_end())
    }

    /// The x offset of byte `index` within a single line of text.
    pub(crate) fn x_at(&self, text: &str, index: usize) -> f32 {
        self.width(&text[..index.min(text.len())])
    }

    /// The byte index of the character boundary closest to `x` within a single line of text.
    pub(crate) fn index_at(&self, text: &str, x: f32) -> usize {
        let mut left = 0.0;
        for (i, c) in text.char_indices() {
            let w = self.advance(c);
            if x < left + w * 0.5 {
                return i;
            }
            left += w;
        }
        text.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn only_a() -> Font {
        let mut bytes = include_bytes!("../../assets/Inter-Medium.ttf").to_vec();
        let head = ttf::find_table(&bytes, b"head").expect("Inter head");
        bytes[head + 18..head + 20].copy_from_slice(&4096u16.to_be_bytes());
        let cmap = ttf::find_table(&bytes, b"cmap").expect("Inter cmap");
        let a = Font::MEDIUM.glyph('A').expect("Inter A");
        let table = [
            1u32,
            0x0003_000a,
            12,
            12 << 16,
            28,
            0,
            1,
            65,
            65,
            u32::from(a),
        ];
        for (chunk, value) in bytes[cmap..].as_chunks_mut::<4>().0.iter_mut().zip(table) {
            chunk.copy_from_slice(&value.to_be_bytes());
        }
        Font::load(bytes).expect("single-character font")
    }

    #[test]
    fn keeps_primary_glyphs_and_pairs_missing_symbols_with_their_own_font() {
        let font = only_a();
        assert_eq!(
            font.resolve_glyph('A'),
            font.glyph('A').map(|id| (font, id))
        );
        assert_eq!(font.glyph('▶'), None);
        let arrow = Font::REGULAR.glyph('▶').expect("Inter arrow");
        assert_eq!(font.resolve_glyph('▶'), Some((Font::REGULAR, arrow)));
    }

    #[test]
    fn fallback_uses_its_own_scale_for_width_wrap_and_caret() {
        let font = only_a();
        let sized = Sized::new(font, 16.0);
        let w = Font::REGULAR.advance(16.0, '▶');
        assert_eq!(font.advance(16.0, '▶'), w);
        assert_eq!(font.measure_width(16.0, "▶A"), w + font.advance(16.0, 'A'));
        assert_eq!(sized.x_at("▶A", '▶'.len_utf8()), w);
        assert_eq!(sized.index_at("▶A", w), '▶'.len_utf8());
        let lines = sized.lines("▶A", Some(w));
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].width, w);
    }

    #[test]
    fn selectors_and_joiners_have_no_glyph_or_width_even_on_an_overfull_line() {
        let font = Font::REGULAR;
        for c in ['\u{fe0e}', '\u{fe0f}', '\u{200d}', '\u{e0100}'] {
            assert_eq!(font.resolve_glyph(c), None);
            assert_eq!(font.advance(16.0, c), 0.0);
        }
        let sized = Sized::new(font, 16.0);
        let text = "▶\u{fe0f}\u{200d}";
        assert_eq!(sized.width(text), sized.width("▶"));
        assert_eq!(sized.lines(text, Some(1.0)).len(), 1);
    }

    #[test]
    fn paint_uses_the_resolved_font_and_pen_position() {
        use crate::{Cx, DrawCommand, Element, Size, Theme, Ui, View, label};

        struct Sample(Font);
        impl View for Sample {
            fn render(&mut self, _: &mut Cx) -> Element {
                label("▶\u{fe0f}\u{200d}A\u{fe0e}")
                    .font(self.0)
                    .text_size(16.0)
            }
        }

        let mut sample = Sample(only_a());
        let mut ui = Ui::new(Theme::dark());
        let list = ui.frame(&mut sample, Size::new(100.0, 50.0), 1.0, 0.0);
        let glyphs: Vec<_> = list
            .commands
            .iter()
            .filter_map(|command| {
                if let DrawCommand::Glyph {
                    font,
                    glyph,
                    origin,
                    ..
                } = command
                {
                    Some((*font, *glyph, origin.x))
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(glyphs.len(), 2);
        assert_eq!(glyphs[0].0, Font::REGULAR);
        assert_eq!(Some(glyphs[0].1), Font::REGULAR.glyph('▶'));
        assert_eq!(glyphs[1].0, sample.0);
        assert_eq!(glyphs[1].2 - glyphs[0].2, Font::REGULAR.advance(16.0, '▶'));
    }

    #[test]
    fn measures_wider_text_as_wider() {
        let font = Sized::new(Font::REGULAR, 14.0);
        assert!(font.width("hello world") > font.width("hello"));
        assert_eq!(font.width(""), 0.0);
        assert!((font.measure("ab\nabcd") - font.width("abcd")).abs() < 1e-4);
    }

    #[test]
    fn breaks_lines_at_spaces_to_fit() {
        let font = Sized::new(Font::REGULAR, 14.0);
        let text = "one two three four";
        let max = font.width("three four") + 1.0;
        let lines = font.lines(text, Some(max));
        let parts: Vec<&str> = lines.iter().map(|l| &text[l.start..l.end]).collect();
        assert_eq!(parts, ["one two", "three four"]);
        assert!(lines.iter().all(|l| l.width <= max));
    }

    #[test]
    fn breaks_inside_a_word_that_does_not_fit() {
        let font = Sized::new(Font::REGULAR, 14.0);
        let text = "abcdefghij";
        let lines = font.lines(text, Some(font.width("abcd") + 0.5));
        assert!(lines.len() >= 2);
        assert_eq!(lines[0].start, 0);
        assert_eq!(lines.last().map(|l| l.end), Some(text.len()));
    }

    #[test]
    fn keeps_newlines_without_a_width() {
        let font = Sized::new(Font::REGULAR, 14.0);
        let lines = font.lines("a\n\nb", None);
        assert_eq!(lines.len(), 3);
        assert_eq!((lines[2].start, lines[2].end), (3, 4));
    }

    #[test]
    fn truncates_with_an_ellipsis() {
        let font = Sized::new(Font::REGULAR, 14.0);
        let short = font.truncate("a long sentence that does not fit", 60.0);
        assert!(short.ends_with('…'));
        assert!(font.width(&short) <= 60.0);
        assert_eq!(font.truncate("fits", 200.0), "fits");
    }

    #[test]
    fn finds_the_character_under_a_position() {
        let font = Sized::new(Font::REGULAR, 14.0);
        let text = "hello";
        assert_eq!(font.index_at(text, -5.0), 0);
        assert_eq!(font.index_at(text, 1000.0), 5);
        let x = font.x_at(text, 2);
        assert_eq!(font.index_at(text, x + 0.1), 2);
    }

    #[test]
    fn outlines_are_closed_contours_above_the_baseline() {
        let font = Font::REGULAR;
        let curves = font.outline(font.glyph('o').expect("Inter has an o"));
        let starts: Vec<usize> = (0..curves.len())
            .filter(|&i| i == 0 || curves[i][0] != curves[i - 1][2])
            .collect();
        assert_eq!(starts.len(), 2, "an o is a ring");
        assert_eq!(curves[0][0], curves[starts[1] - 1][2]);
        let points = curves.iter().flatten();
        assert!(points.clone().all(|p| p.y < 0.05 && p.y > -0.7));
        assert!(points.map(|p| p.x).fold(0.0, f32::max) < font.advance(1.0, 'o'));
        assert!(font.outline(u16::MAX).is_empty());
    }

    #[test]
    fn loads_a_system_font_file_once() {
        let first = Font::load_system(&["Liberation Mono"], false, false);
        let other_list = Font::load_system(&["no such font", "Liberation Mono"], false, false);
        assert_eq!(first, other_list);
    }

    #[test]
    fn rejects_bytes_that_are_not_a_font() {
        assert!(Font::load(vec![0; 64]).is_err());
    }
}
