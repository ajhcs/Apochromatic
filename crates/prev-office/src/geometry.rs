//! Outlines of shapes: Office's presets and drawn ones, both given as
//! formulas over the shape's size.

use crate::package::Node;
use crate::types::{Path, Rect};

/// A shape's outline, from its own top left.
#[derive(Debug, Clone, Default)]
pub struct Outline {
    pub parts: Vec<Part>,
    /// Where its text goes.
    pub text: Rect,
}

#[derive(Debug, Clone)]
pub struct Part {
    pub path: Path,
    pub stroked: bool,
    /// How much lighter (above 0) or darker (below 0) than the shape's fill;
    /// `None` when it is not filled.
    pub fill: Option<f32>,
}

/// The outline of a shape `width` by `height` points, from the `a:prstGeom`
/// or `a:custGeom` in its properties. A rectangle when it has neither.
pub fn outline(_properties: Option<Node<'_>>, _width: f32, _height: f32) -> Outline {
    todo!()
}
