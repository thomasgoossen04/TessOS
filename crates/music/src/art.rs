//! Covers and pictures. Players give the address of a file or of a page's picture, which `curl`
//! fetches and ImageMagick decodes. Only the common picture formats are let through to it.

use g1::ui::Image;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

const MOST: u64 = 12 * 1024 * 1024;

/// The ImageMagick decoder for a file that starts with `head`.
fn format(head: &[u8]) -> Option<&'static str> {
    match head {
        [0xff, 0xd8, 0xff, ..] => Some("jpeg"),
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("webp"),
        [b'G', b'I', b'F', b'8', ..] => Some("gif"),
        _ => None,
    }
}

fn fetch(address: &str) -> Option<Vec<u8>> {
    if let Some(path) = address.strip_prefix("file://") {
        let path = crate::players::percent_decode(path)?;
        let path = Path::new(&path);
        // A pipe or device would never end.
        if !path.metadata().ok()?.is_file() {
            return None;
        }
        let mut data = Vec::new();
        std::fs::File::open(path)
            .ok()?
            .take(MOST)
            .read_to_end(&mut data)
            .ok()?;
        return Some(data);
    }
    if !address.starts_with("https://") && !address.starts_with("http://") {
        return None;
    }
    let output = Command::new("curl")
        .args(["-fsSL", "--proto", "=http,https", "--max-time", "10"])
        .args(["--max-filesize", &MOST.to_string(), "--url", address])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}

/// The size and pixels of a binary PPM file.
fn parse_ppm(data: &[u8]) -> Option<(u32, u32, &[u8])> {
    let mut rest = data.strip_prefix(b"P6")?;
    let mut numbers = [0u32; 3];
    for number in &mut numbers {
        let start = rest.iter().position(|b| !b.is_ascii_whitespace())?;
        let end = start + rest[start..].iter().position(u8::is_ascii_whitespace)?;
        *number = std::str::from_utf8(&rest[start..end]).ok()?.parse().ok()?;
        rest = &rest[end..];
    }
    let [width, height, 255] = numbers else {
        return None;
    };
    let pixels = rest.get(1..)?;
    let len = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(3)?;
    (len > 0)
        .then(|| pixels.get(..len))
        .flatten()
        .map(|pixels| (width, height, pixels))
}

fn decode(data: Vec<u8>, size: u32) -> Option<Image> {
    let input = format!("{}:-[0]", format(&data)?);
    let mut child = Command::new("magick")
        .args(["-limit", "memory", "256MiB", "-limit", "time", "10"])
        .args([&input, "-auto-orient", "-background", "black", "-flatten"])
        .args([
            "-resize",
            &format!("{size}x{size}>"),
            "-depth",
            "8",
            "ppm:-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let writer = std::thread::spawn(move || drop(stdin.write_all(&data)));
    let output = child.wait_with_output().ok()?;
    drop(writer.join());
    let (width, height, rgb) = parse_ppm(&output.stdout)?;
    let rgba = rgb
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|[r, g, b]| [*r, *g, *b, 255])
        .collect();
    Some(Image::from_rgba(width, height, rgba))
}

/// The picture at `address`, at most `size` pixels wide and high. It blocks.
pub fn load(address: &str, size: u32) -> Option<Image> {
    decode(fetch(address)?, size)
}

/// Whether a picture is that of a video, which is much wider than a cover.
pub fn is_wide(image: &Image) -> bool {
    image.width() * 10 > image.height() * 13
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_reach_the_decoder() {
        assert_eq!(format(&[0xff, 0xd8, 0xff, 0xe0]), Some("jpeg"));
        assert_eq!(format(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
        assert_eq!(format(b"<svg xmlns"), None);
        assert_eq!(format(b"%!PS"), None);
        assert!(fetch("ftp://example.com/a.png").is_none());
        assert!(fetch("file:///dev/zero").is_none());
    }

    #[test]
    fn pixels_follow_the_header() {
        let data = b"P6\n2 1\n255\n\x01\x02\x03\x04\x05\x06";
        assert_eq!(parse_ppm(data), Some((2, 1, &[1, 2, 3, 4, 5, 6][..])));
        assert_eq!(parse_ppm(&data[..14]), None);
        assert_eq!(parse_ppm(b"P6\n2 1\n65535\n"), None);
    }

    #[test]
    fn a_video_is_wider_than_a_cover() {
        let image = |w: u32, h: u32| Image::from_rgba(w, h, vec![0; (w * h * 4) as usize]);
        assert!(is_wide(&image(16, 9)));
        assert!(!is_wide(&image(10, 10)));
    }
}
