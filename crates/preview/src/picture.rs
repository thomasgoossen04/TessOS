//! Pictures in every format ImageMagick, FFmpeg and Poppler read, as pixels.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use g1::ui::Image;

use crate::tools::{Input, file_url, run};

/// The most pixels a picture is shown with along a side.
const LARGEST: usize = 8192;
/// The most bytes of all frames of a moving picture.
const ROOM: usize = 384 << 20;
const FRAMES: usize = 300;

/// One picture of a moving one, and how long it shows.
#[derive(Clone, Debug)]
pub struct Frame {
    pub image: Image,
    pub lasts: Duration,
}

/// Reads one picture of the binary netpbm kinds `P6` and `P7`, and gives what follows it.
fn netpbm(bytes: &[u8]) -> Option<(Image, &[u8])> {
    let is_pam = bytes.starts_with(b"P7");
    if !is_pam && !bytes.starts_with(b"P6") {
        return None;
    }
    let (mut width, mut height, mut depth, mut most) = (0, 0, 3, 255);
    let mut at = 2;
    if is_pam {
        loop {
            let end = at + bytes.get(at..)?.iter().position(|b| *b == b'\n')?;
            let line = std::str::from_utf8(&bytes[at..end]).ok()?;
            at = end + 1;
            let (key, value) = line.split_once(' ').unwrap_or((line, ""));
            let number = value.trim().parse::<usize>();
            match key {
                "WIDTH" => width = number.ok()?,
                "HEIGHT" => height = number.ok()?,
                "DEPTH" => depth = number.ok()?,
                "MAXVAL" => most = number.ok()?,
                "ENDHDR" => break,
                _ => {}
            }
        }
    } else {
        for value in [&mut width, &mut height, &mut most] {
            while bytes.get(at)?.is_ascii_whitespace() {
                at += 1;
            }
            let digits = bytes[at..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            *value = std::str::from_utf8(&bytes[at..at + digits])
                .ok()?
                .parse()
                .ok()?;
            at += digits;
        }
        at += 1;
    }
    if most != 255 || !(1..=4).contains(&depth) || width == 0 || height == 0 {
        return None;
    }
    let size = width.checked_mul(height)?.checked_mul(depth)?;
    let data = bytes.get(at..at.checked_add(size)?)?;
    let pixels: Vec<u8> = match depth {
        4 => data.to_vec(),
        _ => data
            .chunks_exact(depth)
            .flat_map(|p| match *p {
                [v] => [v, v, v, 255],
                [v, a] => [v, v, v, a],
                [r, g, b, ..] => [r, g, b, 255],
                [] => [0; 4],
            })
            .collect(),
    };
    let image = Image::from_rgba(width as u32, height as u32, pixels);
    Some((image, &bytes[at + size..]))
}

fn magick() -> Command {
    let mut command = Command::new("magick");
    command
        .args(["-limit", "memory", "1GiB", "-limit", "thread", "4"])
        .args(["-background", "none"]);
    command
}

/// What it is saved as, for [`netpbm`].
fn as_pam(command: &mut Command) -> &mut Command {
    command
        .args(["-colorspace", "sRGB", "-alpha", "set"])
        .args(["-type", "TrueColorAlpha", "-depth", "8", "pam:-"])
}

/// The picture at its own size, or smaller when it is larger than `side`. Naming its `format` keeps
/// a file that claims to be a picture from being run as one of ImageMagick's scripts.
fn still(format: &str, input: Input, side: usize) -> Option<Image> {
    let mut command = magick();
    if ["svg", "svgz"].contains(&format) {
        // So that a small drawing is drawn large.
        command.args(["-density", "384"]);
    }
    command.arg(format!("{format}:-[0]"));
    command.args(["-auto-orient", "-resize"]);
    command.arg(format!("{side}x{side}>"));
    let bytes = run(as_pam(&mut command), input, side * side * 4 + 4096)?;
    Some(netpbm(&bytes)?.0)
}

/// How long each frame of a moving picture lasts, in hundredths of a second.
fn times(path: &Path, format: &str) -> Option<Vec<u64>> {
    let mut command = magick();
    command
        .arg(format!("{format}:-[0-{}]", FRAMES - 1))
        .args(["-format", "%T\n", "info:"]);
    let text = run(&mut command, Input::File(path), 1 << 16)?;
    let text = String::from_utf8(text).ok()?;
    Some(
        text.lines()
            .map(|t| t.trim().parse().unwrap_or(10))
            .collect(),
    )
}

/// Every frame of a picture that moves, or the one of a picture that doesn't.
pub(crate) fn frames(path: &Path, format: &str) -> Option<Vec<Frame>> {
    if ["gif", "webp"].contains(&format) {
        let times = times(path, format).unwrap_or_default();
        if times.len() > 1 {
            let mut command = magick();
            command
                .arg(format!("{format}:-[0-{}]", times.len() - 1))
                .arg("-coalesce");
            let bytes = run(as_pam(&mut command), Input::File(path), ROOM);
            let mut frames = Vec::new();
            let mut rest = bytes.as_deref().unwrap_or_default();
            while let Some((image, next)) = netpbm(rest) {
                // Browsers show very short ones for a tenth of a second.
                let time = match times.get(frames.len()) {
                    Some(time @ 2..) => *time,
                    _ => 10,
                };
                let lasts = Duration::from_millis(time * 10);
                frames.push(Frame { image, lasts });
                rest = next;
            }
            if !frames.is_empty() {
                return Some(frames);
            }
        }
    }
    let image = still(format, Input::File(path), LARGEST)?;
    let lasts = Duration::MAX;
    Some(vec![Frame { image, lasts }])
}

/// A picture that was read already, such as one from an archive.
pub(crate) fn from_bytes(bytes: Vec<u8>, format: &str) -> Option<Image> {
    still(format, Input::Bytes(bytes), LARGEST)
}

/// The first frame of a picture, no larger than `side`.
pub(crate) fn small(path: &Path, format: &str, side: usize) -> Option<Image> {
    still(format, Input::File(path), side)
}

/// How many pages a PDF has.
pub(crate) fn pdf_pages(path: &Path) -> Option<usize> {
    let mut command = Command::new("pdfinfo");
    let about = run(command.arg("-"), Input::File(path), 1 << 20)?;
    let about = String::from_utf8_lossy(&about);
    let count = about.lines().find_map(|l| l.strip_prefix("Pages:"))?;
    count.trim().parse().ok()
}

/// A page of a PDF, counted from 0, with `side` pixels along its longer side.
pub(crate) fn pdf_page(path: &Path, page: usize, side: usize) -> Option<Image> {
    let page = (page + 1).to_string();
    let mut command = Command::new("pdftoppm");
    command
        .args(["-singlefile", "-f", &page, "-l", &page, "-scale-to"])
        .args([&side.to_string(), "-"]);
    let bytes = run(&mut command, Input::File(path), side * side * 3 + 4096)?;
    Some(netpbm(&bytes)?.0)
}

/// A frame of a video, no larger than `side`.
pub(crate) fn video_frame(path: &Path, side: usize) -> Option<Image> {
    let frame = |at: &str| {
        let filter = format!(
            "thumbnail=20,scale='min({side},iw)':'min({side},ih)':force_original_aspect_ratio=decrease"
        );
        ffmpeg(path, &["-ss", at], &["-an", "-sn", "-vf", &filter], side)
    };
    // The first seconds are often black; a short video has nothing after them.
    frame("5").or_else(|| frame("0"))
}

/// The picture of an album in a sound file, as a PNG file no larger than `side`.
pub(crate) fn cover(path: &Path, side: usize) -> Option<Vec<u8>> {
    let filter =
        format!("scale='min({side},iw)':'min({side},ih)':force_original_aspect_ratio=decrease");
    let after = ["-map", "0:v:0", "-vf", &filter];
    encoded(path, &[], &after, "png", side * side * 5)
}

/// How loud a sound file is from its start to its end, as a PNG file.
pub(crate) fn wave(path: &Path, width: usize, height: usize) -> Option<Vec<u8>> {
    let filter = format!(
        "aformat=channel_layouts=mono,showwavespic=s={width}x{height}:colors=0x6d8bf5:scale=sqrt"
    );
    let after = ["-filter_complex", &filter];
    encoded(path, &[], &after, "png", width * height * 5)
}

fn ffmpeg(path: &Path, before: &[&str], after: &[&str], side: usize) -> Option<Image> {
    let bytes = encoded(path, before, after, "pam", side * side * 4 + 4096)?;
    Some(netpbm(&bytes)?.0)
}

fn encoded(
    path: &Path,
    before: &[&str],
    after: &[&str],
    codec: &str,
    limit: usize,
) -> Option<Vec<u8>> {
    let mut command = Command::new("ffmpeg");
    command
        .args(["-v", "error", "-nostdin", "-threads", "2"])
        .args(before)
        .arg("-i")
        .arg(file_url(path))
        .args(after)
        .args(["-frames:v", "1", "-f", "image2pipe", "-c:v", codec])
        .args(["-pix_fmt", "rgba", "-"]);
    run(&mut command, Input::Nothing, limit)
}

/// What FFmpeg says about a file: its `duration`, `width`, `height` and tags such as `title`.
pub(crate) fn about(path: &Path) -> Vec<(String, String)> {
    let mut command = Command::new("ffprobe");
    command
        .args(["-v", "error", "-show_entries"])
        .arg("format=duration:format_tags:stream=width,height:stream_tags=title,artist,album")
        .args(["-of", "default=nw=1"])
        .arg(file_url(path));
    let text = run(&mut command, Input::Nothing, 1 << 20).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let pairs = text.lines().filter_map(|line| line.split_once('='));
    let known = pairs.filter(|(_, value)| !["", "N/A"].contains(value));
    known
        .map(|(key, value)| {
            let key = key.trim_start_matches("TAG:").to_ascii_lowercase();
            (key, value.to_owned())
        })
        .collect()
}

/// Letters in a font, `size` pixels high, black on white.
pub(crate) fn letters(path: &Path, text: &str, size: u32) -> Option<Image> {
    let path = std::path::absolute(path).ok()?;
    let mut command = Command::new("magick");
    command
        .args(["-background", "white", "-fill", "black", "-font"])
        .arg(path)
        .args(["-pointsize", &size.to_string()])
        .arg(format!("label:{text}"))
        .args(["-bordercolor", "white", "-border", &(size / 2).to_string()]);
    let bytes = run(as_pam(&mut command), Input::Nothing, 128 << 20)?;
    Some(netpbm(&bytes)?.0)
}

/// `image` in the middle of a transparent square of `side` pixels, as large as fits.
pub fn fit(image: &Image, side: usize) -> Vec<u8> {
    let (from_width, from_height) = (image.width() as usize, image.height() as usize);
    let scale = side as f32 / from_width.max(from_height) as f32;
    let size = |v: usize| ((v as f32 * scale).round() as usize).clamp(1, side);
    let (width, height) = (size(from_width), size(from_height));
    let (left, top) = ((side - width) / 2, (side - height) / 2);
    let mut out = vec![0; side * side * 4];
    let pixels = image.pixels();
    // The source pixels behind each one, at least one of them.
    let span = |at: usize, of: usize, from: usize| {
        let start = at * from / of;
        start..((at + 1) * from).div_ceil(of).max(start + 1).min(from)
    };
    for y in 0..height {
        for x in 0..width {
            let (mut sum, mut alpha, mut count) = ([0u64; 3], 0u64, 0u64);
            for row in span(y, height, from_height) {
                for column in span(x, width, from_width) {
                    let at = (row * from_width + column) * 4;
                    let a = u64::from(pixels[at + 3]);
                    for (sum, v) in sum.iter_mut().zip(&pixels[at..at + 3]) {
                        *sum += u64::from(*v) * a;
                    }
                    alpha += a;
                    count += 1;
                }
            }
            let to = ((top + y) * side + left + x) * 4;
            for (out, sum) in out[to..].iter_mut().zip(sum) {
                *out = (sum / alpha.max(1)) as u8;
            }
            out[to + 3] = (alpha / count.max(1)) as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn netpbm_files_follow_each_other() {
        let mut bytes = b"P6\n2 1\n255\nabcdef".to_vec();
        bytes.extend(
            b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\nwxyz",
        );
        let (first, rest) = netpbm(&bytes).expect("a picture");
        assert_eq!(first.pixels(), b"abc\xffdef\xff");
        let (second, rest) = netpbm(rest).expect("another");
        assert_eq!((second.pixels(), rest), (&b"wxyz"[..], &b""[..]));
        assert!(netpbm(b"P6\n9 9\n255\nabc").is_none());
        assert!(netpbm(b"P6 99999999999 99999999999 255 ").is_none());
    }

    #[test]
    fn a_picture_fits_a_square() {
        let red = Image::from_rgba(4, 2, [255, 0, 0, 255].repeat(8));
        let out = fit(&red, 2);
        assert_eq!(out[..4], [255, 0, 0, 255]);
        assert_eq!(out[8..], [0; 8]);
        let out = fit(&red, 8);
        assert_eq!(out[8 * 4 * 4..][..4], [255, 0, 0, 255]);
        assert_eq!(out[3], 0);
    }
}
