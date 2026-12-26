//! What `tess-preview` shows and how: which files it knows, reading them, drawing 3D models, and the
//! small pictures the file browser has of them. See `docs/preview/index.md`.

pub mod content;
pub mod kind;
pub mod model;
mod office;
mod pages;
pub mod picture;
pub mod thumb;
mod tools;
mod xml;

pub use pages::{decoded, in_order, linked};

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    /// A folder that is gone when this is.
    pub(crate) struct Scratch(pub PathBuf);

    impl Scratch {
        pub(crate) fn new(name: &str) -> Scratch {
            let name = format!("tess-preview-{name}-{}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&dir).expect("scratch");
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            drop(std::fs::remove_dir_all(&self.0));
        }
    }
}
