//! Writes the PDF a slide becomes. Fonts and pictures used on several pages
//! are written once.

use std::sync::Arc;

use prev_fonts::{Face, Glyph};

use crate::types::{Affine, Color, Paint, Path, Rect, Stroke};

/// A PDF being made.
#[derive(Default)]
pub struct Pdf {}

/// A picture in the PDF, `width` by `height` pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    #[allow(dead_code)]
    pub(crate) object: u32,
}

/// A page being drawn. Coordinates are points from its top left.
pub struct Canvas {}

impl Pdf {
    /// Adds a picture file, or finds the one added before under `key` (its
    /// part name). `None` when it cannot be decoded. JPEG and plain PNG data
    /// go in as they are, undecoded.
    pub fn picture(&mut self, _key: &str, _bytes: &[u8]) -> Option<Picture> {
        todo!()
    }

    pub fn page(&mut self, _width: f32, _height: f32) -> Canvas {
        todo!()
    }

    /// Puts a drawn page at the end, with links to web addresses.
    pub fn finish_page(&mut self, _canvas: Canvas, _links: &[(Rect, String)]) {
        todo!()
    }

    /// The file. `compress` deflates it, for one that is kept.
    pub fn finish(self, _compress: bool) -> Vec<u8> {
        todo!()
    }
}

impl Canvas {
    pub fn save(&mut self) {
        todo!()
    }

    pub fn restore(&mut self) {
        todo!()
    }

    /// Everything drawn until `restore` goes through `transform` first.
    pub fn transform(&mut self, _transform: Affine) {
        todo!()
    }

    /// Limits drawing until `restore` to the inside of `path`.
    pub fn clip(&mut self, _path: &Path) {
        todo!()
    }

    pub fn fill(&mut self, _path: &Path, _paint: &Paint, _even_odd: bool) {
        todo!()
    }

    pub fn stroke(&mut self, _path: &Path, _stroke: &Stroke) {
        todo!()
    }

    pub fn picture(&mut self, _picture: Picture, _into: Rect, _alpha: f32) {
        todo!()
    }

    /// Draws glyphs `size` points tall, the first with its origin at `x`,
    /// `y` on the baseline. `text` is what was shaped, so it can be found and
    /// copied.
    #[allow(clippy::too_many_arguments)]
    pub fn glyphs(
        &mut self,
        _face: &Arc<Face>,
        _size: f32,
        _x: f32,
        _y: f32,
        _glyphs: &[Glyph],
        _text: &str,
        _color: Color,
    ) {
        todo!()
    }
}
