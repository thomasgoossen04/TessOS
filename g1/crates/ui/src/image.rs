//! `Image`: pixels shown by `image()` elements. Cheap to clone; renderers upload each image once
//! and recognize it by its id.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone)]
pub struct Image(Arc<ImageData>);

struct ImageData {
    id: u64,
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Image {
    /// An image from straight-alpha RGBA8 pixels, row by row from the top left.
    ///
    /// # Panics
    /// When `pixels` doesn't hold `width * height * 4` bytes.
    pub fn from_rgba(width: u32, height: u32, pixels: Vec<u8>) -> Image {
        assert_eq!(
            pixels.len(),
            width as usize * height as usize * 4,
            "an RGBA8 image of {width}x{height} holds {} bytes",
            width as usize * height as usize * 4
        );
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Image(Arc::new(ImageData {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            width,
            height,
            pixels,
        }))
    }

    pub fn width(&self) -> u32 {
        self.0.width
    }

    pub fn height(&self) -> u32 {
        self.0.height
    }

    pub fn pixels(&self) -> &[u8] {
        &self.0.pixels
    }

    /// Unique per `from_rgba` call, shared by clones.
    pub fn id(&self) -> u64 {
        self.0.id
    }
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Image({}, {}x{})",
            self.0.id, self.0.width, self.0.height
        )
    }
}

impl PartialEq for Image {
    fn eq(&self, other: &Image) -> bool {
        self.0.id == other.0.id
    }
}
