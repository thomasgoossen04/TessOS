//! Pictures of the mouse pointer, from the Xcursor theme the desktop uses.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryBuffer;
use smithay::backend::renderer::gles::GlesTexture;
use smithay::input::pointer::CursorIcon;

use crate::render::Gfx;

/// One picture of a pointer, which can have several that follow each other.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Frame {
    pub(crate) size: (i32, i32),
    /// The pixel that points.
    pub(crate) hot: (i32, i32),
    delay: Duration,
    /// Premultiplied BGRA.
    pub(crate) pixels: Vec<u8>,
}

struct Loaded {
    frames: Vec<(Arrow, Frame)>,
}

#[derive(Default)]
pub(crate) struct Cursors {
    theme: String,
    size: i32,
    loaded: BTreeMap<(&'static str, i32), Option<Loaded>>,
}

/// A picture for the graphics card, and its pixels for the plane that monitors have for the pointer.
#[derive(Debug, Clone)]
pub(crate) struct Arrow {
    pub(crate) texture: GlesTexture,
    pub(crate) pixels: MemoryBuffer,
}

/// The picture to show, how long until the next one, and its place among them.
pub(crate) struct Shown {
    pub(crate) arrow: Arrow,
    pub(crate) size: (i32, i32),
    pub(crate) hot: (i32, i32),
    pub(crate) next: Option<Duration>,
    pub(crate) at: usize,
}

impl Cursors {
    pub(crate) fn set_theme(&mut self, theme: &str, size: i32) {
        let size = if size > 0 { size } else { 24 };
        if self.theme != theme || self.size != size {
            self.theme = theme.into();
            self.size = size;
            self.loaded.clear();
        }
    }

    /// The pictures themselves, for the X server.
    pub(crate) fn frame(&self, icon: CursorIcon, scale: f64) -> Option<Frame> {
        let size = (f64::from(self.size) * scale).round() as i32;
        let frames = find(&self.theme, icon)?;
        read(&frames, size)?.into_iter().next()
    }

    pub(crate) fn get(
        &mut self,
        gfx: &mut Gfx,
        icon: CursorIcon,
        scale: f64,
        now: Duration,
    ) -> Option<Shown> {
        let size = (f64::from(self.size.max(1)) * scale).round() as i32;
        let theme = &self.theme;
        let loaded = self
            .loaded
            .entry((icon.name(), size))
            .or_insert_with(|| {
                let frames = find(theme, icon).and_then(|file| read(&file, size));
                let frames = frames.unwrap_or_else(|| vec![arrow(size)]);
                let frames = frames.into_iter().filter_map(|mut frame| {
                    let pixels = std::mem::take(&mut frame.pixels);
                    let arrow = Arrow {
                        texture: gfx.image(&pixels, frame.size)?,
                        pixels: MemoryBuffer::from_slice(&pixels, Fourcc::Argb8888, frame.size),
                    };
                    Some((arrow, frame))
                });
                Some(Loaded {
                    frames: frames.collect(),
                })
            })
            .as_ref()?;
        let whole: Duration = loaded.frames.iter().map(|(_, f)| f.delay).sum();
        let mut left = if loaded.frames.len() < 2 || whole.is_zero() {
            Duration::ZERO
        } else {
            Duration::from_nanos((now.as_nanos() % whole.as_nanos()) as u64)
        };
        let mut at = 0;
        while let Some((_, frame)) = loaded.frames.get(at)
            && left >= frame.delay
            && at + 1 < loaded.frames.len()
        {
            left -= frame.delay;
            at += 1;
        }
        let (arrow, frame) = loaded.frames.get(at)?;
        let moves = loaded.frames.len() > 1 && !whole.is_zero();
        Some(Shown {
            arrow: arrow.clone(),
            size: frame.size,
            hot: frame.hot,
            next: moves.then(|| frame.delay.saturating_sub(left)),
            at,
        })
    }
}

fn folders() -> Vec<PathBuf> {
    if let Some(path) = std::env::var_os("XCURSOR_PATH") {
        return std::env::split_paths(&path).collect();
    }
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    vec![
        home.join(".local/share/icons"),
        home.join(".icons"),
        "/usr/share/icons".into(),
        "/usr/share/pixmaps".into(),
    ]
}

/// The file of a pointer in a theme or in one it takes the missing ones from.
fn find(theme: &str, icon: CursorIcon) -> Option<Vec<u8>> {
    let mut themes = vec![theme.to_owned(), "default".into(), "Adwaita".into()];
    let mut at = 0;
    while at < themes.len() && at < 16 {
        let theme = themes[at].clone();
        at += 1;
        if theme.is_empty() || theme.contains('/') {
            continue;
        }
        for folder in folders() {
            let folder = folder.join(&theme);
            let own = icon.name();
            let names = std::iter::once(&own).chain(icon.alt_names());
            for name in names {
                if let Ok(file) = std::fs::read(folder.join("cursors").join(name)) {
                    return Some(file);
                }
            }
            let index = std::fs::read_to_string(folder.join("index.theme")).unwrap_or_default();
            let inherits = index.lines().find_map(|line| line.strip_prefix("Inherits"));
            let parents = inherits.and_then(|rest| rest.trim_start().strip_prefix('='));
            for parent in parents.unwrap_or_default().split([',', ';']) {
                let parent = parent.trim();
                if !parent.is_empty() && !themes.iter().any(|known| known == parent) {
                    themes.insert(at, parent.into());
                }
            }
        }
    }
    None
}

/// The pictures of an Xcursor file whose size is nearest to `size`.
fn read(file: &[u8], size: i32) -> Option<Vec<Frame>> {
    const IMAGE: u32 = 0xfffd_0002;
    let word = |at: usize| -> Option<u32> {
        let bytes = file.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    if file.get(..4)? != b"Xcur" {
        return None;
    }
    let (header, count) = (word(4)? as usize, word(12)?.min(4096) as usize);
    let entries: Vec<(i32, usize)> = (0..count)
        .filter_map(|i| {
            let at = header + i * 12;
            (word(at)? == IMAGE).then_some(())?;
            Some((word(at + 4)? as i32, word(at + 8)? as usize))
        })
        .collect();
    let nearest = entries
        .iter()
        .map(|(s, _)| *s)
        .min_by_key(|s| (s - size).abs())?;
    let frames = entries
        .iter()
        .filter(|(s, _)| *s == nearest)
        .map(|(_, at)| {
            let of = |i: usize| word(at + i * 4);
            let (w, h) = (of(4)?, of(5)?);
            if w == 0 || h == 0 || w > 1024 || h > 1024 {
                return None;
            }
            let from = at + of(0)? as usize;
            let pixels = file.get(from..from.checked_add((w * h * 4) as usize)?)?;
            Some(Frame {
                size: (w as i32, h as i32),
                hot: (of(6)?.min(w) as i32, of(7)?.min(h) as i32),
                delay: Duration::from_millis(of(8)?.into()),
                pixels: pixels.into(),
            })
        });
    frames.collect::<Option<Vec<_>>>().filter(|f| !f.is_empty())
}

/// A plain arrow, for when there is no theme.
fn arrow(size: i32) -> Frame {
    let size = size.clamp(12, 256);
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let edge = size * 5 / 8;
            let inside = x <= y && x + y / 3 <= edge && y < size * 7 / 8;
            let border =
                inside && (x == 0 || x >= y - 1 || x + y / 3 >= edge - 1 || y > size * 7 / 8 - 3);
            let color = if border {
                [255; 4]
            } else if inside {
                [20, 20, 20, 255]
            } else {
                [0; 4]
            };
            pixels.extend_from_slice(&color);
        }
    }
    Frame {
        size: (size, size),
        hot: (0, 0),
        delay: Duration::ZERO,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(sizes: &[(u32, u32)]) -> Vec<u8> {
        let mut out: Vec<u8> = b"Xcur".to_vec();
        let words = |out: &mut Vec<u8>, words: &[u32]| {
            out.extend(words.iter().flat_map(|w| w.to_le_bytes()));
        };
        words(&mut out, &[16, 0x1_0000, sizes.len() as u32]);
        let mut at = 16 + sizes.len() as u32 * 12;
        for (size, _) in sizes {
            words(&mut out, &[0xfffd_0002, *size, at]);
            at += 36 + size * size * 4;
        }
        for (size, delay) in sizes {
            words(
                &mut out,
                &[36, 0xfffd_0002, *size, 1, *size, *size, 1, 2, *delay],
            );
            words(&mut out, &vec![0xff00_00ff; (size * size) as usize]);
        }
        out
    }

    #[test]
    fn the_nearest_size_is_read() {
        let bytes = file(&[(24, 0), (48, 30), (48, 40)]);
        let frames = read(&bytes, 40).expect("frames");
        assert_eq!(frames.len(), 2);
        assert_eq!((frames[0].size, frames[0].hot), ((48, 48), (1, 2)));
        assert_eq!(read(&bytes, 10).map(|f| f.len()), Some(1));
        assert!(read(&bytes[..bytes.len() - 1], 48).is_none());
        assert!(read(b"nothing", 24).is_none());
    }
}
