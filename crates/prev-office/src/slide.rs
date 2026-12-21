//! Reads a deck and draws its slides: backgrounds, shapes, pictures, groups
//! and what a placeholder takes from its layout and master.

use std::collections::HashMap;
use std::sync::Arc;

use prev_fonts::{Face, FontBook, Style};

use crate::Result;
use crate::color::Palette;
use crate::package::{Package, Relations};
use crate::pdf::{Canvas, Pdf};
use crate::types::Rect;

/// An open deck. Slides are laid out when asked for.
pub struct Presentation {}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub area: Rect,
    pub target: Target,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A slide's index.
    Slide(usize),
    Address(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Properties {
    pub title: String,
    pub author: String,
    pub subject: String,
    pub keywords: String,
    pub application: String,
    /// As the file has them: `2026-12-21T14:00:00Z`.
    pub created: String,
    pub modified: String,
}

/// A slide as a one page PDF, and its links.
pub struct Slide {
    pub pdf: Vec<u8>,
    pub links: Vec<Link>,
}

impl Presentation {
    /// Whether these are the first bytes and the archive of a presentation,
    /// rather than another Office file or any ZIP.
    pub fn recognizes(_bytes: &[u8]) -> bool {
        todo!()
    }

    pub fn open(_bytes: Vec<u8>, _fonts: Arc<FontBook>) -> Result<Self> {
        todo!()
    }

    pub fn slide_count(&self) -> usize {
        todo!()
    }

    /// Width and height of every slide, in points.
    pub fn size(&self) -> (f32, f32) {
        todo!()
    }

    /// The text of the slide's title, if it has one.
    pub fn slide_title(&self, _index: usize) -> Option<String> {
        todo!()
    }

    pub fn properties(&self) -> Properties {
        todo!()
    }

    pub fn slide(&self, _index: usize) -> Result<Slide> {
        todo!()
    }

    /// One compressed PDF with these slides, in this order.
    pub fn pdf(&self, _slides: &[usize]) -> Result<Vec<u8>> {
        todo!()
    }
}

/// What drawing part of a slide needs.
pub struct Render<'d> {
    pub package: &'d Package,
    pub fonts: &'d Fonts,
    pub palette: Arc<Palette>,
    pub pdf: &'d mut Pdf,
    pub canvas: &'d mut Canvas,
    /// The part being drawn (slide, layout, master or diagram), for its
    /// relationships.
    pub relations: Arc<Relations>,
    /// Counts from 1, for slide number fields.
    pub number: usize,
    pub links: &'d mut Vec<Link>,
    /// Slide part names to indexes, for links between slides.
    pub slides: &'d HashMap<String, usize>,
}

/// The fonts in the deck, then those on the computer.
pub struct Fonts {}

impl Fonts {
    pub fn face(&self, _family: &str, _style: Style) -> Arc<Face> {
        todo!()
    }

    /// A face that has `character`, starting with `like` itself.
    pub fn with_character(&self, _character: char, _like: &Arc<Face>) -> Arc<Face> {
        todo!()
    }
}
