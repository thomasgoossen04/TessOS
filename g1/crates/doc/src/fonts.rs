//! The fonts pages ask for by family name: an index of what is installed, read from the font files
//! themselves, and the widths of characters.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::OnceLock;

use g1_core::{HashMap, Mutex, parallel_map};
use g1_ui::Font;

use crate::sys;

/// A font as text is drawn with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Face {
    pub(crate) font: Font,
    /// Drawn twice, a little apart, since the family has no bold.
    pub(crate) thicken: bool,
}

/// A character as it is drawn, for a font size of 1.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Glyph {
    pub(crate) font: Font,
    pub(crate) id: Option<u16>,
    pub(crate) advance: f32,
}

#[derive(Clone, Debug)]
struct Installed {
    path: PathBuf,
    families: Vec<String>,
    weight: u16,
    italic: bool,
    /// Usual width, neither condensed nor expanded.
    regular_width: bool,
}

#[derive(Default)]
pub(crate) struct Fonts {
    faces: HashMap<(Rc<str>, u16, bool), Face>,
    glyphs: HashMap<(Font, char), Glyph>,
    metrics: HashMap<Font, (f32, f32)>,
}

const SERIF: &[&str] = &[
    "times new roman",
    "liberation serif",
    "noto serif",
    "dejavu serif",
    "georgia",
];
const SANS: &[&str] = &[
    "arial",
    "liberation sans",
    "noto sans",
    "segoe ui",
    "dejavu sans",
    "inter",
];
const MONO: &[&str] = &[
    "consolas",
    "liberation mono",
    "dejavu sans mono",
    "noto sans mono",
    "courier new",
    "cascadia mono",
    "adwaita mono",
    "noto mono",
];
const SYSTEM: &[&str] = &["segoe ui", "inter"];
/// Tried for characters that neither the font nor `g1-ui`'s own fallbacks have.
const LAST_RESORT: &[&str] = &[
    "droid sans fallback",
    "microsoft yahei",
    "malgun gothic",
    "wenquanyi micro hei",
    "noto sans hebrew",
    "noto sans arabic",
    "noto sans devanagari",
    "noto sans thai",
    "arial unicode ms",
    "freeserif",
];

/// The families that stand in for `family`, itself first.
fn stand_ins(family: &str) -> Vec<&str> {
    let list = match family {
        "serif" | "ui-serif" => SERIF,
        "sans-serif" => SANS,
        "monospace" | "ui-monospace" | "monaco" | "menlo" | "sf mono" | "sfmono-regular" => MONO,
        "system-ui" | "ui-sans-serif" | "-apple-system" | "blinkmacsystemfont" => SYSTEM,
        "cursive" | "fantasy" | "math" => SERIF,
        "helvetica" | "helvetica neue" => &["arial", "liberation sans"],
        "arial" => &["arial", "liberation sans"],
        "times" | "times new roman" => &["times new roman", "liberation serif"],
        "courier" | "courier new" => &["courier new", "liberation mono"],
        "calibri" => &["calibri", "carlito"],
        "cambria" => &["cambria", "caladea"],
        _ => return vec![family],
    };
    list.to_vec()
}

impl Fonts {
    /// The best match for a `font-family` list, with the default font of browsers when none of
    /// its families is there.
    pub(crate) fn face(&mut self, families: &Rc<str>, weight: u16, italic: bool) -> Face {
        let key = (families.clone(), weight, italic);
        if let Some(&face) = self.faces.get(&key) {
            return face;
        }
        let names = families
            .split(',')
            .map(|f| f.trim().trim_matches(['"', '\'']));
        let face = names
            .chain(["serif"])
            .flat_map(stand_ins)
            .find_map(|family| find(family, weight, italic))
            .unwrap_or_else(|| inter(weight));
        self.faces.insert(key, face);
        face
    }

    pub(crate) fn glyph(&mut self, face: Face, c: char) -> Glyph {
        *self.glyphs.entry((face.font, c)).or_insert_with(|| {
            let whole = Glyph {
                font: face.font,
                id: None,
                advance: face.font.advance(1.0, c),
            };
            if c.is_whitespace() || c.is_control() {
                return whole;
            }
            if let Some((font, id)) = face.font.resolve_glyph(c) {
                return Glyph {
                    font,
                    id: Some(id),
                    ..whole
                };
            }
            let found = LAST_RESORT.iter().find_map(|family| {
                let font = find(family, 400, false)?.font;
                Some((font, font.glyph(c)?))
            });
            found.map_or(whole, |(font, id)| Glyph {
                font,
                id: Some(id),
                advance: font.advance(1.0, c),
            })
        })
    }

    pub(crate) fn advance(&mut self, face: Face, c: char) -> f32 {
        self.glyph(face, c).advance
    }

    pub(crate) fn width(&mut self, face: Face, size: f32, spacing: f32, text: &str) -> f32 {
        let mut width = 0.0;
        for c in text.chars() {
            width += self.advance(face, c) * size + spacing;
        }
        width
    }

    /// How far the font reaches above and below the baseline at `size`, in whole pixels.
    pub(crate) fn metrics(&mut self, face: Face, size: f32) -> (f32, f32) {
        let (ascent, descent) = self.exact_metrics(face);
        ((ascent * size).round(), (descent * size).round())
    }

    /// The height of a line of text that asks for none. Fonts whose letters fill less than most
    /// leave a gap between lines.
    pub(crate) fn line_height(&mut self, face: Face, size: f32) -> f32 {
        let (ascent, descent) = self.exact_metrics(face);
        let gap = (1.15 - ascent - descent).max(0.0) * size;
        (ascent * size).round() + (descent * size).round() + gap.round()
    }

    pub(crate) fn exact_metrics(&mut self, face: Face) -> (f32, f32) {
        let load = || face.font.line_metrics(1.0);
        *self.metrics.entry(face.font).or_insert_with(load)
    }
}

fn inter(weight: u16) -> Face {
    Face {
        font: if weight >= 500 {
            Font::MEDIUM
        } else {
            Font::REGULAR
        },
        thicken: weight >= 600,
    }
}

fn find(family: &str, weight: u16, italic: bool) -> Option<Face> {
    static LOADED: OnceLock<Mutex<HashMap<PathBuf, Option<Font>>>> = OnceLock::new();
    let distance = |f: &Installed| {
        let slant = u32::from(f.italic != italic) * 10_000;
        let width = u32::from(!f.regular_width) * 100_000;
        width + slant + u32::from(f.weight.abs_diff(weight))
    };
    let candidates = installed().get(family);
    let Some(best) = candidates.and_then(|list| list.iter().min_by_key(|f| distance(f))) else {
        return (family == "inter").then(|| inter(weight));
    };
    let loaded = LOADED.get_or_init(Mutex::default);
    let font = *loaded.lock().entry(best.path.clone()).or_insert_with(|| {
        let bytes = std::fs::read(&best.path).ok()?;
        Font::load(bytes).ok()
    });
    Some(Face {
        font: font?,
        thicken: weight >= 600 && best.weight < 600,
    })
}

/// The installed TrueType fonts by lower case family name.
fn installed() -> &'static HashMap<String, Vec<Installed>> {
    static INDEX: OnceLock<HashMap<String, Vec<Installed>>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut index: HashMap<String, Vec<Installed>> = HashMap::default();
        let files = sys::font_files();
        let read = parallel_map(&files, describe);
        for font in read.into_iter().flatten() {
            for family in &font.families {
                index.entry(family.clone()).or_default().push(font.clone());
            }
        }
        index
    })
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<usize> {
    let value = u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?);
    usize::try_from(value).ok()
}

/// Reads the `name` and `OS/2` tables of a font file, and nothing else of it.
fn describe(path: &PathBuf) -> Option<Installed> {
    use std::io::{Read, Seek, SeekFrom};

    const LARGEST_TABLE: usize = 1 << 20;
    let mut file = std::fs::File::open(path).ok()?;
    let mut read = |at: usize, length: usize| -> Option<Vec<u8>> {
        let mut bytes = vec![0; length.min(LARGEST_TABLE)];
        file.seek(SeekFrom::Start(at as u64)).ok()?;
        file.read_exact(&mut bytes).ok()?;
        Some(bytes)
    };
    let header = read(0, 12)?;
    let records = read(12, 16 * usize::from(u16_at(&header, 4)?))?;
    let table = |tag: &[u8; 4]| {
        let record = records
            .as_chunks::<16>()
            .0
            .iter()
            .find(|r| r[..4] == *tag)?;
        Some((u32_at(record, 8)?, u32_at(record, 12)?))
    };
    table(b"glyf")?;
    let (at, length) = table(b"name")?;
    let families = family_names(&read(at, length)?);
    let (at, length) = table(b"OS/2")?;
    let os2 = read(at, length)?;
    Some(Installed {
        path: path.clone(),
        families,
        weight: u16_at(&os2, 4)?,
        italic: u16_at(&os2, 62)? & 1 != 0,
        regular_width: u16_at(&os2, 6)? == 5,
    })
}

fn family_names(names: &[u8]) -> Vec<String> {
    const FAMILY: u16 = 1;
    const TYPOGRAPHIC_FAMILY: u16 = 16;
    const MICROSOFT: u16 = 3;
    let mut out = Vec::new();
    let count = usize::from(u16_at(names, 2).unwrap_or(0));
    let strings = usize::from(u16_at(names, 4).unwrap_or(0));
    for i in 0..count {
        let field = |n: usize| u16_at(names, 6 + 12 * i + 2 * n);
        let (Some(platform), Some(id), Some(length), Some(offset)) =
            (field(0), field(3), field(4), field(5))
        else {
            break;
        };
        if platform != MICROSOFT || !matches!(id, FAMILY | TYPOGRAPHIC_FAMILY) {
            continue;
        }
        let start = strings + usize::from(offset);
        let Some(bytes) = names.get(start..start + usize::from(length)) else {
            continue;
        };
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| u16::from_be_bytes(b))
            .collect();
        let name = String::from_utf16_lossy(&units).to_lowercase();
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}
