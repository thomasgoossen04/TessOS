//! Image files: PNG, JPEG, GIF and BMP into pixels and SVG into a drawing, told apart by their
//! first bytes. Damaged files give what could be read, as browsers do, and never more than
//! `MOST_PIXELS`.

mod bmp;
mod gif;
mod inflate;
mod jpeg;
mod jpeg_write;
mod png;

use std::sync::Arc;

use g1_core::HashMap;
use g1_ui::Image;

use crate::Error;
use crate::document::decode_text;
use crate::html::NodeId;
use crate::svg::{self, Drawing};

pub use jpeg_write::encode_jpeg;

const MOST_PIXELS: usize = 1 << 26;

/// Straight RGBA8 pixels.
pub(crate) struct Pixels {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) rgba: Vec<u8>,
}

/// Something to show: pixels, or a drawing that is made into them at the size it is shown at.
#[derive(Clone, Debug)]
pub(crate) enum Picture {
    Pixels(Image),
    Drawing(Arc<Drawing>),
}

/// The pictures of a page.
#[derive(Debug, Default)]
pub(crate) struct Pictures {
    pub(crate) list: Vec<Picture>,
    /// The picture each `<img>` or SVG `<image>` shows.
    pub(crate) shown: HashMap<NodeId, usize>,
    /// The pictures by their address, as style sheets name them.
    pub(crate) addresses: HashMap<String, usize>,
}

impl Picture {
    pub(crate) fn read(bytes: &[u8]) -> Result<Picture, Error> {
        if svg::is_svg(bytes) {
            let drawing =
                svg::read(&decode_text(bytes)).ok_or(broken("not an SVG that is read"))?;
            return Ok(Picture::Drawing(Arc::new(drawing)));
        }
        Ok(Picture::Pixels(decode_pixels(bytes)?))
    }

    /// Its own size in CSS pixels.
    pub(crate) fn size(&self) -> (f32, f32) {
        match self {
            Picture::Pixels(image) => (image.width() as f32, image.height() as f32),
            Picture::Drawing(drawing) => drawing.size,
        }
    }

    /// Whether it has only a shape, and gets as wide as there is space.
    pub(crate) fn fills(&self) -> bool {
        matches!(self, Picture::Drawing(drawing) if drawing.fills)
    }
}

/// Decodes a PNG, JPEG, GIF (its first frame), BMP or SVG file, an SVG at its own size.
pub fn decode_image(bytes: &[u8]) -> Result<Image, Error> {
    match Picture::read(bytes)? {
        Picture::Pixels(image) => Ok(image),
        Picture::Drawing(drawing) => {
            let (width, height) = drawing.size;
            let side = |v: f32| v.ceil().clamp(1.0, 4096.0) as u32;
            Ok(drawing.render(drawing.size, (side(width), side(height))))
        }
    }
}

pub(crate) fn decode_pixels(bytes: &[u8]) -> Result<Image, Error> {
    let pixels = decode(bytes)?;
    Ok(Image::from_rgba(
        pixels.width as u32,
        pixels.height as u32,
        pixels.rgba,
    ))
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Pixels, Error> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => png::decode(bytes),
        [0xff, 0xd8, ..] => jpeg::decode(bytes),
        [b'G', b'I', b'F', b'8', ..] => gif::decode(bytes),
        [b'B', b'M', ..] => bmp::decode(bytes),
        _ => return Err(broken("not a PNG, JPEG, GIF, BMP or SVG file")),
    }
    .ok_or(broken("damaged, too large or of a kind that isn't read"))
}

fn broken(reason: &str) -> Error {
    Error::Image {
        reason: reason.to_owned(),
    }
}

/// `width * height`, unless there are none or too many.
fn area(width: usize, height: usize) -> Option<usize> {
    let area = width.checked_mul(height)?;
    (1..=MOST_PIXELS).contains(&area).then_some(area)
}

/// `image` averaged down to `width` by `height` pixels, so it stays smooth when shown small.
pub(crate) fn shrink(image: &Image, width: u32, height: u32) -> Image {
    let (from_w, from_h) = (image.width() as usize, image.height() as usize);
    let (w, h) = (width.max(1) as usize, height.max(1) as usize);
    let source = image.pixels();
    let span = |i: usize, to: usize, from: usize| {
        let start = i * from / to;
        start..((i + 1) * from).div_ceil(to).clamp(start + 1, from)
    };
    let mut rows = vec![0u8; w * h * 4];
    let mut lines: Vec<&mut [u8]> = rows.chunks_exact_mut(w * 4).collect();
    g1_core::parallel_for_each_mut(&mut lines, |y, line| {
        let ys = span(y, h, from_h);
        for (x, out) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (mut sum, mut count) = ([0u64; 4], 0);
            for sy in ys.clone() {
                let xs = span(x, w, from_w);
                let row = &source[(sy * from_w + xs.start) * 4..(sy * from_w + xs.end) * 4];
                for p in row.as_chunks::<4>().0 {
                    let alpha = u64::from(p[3]);
                    for c in 0..3 {
                        sum[c] += u64::from(p[c]) * alpha;
                    }
                    sum[3] += alpha;
                    count += 1;
                }
            }
            for c in 0..3 {
                out[c] = (sum[c] / sum[3].max(1)) as u8;
            }
            out[3] = (sum[3] / count) as u8;
        }
    });
    Image::from_rgba(w as u32, h as u32, rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_what_is_no_image() {
        for bytes in [
            &b""[..],
            b"hello",
            b"\x89PNG",
            b"\xff\xd8",
            b"GIF89a",
            b"BM",
            b"\xff\xd8\xff\xd9",
        ] {
            assert!(decode_image(bytes).is_err());
        }
    }

    #[test]
    fn decodes_a_drawing_at_its_own_size() {
        let file = b"<?xml version='1.0'?><svg width='3' height='2'><rect width='3' height='2' fill='#f00'/></svg>";
        let image = decode_image(file).expect("an svg");
        assert_eq!((image.width(), image.height()), (3, 2));
        assert_eq!(image.pixels()[..4], [255, 0, 0, 255]);
    }

    #[test]
    fn shrinks_by_averaging() {
        let pixels = [[0, 0, 0, 255], [200, 100, 50, 255]].concat().repeat(2);
        let small = shrink(&Image::from_rgba(2, 2, pixels), 1, 1);
        assert_eq!(small.pixels(), [100, 50, 25, 255]);
    }
}
