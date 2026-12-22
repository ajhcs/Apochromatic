//! What a laid-out page is made of: positioned marks, kept apart from the PDF
//! so a page can be laid out without being drawn.

use std::sync::Arc;

use prev_fonts::{Face, Glyph};

use super::drawing::Drawing;
use super::model::Link;
use crate::types::{Affine, Color, Rect};

#[derive(Debug, Clone)]
pub enum Mark {
    Glyphs {
        face: Arc<Face>,
        size: f32,
        x: f32,
        y: f32,
        glyphs: Vec<Glyph>,
        text: String,
        color: Color,
    },
    Rect {
        rect: Rect,
        color: Color,
    },
    /// A straight line; `dash` is 0 for solid, 1 for dashes, 2 for dots.
    Line {
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
        color: Color,
        dash: u8,
    },
    /// A drawing, and the text in its shapes once the page has laid it out.
    Drawing {
        drawing: Arc<Drawing>,
        rect: Rect,
        text: Vec<Item>,
    },
    /// Marks laid out in a box of their own, and the way from it to the page.
    Placed {
        items: Vec<Item>,
        to: Affine,
        /// From where to where down the box its marks show, when not all do.
        cut: Option<(f32, f32)>,
    },
    Link {
        rect: Rect,
        target: Link,
    },
}

/// A mark with the vertical extent it belongs to, which decides which page a
/// part of a split row or box goes on.
#[derive(Debug, Clone)]
pub struct Item {
    pub top: f32,
    pub bottom: f32,
    pub mark: Mark,
}

impl Item {
    pub fn shift(&mut self, dx: f32, dy: f32) {
        self.top += dy;
        self.bottom += dy;
        match &mut self.mark {
            Mark::Glyphs { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            Mark::Rect { rect, .. } | Mark::Link { rect, .. } => {
                rect.x += dx;
                rect.y += dy;
            }
            Mark::Drawing { rect, text, .. } => {
                rect.x += dx;
                rect.y += dy;
                shift_all(text, dx, dy);
            }
            Mark::Placed { to, .. } => *to = to.then(Affine::translate(dx, dy)),
            Mark::Line { from, to, .. } => {
                from.0 += dx;
                from.1 += dy;
                to.0 += dx;
                to.1 += dy;
            }
        }
    }
}

/// Moves every item of `items`.
pub fn shift_all(items: &mut [Item], dx: f32, dy: f32) {
    for item in items {
        item.shift(dx, dy);
    }
}
