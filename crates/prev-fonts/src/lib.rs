//! The fonts on this computer, found by name without opening them all.
//!
//! Reading every installed font takes seconds, so the names are kept in an
//! index file and read again only when a font folder changes. Font files are
//! memory mapped, so a face costs the pages its glyphs are on.

use std::path::Path;
use std::sync::Arc;

/// Every installed font by family name. Shared between threads.
pub struct FontBook {}

/// How a face was asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
}

/// One face, ready to measure, shape and embed.
pub struct Face {
    /// Different for every face loaded in this process.
    pub id: u64,
    /// The family it was found under, such as "Segoe UI".
    pub family: String,
    /// Line metrics as shares of the font size. `descent` is positive.
    pub ascent: f32,
    pub descent: f32,
    pub line_gap: f32,
    pub units_per_em: u16,
    /// Bold or italic was asked for and the face has none: draw it heavier,
    /// or slanted.
    pub fake_bold: bool,
    pub fake_italic: bool,
    /// Characters sit at U+F000 and up, as in Wingdings.
    pub symbol: bool,
}

/// A shaped glyph. Lengths are shares of the font size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    pub id: u16,
    /// Byte offset in the shaped text of the first character it draws.
    pub cluster: u32,
    pub advance: f32,
    pub x: f32,
    pub y: f32,
}

impl FontBook {
    /// The system's fonts. Returns at once; the index is read, or built, by
    /// the first lookup. `cache` is the index file, `None` to not keep one.
    pub fn system(_cache: Option<&Path>) -> Arc<Self> {
        todo!()
    }

    /// Exactly this family, by any of its names in any case; `None` when it
    /// is not installed.
    pub fn find(&self, _family: &str, _style: Style) -> Option<Arc<Face>> {
        todo!()
    }

    /// This family, or the closest there is: a font with the same metrics,
    /// one of the same kind, then any at all.
    pub fn closest(&self, _family: &str, _style: Style) -> Arc<Face> {
        todo!()
    }

    /// A face that has `character`, in the style of `like`.
    pub fn with_character(&self, _character: char, _like: &Face) -> Option<Arc<Face>> {
        todo!()
    }
}

impl Face {
    /// A font that came inside a document.
    pub fn from_bytes(_family: &str, _bytes: Vec<u8>, _style: Style) -> Option<Arc<Face>> {
        todo!()
    }

    pub fn has(&self, _character: char) -> bool {
        todo!()
    }

    /// `text` as glyphs in visual order, with kerning and ligatures.
    pub fn shape(&self, _text: &str, _right_to_left: bool) -> Vec<Glyph> {
        todo!()
    }

    /// A font file with only `glyphs` (and what they are made of) drawn,
    /// keeping every glyph's number, for a PDF. Faces from collections come
    /// out as a file of their own.
    pub fn subset(&self, _glyphs: &[u16]) -> Subset {
        todo!()
    }
}

/// How a subset goes into a PDF.
pub enum Subset {
    /// TrueType outlines, for /FontFile2.
    TrueType(Vec<u8>),
    /// A bare CFF table, for /FontFile3 with /CIDFontType0C.
    Cff(Vec<u8>),
}
