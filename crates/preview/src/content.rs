//! Reads a file into what a window can show. It takes a while, so it runs on a thread.

use std::path::Path;

use g1::doc::{Document, Look};
use g1::uic::{tr, trn};

use crate::kind::Kind;
use crate::model::{Scene, scene};
use crate::picture::{self, Frame};
use crate::{pages, tools};

/// The most of a text file that is read, and of a line that is shown.
const TEXT: u64 = 8 << 20;
const LINE: usize = 1000;
/// The pixels along the longer side of a page.
const PAGE: usize = 2200;

/// What is shown.
pub enum Content {
    /// More than one frame moves.
    Picture(Vec<Frame>),
    Document(Box<Document>, Look),
    Text {
        lines: Vec<String>,
        language: &'static str,
    },
    Model(Scene),
}

/// A page of a file, or all of it.
pub struct Preview {
    pub content: Content,
    /// Counted from 0.
    pub page: usize,
    pub pages: usize,
    /// What there is to say about it beside its name.
    pub about: String,
}

/// Seconds as a clock shows them.
pub(crate) fn clock(seconds: f64) -> String {
    let all = seconds.max(0.0).round() as u64;
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub fn size_text(bytes: u64) -> String {
    if bytes < 1000 {
        return trn!(bytes, "{n} byte", "{n} bytes");
    }
    let mut size = bytes as f64 / 1000.0;
    let mut step = 0usize;
    while size >= 1000.0 && step < 2 {
        size /= 1000.0;
        step += 1;
    }
    let n = if size >= 100.0 {
        format!("{size:.0}")
    } else {
        format!("{size:.1}")
    };
    match step {
        0 => tr!("{n} KB", n = n),
        1 => tr!("{n} MB", n = n),
        _ => tr!("{n} GB", n = n),
    }
}

/// The start of a text file.
pub(crate) fn text_of(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let read = file.take(TEXT).read_to_end(&mut bytes);
    read.map_err(|e| e.to_string())?;
    let wide = |of: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| of(*b))
            .collect();
        String::from_utf16_lossy(&units)
    };
    Ok(match bytes.get(..2) {
        Some(b"\xff\xfe") => wide(u16::from_le_bytes),
        Some(b"\xfe\xff") => wide(u16::from_be_bytes),
        _ => String::from_utf8_lossy(&bytes).into_owned(),
    })
}

/// The lines of a text file as they are shown.
pub(crate) fn lines(path: &Path) -> Result<Vec<String>, String> {
    let text = text_of(path)?;
    let line = |line: &str| {
        let short: String = line.chars().take(LINE).collect();
        short.replace('\t', "    ").replace('\0', "\u{fffd}")
    };
    Ok(text.lines().map(line).collect())
}

fn picture(frames: Vec<Frame>) -> Preview {
    let first = &frames[0].image;
    Preview {
        about: format!("{} × {}", first.width(), first.height()),
        content: Content::Picture(frames),
        page: 0,
        pages: 1,
    }
}

fn still(image: g1::ui::Image) -> Preview {
    picture(vec![Frame {
        image,
        lasts: std::time::Duration::MAX,
    }])
}

fn comic(path: &Path, page: usize) -> Option<Preview> {
    let names = pages::comic_pages(path);
    let name = names.get(page)?;
    let Some(Kind::Picture(format)) = Kind::of(name.rsplit('/').next()?) else {
        return None;
    };
    let bytes = tools::unpack(path, name, 128 << 20)?;
    Some(Preview {
        page,
        pages: names.len(),
        ..still(picture::from_bytes(bytes, format)?)
    })
}

/// Reads a page of the file, counted from 0.
pub fn load(path: &Path, page: usize) -> Result<Preview, String> {
    if !path.exists() {
        return Err(tr!("The file is gone."));
    }
    let kind = Kind::read(path).ok_or_else(|| tr!("There is no preview for this kind of file."))?;
    let broken = || {
        tr!(
            "This {kind} can't be read.",
            kind = kind.translated_label().to_lowercase()
        )
    };
    match kind {
        Kind::Picture(format) => {
            let frames = picture::frames(path, format).ok_or_else(broken)?;
            Ok(picture(frames))
        }
        Kind::Drawing => pages::drawing(path),
        Kind::Html => pages::html(path),
        Kind::Markdown => pages::markdown_page(path),
        Kind::Notebook => pages::notebook(path),
        Kind::Table(by) => pages::table_page(path, by),
        Kind::Book => pages::chapter(path, page),
        Kind::Office(kind) => pages::office_page(path, kind, page),
        Kind::Archive => pages::archive(path),
        Kind::Audio => pages::sound(path),
        Kind::Text(language) => {
            let lines = lines(path)?;
            Ok(Preview {
                about: trn!(lines.len() as u64, "{n} line", "{n} lines"),
                content: Content::Text { lines, language },
                page: 0,
                pages: 1,
            })
        }
        Kind::Model => {
            let scene = scene::read(path)?;
            Ok(Preview {
                about: crate::model::summary(&scene),
                content: Content::Model(scene),
                page: 0,
                pages: 1,
            })
        }
        Kind::Pdf => {
            let pages = picture::pdf_pages(path).ok_or_else(broken)?;
            let image = picture::pdf_page(path, page, PAGE).ok_or_else(broken)?;
            Ok(Preview {
                page,
                pages,
                about: String::new(),
                ..still(image)
            })
        }
        Kind::Comic => comic(path, page).ok_or_else(broken),
        Kind::Video => {
            let image = picture::video_frame(path, 1920).ok_or_else(broken)?;
            let about = picture::about(path);
            let get = |key: &str| about.iter().find(|(of, _)| of == key).map(|(_, v)| v);
            let mut text = Vec::new();
            if let (Some(width), Some(height)) = (get("width"), get("height")) {
                text.push(format!("{width} × {height}"));
            }
            text.extend(get("duration").and_then(|d| d.parse().ok()).map(clock));
            Ok(Preview {
                about: text.join(", "),
                ..still(image)
            })
        }
        Kind::Font => {
            let text = "ABCDEFGHIJKLM\\nNOPQRSTUVWXYZ\\nabcdefghijklm\\nnopqrstuvwxyz\\n\
                        0123456789 &?!@\\nThe quick brown fox\\njumps over the lazy dog";
            let image = picture::letters(path, text, 96).ok_or_else(broken)?;
            Ok(Preview {
                about: String::new(),
                ..still(image)
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Scratch;

    #[test]
    fn sizes_and_times_are_short() {
        assert_eq!(
            (clock(61.2), clock(3601.0)),
            ("1:01".into(), "1:00:01".into())
        );
        assert_eq!(
            (size_text(999), size_text(1500)),
            ("999 bytes".into(), "1.5 KB".into())
        );
        assert_eq!(size_text(250_000_000_000_000), "250000 GB");
    }

    #[test]
    fn text_is_read_whatever_its_name_and_encoding() {
        let scratch = Scratch::new("text");
        let path = scratch.0.join("notes");
        std::fs::write(&path, b"\xff\xfea\0\t\0b\0\n\0c\0").expect("write");
        assert_eq!(lines(&path), Ok(vec!["a    b".into(), "c".into()]));
        std::fs::write(&path, "one\ntwo").expect("write");
        let preview = load(&path, 0).expect("a preview");
        assert_eq!(preview.about, "2 lines");
        std::fs::write(&path, b"\x7fELF\0").expect("write");
        assert!(load(&path, 0).is_err());
        assert!(load(&scratch.0.join("none"), 0).is_err());
    }

    /// Packs files, or gives none where the programs for it aren't installed.
    fn packed(
        scratch: &Scratch,
        name: &str,
        files: &[(&str, &[u8])],
    ) -> Option<std::path::PathBuf> {
        let folder = scratch.0.join(format!("{name} files"));
        for (file, bytes) in files {
            let path = folder.join(file);
            std::fs::create_dir_all(path.parent()?).ok()?;
            std::fs::write(path, bytes).ok()?;
        }
        let path = scratch.0.join(name);
        let mut pack = std::process::Command::new("bsdtar");
        pack.args(["--format", "zip", "-cf"]).arg(&path);
        pack.arg("-C").arg(&folder).arg(".");
        pack.status().ok()?.success().then_some(path)
    }

    #[test]
    fn a_book_has_chapters_and_links_between_them() {
        let scratch = Scratch::new("book");
        let container = r#"<container><rootfile full-path="O/c.opf"/></container>"#;
        let package = r#"<package><item id="a" href="t/a%201.xhtml"/><item id="b" href="t/b.xhtml"/>
            <itemref idref="a"/><itemref idref="b"/></package>"#;
        let files: &[(&str, &[u8])] = &[
            ("META-INF/container.xml", container.as_bytes()),
            ("O/c.opf", package.as_bytes()),
            ("O/t/a 1.xhtml", b"<title/><p>One <img src='../a.svg'/>"),
            ("O/t/b.xhtml", b"<title>Two</title><p>Two"),
            (
                "O/a.svg",
                b"<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'/>",
            ),
        ];
        let Some(path) = packed(&scratch, "a.epub", files) else {
            return;
        };
        let first = load(&path, 0).expect("a chapter");
        assert_eq!(first.pages, 2);
        assert!(
            matches!(&first.content, Content::Document(d, _) if d.missing().is_empty()),
            "its picture is found"
        );
        assert_eq!(crate::linked(&path, 0, "b.xhtml#x"), Some(1));
        assert_eq!(crate::linked(&path, 1, "none.xhtml"), None);
        let second = load(&path, 1).expect("a chapter");
        assert!(matches!(&second.content, Content::Document(d, _) if d.title() == "Two"));
        assert!(load(&path, 2).is_err());

        let mut listed = path.clone();
        listed.set_extension("zip");
        std::fs::rename(&path, &listed).expect("rename");
        let list = load(&listed, 0).expect("a list");
        assert!(matches!(list.content, Content::Document(..)));
        assert!(list.about.is_empty() && list.pages == 1);
    }

    #[test]
    fn a_moving_picture_has_all_of_its_frames() {
        let scratch = Scratch::new("moving");
        let path = scratch.0.join("a.gif");
        let mut save = std::process::Command::new("magick");
        save.args(["-delay", "20", "-size", "3x2", "xc:red", "xc:blue"]);
        if !save.arg(&path).status().is_ok_and(|s| s.success()) {
            return;
        }
        let moving = load(&path, 0).expect("a picture");
        assert_eq!(moving.about, "3 × 2");
        let Content::Picture(frames) = moving.content else {
            panic!("no picture");
        };
        let first: Vec<&[u8]> = frames.iter().map(|f| &f.image.pixels()[..4]).collect();
        assert_eq!(first, [[255, 0, 0, 255], [0, 0, 255, 255]]);
        assert_eq!(frames[1].lasts, std::time::Duration::from_millis(200));
    }
}
