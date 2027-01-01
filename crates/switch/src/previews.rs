//! Pictures of the windows, taken with `grim` while the switcher shows.

use g1::ui::Image;
use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};

use crate::Wake;
use crate::windows::Window;

/// The most pixels a preview has, for the largest tile on a monitor at twice the scale.
const MOST: (u32, u32) = (560, 348);
const WORKERS: usize = 4;
/// How many seconds a window has, as one that isn't drawn may never answer.
const PATIENCE: &str = "1";

/// The pictures that are there, by the window's address.
#[derive(Default)]
pub(crate) struct Previews {
    ready: HashMap<String, Image>,
    from: Option<Receiver<(String, Image)>>,
}

impl Previews {
    /// Takes them on threads, the windows nearest to the selected one first.
    pub(crate) fn start(windows: &[Window], selected: usize, wake: &Wake) -> Previews {
        let mut wanted: Vec<(usize, String, String)> = windows
            .iter()
            .enumerate()
            .filter(|(_, w)| !w.toplevel.is_empty())
            .map(|(n, w)| (n.abs_diff(selected), w.address.clone(), w.toplevel.clone()))
            .collect();
        wanted.sort_by_key(|(far, ..)| *far);
        let workers = WORKERS.min(wanted.len());
        let (send, from) = channel();
        let (wanted, next) = (Arc::new(wanted), Arc::new(AtomicUsize::new(0)));
        for _ in 0..workers {
            let (send, wake) = (send.clone(), Arc::clone(wake));
            let (wanted, next) = (Arc::clone(&wanted), Arc::clone(&next));
            std::thread::spawn(move || {
                while let Some((_, address, id)) = wanted.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    let Some(picture) = take(id) else { continue };
                    if send.send((address.clone(), picture)).is_err() {
                        return;
                    }
                    wake.lock().wake();
                }
            });
        }
        Previews {
            ready: HashMap::new(),
            from: Some(from),
        }
    }

    pub(crate) fn poll(&mut self) {
        if let Some(from) = &self.from {
            self.ready.extend(from.try_iter());
        }
    }

    pub(crate) fn get(&self, window: &Window) -> Option<&Image> {
        self.ready.get(&window.address)
    }

    /// Made-up ones, for every window but each fourth.
    pub(crate) fn samples(windows: &[Window]) -> Previews {
        let some = windows.iter().enumerate().filter(|(n, _)| n % 4 != 3);
        Previews {
            ready: some
                .map(|(n, w)| (w.address.clone(), sample(n as u32)))
                .collect(),
            from: None,
        }
    }
}

/// A window with a title bar and lines of text, wide or high.
fn sample(n: u32) -> Image {
    let (width, height) = [(480, 300), (300, 348), (560, 240)][n as usize % 3];
    let hue = (n * 47 % 160) as u8;
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let line = y > 50 && y % 22 < 8 && x > 24 && x < width - 24 - (y * 7 % 90);
            pixels.extend_from_slice(&match (y < 28, line) {
                (true, _) => [60 + hue / 2, 70, 200 - hue, 255],
                (_, true) => [150, 155, 170, 255],
                _ => [28, 30, 40, 255],
            });
        }
    }
    Image::from_rgba(width, height, pixels)
}

fn take(toplevel: &str) -> Option<Image> {
    let out = Command::new("timeout")
        .args([PATIENCE, "grim", "-t", "ppm", "-T", toplevel, "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    let (width, height, pixels) = read_ppm(&out.stdout)?;
    Some(shrink(width, height, pixels))
}

/// The size and pixels of a binary PPM with 8 bits per color.
fn read_ppm(bytes: &[u8]) -> Option<(u32, u32, &[u8])> {
    let mut rest = bytes.strip_prefix(b"P6")?;
    let mut numbers = [0u32; 3];
    for number in &mut numbers {
        rest = rest.trim_ascii_start();
        let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        *number = std::str::from_utf8(&rest[..digits]).ok()?.parse().ok()?;
        rest = &rest[digits..];
    }
    let [width, height, most] = numbers;
    // One space or line end stands before the pixels.
    let pixels = rest.get(1..)?;
    let size = (width as usize).checked_mul(height as usize)?;
    let fits = most == 255 && size > 0 && pixels.len() >= size.checked_mul(3)?;
    fits.then_some((width, height, pixels))
}

/// The picture at no more than [`MOST`], each pixel the average of those it stands for.
fn shrink(width: u32, height: u32, rgb: &[u8]) -> Image {
    let by = (MOST.0 as f32 / width as f32)
        .min(MOST.1 as f32 / height as f32)
        .min(1.0);
    let small = |size: u32| ((size as f32 * by).round() as u32).max(1);
    let (to_width, to_height) = (small(width), small(height));
    // Where the pixels of a row or column start and end in the large picture.
    let spans = |from: u32, to: u32| -> Vec<(usize, usize)> {
        let at = |n: u32| (u64::from(n) * u64::from(from) / u64::from(to)) as usize;
        (0..to).map(|n| (at(n), at(n + 1))).collect()
    };
    let columns = spans(width, to_width);
    let mut pixels = Vec::with_capacity(to_width as usize * to_height as usize * 4);
    let mut sums = vec![[0u32; 3]; columns.len()];
    for (top, bottom) in spans(height, to_height) {
        sums.fill([0; 3]);
        for y in top..bottom {
            let start = y * width as usize * 3;
            let line = rgb[start..start + width as usize * 3].as_chunks::<3>().0;
            for (sum, (left, right)) in sums.iter_mut().zip(&columns) {
                for pixel in &line[*left..*right] {
                    for (sum, color) in sum.iter_mut().zip(pixel) {
                        *sum += u32::from(*color);
                    }
                }
            }
        }
        for (sum, (left, right)) in sums.iter().zip(&columns) {
            let count = ((right - left) * (bottom - top)) as u32;
            pixels.extend(sum.map(|sum| (sum / count) as u8));
            pixels.push(255);
        }
    }
    Image::from_rgba(to_width, to_height, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_read_and_scaled_to_the_average() {
        // The left half black, the right half white.
        let (width, height) = (MOST.0 * 2, 100);
        let mut file = format!("P6\n{width} {height}\n255\n").into_bytes();
        for _ in 0..height {
            for x in 0..width {
                file.extend([if x < width / 2 { 0 } else { 255 }; 3]);
            }
        }
        let (w, h, pixels) = read_ppm(&file).expect("a picture");
        assert_eq!((w, h), (width, height));
        let small = shrink(w, h, pixels);
        assert_eq!((small.width(), small.height()), (MOST.0, 50));
        assert_eq!(small.pixels()[..4], [0, 0, 0, 255]);
        assert!(small.pixels().ends_with(&[255; 4]));
        // A small one stays as it is.
        let dots = [10, 20, 30, 50, 60, 70];
        let small = shrink(2, 1, &dots);
        assert_eq!(small.pixels(), [10, 20, 30, 255, 50, 60, 70, 255]);
        let average = shrink(1, MOST.1 * 2, &[4, 8, 12].repeat(MOST.1 as usize * 2));
        assert_eq!(average.pixels()[..4], [4, 8, 12, 255]);
        assert!(read_ppm(b"P6\n2 2\n255\nabc").is_none() && read_ppm(b"").is_none());
    }
}
