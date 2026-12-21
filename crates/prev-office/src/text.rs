//! Lays out the text of a shape or a table cell: styles inherited from the
//! layout and master, bullets, wrapping, alignment and both directions.

use crate::package::Node;
use crate::slide::Render;
use crate::types::{Color, Rect};

/// Text to lay out, with where its styles come from.
pub struct Body<'a> {
    /// The `p:txBody` or `a:txBody`.
    pub node: Node<'a>,
    /// `a:bodyPr` elements it inherits, most general first, without its own.
    pub properties: Vec<Node<'a>>,
    /// Elements holding `a:lvl1pPr` to `a:lvl9pPr`, most general first,
    /// without the body's own `a:lstStyle`.
    pub lists: Vec<Node<'a>>,
    /// From the shape's or table's style, under everything in `lists` that
    /// the shape states itself.
    pub color: Option<Color>,
    pub typeface: Option<String>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    /// The size where nothing states one, in points.
    pub size: f32,
    /// Left, top, right and bottom space inside the area, in points, where
    /// the owner states it (a table cell); otherwise `a:bodyPr` decides.
    pub insets: Option<[f32; 4]>,
    /// Where the lines sit in the area, where the owner states it.
    pub anchor: Option<Anchor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    Top,
    Middle,
    Bottom,
}

/// Draws `body` in `area`, the shape's text rectangle, before insets.
pub fn draw(_render: &mut Render<'_>, _body: &Body<'_>, _area: Rect) {
    todo!()
}

/// How tall `body` is at `width`, with its insets, for a table row.
pub fn height(_render: &Render<'_>, _body: &Body<'_>, _width: f32) -> f32 {
    todo!()
}

/// Draws one line of `text`, for chart labels. `anchor` is 0 to put `x` at
/// its start, 0.5 at its middle and 1 at its end; `y` is the baseline.
#[allow(clippy::too_many_arguments)]
pub fn label(
    _render: &mut Render<'_>,
    _text: &str,
    _typeface: &str,
    _size: f32,
    _bold: bool,
    _color: Color,
    _x: f32,
    _y: f32,
    _anchor: f32,
) {
    todo!()
}

/// How wide `label` draws `text`.
pub fn label_width(
    _render: &Render<'_>,
    _text: &str,
    _typeface: &str,
    _size: f32,
    _bold: bool,
) -> f32 {
    todo!()
}
