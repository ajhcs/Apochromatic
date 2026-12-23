//! Page text as the engine finds it, line by line. Reading order, and
//! everything to do with selecting text, is in `reading`.

use crate::geometry::{Point, Quad, Rect};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextLayout {
    pub lines: Vec<TextLine>,
    /// Thin straight lines on the page, such as the bars of fractions.
    pub rules: Vec<Rect>,
    /// The letters are invisible, over a scan whose words a program read:
    /// their sizes and heights are only roughly those on the page.
    pub scanned: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    pub bounds: Rect,
    pub chars: Vec<TextChar>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextChar {
    pub character: char,
    pub quad: Quad,
    /// Where the character stands on its baseline.
    pub origin: Point,
    /// The font size, in points.
    pub size: f32,
    /// A bracket, root or sum drawn larger than its line, whose `quad` is
    /// the box of its ink rather than one made from the font size.
    pub tall: bool,
}
