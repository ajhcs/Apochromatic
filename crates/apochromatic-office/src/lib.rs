//! PowerPoint slides as PDF pages, made one at a time.
//!
//! The viewer already draws, searches, prints and exports PDF pages, so a
//! slide becomes a page: opening a deck reads only its list of slides, and
//! each slide is laid out when it is first shown. See
//! docs/decisions/0002-presentations.md.

mod charset;
mod chart;
mod color;
mod document;
mod effects;
mod emf;
mod fills;
mod geometry;
mod image;
mod iwork;
mod package;
pub mod pdf;
mod slide;
mod smartart;
mod svg;
mod table;
mod text;
pub mod types;
mod wmf;

pub use document::{Count, DocLink, DocPage, Document, Goto, Heading};
pub use iwork::AppleDocument;
pub use slide::{Link, Presentation, Properties, Target};
pub use types::Rect;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Not a presentation this reads, and why.
    Invalid(String),
    /// Encrypted with a password.
    Encrypted,
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(reason) => formatter.write_str(reason),
            Self::Encrypted => formatter.write_str("the file is password protected"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;
