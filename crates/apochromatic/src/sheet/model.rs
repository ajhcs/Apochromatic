//! Where the grid is looking and what is selected, without any drawing.
//!
//! A place is a row and an offset into it, and a column and an offset into
//! it, never a distance in pixels: an `f32` cannot tell the pixels of a
//! million rows apart, and the scrollbar maps to rows, so a drag across 26
//! million of them lands on the row it says.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use apochromatic_sheet::{Column, Count, Layout, Merged, Row, Shape, Style, StyleId, UsualText};
use iced::Size;

use crate::ui::motion::{snap, snap_up};

use super::cache::Cache;
use super::faces::Typeface;
use super::text;

/// The sizes the zoom steps through, as the Markdown window's do.
pub const ZOOMS: &[f32] = &[0.625, 0.75, 0.875, 1.0, 1.125, 1.25, 1.5, 1.75, 2.0, 2.5];
pub const NORMAL_ZOOM: usize = 3;

/// Sizes at 100%, in logical pixels.
pub const ROW_HEIGHT: f32 = 26.0;
pub const HEADER_HEIGHT: f32 = 26.0;
pub const TEXT_SIZE: f32 = 14.0;
const LINE_HEIGHT: f32 = 20.0;
pub const HEADER_SIZE: f32 = 12.0;
pub const PAD: f32 = 8.0;
/// The same in workbooks, whose columns are as wide as their numbers need
/// with little more than Excel's own two or three pixels beside them.
const CLOSE_PAD: f32 = 4.0;
/// What Excel keeps free beside a number, both sides together.
const CLOSEST: f32 = 5.0;
pub const DEFAULT_WIDTH: f32 = 96.0;
pub const MIN_WIDTH: f32 = 24.0;
pub const MAX_WIDTH: f32 = 1200.0;
/// What measuring may make a column, at 100%.
const MIN_AUTO: f32 = 48.0;
const MAX_AUTO: f32 = 320.0;
/// The most rows or columns laid out at once.
const MOST_SLOTS: usize = 600;
/// How many hidden rows or columns are stepped over in one go.
const MOST_HIDDEN: usize = 20_000;

pub type Place = (Row, Column);

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Anchor {
    pub row: Row,
    /// How far the row is scrolled up out of view, in pixels.
    pub dy: f32,
    pub column: Column,
    pub dx: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slot<T> {
    pub index: T,
    pub start: f32,
    pub size: f32,
}

impl<T> Slot<T> {
    pub fn end(&self) -> f32 {
        self.start + self.size
    }
}

/// The rows and columns on screen, positioned from the top left of the
/// grid, headers included, for a left to right sheet.
#[derive(Debug, Clone, Default)]
pub struct Frame {
    pub rows: Vec<Slot<Row>>,
    pub columns: Vec<Slot<Column>>,
    /// Slots at the start of each list that are frozen.
    pub frozen_rows: usize,
    pub frozen_columns: usize,
    /// Where the cells begin: after the row numbers and the column names.
    pub left: f32,
    pub top: f32,
    /// Where the part that scrolls begins.
    pub scroll_left: f32,
    pub scroll_top: f32,
    pub size: Size,
}

impl Frame {
    pub fn row(&self, row: Row) -> Option<&Slot<Row>> {
        let at = self
            .rows
            .binary_search_by_key(&row, |slot| slot.index)
            .ok()?;
        self.rows.get(at)
    }

    pub fn column(&self, column: Column) -> Option<&Slot<Column>> {
        let at = self
            .columns
            .binary_search_by_key(&column, |slot| slot.index)
            .ok()?;
        self.columns.get(at)
    }

    /// The row under `y`, frozen rows first.
    pub fn row_at(&self, y: f32) -> Option<Row> {
        if y < self.top {
            return None;
        }
        self.rows.iter().enumerate().find_map(|(at, slot)| {
            let start = if at < self.frozen_rows {
                slot.start
            } else {
                slot.start.max(self.scroll_top)
            };
            (y >= start && y < slot.end()).then_some(slot.index)
        })
    }

    pub fn column_at(&self, x: f32) -> Option<Column> {
        if x < self.left {
            return None;
        }
        self.columns.iter().enumerate().find_map(|(at, slot)| {
            let start = if at < self.frozen_columns {
                slot.start
            } else {
                slot.start.max(self.scroll_left)
            };
            (x >= start && x < slot.end()).then_some(slot.index)
        })
    }

    /// The nearest row to `y`, for a drag that has left the grid.
    pub fn nearest_row(&self, y: f32) -> Option<Row> {
        if let Some(row) = self.row_at(y) {
            return Some(row);
        }
        if y < self.scroll_top {
            self.rows.get(self.frozen_rows).map(|slot| slot.index)
        } else {
            self.rows.last().map(|slot| slot.index)
        }
    }

    pub fn nearest_column(&self, x: f32) -> Option<Column> {
        if let Some(column) = self.column_at(x) {
            return Some(column);
        }
        if x < self.scroll_left {
            self.columns.get(self.frozen_columns).map(|slot| slot.index)
        } else {
            self.columns.last().map(|slot| slot.index)
        }
    }
}

/// Widths of columns: what the user dragged them to, what the file says,
/// what measuring the first rows found, and a default. At 100%.
#[derive(Debug, Default)]
pub struct Widths {
    stated: Vec<(Column, Column, f32)>,
    /// What columns without a width of their own have, where the file says.
    usual: Option<f32>,
    user: HashMap<Column, f32>,
    auto: HashMap<Column, f32>,
    measured: HashSet<Column>,
    /// What the numbers and dates read so far need, whatever the file says:
    /// a part of a number would be taken for another.
    need: HashMap<Column, f32>,
    /// Columns that are to grow once the view rests, and the width they
    /// grow from.
    wish: HashMap<Column, f32>,
    growing: Vec<(Column, f32, f32)>,
    /// The file counts its widths in digits.
    counted: bool,
}

impl Widths {
    /// Takes the widths the file states. `digit` is how wide a digit of its
    /// usual text is.
    pub fn set_stated(&mut self, layout: &Layout, digit: f32) {
        self.counted = layout.digit_width.is_some();
        let pixels = |width: f32| match layout.digit_width {
            Some(taken) => (width * digit / taken).round(),
            None => width,
        };
        let mut stated: Vec<_> = layout
            .widths
            .iter()
            .filter(|(range, width)| range.start < range.end && width.is_finite())
            .map(|(range, width)| (range.start, range.end, pixels(*width).clamp(0.0, MAX_WIDTH)))
            .collect();
        stated.sort_by_key(|(start, _, _)| *start);
        self.stated = stated;
        self.usual = layout
            .column_width
            .filter(|width| width.is_finite() && *width > 0.0)
            .map(|width| pixels(width).clamp(MIN_WIDTH, MAX_WIDTH));
    }

    /// The room at each side of a cell's text.
    pub fn pad(&self) -> f32 {
        if self.counted { CLOSE_PAD } else { PAD }
    }

    /// How far a number may reach into the room beside it before it no longer
    /// fits: as far as Excel lets it.
    pub fn spare(&self) -> f32 {
        if self.counted {
            CLOSE_PAD * 2.0 - CLOSEST
        } else {
            0.0
        }
    }

    /// The width a column needs for `content` between its sides.
    pub fn around(&self, content: f32) -> f32 {
        content + self.pad() * 2.0 + if self.counted { 0.0 } else { 2.0 }
    }

    fn stated(&self, column: Column) -> Option<f32> {
        let after = self
            .stated
            .partition_point(|(start, _, _)| *start <= column);
        // Ranges may overlap a little; the latest one that starts before wins.
        self.stated[..after]
            .iter()
            .rev()
            .take(8)
            .find(|(_, end, _)| column < *end)
            .map(|(_, _, width)| *width)
    }

    pub fn get(&self, column: Column) -> f32 {
        if let Some(width) = self.user.get(&column) {
            return *width;
        }
        let width = self.asked(column);
        // A width of nothing hides the column.
        match self.need.get(&column) {
            Some(need) if width > 0.0 => width.max(*need),
            _ => width,
        }
    }

    /// The width before any number asks for more.
    fn asked(&self, column: Column) -> f32 {
        if let Some(stated) = self.stated(column) {
            return stated;
        }
        match (self.auto.get(&column), self.usual) {
            (Some(auto), Some(usual)) => auto.max(usual),
            (auto, usual) => auto.copied().or(usual).unwrap_or(DEFAULT_WIDTH),
        }
    }

    /// Notes how much room a number or date in `column` takes. The column
    /// grows at once with `now`, and otherwise when the view rests, so that
    /// nothing moves under the eye while it scrolls. Whether anything waits.
    pub fn require(&mut self, column: Column, content_width: f32, now: bool) -> bool {
        let width = (self.around(content_width) - self.spare()).min(MAX_AUTO);
        if !width.is_finite() || self.user.contains_key(&column) || width <= self.get(column) {
            return false;
        }
        if self.asked(column) <= 0.0 {
            return false;
        }
        if now {
            self.need.insert(column, width);
            return false;
        }
        let wish = self.wish.entry(column).or_insert(0.0);
        *wish = wish.max(width);
        true
    }

    pub fn has_wishes(&self) -> bool {
        !self.wish.is_empty()
    }

    /// Begins to widen the columns that asked for it while scrolling.
    pub fn start_growing(&mut self) {
        self.finish_growing();
        let wishes = std::mem::take(&mut self.wish);
        for (column, goal) in wishes {
            let from = self.get(column);
            if goal > from && !self.user.contains_key(&column) {
                self.growing.push((column, from, goal));
            }
        }
    }

    /// The widening at `share` of its way, from 0 to 1.
    pub fn grow_to(&mut self, share: f32) {
        for (column, from, goal) in &self.growing {
            self.need.insert(*column, from + (goal - from) * share);
        }
    }

    pub fn finish_growing(&mut self) {
        self.grow_to(1.0);
        self.growing.clear();
    }

    pub fn set(&mut self, column: Column, width: f32) {
        if width.is_finite() {
            self.user.insert(column, width.clamp(MIN_WIDTH, MAX_WIDTH));
        }
    }

    /// Whether the file has one width for every column it says nothing of.
    /// Those are widened only for text its neighbour would cut, since text
    /// before an empty cell runs on into it.
    pub fn has_usual(&self) -> bool {
        self.usual.is_some()
    }

    pub fn is_measured(&self, column: Column) -> bool {
        self.measured.contains(&column) || self.stated(column).is_some()
    }

    /// Takes the width of text found in `column`, once.
    pub fn measure(&mut self, column: Column, content_width: f32) {
        self.measured.insert(column);
        if self.stated(column).is_none() && !self.user.contains_key(&column) {
            let width = self.around(content_width).clamp(MIN_AUTO, MAX_AUTO);
            self.auto.insert(column, width);
        }
    }

    pub fn mark_measured(&mut self, column: Column) {
        self.measured.insert(column);
    }
}

/// Merged cells, found by place.
#[derive(Debug, Default)]
pub struct MergedIndex {
    items: Vec<Merged>,
    tallest: u64,
}

impl MergedIndex {
    pub fn new(layout: &Layout) -> Self {
        let mut items: Vec<Merged> = layout
            .merged
            .iter()
            .copied()
            .filter(|merged| merged.rows > 0 && merged.columns > 0)
            .filter(|merged| merged.rows > 1 || merged.columns > 1)
            .collect();
        items.sort_by_key(|merged| (merged.row, merged.column));
        let tallest = items
            .iter()
            .map(|merged| u64::from(merged.rows))
            .max()
            .unwrap_or(0);
        Self { items, tallest }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The merged cells that touch the rows and columns given.
    pub fn touching(
        &self,
        rows: Range<Row>,
        columns: Range<Column>,
    ) -> impl Iterator<Item = &Merged> {
        let first = self
            .items
            .partition_point(|merged| merged.row < rows.start.saturating_sub(self.tallest));
        let last = self.items.partition_point(|merged| merged.row < rows.end);
        self.items[first..last.max(first)]
            .iter()
            .filter(move |merged| {
                merged.row.saturating_add(u64::from(merged.rows)) > rows.start
                    && merged.column < columns.end
                    && merged.column.saturating_add(merged.columns) > columns.start
            })
    }

    pub fn covering(&self, row: Row, column: Column) -> Option<&Merged> {
        self.touching(row..row.saturating_add(1), column..column.saturating_add(1))
            .next()
    }
}

/// How much of the sheet a selection takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extent {
    Cells,
    Rows,
    Columns,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Place,
    pub active: Place,
    pub extent: Extent,
}

/// A rectangle of cells, ends included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub top: Row,
    pub bottom: Row,
    pub left: Column,
    pub right: Column,
}

impl Area {
    pub fn contains(&self, row: Row, column: Column) -> bool {
        (self.top..=self.bottom).contains(&row) && (self.left..=self.right).contains(&column)
    }

    pub fn cells(&self) -> u64 {
        (self.bottom - self.top + 1).saturating_mul(u64::from(self.right - self.left) + 1)
    }
}

impl Selection {
    pub fn cell(row: Row, column: Column) -> Self {
        Self {
            anchor: (row, column),
            active: (row, column),
            extent: Extent::Cells,
        }
    }

    pub fn area(&self, rows: Row, columns: Column) -> Area {
        let last_row = rows.saturating_sub(1);
        let last_column = columns.saturating_sub(1);
        let (a, b) = (self.anchor, self.active);
        let (top, bottom) = (a.0.min(b.0).min(last_row), a.0.max(b.0).min(last_row));
        let (left, right) = (a.1.min(b.1).min(last_column), a.1.max(b.1).min(last_column));
        match self.extent {
            Extent::Cells => Area {
                top,
                bottom,
                left,
                right,
            },
            Extent::Rows => Area {
                top,
                bottom,
                left: 0,
                right: last_column,
            },
            Extent::Columns => Area {
                top: 0,
                bottom: last_row,
                left,
                right,
            },
            Extent::All => Area {
                top: 0,
                bottom: last_row,
                left: 0,
                right: last_column,
            },
        }
    }
}

/// A resolved style: what drawing needs, worked out once.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub style: Style,
    pub face: Arc<Typeface>,
    /// The size of the text and the height of its lines, at 100%.
    pub size: f32,
    pub line: f32,
}

impl Resolved {
    /// `usual` is the text of the workbook, `None` for files without fonts,
    /// which show in the interface's own. It may read font files, so it is
    /// not for the thread that draws.
    pub fn new(style: Style, usual: Option<&UsualText>) -> Self {
        let scale = if style.scale.is_finite() && style.scale > 0.0 {
            style.scale.clamp(0.4, 4.0)
        } else {
            1.0
        };
        let named = usual.and_then(|usual| style.font.as_ref().or(usual.font.as_ref()));
        let face = match named {
            Some(name) => Typeface::named(name, style.bold, style.italic),
            None => Typeface::interface(style.bold, style.italic),
        };
        let (size, line) = match usual {
            Some(usual) => {
                let size = usual.size.clamp(4.0, 200.0) * scale;
                (size, face.line_height(size))
            }
            None => (TEXT_SIZE * scale, LINE_HEIGHT * scale),
        };
        Self {
            style,
            face,
            size,
            line,
        }
    }

    /// How wide `shown` is at 100%.
    pub fn width(&self, shown: &str) -> f32 {
        self.face.advances().width(shown, self.size)
    }
}

/// What a selection of numbers adds up to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sums {
    pub cells: u64,
    pub numbers: u64,
    pub sum: f64,
}

pub struct Viewer {
    pub shape: Shape,
    pub layout: Arc<Layout>,
    pub widths: Widths,
    pub merged: MergedIndex,
    pub cache: Cache,
    pub styles: HashMap<StyleId, Arc<Resolved>>,
    pub default_style: Arc<Resolved>,
    pub zoom: usize,
    pub anchor: Anchor,
    /// The size of the grid widget.
    pub size: Size,
    pub selection: Selection,
    /// The part of the lower edge a card lies over. The active cell is kept
    /// above it.
    pub covered: f32,
}

impl Viewer {
    pub fn new() -> Self {
        Self {
            shape: Shape {
                rows: Count::Estimate(0),
                columns: 0,
                progress: 0.0,
            },
            layout: Arc::new(Layout::default()),
            widths: Widths::default(),
            merged: MergedIndex::default(),
            cache: Cache::default(),
            styles: HashMap::new(),
            default_style: Arc::new(Resolved::new(Style::default(), None)),
            zoom: NORMAL_ZOOM,
            anchor: Anchor::default(),
            size: Size::new(1000.0, 700.0),
            selection: Selection::cell(0, 0),
            covered: 0.0,
        }
    }

    /// Starts again for another sheet.
    pub fn reset(&mut self) {
        let (zoom, size) = (self.zoom, self.size);
        *self = Self::new();
        self.zoom = zoom;
        self.size = size;
    }

    pub fn scale(&self) -> f32 {
        ZOOMS[self.zoom.min(ZOOMS.len() - 1)]
    }

    pub fn rows(&self) -> Row {
        self.shape.rows.rows()
    }

    pub fn columns(&self) -> Column {
        self.shape.columns
    }

    pub fn style(&self, id: StyleId) -> &Arc<Resolved> {
        self.styles.get(&id).unwrap_or(&self.default_style)
    }

    /// Takes the arrangement of the sheet, after `default_style`, whose digits
    /// its widths are counted in.
    pub fn set_layout(&mut self, layout: Arc<Layout>) {
        let usual = &self.default_style;
        let digit = usual.face.advances().digit() * usual.size;
        self.widths.set_stated(&layout, digit);
        self.merged = MergedIndex::new(&layout);
        self.layout = layout;
        let (rows, columns) = self.frozen();
        self.anchor.row = self.anchor.row.max(rows);
        self.anchor.column = self.anchor.column.max(columns);
    }

    /// Whether the first row is a text file's column names. They are shown
    /// where the letters would be, and the row itself is not shown again.
    pub fn named(&self) -> bool {
        self.layout.header && self.rows() > 0
    }

    /// The first row under the column names.
    pub fn first_row(&self) -> Row {
        Row::from(self.named()).min(self.rows().saturating_sub(1))
    }

    /// Whether a row can be gone to: on screen it has a height, or it is
    /// the names above the columns.
    fn reachable(&self, row: Row) -> bool {
        self.row_height(row) > 0.0 || (row == 0 && self.named())
    }

    pub fn frozen(&self) -> (Row, Column) {
        let (rows, columns) = self.layout.frozen;
        // A frozen part that filled the grid would leave nothing to scroll.
        (
            rows.min(self.rows()).min(64),
            columns.min(self.columns()).min(64),
        )
    }

    /// The width of the row numbers.
    pub fn gutter(&self) -> f32 {
        let digits = self.rows().max(1000).ilog10() as f32 + 1.0;
        snap((digits * 8.2 + 22.0).max(46.0) * self.scale())
    }

    pub fn header_height(&self) -> f32 {
        // A second line, for the descriptions some datasets keep with names.
        let lines = if self
            .layout
            .fields
            .iter()
            .any(|field| !field.label.is_empty())
        {
            1.7
        } else {
            1.0
        };
        snap(HEADER_HEIGHT * lines * self.scale())
    }

    /// The height of a row that states none, at 100%.
    fn usual_row_height(&self) -> f32 {
        self.layout
            .row_height
            .filter(|height| height.is_finite() && *height > 0.0)
            .map_or(ROW_HEIGHT, |height| height.clamp(4.0, 400.0))
    }

    /// The height of a row on screen, in whole pixels of it: rows then all
    /// move by the same when the sheet scrolls, and nothing of them needs to
    /// be drawn again.
    pub fn row_height(&self, row: Row) -> f32 {
        if row == 0 && self.named() {
            return 0.0;
        }
        let height = self
            .cache
            .row_height(row)
            .unwrap_or(self.usual_row_height())
            .max(0.0)
            * self.scale();
        let whole = snap(height);
        // Not hidden, however low.
        if whole > 0.0 { whole } else { snap_up(height) }
    }

    /// The width of a column on screen, in whole pixels as rows are. Never
    /// less than asked for, which has room for the numbers in it.
    pub fn column_width(&self, column: Column) -> f32 {
        snap_up(self.widths.get(column) * self.scale())
    }

    /// The rows and columns on screen.
    pub fn frame(&self) -> Frame {
        self.frame_in(self.size)
    }

    /// The same, for a grid of another size, such as one just resized.
    pub fn frame_in(&self, size: Size) -> Frame {
        let (frozen_rows, frozen_columns) = self.frozen();
        let left = self.gutter();
        let top = self.header_height();
        let mut frame = Frame {
            left,
            top,
            size,
            ..Frame::default()
        };

        let mut y = top;
        for row in 0..frozen_rows {
            let size = self.row_height(row);
            if size > 0.0 {
                frame.rows.push(Slot {
                    index: row,
                    start: y,
                    size,
                });
                y += size;
            }
        }
        frame.frozen_rows = frame.rows.len();
        frame.scroll_top = y;
        // The place itself keeps its fraction, so that small steps add up.
        let mut y = y - snap(self.anchor.dy);
        let mut row = self.anchor.row.max(frozen_rows);
        let mut hidden = 0;
        while y < size.height && row < self.rows() && frame.rows.len() < MOST_SLOTS {
            let size = self.row_height(row);
            if size > 0.0 {
                frame.rows.push(Slot {
                    index: row,
                    start: y,
                    size,
                });
                y += size;
            } else {
                hidden += 1;
                if hidden > MOST_HIDDEN {
                    break;
                }
            }
            row += 1;
        }

        let mut x = left;
        for column in 0..frozen_columns {
            let size = self.column_width(column);
            if size > 0.0 {
                frame.columns.push(Slot {
                    index: column,
                    start: x,
                    size,
                });
                x += size;
            }
        }
        frame.frozen_columns = frame.columns.len();
        frame.scroll_left = x;
        let mut x = x - snap(self.anchor.dx);
        let mut column = self.anchor.column.max(frozen_columns);
        let mut hidden = 0;
        while x < size.width && column < self.columns() && frame.columns.len() < MOST_SLOTS {
            let size = self.column_width(column);
            if size > 0.0 {
                frame.columns.push(Slot {
                    index: column,
                    start: x,
                    size,
                });
                x += size;
            } else {
                hidden += 1;
                if hidden > MOST_HIDDEN {
                    break;
                }
            }
            column += 1;
        }
        frame
    }

    /// The first row the sheet can be scrolled to: the one that puts the
    /// last row at the bottom edge when the count is known, and the last row
    /// itself otherwise.
    pub fn last_anchor_row(&self) -> Row {
        self.last_anchor().0
    }

    /// The furthest the view can be scrolled: a row, and how far into it, so
    /// that the last row ends at the bottom edge.
    pub fn last_anchor(&self) -> (Row, f32) {
        let (frozen, _) = self.frozen();
        let last = self.rows().saturating_sub(1);
        if !matches!(self.shape.rows, Count::Exact(_)) {
            return (last.max(frozen), 0.0);
        }
        let room = self.bottom() - self.header_height() - self.frozen_height();
        let mut used = 0.0;
        let mut row = last;
        let mut steps = 0;
        while row > frozen && steps < MOST_SLOTS {
            let size = self.row_height(row);
            if used + size > room {
                // This row shows in part: the view starts that far into it.
                return (row, (used + size - room).max(0.0));
            }
            used += size;
            row -= 1;
            steps += 1;
        }
        (frozen.min(last), 0.0)
    }

    /// Where the part of the grid that can be read ends.
    fn bottom(&self) -> f32 {
        let least = self.header_height() + self.frozen_height() + self.usual_row_height();
        (self.size.height - self.covered).max(least.min(self.size.height))
    }

    pub fn last_anchor_column(&self) -> Column {
        let (_, frozen) = self.frozen();
        let last = self.columns().saturating_sub(1);
        let room = self.size.width - self.gutter() - self.frozen_width();
        let mut used = 0.0;
        let mut column = last;
        let mut steps = 0;
        while column > frozen && steps < MOST_HIDDEN {
            let size = self.column_width(column);
            if used + size > room {
                break;
            }
            used += size;
            column -= 1;
            steps += 1;
        }
        if column > frozen {
            (column + 1).min(last)
        } else {
            frozen.min(last)
        }
    }

    fn frozen_height(&self) -> f32 {
        (0..self.frozen().0).map(|row| self.row_height(row)).sum()
    }

    fn frozen_width(&self) -> f32 {
        (0..self.frozen().1)
            .map(|column| self.column_width(column))
            .sum()
    }

    /// Scrolls by pixels. Rows and columns pass one at a time, so a step of
    /// any size lands in the right place; a jump of many thousands goes by
    /// the usual size of a row.
    pub fn scroll_by(&mut self, dx: f32, dy: f32) {
        let (frozen_rows, frozen_columns) = self.frozen();
        if dy != 0.0 && dy.is_finite() {
            let usual = self.usual_row_height() * self.scale();
            let mut offset = self.anchor.dy + dy;
            let far = (offset.abs() / usual) as u64;
            if far > 10_000 {
                let jump = far - 1000;
                offset -= jump as f32 * usual * offset.signum();
                self.anchor.row = if dy > 0.0 {
                    self.anchor.row.saturating_add(jump)
                } else {
                    self.anchor.row.saturating_sub(jump)
                }
                .clamp(frozen_rows, self.rows().saturating_sub(1).max(frozen_rows));
            }
            let mut steps = 0;
            while steps < MOST_HIDDEN {
                steps += 1;
                let size = self.row_height(self.anchor.row);
                if offset >= size && self.anchor.row + 1 < self.rows() {
                    offset -= size;
                    self.anchor.row += 1;
                } else if offset < 0.0 && self.anchor.row > frozen_rows {
                    self.anchor.row -= 1;
                    offset += self.row_height(self.anchor.row);
                } else {
                    break;
                }
            }
            self.anchor.dy = offset.max(0.0);
        }
        if dx != 0.0 && dx.is_finite() {
            let usual = DEFAULT_WIDTH * self.scale();
            let mut offset = self.anchor.dx + dx;
            let far = (offset.abs() / usual) as u64;
            if far > 10_000 {
                let jump = (far - 1000) as Column;
                offset -= jump as f32 * usual * offset.signum();
                self.anchor.column = if dx > 0.0 {
                    self.anchor.column.saturating_add(jump)
                } else {
                    self.anchor.column.saturating_sub(jump)
                }
                .clamp(
                    frozen_columns,
                    self.columns().saturating_sub(1).max(frozen_columns),
                );
            }
            let mut steps = 0;
            while steps < MOST_HIDDEN {
                steps += 1;
                let size = self.column_width(self.anchor.column);
                if offset >= size && self.anchor.column + 1 < self.columns() {
                    offset -= size;
                    self.anchor.column += 1;
                } else if offset < 0.0 && self.anchor.column > frozen_columns {
                    self.anchor.column -= 1;
                    offset += self.column_width(self.anchor.column);
                } else {
                    break;
                }
            }
            self.anchor.dx = offset.max(0.0);
        }
        self.clamp();
    }

    /// Keeps the position inside the sheet.
    pub fn clamp(&mut self) {
        let (frozen_rows, frozen_columns) = self.frozen();
        let (last_row, last_dy) = self.last_anchor();
        if self.anchor.row > last_row {
            self.anchor.row = last_row;
            self.anchor.dy = last_dy;
        } else if self.anchor.row == last_row {
            self.anchor.dy = self.anchor.dy.min(last_dy);
        }
        self.anchor.row = self.anchor.row.max(frozen_rows);
        let last_column = self.last_anchor_column();
        if self.anchor.column >= last_column {
            self.anchor.column = last_column;
            self.anchor.dx = 0.0;
        }
        self.anchor.column = self.anchor.column.max(frozen_columns);
        let height = self.row_height(self.anchor.row);
        if height > 0.0 {
            self.anchor.dy = self.anchor.dy.min(height);
        }
    }

    pub fn scroll_to_row(&mut self, row: Row) {
        self.anchor.row = row;
        self.anchor.dy = 0.0;
        self.clamp();
    }

    pub fn scroll_to_column(&mut self, column: Column) {
        self.anchor.column = column;
        self.anchor.dx = 0.0;
        self.clamp();
    }

    /// How far down the sheet the view is, from 0 to 1, by rows.
    pub fn vertical_fraction(&self) -> f64 {
        let (first, _) = self.frozen();
        let room = self.last_anchor_row().saturating_sub(first).max(1);
        let at = self.anchor.row.saturating_sub(first).min(room);
        (at as f64 / room as f64).clamp(0.0, 1.0)
    }

    pub fn horizontal_fraction(&self) -> f64 {
        let (_, first) = self.frozen();
        let room = self.last_anchor_column().saturating_sub(first).max(1);
        let at = self.anchor.column.saturating_sub(first).min(room);
        (f64::from(at) / f64::from(room)).clamp(0.0, 1.0)
    }

    /// Scrolls to the row a position along the scrollbar stands for.
    pub fn scroll_to_vertical_fraction(&mut self, fraction: f64) {
        let last = self.last_anchor_row();
        let (frozen, _) = self.frozen();
        let room = last.saturating_sub(frozen);
        let row = frozen + (fraction.clamp(0.0, 1.0) * room as f64).round() as Row;
        self.scroll_to_row(row.clamp(frozen, last.max(frozen)));
        if row >= last {
            self.anchor.dy = self.last_anchor().1;
        }
    }

    pub fn scroll_to_horizontal_fraction(&mut self, fraction: f64) {
        let last = self.last_anchor_column();
        let (_, frozen) = self.frozen();
        let room = last.saturating_sub(frozen);
        let column = frozen + (fraction.clamp(0.0, 1.0) * f64::from(room)).round() as Column;
        self.scroll_to_column(column);
    }

    /// Scrolls the least that shows a cell; far away, puts it in the middle.
    pub fn reveal(&mut self, row: Row, column: Column) {
        let (frozen_rows, frozen_columns) = self.frozen();
        let frame = self.frame();
        if row >= frozen_rows {
            let visible = frame.rows.len().saturating_sub(frame.frozen_rows) as u64;
            match frame.row(row) {
                Some(slot) if slot.start < frame.scroll_top => {
                    self.scroll_by(0.0, slot.start - frame.scroll_top);
                }
                Some(slot) if slot.end() > self.bottom() => {
                    self.scroll_by(0.0, slot.end() - self.bottom());
                }
                Some(_) => {}
                None if row < self.anchor.row => self.scroll_to_row(row),
                None => self.scroll_to_row(row.saturating_sub(visible.saturating_sub(2))),
            }
        }
        if column >= frozen_columns {
            let visible = frame.columns.len().saturating_sub(frame.frozen_columns) as Column;
            match frame.column(column) {
                Some(slot) if slot.start < frame.scroll_left => {
                    self.scroll_by(slot.start - frame.scroll_left, 0.0);
                }
                Some(slot) if slot.end() > self.size.width => {
                    self.scroll_by(slot.end() - self.size.width, 0.0);
                }
                Some(_) => {}
                None if column < self.anchor.column => self.scroll_to_column(column),
                None => self.scroll_to_column(column.saturating_sub(visible.saturating_sub(2))),
            }
        }
    }

    /// Puts a cell near the middle of the screen unless it is in view, for
    /// a jump to a hit or to a place typed in.
    pub fn center_on(&mut self, row: Row, column: Column) {
        let (frozen_rows, frozen_columns) = self.frozen();
        let frame = self.frame();
        let rows = frame.rows.len().saturating_sub(frame.frozen_rows) as u64;
        let columns = frame.columns.len().saturating_sub(frame.frozen_columns) as Column;
        let seen_row = frame
            .row(row)
            .is_some_and(|slot| slot.start >= frame.scroll_top && slot.end() <= self.bottom());
        let seen_column = frame
            .column(column)
            .is_some_and(|slot| slot.start >= frame.scroll_left && slot.end() <= self.size.width);
        if row >= frozen_rows && !seen_row {
            self.scroll_to_row(row.saturating_sub(rows / 2));
        }
        if column >= frozen_columns && !seen_column {
            self.scroll_to_column(column.saturating_sub(columns / 2));
        }
    }

    pub fn area(&self) -> Area {
        self.selection.area(self.rows(), self.columns())
    }

    pub fn select_cell(&mut self, row: Row, column: Column) {
        let (row, column) = self.snap(row, column);
        self.selection = Selection::cell(row, column);
    }

    /// A cell inside merged cells stands for the merged cells' first.
    fn snap(&self, row: Row, column: Column) -> Place {
        match self.merged.covering(row, column) {
            Some(merged) => (merged.row, merged.column),
            None => (row, column),
        }
    }

    /// Moves the selected cell, or with `extend` the far end of the
    /// selection, by rows and columns, skipping what is hidden.
    pub fn step(&mut self, rows: i64, columns: i64, extend: bool) {
        let (mut row, mut column) = self.selection.active;
        let last_row = self.rows().saturating_sub(1);
        let last_column = self.columns().saturating_sub(1);
        if rows != 0 {
            row = self.step_row(row, rows, last_row);
        }
        if columns != 0 {
            column = self.step_column(column, columns, last_column);
        }
        self.move_to(row, column, extend);
    }

    pub fn move_to(&mut self, row: Row, column: Column, extend: bool) {
        let row = row.min(self.rows().saturating_sub(1));
        let column = column.min(self.columns().saturating_sub(1));
        if extend {
            self.selection.active = (row, column);
            if self.selection.extent == Extent::All {
                self.selection.extent = Extent::Cells;
            }
        } else {
            let (row, column) = self.snap(row, column);
            self.selection = Selection::cell(row, column);
        }
        self.reveal(row, column);
    }

    fn step_row(&self, from: Row, by: i64, last: Row) -> Row {
        let mut row = from;
        let mut left = by.unsigned_abs();
        let mut hidden = 0;
        while left > 0 {
            row = if by > 0 {
                if row >= last {
                    break;
                }
                row + 1
            } else {
                if row == 0 {
                    break;
                }
                row - 1
            };
            if self.reachable(row) {
                left -= 1;
            } else {
                hidden += 1;
                if hidden > MOST_HIDDEN {
                    break;
                }
            }
        }
        if self.reachable(row) { row } else { from }
    }

    fn step_column(&self, from: Column, by: i64, last: Column) -> Column {
        let mut column = from;
        let mut left = by.unsigned_abs();
        let mut hidden = 0;
        while left > 0 {
            column = if by > 0 {
                if column >= last {
                    break;
                }
                column + 1
            } else {
                if column == 0 {
                    break;
                }
                column - 1
            };
            if self.column_width(column) > 0.0 {
                left -= 1;
            } else {
                hidden += 1;
                if hidden > MOST_HIDDEN {
                    break;
                }
            }
        }
        if self.column_width(column) > 0.0 {
            column
        } else {
            from
        }
    }

    /// How many rows a Page Up or Page Down moves.
    pub fn page_rows(&self) -> i64 {
        let frame = self.frame();
        frame
            .rows
            .len()
            .saturating_sub(frame.frozen_rows)
            .saturating_sub(1)
            .max(1) as i64
    }

    /// Adds up the numbers of the selection, when it is small and every cell
    /// of it is here.
    pub fn sums(&self) -> Option<Sums> {
        const MOST: u64 = 20_000;
        let area = self.area();
        if area.cells() > MOST {
            return None;
        }
        let mut sums = Sums {
            cells: area.cells(),
            numbers: 0,
            sum: 0.0,
        };
        for row in area.top..=area.bottom {
            for column in area.left..=area.right {
                if !self.cache.knows(row, column) {
                    return None;
                }
                let Some((block, cell)) = self.cache.cell(row, column) else {
                    continue;
                };
                if cell.kind == apochromatic_sheet::Kind::Number
                    && let Some(value) = text::parse_number(block.text(cell))
                {
                    sums.numbers += 1;
                    sums.sum += value;
                }
            }
        }
        Some(sums)
    }

    /// The selected cell as a spreadsheet names it.
    pub fn reference(&self) -> String {
        let (row, column) = self.selection.active;
        format!("{}{}", text::column_name(column), row + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewer(rows: Row, columns: Column) -> Viewer {
        let mut viewer = Viewer::new();
        viewer.shape = Shape {
            rows: Count::Exact(rows),
            columns,
            progress: 1.0,
        };
        viewer.size = Size::new(800.0, 26.0 * 11.0);
        viewer
    }

    #[test]
    fn scrolling_a_step_at_a_time_passes_rows() {
        let mut viewer = viewer(1000, 10);
        viewer.scroll_by(0.0, 26.0 * 5.0 + 10.0);
        assert_eq!((viewer.anchor.row, viewer.anchor.dy), (5, 10.0));
        viewer.scroll_by(0.0, -20.0);
        assert_eq!(viewer.anchor.row, 4);
        assert!((viewer.anchor.dy - 16.0).abs() < 1e-3);
        viewer.scroll_by(0.0, -1.0e6);
        assert_eq!((viewer.anchor.row, viewer.anchor.dy), (0, 0.0));
    }

    #[test]
    fn small_steps_scroll_by_whole_pixels_and_add_up() {
        let mut viewer = viewer(1000, 60);
        viewer.zoom = ZOOMS.iter().position(|zoom| *zoom > 1.0).unwrap_or(0);
        let start = |viewer: &Viewer| {
            let frame = viewer.frame();
            let row = frame.row(8).map_or(f32::NAN, |slot| slot.start);
            let column = frame.column(3).map_or(f32::NAN, |slot| slot.start);
            (row, column)
        };
        let from = start(&viewer);
        for step in 1..=300 {
            viewer.scroll_by(0.3, 0.3);
            let (row, column) = start(&viewer);
            let gone = step as f32 * 0.3;
            for moved in [from.0 - row, from.1 - column] {
                assert_eq!(moved.fract(), 0.0, "{step}");
                assert!((moved - gone).abs() < 0.51, "{moved} for {gone}");
            }
        }
    }

    #[test]
    fn the_end_of_the_sheet_is_a_full_screen() {
        let mut viewer = viewer(1000, 10);
        viewer.scroll_by(0.0, 1.0e9);
        let frame = viewer.frame();
        assert_eq!(frame.rows.last().map(|slot| slot.index), Some(999));
        let end = frame.rows.last().map_or(0.0, |slot| slot.end());
        assert!(end <= viewer.size.height + 0.01 && end > viewer.size.height - 26.0);
        assert_eq!(viewer.vertical_fraction(), 1.0);
    }

    #[test]
    fn the_scrollbar_lands_on_exact_rows_in_a_huge_sheet() {
        let mut viewer = viewer(26_000_000, 40);
        for target in [0u64, 1, 12_345_678, 25_999_990, 17] {
            viewer.scroll_to_row(target);
            let at = viewer.vertical_fraction();
            viewer.scroll_to_vertical_fraction(at);
            assert_eq!(viewer.anchor.row, target.min(viewer.last_anchor_row()));
        }
        viewer.scroll_to_vertical_fraction(0.5);
        let frame = viewer.frame();
        assert_eq!(frame.rows[0].index, viewer.anchor.row);
        assert!((viewer.anchor.row as i64 - 12_999_995).abs() < 20);
    }

    #[test]
    fn frozen_rows_and_columns_stay_while_the_rest_scrolls() {
        let mut viewer = viewer(1000, 100);
        viewer.set_layout(Arc::new(Layout {
            frozen: (2, 1),
            ..Layout::default()
        }));
        viewer.scroll_by(500.0, 26.0 * 40.0);
        let frame = viewer.frame();
        assert_eq!(frame.rows[0].index, 0);
        assert_eq!(frame.rows[1].index, 1);
        assert_eq!(frame.rows[2].index, 42);
        assert_eq!(frame.columns[0].index, 0);
        assert!(frame.columns[1].index > 1);
        assert_eq!(frame.row_at(frame.top + 5.0), Some(0));
        assert_eq!(frame.row_at(frame.scroll_top + 5.0), Some(42));
    }

    #[test]
    fn hidden_columns_take_no_room_and_are_stepped_over() {
        let mut viewer = viewer(10, 6);
        viewer.set_layout(Arc::new(Layout {
            widths: vec![(2..4, 0.0)],
            ..Layout::default()
        }));
        let frame = viewer.frame();
        let shown: Vec<_> = frame.columns.iter().map(|slot| slot.index).collect();
        assert_eq!(shown, [0, 1, 4, 5]);
        viewer.select_cell(0, 1);
        viewer.step(0, 1, false);
        assert_eq!(viewer.selection.active, (0, 4));
        viewer.step(0, -1, false);
        assert_eq!(viewer.selection.active, (0, 1));
    }

    #[test]
    fn merged_cells_are_found_and_stand_for_their_first_cell() {
        let mut viewer = viewer(100, 10);
        viewer.set_layout(Arc::new(Layout {
            merged: vec![
                Merged {
                    row: 5,
                    column: 2,
                    rows: 3,
                    columns: 2,
                },
                Merged {
                    row: 50,
                    column: 0,
                    rows: 1,
                    columns: 1,
                },
            ],
            ..Layout::default()
        }));
        assert!(viewer.merged.covering(7, 3).is_some());
        assert!(viewer.merged.covering(8, 3).is_none());
        assert!(viewer.merged.covering(50, 0).is_none());
        viewer.select_cell(7, 3);
        assert_eq!(viewer.selection.active, (5, 2));
    }

    #[test]
    fn selections_cover_cells_rows_columns_or_all() {
        let mut selection = Selection::cell(3, 4);
        selection.active = (1, 6);
        let area = selection.area(10, 8);
        assert_eq!((area.top, area.bottom, area.left, area.right), (1, 3, 4, 6));
        assert_eq!(area.cells(), 9);
        selection.extent = Extent::Rows;
        let rows = selection.area(10, 8);
        assert_eq!((rows.left, rows.right, rows.top, rows.bottom), (0, 7, 1, 3));
        selection.extent = Extent::Columns;
        let columns = selection.area(10, 8);
        assert_eq!((columns.top, columns.bottom), (0, 9));
        selection.extent = Extent::All;
        assert_eq!(selection.area(10, 8).cells(), 80);
    }

    #[test]
    fn column_widths_come_from_the_user_then_the_file_then_measuring() {
        let mut widths = Widths::default();
        widths.set_stated(
            &Layout {
                widths: vec![(1..3, 50.0)],
                ..Layout::default()
            },
            7.0,
        );
        assert_eq!(widths.get(0), DEFAULT_WIDTH);
        assert_eq!(widths.get(2), 50.0);
        widths.measure(0, 30.0);
        assert!(widths.get(0) >= MIN_AUTO && widths.get(0) <= MAX_AUTO);
        widths.measure(1, 300.0);
        assert_eq!(widths.get(1), 50.0, "the file's width is kept");
        widths.set(1, 70.0);
        assert_eq!(widths.get(1), 70.0);
        widths.measure(5, 5000.0);
        assert_eq!(widths.get(5), MAX_AUTO);
    }

    #[test]
    fn numbers_that_fit_their_column_in_excel_fit_here() {
        // The width Excel states for a column of `digits` digits, which has
        // five pixels more, in digits of `pixels`.
        let stated = |digits: f32, pixels: f32| (digits * pixels + 5.0) / pixels;
        for (font, points, pixels) in [
            ("Calibri", 11.0, 7.0),
            ("Calibri", 9.0, 6.0),
            ("Arial", 10.0, 7.0),
            ("Aptos Narrow", 11.0, 7.0),
            ("No Such Font", 12.0, 8.0),
        ] {
            let usual = UsualText {
                font: Some(font.into()),
                size: points * 96.0 / 72.0,
            };
            let mut viewer = viewer(100, 10);
            viewer.default_style = Arc::new(Resolved::new(Style::default(), Some(&usual)));
            let layout = |digits| Layout {
                widths: vec![(0..1, stated(digits, pixels) * 7.0)],
                digit_width: Some(7.0),
                text: Some(usual.clone()),
                ..Layout::default()
            };
            viewer.set_layout(Arc::new(layout(8.0)));
            let before = viewer.widths.get(0);
            let width = viewer.default_style.width("12345678");
            viewer.widths.require(0, width, true);
            assert!(viewer.widths.get(0) <= before + 1.0, "{font} {points}");
            let width = viewer.default_style.width("1234567890");
            viewer.widths.require(0, width, true);
            assert!(viewer.widths.get(0) > before + 5.0, "{font} {points}");
        }
    }

    #[test]
    fn numbers_get_the_room_they_need() {
        let mut widths = Widths::default();
        widths.set_stated(
            &Layout {
                widths: vec![(1..3, 50.0), (4..5, 0.0)],
                ..Layout::default()
            },
            7.0,
        );
        assert!(!widths.require(1, 100.0, true));
        assert_eq!(widths.get(1), 118.0);
        // A longer one met while scrolling waits, then grows from there.
        assert!(widths.require(1, 200.0, false));
        assert_eq!(widths.get(1), 118.0);
        widths.start_growing();
        widths.grow_to(0.5);
        assert_eq!(widths.get(1), 168.0);
        widths.finish_growing();
        assert_eq!(widths.get(1), 218.0);
        assert!(!widths.has_wishes());
        widths.require(1, 9000.0, true);
        assert_eq!(widths.get(1), MAX_AUTO);
        // Hidden columns stay hidden, and a person's width is theirs.
        widths.require(4, 100.0, true);
        assert_eq!(widths.get(4), 0.0);
        widths.set(2, 40.0);
        assert!(!widths.require(2, 100.0, false));
        assert_eq!(widths.get(2), 40.0);
    }

    #[test]
    fn a_header_row_is_shown_once_and_still_reached() {
        let mut viewer = viewer(100, 5);
        viewer.set_layout(Arc::new(Layout {
            header: true,
            frozen: (1, 0),
            ..Layout::default()
        }));
        let frame = viewer.frame();
        assert_eq!(frame.rows[0].index, 1);
        assert_eq!(frame.rows[0].start, frame.top);
        assert_eq!(viewer.vertical_fraction(), 0.0);
        viewer.select_cell(1, 2);
        viewer.step(-1, 0, false);
        assert_eq!(viewer.selection.active, (0, 2));
        viewer.step(1, 0, false);
        assert_eq!(viewer.selection.active, (1, 2));
        // Whole columns are copied with their names.
        viewer.selection.extent = Extent::Columns;
        assert_eq!(viewer.area().top, 0);
    }

    #[test]
    fn keys_move_the_selection_and_scroll_it_into_view() {
        let mut viewer = viewer(1000, 10);
        viewer.step(30, 0, false);
        assert_eq!(viewer.selection.active, (30, 0));
        let frame = viewer.frame();
        let slot = frame.row(30).expect("the row is on screen");
        assert!(slot.end() <= viewer.size.height + 0.01);
        viewer.step(-1000, 0, false);
        assert_eq!(viewer.selection.active, (0, 0));
        assert_eq!(viewer.anchor.row, 0);
        viewer.step(2, 2, true);
        assert_eq!(viewer.selection.anchor, (0, 0));
        assert_eq!(viewer.area().cells(), 9);
    }
}
