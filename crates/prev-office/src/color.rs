//! Theme colors and fonts, and what is done to colors where they are used.

use crate::package::Node;
use crate::types::Color;

/// The colors and fonts of a slide: its theme through its color map.
#[derive(Debug, Clone, Default)]
pub struct Palette {}

impl Palette {
    /// The color `node` holds as a child (`a:srgbClr`, `a:schemeClr` and so
    /// on) with its changes applied. `placeholder` stands in for `phClr`.
    pub fn color(&self, _node: Node<'_>, _placeholder: Option<Color>) -> Option<Color> {
        todo!()
    }

    /// A color by theme name, such as "accent1" or "tx1".
    pub fn named(&self, _name: &str) -> Option<Color> {
        todo!()
    }

    /// The family for a typeface, following "+mn-lt" and the like.
    pub fn typeface<'a>(&'a self, _name: &'a str) -> &'a str {
        todo!()
    }
}
