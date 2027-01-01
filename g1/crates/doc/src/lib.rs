//! Documents in a `g1-ui` view. [`Document`] reads a file, HTML with its CSS, and
//! [`DocumentView`] shows it: laid out for the space it has, scrolling, with links to follow and
//! text to select. Scripts never run, and nothing is loaded unless the program hands it over.
//! See docs/doc/index.md.

mod css;
mod document;
mod fonts;
mod html;
mod image;
mod layout;
mod markdown;
mod paint;
mod style;
mod svg;
mod sys;
mod view;

pub use document::{Document, Resource, ResourceKind};
pub use image::{decode_image, encode_jpeg};
pub use markdown::markdown;
pub use view::{DocumentView, Look};

g1_core::error! {
    /// What can go wrong with a document.
    pub enum Error {
        /// The file can't be read.
        Io { source: std::io::Error } => "can't read the document: {source}",
        Image { reason: String } => "can't read the image: {reason}",
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/doc/index.md")]
struct Docs;
