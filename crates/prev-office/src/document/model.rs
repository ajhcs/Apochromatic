//! What the reader makes of the body: paragraphs with their text and run
//! styles settled, tables, and drawings. Nothing here refers back to the XML,
//! so a block can be laid out and dropped.

use std::sync::Arc;

use super::drawing::Drawing;
use super::math::Node;
use super::props::{
    Align, Border, Emphasis, Frame, Leader, LineRule, Name, SectPr, TabKind, TabStop, TblPr, TcPr,
    TrPr, Underline,
};
use super::styles::TableStyle;
use crate::types::Color;

/// Marks inside a paragraph's text.
pub const TAB: char = '\t';
pub const BREAK: char = '\n';
pub const PAGE_BREAK: char = '\u{000C}';
pub const COLUMN_BREAK: char = '\u{000E}';
/// Stands for the next entry of the paragraph's `objects`.
pub const OBJECT: char = '\u{FFFC}';

/// A run's formatting, settled.
#[derive(Debug, Clone, PartialEq)]
pub struct RunStyle {
    /// Families for Latin, high ANSI, East Asian and complex script text.
    pub fonts: [Name; 4],
    pub size: f32,
    pub size_cs: f32,
    pub bold: bool,
    pub bold_cs: bool,
    pub italic: bool,
    pub italic_cs: bool,
    pub caps: bool,
    pub small_caps: bool,
    pub strike: bool,
    pub dstrike: bool,
    pub hidden: bool,
    pub underline: Underline,
    pub underline_color: Option<Color>,
    /// `None` for automatic.
    pub color: Option<Color>,
    pub highlight: Option<Color>,
    pub shade: Option<Color>,
    pub vert: i8,
    pub spacing: f32,
    pub position: f32,
    pub scale: f32,
    pub rtl: bool,
    pub force_cs: bool,
    pub emphasis: Emphasis,
}

/// How the reading above some words is spread over them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideAlign {
    Left,
    Center,
    Right,
    /// Room between the letters, and half as much at either end.
    Spaced,
    /// Room between the letters only.
    Letters,
}

/// The reading set in small letters above some words (`w:ruby`).
#[derive(Debug, Clone)]
pub struct Guide {
    pub start: u32,
    pub end: u32,
    pub text: String,
    pub style: Arc<RunStyle>,
    pub align: GuideAlign,
    /// How far its baseline is above that of the words.
    pub raise: f32,
}

/// A paragraph's formatting, settled.
#[derive(Debug, Clone, PartialEq)]
pub struct ParaProps {
    pub style: Option<Name>,
    pub align: Align,
    pub ind_start: f32,
    pub ind_end: f32,
    /// First line relative to the start indent: negative when hanging.
    pub first: f32,
    pub before: f32,
    pub after: f32,
    pub before_auto: bool,
    pub after_auto: bool,
    pub line: f32,
    pub rule: LineRule,
    pub contextual: bool,
    pub keep_next: bool,
    pub keep_lines: bool,
    pub page_break_before: bool,
    pub widow: bool,
    pub tabs: Vec<TabStop>,
    pub shade: Option<Color>,
    /// Top, left, bottom, right, between, bar.
    pub borders: [Option<Border>; 6],
    pub outline: Option<u8>,
    pub bidi: bool,
    pub snap: bool,
    pub num: Option<(i64, u8)>,
    pub frame: Option<Frame>,
    pub hang: bool,
    pub line_numbers: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Page,
    NumPages,
    SectionPages,
    Section,
}

#[derive(Debug, Clone)]
pub enum Link {
    External(String),
    Bookmark(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteRef {
    pub id: i64,
    pub end: bool,
    /// The author typed the mark, and the note is not counted.
    pub custom: bool,
}

#[derive(Debug, Clone)]
pub enum Inline {
    Drawing(Arc<Drawing>),
    /// A piece of an equation; a line may end after one that has more to
    /// follow.
    Math {
        node: Arc<Node>,
        /// Standing by itself, not in a line of text.
        display: bool,
        more: bool,
    },
    /// A tab to the middle or the end of the line, whatever its stops are.
    Tab {
        kind: TabKind,
        leader: Leader,
    },
    Field(FieldKind),
    /// A reference to a footnote or endnote.
    Note(NoteRef),
    /// The number at the start of a note's own text.
    NoteMark,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub start: u32,
    pub end: u32,
    pub style: u32,
}

#[derive(Debug, Clone)]
pub struct Float {
    pub drawing: Arc<Drawing>,
    /// Where in the text its anchor is.
    pub at: u32,
}

impl Para {
    /// Whether it shows nothing and only carries the end of a section.
    pub fn only_ends_section(&self) -> bool {
        self.section.is_some() && self.text.is_empty() && self.floats.is_empty()
    }

    /// Whether the text that goes on at `from` does so where the paragraph
    /// starts or where its author asked for a new page or column.
    pub fn starts_at(&self, from: u32) -> bool {
        let before = self.text.get(..from as usize).unwrap_or("");
        before.is_empty() || before.ends_with([PAGE_BREAK, COLUMN_BREAK])
    }

    /// What is anchored between `from` and the next break its author made.
    pub fn floats_from(&self, from: u32) -> impl Iterator<Item = &Float> {
        let rest = self.text.get(from as usize..).unwrap_or("");
        // What follows a break that ends the text stays before it.
        let end = rest
            .find([PAGE_BREAK, COLUMN_BREAK])
            .filter(|at| at + 1 < rest.len())
            .map_or(u32::MAX, |at| from.saturating_add(at as u32));
        self.floats
            .iter()
            .filter(move |float| float.at >= from && float.at <= end)
    }
}

#[derive(Debug, Clone)]
pub struct Para {
    pub props: Arc<ParaProps>,
    pub text: String,
    pub spans: Vec<Span>,
    pub styles: Vec<Arc<RunStyle>>,
    pub objects: Vec<Inline>,
    pub floats: Vec<Float>,
    pub links: Vec<(u32, u32, Link)>,
    /// Few paragraphs have any, so they take little room when empty.
    pub guides: Box<[Guide]>,
    pub bookmarks: Vec<(u32, Name)>,
    pub section: Option<Box<SectPr>>,
    /// The style of the paragraph mark, for an empty paragraph's height.
    pub mark: u32,
}

#[derive(Debug, Clone)]
pub enum Block {
    Para(Para),
    Table(Box<Table>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrap {
    /// In front of or behind the text, which ignores it.
    None,
    /// Text on both sides, where there is room.
    Square,
    /// Text on one side only.
    OneSide,
    TopBottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relative {
    Page,
    Margin,
    Column,
    Paragraph,
    Line,
    Character,
    LeftMargin,
    RightMargin,
    InsideMargin,
    OutsideMargin,
    TopMargin,
    BottomMargin,
}

impl Relative {
    /// From the names DrawingML uses.
    pub fn named(name: &str) -> Self {
        match name {
            "margin" => Self::Margin,
            "column" => Self::Column,
            "paragraph" => Self::Paragraph,
            "line" => Self::Line,
            "character" => Self::Character,
            "leftMargin" => Self::LeftMargin,
            "rightMargin" => Self::RightMargin,
            "insideMargin" => Self::InsideMargin,
            "outsideMargin" => Self::OutsideMargin,
            "topMargin" => Self::TopMargin,
            "bottomMargin" => Self::BottomMargin,
            _ => Self::Page,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    Offset(f32),
    Start,
    Center,
    End,
    Inside,
    Outside,
    Top,
    Bottom,
}

impl Place {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "left" => Self::Start,
            "right" => Self::End,
            "top" => Self::Top,
            "bottom" => Self::Bottom,
            "center" => Self::Center,
            "inside" => Self::Inside,
            "outside" => Self::Outside,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Anchor {
    pub h: (Relative, Place),
    pub v: (Relative, Place),
    pub wrap: Wrap,
    pub behind: bool,
    /// Which of the drawings that meet is on top: the higher.
    pub level: i64,
    /// Distance of the text from the object: top, left, bottom, right.
    pub distance: [f32; 4],
}

#[derive(Debug, Clone)]
pub struct TableHead {
    pub grid: Vec<f32>,
    pub pr: TblPr,
    pub style: Option<Arc<TableStyle>>,
    /// Top, left, bottom, right, inside horizontal, inside vertical, from
    /// the style and the table itself.
    pub borders: [Option<Border>; 6],
    pub margins: [f32; 4],
}

#[derive(Debug, Clone)]
pub struct Cell {
    pub pr: TcPr,
    /// The grid column it starts at.
    pub column: usize,
    pub span: usize,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone)]
pub struct Row {
    pub pr: TrPr,
    pub cells: Vec<Cell>,
    pub index: u32,
    /// Has the format of the table's first row.
    pub heads: bool,
    /// The last row of its table, when that is known.
    pub last: bool,
}

#[derive(Debug, Clone)]
pub struct Table {
    pub head: TableHead,
    pub rows: Vec<Row>,
}
