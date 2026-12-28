//! What a file is, by its name or else by how it starts.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use g1::uic::tr;

/// How a file is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// ImageMagick's name of the format.
    Picture(&'static str),
    Drawing,
    Html,
    Markdown,
    Notebook,
    /// The language its colors follow.
    Text(&'static str),
    /// What stands between the cells.
    Table(char),
    Model,
    Video,
    Audio,
    Pdf,
    Font,
    Book,
    Comic,
    Office(Office),
    Archive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Office {
    /// Microsoft's formats and those of LibreOffice.
    Docx,
    Xlsx,
    Pptx,
    Open,
}

const KINDS: &[(Kind, &[&str])] = &[
    (Kind::Picture("png"), &["png", "apng"]),
    (Kind::Picture("jpeg"), &["jpg", "jpeg", "jfif"]),
    (Kind::Picture("gif"), &["gif"]),
    (Kind::Picture("webp"), &["webp"]),
    (Kind::Picture("bmp"), &["bmp", "dib"]),
    (Kind::Picture("tiff"), &["tif", "tiff"]),
    (Kind::Picture("avif"), &["avif"]),
    (Kind::Picture("heic"), &["heic", "heif"]),
    (Kind::Picture("jxl"), &["jxl"]),
    (Kind::Picture("ico"), &["ico"]),
    (Kind::Picture("qoi"), &["qoi"]),
    (Kind::Picture("tga"), &["tga"]),
    (Kind::Picture("exr"), &["exr"]),
    (Kind::Picture("hdr"), &["hdr"]),
    (Kind::Picture("dds"), &["dds"]),
    (Kind::Picture("psd"), &["psd"]),
    (Kind::Picture("jp2"), &["jp2", "jpg2"]),
    (Kind::Picture("pnm"), &["pnm", "ppm", "pgm", "pbm", "pam"]),
    (Kind::Picture("xpm"), &["xpm"]),
    (Kind::Picture("svgz"), &["svgz"]),
    (Kind::Drawing, &["svg"]),
    (Kind::Html, &["html", "htm", "xhtml"]),
    (Kind::Markdown, &["md", "markdown"]),
    (Kind::Notebook, &["ipynb"]),
    (Kind::Table(','), &["csv"]),
    (Kind::Table('\t'), &["tsv"]),
    (Kind::Model, &["glb", "gltf", "obj", "stl", "ply"]),
    (
        Kind::Video,
        &[
            "mp4", "mkv", "webm", "mov", "avi", "m4v", "mpg", "mpeg", "wmv", "flv", "ogv", "3gp",
        ],
    ),
    (
        Kind::Audio,
        &[
            "mp3", "flac", "ogg", "opus", "wav", "m4a", "aac", "wma", "aiff", "oga",
        ],
    ),
    (Kind::Pdf, &["pdf"]),
    (Kind::Font, &["ttf", "otf", "ttc", "woff", "woff2"]),
    (Kind::Book, &["epub"]),
    (Kind::Comic, &["cbz", "cbr", "cb7", "cbt"]),
    (Kind::Office(Office::Docx), &["docx", "docm"]),
    (Kind::Office(Office::Xlsx), &["xlsx", "xlsm"]),
    (Kind::Office(Office::Pptx), &["pptx", "pptm"]),
    (Kind::Office(Office::Open), &["odt", "ods", "odp"]),
    (
        Kind::Archive,
        &[
            "zip", "tar", "tgz", "tbz2", "txz", "tzst", "gz", "bz2", "xz", "zst", "7z", "rar",
            "iso", "cpio", "jar", "deb", "rpm", "apk",
        ],
    ),
    (Kind::Text("rust"), &["rs"]),
    (Kind::Text("python"), &["py", "pyi"]),
    (
        Kind::Text("sh"),
        &["sh", "bash", "zsh", "fish", "nix", "rb", "r", "pl"],
    ),
    (
        Kind::Text("toml"),
        &["toml", "conf", "cfg", "ini", "desktop", "service"],
    ),
    (Kind::Text("yaml"), &["yaml", "yml"]),
    (Kind::Text("json"), &["json", "jsonl", "geojson"]),
    (
        Kind::Text("code"),
        &[
            "c", "h", "cpp", "hpp", "cc", "js", "mjs", "ts", "tsx", "jsx", "java", "kt", "go",
            "php", "lua", "css", "scss", "xml", "sql", "swift", "cs", "zig", "vim", "glsl", "wgsl",
            "hlsl", "dart", "scala",
        ],
    ),
    (
        Kind::Text("text"),
        &[
            "txt", "log", "rst", "tex", "org", "adoc", "srt", "vtt", "nfo", "diff", "patch", "mtl",
        ],
    ),
];

/// Files known by their whole name.
const NAMES: &[(Kind, &[&str])] = &[
    (
        Kind::Text("sh"),
        &["makefile", "dockerfile", "pkgbuild", "justfile", ".bashrc"],
    ),
    (
        Kind::Text("text"),
        &["readme", "license", "copying", "authors", "changelog"],
    ),
];

fn find(list: &[(Kind, &[&str])], name: &str) -> Option<Kind> {
    let (kind, _) = list.iter().find(|(_, names)| names.contains(&name))?;
    Some(*kind)
}

impl Kind {
    /// What a file with this name should be.
    pub fn of(name: &str) -> Option<Kind> {
        let name = name.to_ascii_lowercase();
        let by_ending = match name.rsplit_once('.') {
            Some((stem, ending)) if !stem.is_empty() => find(KINDS, ending),
            _ => None,
        };
        by_ending.or_else(|| find(NAMES, &name))
    }

    /// What the file at `path` is: by its name, or by how it starts when the name says nothing.
    pub fn read(path: &Path) -> Option<Kind> {
        let name = path.file_name()?.to_string_lossy();
        // Reading a pipe or a device could wait forever.
        if !path.is_file() {
            return None;
        }
        Kind::of(&name).or_else(|| {
            let mut start = Vec::new();
            File::open(path)
                .ok()?
                .take(2048)
                .read_to_end(&mut start)
                .ok()?;
            Kind::sniff(&start)
        })
    }

    /// What a file that starts with these bytes is.
    pub fn sniff(start: &[u8]) -> Option<Kind> {
        let known: &[(&[u8], Kind)] = &[
            (b"\x89PNG", Kind::Picture("png")),
            (b"\xff\xd8\xff", Kind::Picture("jpeg")),
            (b"GIF8", Kind::Picture("gif")),
            (b"BM", Kind::Picture("bmp")),
            (b"II*\0", Kind::Picture("tiff")),
            (b"MM\0*", Kind::Picture("tiff")),
            (b"qoif", Kind::Picture("qoi")),
            (b"8BPS", Kind::Picture("psd")),
            (b"%PDF-", Kind::Pdf),
            (b"glTF", Kind::Model),
            (b"\x1aE\xdf\xa3", Kind::Video),
            (b"fLaC", Kind::Audio),
            (b"ID3", Kind::Audio),
            (b"OggS", Kind::Audio),
            (b"\0\x01\0\0\0", Kind::Font),
            (b"OTTO", Kind::Font),
            (b"wOF2", Kind::Font),
            (b"PK\x03\x04", Kind::Archive),
            (b"7z\xbc\xaf", Kind::Archive),
            (b"Rar!", Kind::Archive),
        ];
        // Text can start with the two letters of a BMP.
        let is_text = !start.is_empty() && !start.contains(&0);
        let by_start = known.iter().find(|(magic, _)| start.starts_with(magic));
        if let Some((magic, kind)) = by_start
            && !(is_text && magic.len() == 2)
        {
            return Some(*kind);
        }
        match (start.get(..4), start.get(4..8), start.get(8..12)) {
            (Some(b"RIFF"), _, Some(b"WEBP")) => return Some(Kind::Picture("webp")),
            (Some(b"RIFF"), _, Some(b"WAVE")) => return Some(Kind::Audio),
            (_, Some(b"ftyp"), Some(b"avif")) => return Some(Kind::Picture("avif")),
            (_, Some(b"ftyp"), Some(b"heic")) => return Some(Kind::Picture("heic")),
            (_, Some(b"ftyp"), _) => return Some(Kind::Video),
            _ => {}
        }
        if !is_text {
            return None;
        }
        let text = String::from_utf8_lossy(start).trim_start().to_lowercase();
        let starts = |with: &[&str]| with.iter().any(|w| text.starts_with(w));
        Some(if starts(&["<!doctype html", "<html"]) {
            Kind::Html
        } else if starts(&["<svg"]) || starts(&["<?xml"]) && text.contains("<svg") {
            Kind::Drawing
        } else if starts(&["#!"]) {
            Kind::Text(if text.contains("python") {
                "python"
            } else {
                "sh"
            })
        } else {
            Kind::Text("text")
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Picture(_) => "Picture",
            Kind::Drawing => "Drawing",
            Kind::Html => "Web page",
            Kind::Markdown => "Markdown",
            Kind::Notebook => "Notebook",
            Kind::Text("text") => "Text",
            Kind::Text(_) => "Code",
            Kind::Table(_) => "Table",
            Kind::Model => "3D model",
            Kind::Video => "Video",
            Kind::Audio => "Audio",
            Kind::Pdf => "PDF",
            Kind::Font => "Font",
            Kind::Book => "Book",
            Kind::Comic => "Comic",
            Kind::Office(_) => "Document",
            Kind::Archive => "Archive",
        }
    }

    pub fn translated_label(self) -> String {
        match self {
            Kind::Picture(_) => tr!("Picture"),
            Kind::Drawing => tr!("Drawing"),
            Kind::Html => tr!("Web page"),
            Kind::Markdown => tr!("Markdown"),
            Kind::Notebook => tr!("Notebook"),
            Kind::Text("text") => tr!("Text"),
            Kind::Text(_) => tr!("Code"),
            Kind::Table(_) => tr!("Table"),
            Kind::Model => tr!("3D model"),
            Kind::Video => tr!("Video"),
            Kind::Audio => tr!("Audio"),
            Kind::Pdf => tr!("PDF"),
            Kind::Font => tr!("Font"),
            Kind::Book => tr!("Book"),
            Kind::Comic => tr!("Comic"),
            Kind::Office(_) => tr!("Document"),
            Kind::Archive => tr!("Archive"),
        }
    }

    /// Whether [`crate::thumb`] makes a picture of it that says more than an icon.
    pub fn has_thumbnail(self) -> bool {
        self != Kind::Archive
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_says_what_a_file_is() {
        assert_eq!(Kind::of("a.PNG"), Some(Kind::Picture("png")));
        assert_eq!(Kind::of("ship.v2.glb"), Some(Kind::Model));
        assert_eq!(Kind::of("Makefile"), Some(Kind::Text("sh")));
        assert_eq!(Kind::of(".png"), None);
        assert_eq!(Kind::of("core"), None);
    }

    #[test]
    fn the_start_says_what_a_file_without_a_known_name_is() {
        assert_eq!(Kind::sniff(b"\x89PNG\r\n"), Some(Kind::Picture("png")));
        assert_eq!(
            Kind::sniff(b"RIFF1234WEBPVP8 "),
            Some(Kind::Picture("webp"))
        );
        assert_eq!(Kind::sniff(b"BMW is a car"), Some(Kind::Text("text")));
        assert_eq!(Kind::sniff(b"  <!DOCTYPE HTML><p>"), Some(Kind::Html));
        assert_eq!(
            Kind::sniff(b"#!/usr/bin/python"),
            Some(Kind::Text("python"))
        );
        assert_eq!(Kind::sniff(b"\x7fELF\0\0"), None);
        assert_eq!(Kind::sniff(b""), None);
    }
}
