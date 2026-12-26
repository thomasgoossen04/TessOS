//! The small picture of a file that shows what is in it. A program of its own makes it, so that a
//! broken file can end that and not the file browser.

use std::path::Path;
use std::process::Command;

use g1::doc::{Document, DocumentView, Look, decode_image};
use g1::ui::{Cx, Element, Image, Size, SoftwareRenderer, Theme, Ui, View, column};

use crate::content::{Content, lines, load};
use crate::kind::Kind;
use crate::model::{CORNER, Camera, Look as From, Scene, draw, draw::NOBODY, scene};
use crate::xml::escape;
use crate::{pages, picture, tools};

/// The largest side that is made.
pub const LARGEST: usize = 1024;

/// The command that prints the picture of `path`: `side` rows of `side` RGBA pixels. It fails when
/// there is none.
pub fn command(path: &Path, side: usize) -> Command {
    // While developing, the one that was built last is beside the program that asks.
    let beside = g1::current_exe().ok();
    let beside = beside.map(|path| path.with_file_name("tess-preview"));
    let program = beside.filter(|path| cfg!(debug_assertions) && path.is_file());
    let mut command = Command::new(program.unwrap_or_else(|| "tess-preview".into()));
    command
        .arg("--thumbnail")
        .arg(side.to_string())
        .arg("--")
        .arg(path);
    command
}

/// The picture of a file, `side` pixels wide and high.
pub fn make(path: &Path, side: usize) -> Option<Vec<u8>> {
    let side = side.clamp(16, LARGEST);
    let kind = Kind::read(path)?;
    let whole = |image: Image| picture::fit(&image, side);
    match kind {
        Kind::Picture(format) => picture::small(path, format, side * 2).map(whole),
        Kind::Drawing => {
            let image = picture::small(path, "svg", side * 2);
            let read = || decode_image(&std::fs::read(path).ok()?).ok();
            image.or_else(read).map(whole)
        }
        Kind::Video => picture::video_frame(path, side * 2).map(whole),
        Kind::Pdf => {
            let page = picture::pdf_page(path, 0, side * 2)?;
            Some(framed(whole(page), side))
        }
        Kind::Font => {
            let letters = picture::letters(path, "Aa", side as u32)?;
            Some(framed(whole(letters), side))
        }
        Kind::Audio => {
            let image = picture::cover(path, side * 2);
            let image = image.or_else(|| picture::wave(path, side, side / 2))?;
            decode_image(&image).ok().map(whole)
        }
        Kind::Model => cut_out(&scene::read(path).ok()?, side),
        Kind::Book => {
            let cover = pages::book(path)?.cover.and_then(|name| {
                let Some(Kind::Picture(format)) = Kind::of(name.rsplit('/').next()?) else {
                    return None;
                };
                picture::from_bytes(tools::unpack(path, &name, 64 << 20)?, format)
            });
            cover.map(whole).or_else(|| paper(path, 480.0, side))
        }
        Kind::Comic => paper(path, 480.0, side),
        Kind::Text(_) => {
            let page = Document::html(&code(&lines(path).ok()?));
            Some(printed(page, Look::Page, 460.0, side))
        }
        Kind::Html => paper(path, 900.0, side),
        Kind::Markdown | Kind::Notebook | Kind::Table(_) | Kind::Office(_) => {
            paper(path, 480.0, side)
        }
        Kind::Archive => None,
    }
}

/// The first lines of a text, with its comments and strings in colors.
fn code(lines: &[String]) -> String {
    let mut out = String::from(
        "<body style=\"margin:20px\"><pre style=\"margin:0;font:13px/1.35 monospace;color:#33363d\">",
    );
    for line in lines.iter().take(60) {
        let line: String = line.chars().take(90).collect();
        let start = line.trim_start();
        let is_note = ["//", "#", "--", "/*", "* ", "<!--"]
            .iter()
            .any(|mark| start.starts_with(mark));
        if is_note {
            out += &format!("<span style=\"color:#5b8a5e\">{}</span>\n", escape(&line));
            continue;
        }
        for (at, piece) in line.split('"').enumerate() {
            if at % 2 == 1 {
                out += &format!(
                    "<span style=\"color:#b0582c\">&quot;{}&quot;</span>",
                    escape(piece)
                );
            } else {
                out += &escape(piece);
            }
        }
        out.push('\n');
    }
    out + "</pre>"
}

/// The first page of what a window would show, on paper that is `width` wide.
fn paper(path: &Path, width: f32, side: usize) -> Option<Vec<u8>> {
    match load(path, 0).ok()?.content {
        Content::Document(document, look) => Some(printed(*document, look, width, side)),
        Content::Picture(frames) => Some(picture::fit(&frames.first()?.image, side)),
        Content::Text { .. } | Content::Model(_) => None,
    }
}

struct Paper(DocumentView);

impl View for Paper {
    fn render(&mut self, cx: &mut Cx) -> Element {
        column().full_size().child(self.0.view(cx, "paper"))
    }
}

/// The top of a document on an upright sheet of paper, drawn without a graphics card.
fn printed(document: Document, look: Look, width: f32, side: usize) -> Vec<u8> {
    let mut view = DocumentView::new(document);
    view.look = look;
    let mut paper = Paper(view);
    let theme = Theme {
        background: g1::ui::Color::WHITE,
        ..Theme::light()
    };
    let mut ui = Ui::new(theme);
    // Drawn twice as large, since the letters are smaller than pixels.
    let (across, down) = (side * 3 / 2, side * 2);
    let scale = across as f32 / width;
    // The scroll bars are beyond what is drawn.
    const BARS: f32 = 20.0;
    let size = Size::new(width + BARS, down as f32 / scale + BARS);
    // The document knows its place from the second frame on.
    for _ in 0..3 {
        ui.frame(&mut paper, size, scale, 0.016);
    }
    let image = SoftwareRenderer::new().image(ui.draw_list(), across as u32, down as u32);
    framed(picture::fit(&image, side), side)
}

/// Draws a thin line around what isn't transparent, or white paper is lost on white.
fn framed(mut pixels: Vec<u8>, side: usize) -> Vec<u8> {
    let is_there = |pixels: &[u8], x: usize, y: usize| pixels[(y * side + x) * 4 + 3] > 0;
    let before = pixels.clone();
    for y in 0..side {
        for x in 0..side {
            let is_edge = |x: usize, y: usize| x == 0 || y == 0 || x == side - 1 || y == side - 1;
            let ends = || {
                [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
                    .iter()
                    .any(|(x, y)| !is_there(&before, *x, *y))
            };
            if is_there(&before, x, y) && (is_edge(x, y) || ends()) {
                let at = (y * side + x) * 4;
                for value in &mut pixels[at..at + 3] {
                    *value = (u16::from(*value) * 3 / 4) as u8;
                }
            }
        }
    }
    pixels
}

/// A model from a corner, without anything behind it.
fn cut_out(scene: &Scene, side: usize) -> Option<Vec<u8>> {
    const SAMPLES: usize = 3;
    let large = side * SAMPLES;
    let mut drawn = draw(
        scene,
        &From {
            camera: Camera::fit(CORNER.0, CORNER.1, scene.low, scene.high, 1.0),
            width: large,
            height: large,
            samples: 1,
            hidden: &[],
            chosen: None,
        },
    );
    for (pixel, part) in drawn
        .pixels
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(&drawn.parts)
    {
        if *part == NOBODY {
            *pixel = [0; 4];
        }
    }
    let image = Image::from_rgba(large as u32, large as u32, drawn.pixels);
    Some(picture::fit(&image, side))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::scene::tests::boxes;
    use crate::tests::Scratch;

    const SIDE: usize = 96;

    fn at(pixels: &[u8], x: usize, y: usize) -> [u8; 4] {
        let start = (y * SIDE + x) * 4;
        std::array::from_fn(|i| pixels[start + i])
    }

    #[test]
    fn a_document_is_drawn_on_paper() {
        let scratch = Scratch::new("paper");
        let write = |name: &str, text: &str| {
            let path = scratch.0.join(name);
            std::fs::write(&path, text).expect("write");
            path
        };
        let page = write("a.html", "<body style='margin:0;background:#00f'>");
        let made = make(&page, SIDE).expect("a picture");
        assert_eq!(made.len(), SIDE * SIDE * 4);
        assert_eq!(at(&made, SIDE / 2, SIDE / 2), [0, 0, 255, 255]);
        assert_eq!(at(&made, 1, SIDE / 2)[3], 0, "paper is upright");
        for (name, text) in [
            ("a.md", "# Title\n\nText"),
            ("a.csv", "a,b\n1,2"),
            ("a.rs", "// Note\nfn main() {}"),
            (
                "a.ipynb",
                r##"{"cells":[{"cell_type":"code","source":["MMMM = WWWW\n","MMMM = MMMM"]}]}"##,
            ),
            ("notes", "Just text"),
        ] {
            let made = make(&write(name, text), SIDE).expect(name);
            let is_dark = |p: &[u8; 4]| p[3] == 255 && p[0] < 185;
            assert_eq!(at(&made, SIDE / 2, SIDE - 3), [255; 4], "{name}");
            assert!(made.as_chunks::<4>().0.iter().any(is_dark), "{name}");
        }
        assert!(make(&write("a.bin", "\0"), SIDE).is_none());
        assert!(make(&write("a.glb", "glTF"), SIDE).is_none());
    }

    #[test]
    fn a_picture_is_read_whatever_its_name_looks_like() {
        if Command::new("magick").arg("-version").output().is_err() {
            return;
        }
        let scratch = Scratch::new("magick");
        let path = scratch.0.join("-odd [1] %d.ppm.png");
        let mut save = Command::new("magick");
        save.args(["-size", "40x20", "xc:red", "png:-"]);
        std::fs::write(&path, save.output().expect("magick").stdout).expect("write");
        let made = make(&path, SIDE).expect("a picture");
        assert_eq!(at(&made, SIDE / 2, SIDE / 2), [255, 0, 0, 255]);
        assert_eq!(at(&made, SIDE / 2, 2)[3], 0);
        let script = scratch.0.join("script.png");
        std::fs::write(&script, "push graphic-context\nviewbox 0 0 9 9\n").expect("write");
        assert!(make(&script, SIDE).is_none(), "scripts don't run");
    }

    #[test]
    fn a_model_has_nothing_behind_it() {
        let scratch = Scratch::new("cut-out");
        let made = make(&boxes(&scratch), SIDE).expect("a picture");
        assert_eq!(at(&made, 1, 1)[3], 0);
        assert_eq!(at(&made, SIDE / 2, SIDE / 2)[3], 255);
    }
}
