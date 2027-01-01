//! Pictures and 3D models in a series, and how a page shows a picture: as a Markdown image whose address
//! ends in `#page` or `#opener` when it isn't in the text, and whose title is the caption.

use crate::series::{Library, name, page_parts};
use g1::ui::Image;
use std::{fmt::Write, fs, io, path::Path};

pub(crate) const PICTURES: &str = "Pictures";
pub(crate) const MODELS: &str = "Models";
/// The endings of what a picture is made from.
const SOURCES: [&str; 2] = ["blend", "svg"];
/// The largest file that is read from a series or taken from elsewhere.
pub(crate) const LARGEST: u64 = 64 << 20;
/// Files up to these sizes are kept as they are.
const JPEG_KEPT: usize = 3 << 20;
const PNG_KEPT: usize = 600 << 10;
/// The longest side of a picture, which fills a large page at 300 dots per inch.
const LONGEST: u32 = 3600;
const QUALITY: u8 = 88;

/// How a page shows a picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Fit {
    #[default]
    Text,
    Page,
    /// Above the title of a chapter.
    Opener,
}

impl Fit {
    pub(crate) const NAMES: [&str; 3] = ["In the text", "Full page", "Chapter opener"];

    pub(crate) fn from_index(at: usize) -> Fit {
        [Fit::Text, Fit::Page, Fit::Opener][at.min(2)]
    }

    fn mark(self) -> &'static str {
        match self {
            Fit::Text => "",
            Fit::Page => "#page",
            Fit::Opener => "#opener",
        }
    }
}

/// A picture as a page shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Figure {
    /// As the page gives it.
    pub address: String,
    /// For people who can't see it.
    pub about: String,
    pub caption: String,
    pub fit: Fit,
}

impl Figure {
    pub(crate) fn new(address: String, about: String, caption: String) -> Figure {
        let fit = match address.rsplit_once('#') {
            Some((_, "page")) => Fit::Page,
            Some((_, "opener")) => Fit::Opener,
            _ => Fit::Text,
        };
        Figure {
            address,
            about,
            caption,
            fit,
        }
    }

    /// The picture of the series that a page in the folder of `page` names, if it is one.
    pub(crate) fn key(&self, page: &str) -> Option<String> {
        let address = self.address.split(['#', '?']).next().unwrap_or_default();
        let key = resolve(folder(page), &decode(address))?;
        is_picture(&key).then_some(key)
    }
}

pub(crate) fn folder(key: &str) -> &str {
    key.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// A path relative to a folder of the series, from its top.
pub(crate) fn resolve(folder: &str, path: &str) -> Option<String> {
    let mut parts = folder.split('/').collect::<Vec<_>>();
    for part in path.split('/') {
        match part {
            "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

pub(crate) fn encode(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        if c.is_control() || " ()<>%#?\"'\\[]`*".contains(c) {
            let _ = write!(out, "%{:02X}", u32::from(c));
        } else {
            out.push(c);
        }
    }
    out
}

pub(crate) fn decode(address: &str) -> String {
    let mut out = Vec::with_capacity(address.len());
    let bytes = address.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let digits = bytes.get(at + 1..at + 3);
        let code = digits
            .filter(|_| bytes[at] == b'%')
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        out.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The Markdown that shows a picture of the series on the page `page`.
pub(crate) fn markdown(page: &str, key: &str, about: &str, caption: &str, fit: Fit) -> String {
    let line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let escape = |text: &str, marks: &str| {
        line(text).chars().fold(String::new(), |mut out, c| {
            if marks.contains(c) {
                out.push('\\');
            }
            out.push(c);
            out
        })
    };
    let up = "../".repeat(page.matches('/').count());
    let caption = match escape(caption, "\"\\") {
        caption if caption.is_empty() => caption,
        caption => format!(" \"{caption}\""),
    };
    format!(
        "![{}]({up}{}{}{caption})",
        escape(about, "[]\\*_`<"),
        encode(key),
        fit.mark()
    )
}

/// The path of a picture with this title.
pub(crate) fn picture(title: &str, end: &str) -> io::Result<String> {
    Ok(format!("{PICTURES}/{}.{end}", name(title)?))
}

/// The model that belongs to a page of the world or a character.
pub(crate) fn model_of(page: &str) -> Option<String> {
    let (mode, _, _) = page_parts(page)?;
    let stem = page.strip_suffix(".md")?;
    matches!(mode, 1 | 2).then(|| format!("{MODELS}/{stem}.blend"))
}

/// The page that a model belongs to.
pub(crate) fn page_of(model: &str) -> Option<String> {
    let stem = model.strip_prefix(MODELS)?.strip_prefix('/')?;
    Some(format!("{}.md", stem.strip_suffix(".blend")?))
}

/// What a picture can be made from, a model or a drawing, which is saved beside it.
pub(crate) fn sources_of(picture: &str) -> Vec<String> {
    match picture.rsplit_once('.') {
        Some((stem, _)) if is_picture(picture) => {
            SOURCES.map(|end| format!("{stem}.{end}")).to_vec()
        }
        _ => Vec::new(),
    }
}

/// A drawing with the models and pictures that the series has now by where those are saved.
pub(crate) fn settled(drawing: &str, art: &std::collections::BTreeSet<String>) -> String {
    let mut text = drawing.to_owned();
    for name in tess_code::models::named_in(drawing) {
        let plain = name.strip_prefix("./").unwrap_or(&name);
        if let Some(key) = plain.strip_prefix("Art/").filter(|key| art.contains(*key)) {
            for quote in ['"', '\''] {
                text = text.replace(
                    &format!("{quote}{name}{quote}"),
                    &format!("{quote}Accepted/{key}{quote}"),
                );
            }
        }
    }
    text
}

/// Where a file that the chat made is saved, unless it is a try or what a picture is made from.
pub(crate) fn saved_as(file: &str) -> Option<&str> {
    let key = file.strip_prefix("Art/")?;
    (is_picture(key) || page_of(key).is_some() && valid(key)).then_some(key)
}

pub(crate) fn is_picture(key: &str) -> bool {
    valid(key) && !SOURCES.iter().any(|end| key.ends_with(end))
}

/// The files that go along with this page or picture when it is renamed or deleted.
pub(crate) fn companions(key: &str) -> Vec<String> {
    model_of(key).map_or_else(|| sources_of(key), |model| vec![model])
}

/// Whether a path is one of a picture or a model in a series.
pub(crate) fn valid(key: &str) -> bool {
    let parts = key.split('/').collect::<Vec<_>>();
    let ends = |ends: &[&str]| {
        key.rsplit_once('.')
            .is_some_and(|(stem, end)| !stem.ends_with('/') && ends.contains(&end))
    };
    let fits = match parts.as_slice() {
        [PICTURES, _] => ends(&["jpg", "jpeg", "png", "blend", "svg"]),
        [MODELS, "World" | "Characters", _] => ends(&["blend"]),
        _ => false,
    };
    fits && parts.iter().all(|part| name(part).is_ok())
}

pub(crate) fn title(key: &str) -> &str {
    let file = key.rsplit('/').next().unwrap_or(key);
    file.rsplit_once('.').map_or(file, |(title, _)| title)
}

/// The bytes of a picture or a model of the series. Nothing outside it is read.
pub(crate) fn read(root: &Path, key: &str) -> io::Result<Vec<u8>> {
    fs::read(file(root, key)?)
}

/// The file of a picture or a model, which no link leads to.
pub(crate) fn file(root: &Path, key: &str) -> io::Result<std::path::PathBuf> {
    if !valid(key) {
        return Err(io::Error::other(
            "It isn’t a picture or model of the series.",
        ));
    }
    let mut path = root.to_owned();
    for part in key.split('/') {
        path.push(part);
        if path.symlink_metadata()?.is_symlink() {
            return Err(io::Error::other("It is a link, which isn’t followed."));
        }
    }
    let info = path.metadata()?;
    if !info.is_file() || info.len() > LARGEST {
        return Err(io::Error::other("It isn’t a file of up to 64 MB."));
    }
    Ok(path)
}

/// The pages that show a picture.
pub(crate) fn shown_on<'a>(pages: &'a Library, picture: &str) -> Vec<&'a str> {
    let name = encode(picture.rsplit('/').next().unwrap_or(picture));
    pages
        .iter()
        // Most pages have no picture, and reading one as Markdown takes time.
        .filter(|(_, text)| text.contains(&name) || text.contains(&*decode(&name)))
        .filter(|(key, text)| {
            crate::book::figures(text)
                .iter()
                .any(|figure| figure.key(key).as_deref() == Some(picture))
        })
        .map(|(key, _)| key.as_str())
        .collect()
}

/// `jpg` or `png` from what the file is, not from what it is called.
pub(crate) fn kind(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0xff, 0xd8, 0xff, ..] => Some("jpg"),
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        _ => None,
    }
}

/// A picture as the series keeps it: a JPEG, or a small PNG. Cameras write where a photo was taken into
/// it, so nothing but the picture itself is kept.
pub(crate) fn compact(bytes: &[u8]) -> Result<(&'static str, Vec<u8>), String> {
    let image = g1::doc::decode_image(bytes).map_err(
        |_| "This isn’t a picture that can be read. Use a PNG, JPEG, GIF, BMP or SVG file.",
    )?;
    let small = image.width().max(image.height()) <= LONGEST;
    let (turn, tagged) = exif(bytes);
    match kind(bytes) {
        Some("jpg") if small && !tagged && bytes.len() <= JPEG_KEPT => {
            return Ok(("jpg", bytes.to_vec()));
        }
        Some("png")
            if small
                && bytes.len() <= PNG_KEPT
                && image.pixels().iter().skip(3).step_by(4).all(|a| *a == 255) =>
        {
            return Ok(("png", bytes.to_vec()));
        }
        _ => {}
    }
    jpeg(&turned(&shrunk(&image), turn)).map(|bytes| ("jpg", bytes))
}

pub(crate) fn jpeg(image: &Image) -> Result<Vec<u8>, String> {
    g1::doc::encode_jpeg(image, QUALITY).ok_or_else(|| "The picture is too large.".to_owned())
}

/// The picture with its longest side no longer than `LONGEST`, averaged.
fn shrunk(image: &Image) -> Image {
    fit_in(image, LONGEST)
}

pub(crate) fn fit_in(image: &Image, longest: u32) -> Image {
    let (w, h) = (image.width(), image.height());
    if w.max(h) <= longest {
        return image.clone();
    }
    let scale = f64::from(longest) / f64::from(w.max(h));
    let to = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
    let (to_w, to_h) = (to(w), to(h));
    let span = |at: u32, to: u32, from: u32| {
        let start = (u64::from(at) * u64::from(from) / u64::from(to)) as u32;
        let end = (u64::from(at + 1) * u64::from(from)).div_ceil(u64::from(to)) as u32;
        start as usize..(end.clamp(start + 1, from)) as usize
    };
    let source = image.pixels();
    let mut pixels = vec![0u8; to_w as usize * to_h as usize * 4];
    let mut lines: Vec<&mut [u8]> = pixels.chunks_exact_mut(to_w as usize * 4).collect();
    g1::parallel_for!(y, line in &mut lines {
        let rows = span(y as u32, to_h, h);
        for x in 0..to_w {
            let columns = span(x, to_w, w);
            let (mut sum, mut count) = ([0u32; 4], 0);
            for row in rows.clone() {
                for column in columns.clone() {
                    let at = (row * w as usize + column) * 4;
                    (0..4).for_each(|c| sum[c] += u32::from(source[at + c]));
                    count += 1;
                }
            }
            (0..4).for_each(|c| line[x as usize * 4 + c] = (sum[c] / count) as u8);
        }
    });
    Image::from_rgba(to_w, to_h, pixels)
}

/// Turns a picture the way its camera was held, as EXIF numbers it.
fn turned(image: &Image, turn: u8) -> Image {
    if !(2..=8).contains(&turn) {
        return image.clone();
    }
    let (w, h) = (image.width() as usize, image.height() as usize);
    let (to_w, to_h) = if turn >= 5 { (h, w) } else { (w, h) };
    let source = image.pixels();
    let mut pixels = Vec::with_capacity(source.len());
    for y in 0..to_h {
        for x in 0..to_w {
            let (from_x, from_y) = match turn {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                _ => (w - 1 - y, x),
            };
            let at = (from_y * w + from_x) * 4;
            pixels.extend_from_slice(&source[at..at + 4]);
        }
    }
    Image::from_rgba(to_w as u32, to_h as u32, pixels)
}

/// How the camera was held, and whether the JPEG says anything about how it was made.
fn exif(bytes: &[u8]) -> (u8, bool) {
    let mut at = 2;
    while let Some([0xff, kind, high, low]) = bytes.get(at..at + 4) {
        if *kind == 0xda {
            break;
        }
        let length = usize::from(u16::from_be_bytes([*high, *low]));
        let segment = bytes.get(at + 4..at + 2 + length).unwrap_or_default();
        if *kind == 0xe1 {
            let turn = segment.strip_prefix(b"Exif\0\0").and_then(orientation);
            return (turn.unwrap_or(1), true);
        }
        at += 2 + length;
    }
    (1, false)
}

fn orientation(tiff: &[u8]) -> Option<u8> {
    let little = tiff.starts_with(b"II");
    let short = |at: usize| {
        let pair = [*tiff.get(at)?, *tiff.get(at + 1)?];
        Some(if little {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        })
    };
    let (a, b) = (usize::from(short(4)?), usize::from(short(6)?));
    let list = if little { a | b << 16 } else { a << 16 | b };
    (0..usize::from(short(list)?))
        .map(|entry| list + 2 + entry * 12)
        .find(|at| short(*at) == Some(0x112))
        .and_then(|at| u8::try_from(short(at + 8)?).ok())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A picture with a red corner at the top left.
    pub(crate) fn sample(width: u32, height: u32) -> Image {
        let pixels = (0..width * height).flat_map(|i| {
            let (x, y) = (i % width, i / width);
            if x < width / 3 && y < height / 3 {
                [220, 30, 30, 255]
            } else {
                [
                    (x * 200 / width) as u8 + 30,
                    120,
                    (y * 200 / height) as u8 + 30,
                    255,
                ]
            }
        });
        Image::from_rgba(width, height, pixels.collect())
    }

    #[test]
    fn a_page_names_a_picture_in_plain_markdown() {
        let page = "Stories/Rain/Chapters/01 - The Bar.md";
        let text = markdown(
            page,
            "Pictures/The Merlin (old).jpg",
            "A ship [grey]\nin a hangar",
            "The \"Merlin\"",
            Fit::Page,
        );
        assert_eq!(
            text,
            "![A ship \\[grey\\] in a hangar](../../../Pictures/The%20Merlin%20%28old%29.jpg#page \"The \\\"Merlin\\\"\")"
        );
        let figures = crate::book::figures(&format!("Before.\n\n{text}\n\nAfter."));
        assert_eq!(figures.len(), 1, "{figures:?}");
        assert_eq!(figures[0].fit, Fit::Page);
        assert_eq!(figures[0].about, "A ship [grey] in a hangar");
        assert_eq!(figures[0].caption, "The \"Merlin\"");
        let key = figures[0].key(page);
        assert_eq!(key.as_deref(), Some("Pictures/The Merlin (old).jpg"));
        for address in [
            "https://a.b/Pictures/x.jpg",
            "../../../../Pictures/x.jpg",
            "../../../Pictures/../World/x.jpg",
            "../../../Pictures/x.svg",
            "/etc/passwd",
        ] {
            let figure = Figure::new(address.into(), String::new(), String::new());
            assert_eq!(figure.key(page), None, "{address}");
        }
    }

    #[test]
    fn only_pictures_and_models_in_their_folders_are_art() {
        for key in [
            "Pictures/A.jpg",
            "Pictures/A.blend",
            "Models/World/The Merlin.blend",
        ] {
            assert!(valid(key), "{key}");
        }
        for key in [
            "Pictures/.jpg",
            "Pictures/A.exe",
            "Pictures/B/A.jpg",
            "Models/A.blend",
            "Models/World/A.jpg",
            "Models/../A.blend",
            "World/A.md",
        ] {
            assert!(!valid(key), "{key}");
        }
        let model = model_of("World/Merlin.md").expect("a model");
        assert_eq!(model, "Models/World/Merlin.blend");
        assert_eq!(page_of(&model).as_deref(), Some("World/Merlin.md"));
        assert_eq!(model_of("Plans/A.md"), None);
    }

    #[test]
    fn pictures_are_kept_small_and_say_nothing_of_their_camera() -> Result<(), String> {
        let image = sample(90, 60);
        let plain = jpeg(&image)?;
        assert_eq!(compact(&plain)?, ("jpg", plain.clone()));
        // A photo of a camera that was held on its side.
        let mut photo = plain[..2].to_vec();
        photo.extend(b"\xff\xe1\x00\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0");
        photo.extend(&plain[2..]);
        let (end, kept) = compact(&photo)?;
        assert!(end == "jpg" && !kept.windows(4).any(|part| part == b"Exif"));
        let upright = g1::doc::decode_image(&kept).map_err(|e| e.to_string())?;
        assert_eq!((upright.width(), upright.height()), (60, 90));
        let corner = |x: usize, y: usize| upright.pixels()[(y * 60 + x) * 4];
        assert!(corner(55, 5) > 180 && corner(5, 5) < 120);
        let wide = jpeg(&sample(4000, 20))?;
        let (_, kept) = compact(&wide)?;
        let kept = g1::doc::decode_image(&kept).map_err(|e| e.to_string())?;
        assert_eq!((kept.width(), kept.height()), (3600, 18));
        assert!(compact(b"no picture").is_err() && compact(&plain[..40]).is_err());
        Ok(())
    }
}
