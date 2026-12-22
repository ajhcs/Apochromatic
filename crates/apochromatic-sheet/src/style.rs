//! How a cell looks. Text files use the default for every cell.

use std::sync::Arc;

/// A style's place in the workbook's list. The first, 0, is that of a cell
/// without a look of its own: the grid never asks for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct StyleId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb(pub u8, pub u8, pub u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    /// Text at the start, numbers at the end, truth values in the middle.
    #[default]
    General,
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VerticalAlign {
    Top,
    Middle,
    #[default]
    Bottom,
}

/// `color` is `None` for the text color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edge {
    pub width: f32,
    pub color: Option<Rgb>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Borders {
    pub left: Option<Edge>,
    pub right: Option<Edge>,
    pub top: Option<Edge>,
    pub bottom: Option<Edge>,
}

/// Colors are `None` where the file leaves them to the program, so they follow
/// the light or dark theme.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: Option<Rgb>,
    pub fill: Option<Rgb>,
    /// The font the file names: a family, or in Numbers' files the PostScript
    /// name of a face. `None` where the file leaves it to the program.
    pub font: Option<Arc<str>>,
    /// Size of the text as a multiple of the workbook's usual one: 1.5 is half
    /// as large again. 0 is the usual size too.
    pub scale: f32,
    pub align: Align,
    pub vertical: VerticalAlign,
    pub wrap: bool,
    pub indent: u8,
    pub borders: Borders,
}
