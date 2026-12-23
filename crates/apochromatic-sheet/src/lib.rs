//! Sheets of any size, read from disk as they are looked at. See
//! `docs/decisions/0003-spreadsheets.md`.
//!
//! Nothing here knows of the interface. Every call that reads the file may
//! take milliseconds, so it belongs on a worker thread.

mod block;
mod delimited;
mod encoding;
mod excel;
mod marks;
mod numbers;
mod parquet;
mod records;
mod source;
mod spss;
mod stata;
mod style;
#[cfg(test)]
mod testing;
mod values;

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub use block::{Block, Cell, Kind};
pub use delimited::{DelimitedOptions, Encoding, open_delimited};
pub use excel::{SheetInfo, SheetKind, Unshown, Visibility, Workbook, open_workbook};
pub use numbers::{NumbersBook, open_numbers};
pub use parquet::open_parquet;
pub use spss::{open_por, open_sav};
pub use stata::open_dta;
pub use style::{Align, Borders, Edge, Rgb, Style, StyleId, VerticalAlign};

/// Rows are counted from 0. Excel stops at 1,048,576; text files do not.
pub type Row = u64;
pub type Column = u32;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    /// The file is not what it claims to be, or is damaged.
    Damaged(String),
    /// A kind of file, or a feature of one, that is not read.
    Unsupported(String),
    /// The file was changed by another program after it was opened, so what is
    /// known about it no longer holds.
    Changed,
    Cancelled,
}

pub type Result<T> = std::result::Result<T, Error>;

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => error.fmt(formatter),
            Self::Damaged(what) | Self::Unsupported(what) => formatter.write_str(what),
            Self::Changed => formatter.write_str("the file has changed"),
            Self::Cancelled => formatter.write_str("cancelled"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// How many rows there are, as far as is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Count {
    /// From the part read so far and the size of the file.
    Estimate(Row),
    Exact(Row),
}

impl Count {
    pub fn rows(self) -> Row {
        match self {
            Self::Estimate(rows) | Self::Exact(rows) => rows,
        }
    }
}

/// What the grid needs to know before it has any rows.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub rows: Count,
    pub columns: Column,
    /// How much of the file has been read, from 0 to 1.
    pub progress: f32,
}

/// The arrangement the file asks for. Sizes are logical pixels at 100%.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layout {
    /// Widths the file states, as `(columns, width)` in order. Others are
    /// measured from what is on screen. A width of 0 hides the columns.
    pub widths: Vec<(Range<Column>, f32)>,
    /// Set where the file counts widths in digits of its usual font: how wide
    /// a digit was taken to be, as nothing here knows the font.
    pub digit_width: Option<f32>,
    /// The text of cells with no look of their own, where the file says.
    pub text: Option<UsualText>,
    /// The width of the columns not in `widths`, and the height of rows that
    /// state none, where the file says so.
    pub column_width: Option<f32>,
    pub row_height: Option<f32>,
    /// Rows and columns that stay in place while the rest scrolls.
    pub frozen: (Row, Column),
    /// The first row names the columns.
    pub header: bool,
    pub right_to_left: bool,
    pub grid_lines: bool,
    /// Cells joined into one, by their first cell and their size.
    pub merged: Vec<Merged>,
    /// What the file says of each column, for datasets, whose names are not a
    /// row. Empty for text and Excel files. Shown in place of A, B, C.
    pub fields: Arc<[Field]>,
}

/// The usual text of a workbook.
#[derive(Debug, Clone, PartialEq)]
pub struct UsualText {
    /// As in [`Style::font`].
    pub font: Option<Arc<str>>,
    /// In logical pixels at 100%.
    pub size: f32,
}

/// A named column of a dataset.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    /// The longer description some files keep beside the name, or empty.
    pub label: String,
    /// What the column holds, in a few words, such as `timestamp, UTC`.
    pub kind: String,
}

/// A sheet of a file and what the file calls it.
#[derive(Clone)]
pub struct NamedSheet {
    pub name: String,
    pub sheet: Arc<dyn Sheet>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Merged {
    pub row: Row,
    pub column: Column,
    pub rows: u32,
    pub columns: u32,
}

/// The longest text [`Sheet::read_whole`] gives for a cell, in characters.
pub const WHOLE_CHARS: usize = 1 << 20;

/// One cell in full, for reading it on its own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Detail {
    /// What the cell shows, past where [`Sheet::read`] cuts it.
    pub text: String,
    pub kind: Kind,
    /// The value as the file stores it, where it shows as something else.
    pub raw: Option<String>,
    /// With its equals sign.
    pub formula: Option<String>,
}

/// Stops work that is no longer wanted. Clones share one state.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// For `?` at the points where long work may stop.
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Text to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    pub match_case: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hit {
    pub row: Row,
    pub column: Column,
}

/// One sheet. Its methods may be called from several threads at once.
pub trait Sheet: Send + Sync {
    /// Cheap; asked for on every frame while the map grows.
    fn shape(&self) -> Shape;

    /// May gain merged cells while the map grows.
    fn layout(&self) -> Arc<Layout>;

    /// The style a cell names. Unknown ids give the default.
    fn style(&self, id: StyleId) -> Style;

    /// Reads the whole sheet once to complete the map, calling `progress` a
    /// few times a second. Rows can be read meanwhile. The caller runs this
    /// once, on a thread of its own.
    fn map(&self, cancel: &Cancel, progress: &mut dyn FnMut(&Shape)) -> Result<()>;

    /// Fills `block`, whose memory is used again, with the cells of `rows`
    /// that lie in `columns`. Rows past the end are left out. A row not yet
    /// in the map is found by reading on from the last one that is.
    fn read(
        &self,
        rows: Range<Row>,
        columns: Range<Column>,
        cancel: &Cancel,
        block: &mut Block,
    ) -> Result<()>;

    /// The same as [`Sheet::read`] for a sheet that cuts long cells there, but
    /// with up to [`WHOLE_CHARS`] of each, for copying and exporting.
    fn read_whole(
        &self,
        rows: Range<Row>,
        columns: Range<Column>,
        cancel: &Cancel,
        block: &mut Block,
    ) -> Result<()> {
        self.read(rows, columns, cancel, block)
    }

    /// One cell in full. A place with nothing in it gives empty text.
    fn detail(&self, row: Row, column: Column, cancel: &Cancel) -> Result<Detail> {
        let mut block = Block::default();
        let (next_row, next_column) = (row.saturating_add(1), column.saturating_add(1));
        self.read_whole(row..next_row, column..next_column, cancel, &mut block)?;
        Ok(block
            .row(row)
            .first()
            .map_or_else(Detail::default, |cell| Detail {
                text: block.text(cell).to_owned(),
                kind: cell.kind,
                ..Detail::default()
            }))
    }

    /// Calls `found` with every match, in order of rows and then columns.
    /// It searches what is shown, not what is stored.
    fn find(&self, query: &Query, cancel: &Cancel, found: &mut dyn FnMut(&[Hit])) -> Result<()>;
}
