//! What a document says, the same for every version of the files: styles are
//! worked out, lengths are points and y grows down.

use std::collections::HashMap;
use std::sync::Arc;

use crate::format::Format;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Segment {
    Move(Point),
    Line(Point),
    Curve(Point, Point, Point),
    Close,
}

/// Channels from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub red: f32,
    pub green: f32,
    pub blue: f32,
    pub alpha: f32,
}

impl Color {
    pub const BLACK: Self = Self::grey(0.0);

    pub const fn grey(white: f32) -> Self {
        Self {
            red: white,
            green: white,
            blue: white,
            alpha: 1.0,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Fill {
    #[default]
    None,
    Solid(Color),
    Gradient(Gradient),
    Picture(PictureFill),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub stops: Vec<(f32, Color)>,
    pub radial: bool,
    /// Radians, counterclockwise from pointing right.
    pub angle: f32,
    /// Where it starts and ends in an area of this width and height.
    pub ends: Option<(Point, Point, f32, f32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placing {
    Natural,
    Stretch,
    Tile,
    /// Covers the area, keeping its shape.
    Cover,
    /// Fits inside the area.
    Fit,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PictureFill {
    /// Its name in the package.
    pub name: String,
    pub placing: Placing,
    pub size: Option<(f32, f32)>,
    pub tint: Option<Color>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Cap {
    #[default]
    Butt,
    Round,
    Square,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Join {
    #[default]
    Miter,
    Round,
    Bevel,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub color: Color,
    pub width: f32,
    pub cap: Cap,
    pub join: Join,
    /// On and off lengths in points; empty for a solid line.
    pub dash: Vec<f32>,
}

/// The shape at the end of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Triangle,
    Arrow,
    Diamond,
    Circle,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    pub color: Color,
    pub dx: f32,
    pub dy: f32,
    pub blur: f32,
}

/// Where something sits. It is turned and mirrored about its middle.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Degrees, clockwise on screen.
    pub angle: f32,
    pub flip_x: bool,
    pub flip_y: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrapKind {
    /// Text goes around it on both sides, or on the wider one.
    Around,
    /// Text goes above and below only.
    Above,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wrap {
    pub kind: WrapKind,
    pub margin: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drawable {
    pub frame: Frame,
    pub content: Content,
    pub opacity: f32,
    pub shadow: Option<Shadow>,
    pub link: Option<Arc<str>>,
    pub wrap: Option<Wrap>,
}

impl Drawable {
    pub fn new(frame: Frame, content: Content) -> Self {
        Self {
            frame,
            content,
            opacity: 1.0,
            shadow: None,
            link: None,
            wrap: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    /// Something this does not draw.
    Nothing,
    Shape(Box<Shape>),
    Picture(Picture),
    /// Placed from the group's corner.
    Group(Vec<Drawable>),
    Table(Arc<Table>),
    Chart(Box<Chart>),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shape {
    /// Within the frame, from its corner.
    pub path: Vec<Segment>,
    pub fill: Fill,
    pub stroke: Option<Stroke>,
    pub head: Option<End>,
    pub tail: Option<End>,
    pub text: Option<TextBox>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Picture {
    /// Its name in the package.
    pub name: Option<String>,
    /// What is seen of it: a path in a frame within the picture's.
    pub mask: Option<(Frame, Vec<Segment>)>,
    pub stroke: Option<Stroke>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Anchor {
    #[default]
    Top,
    Middle,
    Bottom,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextBox {
    /// Left, top, right and bottom.
    pub insets: [f32; 4],
    pub anchor: Anchor,
    pub columns: Columns,
    /// The letters get smaller until the text fits.
    pub shrink: bool,
    /// It is as wide as its text, whatever the frame says.
    pub grows: bool,
    pub story: Story,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Columns {
    pub count: u32,
    pub gap: f32,
}

impl Default for Columns {
    fn default() -> Self {
        Self {
            count: 1,
            gap: 36.0,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Story {
    pub paragraphs: Vec<Paragraph>,
    pub footnotes: Vec<Story>,
}

impl Story {
    /// Without letters or anything else to show.
    pub fn is_blank(&self) -> bool {
        self.paragraphs
            .iter()
            .all(|p| p.inlines.is_empty() && p.text.trim().is_empty())
    }

    /// The text on one line, without what stands for objects.
    pub fn plain(&self) -> String {
        let mut out = String::new();
        for word in self
            .paragraphs
            .iter()
            .flat_map(|p| p.text.split_whitespace())
        {
            let end = out.len();
            if end > 0 {
                out.push(' ');
            }
            let start = out.len();
            out.extend(word.chars().filter(|c| *c != OBJECT));
            if out.len() == start {
                out.truncate(end);
            }
        }
        out
    }
}

/// Stands in a paragraph's text for each of its `inlines`.
pub const OBJECT: char = '\u{fffc}';

#[derive(Debug, Clone, PartialEq)]
pub struct Paragraph {
    /// Line breaks are `\n`.
    pub text: String,
    /// Where each run of one style ends in `text`, in bytes.
    pub runs: Vec<(usize, Arc<CharStyle>)>,
    pub inlines: Vec<Inline>,
    pub style: Arc<ParaStyle>,
    /// How its letters look where no run says.
    pub lead: Arc<CharStyle>,
    pub level: usize,
    pub label: Option<Label>,
    pub before: Break,
}

/// What a paragraph starts, besides itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Break {
    #[default]
    None,
    Column,
    Page,
    /// The section with this number.
    Section(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    /// Written as said, or else as the section's are.
    PageNumber(Option<crate::lists::Numbering>),
    PageCount,
    /// The number of a footnote, and the note.
    Footnote {
        mark: String,
        note: usize,
    },
    /// The mark a footnote itself starts with.
    Mark(String),
    Object(Arc<Drawable>),
    /// An object that moves with the text without being part of a line. Its
    /// place is from the line's corner, or from the page's where said.
    Floating {
        object: Arc<Drawable>,
        page_x: bool,
        page_y: bool,
    },
}

/// The bullet or number of a paragraph in a list.
#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    pub kind: LabelKind,
    /// Its size as a share of the text's.
    pub scale: f32,
    /// How far up it sits, as a share of the text's size.
    pub raise: f32,
    /// Where it stands, from the paragraph's left.
    pub at: f32,
    /// Where the text starts, from the same place.
    pub text_at: f32,
    pub color: Option<Color>,
    pub font: Option<Arc<str>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LabelKind {
    Text(String),
    Picture(String),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Align {
    /// The side the text starts on.
    #[default]
    Natural,
    Left,
    Right,
    Center,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spacing {
    /// Times the font's own.
    Lines(f32),
    AtLeast(f32),
    Exactly(f32),
    AtMost(f32),
    /// More room between lines, in points.
    Between(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabKind {
    Left,
    Center,
    Right,
    Decimal,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParaStyle {
    pub align: Align,
    pub rtl: bool,
    /// Where the first line starts, from the same place as `left`.
    pub first: f32,
    pub left: f32,
    pub right: f32,
    pub before: f32,
    pub after: f32,
    pub spacing: Spacing,
    pub tabs: Vec<(f32, TabKind)>,
    pub default_tab: f32,
    pub page_break: bool,
    pub keep_next: bool,
    pub keep_lines: bool,
    pub widows: bool,
    pub fill: Option<Color>,
    /// Where lines are drawn: 1 above, 2 below, 3 both, 4 all around.
    pub borders: u8,
    pub rule: Option<Stroke>,
    pub rule_offset: f32,
    /// 1 for the highest heading, 0 for body text.
    pub outline: u8,
}

impl Default for ParaStyle {
    fn default() -> Self {
        Self {
            align: Align::Natural,
            rtl: false,
            first: 0.0,
            left: 0.0,
            right: 0.0,
            before: 0.0,
            after: 0.0,
            spacing: Spacing::Lines(1.0),
            tabs: Vec::new(),
            default_tab: 36.0,
            page_break: false,
            keep_next: false,
            keep_lines: false,
            widows: true,
            fill: None,
            borders: 0,
            rule: None,
            rule_offset: 0.0,
            outline: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Caps {
    #[default]
    None,
    All,
    Small,
    /// The first letter of each word.
    Title,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Script {
    #[default]
    None,
    Super,
    Sub,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CharStyle {
    /// As the file names it: often "HelveticaNeue-Bold".
    pub font: Arc<str>,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    /// How many lines are under it.
    pub underline: u8,
    pub strike: bool,
    pub color: Color,
    pub script: Script,
    /// Points up.
    pub shift: f32,
    pub caps: Caps,
    /// More room between letters, as a share of the size.
    pub tracking: f32,
    pub highlight: Option<Color>,
    pub link: Option<Arc<str>>,
}

impl Default for CharStyle {
    fn default() -> Self {
        Self {
            font: "Helvetica".into(),
            size: 12.0,
            bold: false,
            italic: false,
            underline: 0,
            strike: false,
            color: Color::BLACK,
            script: Script::None,
            shift: 0.0,
            caps: Caps::None,
            tracking: 0.0,
            highlight: None,
            link: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CellStyle {
    pub fill: Fill,
    pub wrap: bool,
    pub anchor: Anchor,
    /// Left, top, right and bottom.
    pub padding: [f32; 4],
    pub para: Arc<ParaStyle>,
    pub text: Arc<CharStyle>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CellValue {
    Empty,
    Number(f64),
    /// Seconds since the start of 2001.
    Date(f64),
    /// Seconds.
    Duration(f64),
    Truth(bool),
    /// Text by its place in the table's `strings`.
    Text(u32),
    /// Styled text by its place in the table's `stories`.
    Rich(u32),
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    pub row: u32,
    pub column: u32,
    pub value: CellValue,
    /// Its place in the table's `styles`.
    pub style: u32,
    /// Its place in the table's `formats`, `u32::MAX` for none.
    pub format: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Merge {
    pub row: u32,
    pub column: u32,
    pub rows: u32,
    pub columns: u32,
}

/// The parts of a table that have styles of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Body = 0,
    HeaderRow = 1,
    HeaderColumn = 2,
    Footer = 3,
}

/// Lines a table draws where no cell says otherwise.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lines {
    pub outer: Option<Stroke>,
    /// Between rows and between columns, by part.
    pub rows: [Option<Stroke>; 4],
    pub columns: [Option<Stroke>; 4],
    pub below_header: Option<Stroke>,
    pub after_header: Option<Stroke>,
    pub above_footer: Option<Stroke>,
}

/// A run of cells along one line of the grid with its own stroke, `None` for
/// no line.
#[derive(Debug, Clone, PartialEq)]
pub struct LineRun {
    pub from: u32,
    pub to: u32,
    pub stroke: Option<Stroke>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub name: String,
    pub shows_name: bool,
    pub name_style: Arc<CharStyle>,
    pub header_rows: u32,
    pub header_columns: u32,
    pub footer_rows: u32,
    /// 0 for a hidden one.
    pub widths: Vec<f32>,
    pub heights: Vec<f32>,
    /// In order of rows, then columns.
    pub cells: Vec<Cell>,
    pub styles: Vec<CellStyle>,
    /// The style of cells that have none, by part.
    pub parts: [u32; 4],
    pub strings: Vec<String>,
    pub stories: Vec<Story>,
    pub formats: Vec<Format>,
    pub merges: Vec<Merge>,
    /// The fill of every other body row.
    pub banding: Option<Color>,
    pub lines: Lines,
    /// By `line * 2`, plus 1 for those between columns; in order of cells.
    pub own_lines: HashMap<u32, Vec<LineRun>>,
}

impl Table {
    pub fn rows(&self) -> u32 {
        self.heights.len() as u32
    }

    pub fn columns(&self) -> u32 {
        self.widths.len() as u32
    }

    pub fn part(&self, row: u32, column: u32) -> Part {
        if row < self.header_rows {
            Part::HeaderRow
        } else if row >= self.rows().saturating_sub(self.footer_rows) {
            Part::Footer
        } else if column < self.header_columns {
            Part::HeaderColumn
        } else {
            Part::Body
        }
    }

    pub fn row_cells(&self, row: u32) -> &[Cell] {
        let from = self.cells.partition_point(|cell| cell.row < row);
        let to = from + self.cells[from..].partition_point(|cell| cell.row == row);
        &self.cells[from..to]
    }

    pub fn style(&self, id: u32) -> Option<&CellStyle> {
        self.styles.get(id as usize)
    }

    /// The fill of every other row, for the rows that have it.
    pub fn band(&self, row: u32) -> Option<Color> {
        let body = self.rows().saturating_sub(self.footer_rows);
        let banded = (self.header_rows..body).contains(&row) && (row - self.header_rows) % 2 == 1;
        self.banding.filter(|_| banded)
    }

    /// The line above row `line` (or below the last), over column `at`.
    pub fn row_line(&self, line: u32, at: u32) -> Option<&Stroke> {
        if let Some(own) = self.own(line.saturating_mul(2), at) {
            return own.stroke.as_ref();
        }
        let footer = self.rows().saturating_sub(self.footer_rows);
        if line == 0 || line >= self.rows() {
            self.lines.outer.as_ref()
        } else if line == self.header_rows {
            self.lines.below_header.as_ref()
        } else if line == footer {
            self.lines.above_footer.as_ref()
        } else {
            self.lines.rows[self.part(line, at) as usize].as_ref()
        }
    }

    /// The line left of column `line` (or right of the last), beside row `at`.
    pub fn column_line(&self, line: u32, at: u32) -> Option<&Stroke> {
        if let Some(own) = self.own(line.saturating_mul(2).saturating_add(1), at) {
            return own.stroke.as_ref();
        }
        if line == 0 || line >= self.columns() {
            self.lines.outer.as_ref()
        } else if line == self.header_columns && self.part(at, line) == Part::Body {
            self.lines.after_header.as_ref()
        } else {
            self.lines.columns[self.part(at, line) as usize].as_ref()
        }
    }

    fn own(&self, line: u32, at: u32) -> Option<&LineRun> {
        let runs = self.own_lines.get(&line)?;
        let next = runs.partition_point(|run| run.to <= at);
        runs.get(next).filter(|run| run.from <= at)
    }

    /// Appends what a cell shows.
    pub fn write(&self, cell: &Cell, out: &mut String) {
        let format = self.formats.get(cell.format as usize);
        match cell.value {
            CellValue::Empty => {}
            CellValue::Number(value) => match format {
                Some(format) => format.number(value, out),
                None => crate::format::automatic(value, false, out),
            },
            CellValue::Date(value) => match format {
                Some(format) => format.date(value, out),
                None => crate::format::date(value, "d MMM y", out),
            },
            CellValue::Duration(value) => match format {
                Some(format) => format.duration(value, out),
                None => Format::default().duration(value, out),
            },
            CellValue::Truth(value) => match format {
                Some(format) if format.is_checkbox() => out.push(if value { '☑' } else { '☐' }),
                _ => out.push_str(if value { "TRUE" } else { "FALSE" }),
            },
            CellValue::Text(at) => {
                let text = self.strings.get(at as usize).map_or("", String::as_str);
                match format {
                    Some(format) => format.text(text, out),
                    None => out.push_str(text),
                }
            }
            CellValue::Rich(at) => {
                let paragraphs = self.stories.get(at as usize).map(|story| &story.paragraphs);
                for (index, paragraph) in paragraphs.into_iter().flatten().enumerate() {
                    if index > 0 {
                        out.push('\n');
                    }
                    if let Some(LabelKind::Text(label)) = paragraph.label.as_ref().map(|l| &l.kind)
                    {
                        out.push_str(label);
                        out.push(' ');
                    }
                    out.extend(paragraph.text.chars().filter(|c| *c != OBJECT));
                }
            }
            CellValue::Error => out.push('⚠'),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartKind {
    Bar,
    Line,
    Area,
    Pie,
    Donut,
    Scatter,
    Bubble,
    Radar,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Series {
    pub name: String,
    /// NaN where there is none.
    pub values: Vec<f64>,
    /// For points: where they are across, and how large.
    pub xs: Vec<f64>,
    pub sizes: Vec<f64>,
    pub fill: Option<Color>,
    pub stroke: Option<Stroke>,
    /// Drawn unlike the chart's own kind.
    pub kind: Option<ChartKind>,
    pub labels: bool,
    pub symbol: bool,
    /// On the second value axis.
    pub second: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChartAxis {
    pub title: Option<String>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub hidden: bool,
    pub grid: Option<Stroke>,
    /// The line the bars stand on.
    pub base: Option<Stroke>,
    /// Into how many equal steps it is divided.
    pub steps: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chart {
    pub kind: ChartKind,
    /// Bars that lie down.
    pub horizontal: bool,
    pub stacked: bool,
    pub series: Vec<Series>,
    pub categories: Vec<String>,
    pub title: Option<String>,
    /// Where the legend is, from the corner of the chart's frame, which holds
    /// the bars and lines but not what is written around them.
    pub legend: Option<Frame>,
    pub values: ChartAxis,
    pub across: ChartAxis,
    /// How the axes' labels, the legend and the title look.
    pub text: CharStyle,
    pub legend_text: CharStyle,
    pub title_text: CharStyle,
    /// Percent of a bar's width between bars and between groups of them.
    pub bar_gap: f32,
    pub group_gap: f32,
}

/// A slide, ready to draw.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Slide {
    pub fill: Fill,
    /// From back to front, the master's first.
    pub items: Vec<Drawable>,
}

/// Three texts across the top or bottom of a page.
pub type Band = [Story; 3];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Margin {
    pub header: Band,
    pub footer: Band,
    /// Behind the text of every page.
    pub items: Vec<Drawable>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Start {
    #[default]
    Next,
    Right,
    Left,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Section {
    pub first_differs: bool,
    pub sides_differ: bool,
    /// The first page's, even pages' and odd pages'.
    pub pages: [Arc<Margin>; 3],
    pub start: Start,
    /// The number of its first page, if it does not go on counting.
    pub number: Option<u32>,
    pub numbering: crate::lists::Numbering,
}

/// A text document.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pages {
    pub width: f32,
    pub height: f32,
    /// Left, top, right and bottom.
    pub margins: [f32; 4],
    /// How far the header is from the top and the footer from the bottom.
    pub header: f32,
    pub footer: f32,
    /// `None` for a page layout document.
    pub body: Option<Story>,
    pub columns: Columns,
    pub sections: Vec<Section>,
    /// Objects placed on a page, by its index, and whether they are behind
    /// the text.
    pub floating: Vec<(usize, bool, Drawable)>,
    /// Notes are gathered at the end instead of under their page.
    pub endnotes: bool,
}
