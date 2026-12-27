//! CSV, TSV and other text with a separator. See
//! `docs/decisions/0003-spreadsheets.md`.
//!
//! The file is never held in memory. Opening reads 64 KB to tell how the file
//! is written. [`Sheet::map`] then reads the whole file once, in parts at the
//! same time, to find where every 1,024th row starts (`map`). A read starts
//! at the nearest of those places and reads only as far as the rows it was
//! asked for (`cursor`), so its cost depends on the rows and columns wanted
//! and not on the size of the file. The rules for where rows end are in
//! `machine`, and are the same wherever the file is read from.
//!
//! What a cell shows is the text as stored: nothing is trimmed, quotes are
//! removed and doubled quotes made single. A cell of more than 1,024
//! characters is cut there and ends in `…`, except in [`Sheet::read_whole`].

mod cursor;
mod dialect;
mod find;
mod machine;
mod map;
#[cfg(test)]
mod tests;
mod text;

use std::ops::Range;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use cursor::{Cursor, Format, Scratch};
use map::{Map, Tuning};
pub use text::Encoding;
use text::Sink;
pub(crate) use text::{CELL_CHARS, CUT, Matcher};

use crate::{
    Block, Cancel, Column, Count, Error, Hit, Layout, Query, Result, Row, Shape, Sheet, Style,
    StyleId, WHOLE_CHARS, source::Source,
};

/// What to take as given instead of working it out from the file.
#[derive(Debug, Clone, Default)]
pub struct DelimitedOptions {
    /// One ASCII character other than a quote or a line end.
    pub separator: Option<u8>,
    pub encoding: Option<Encoding>,
    /// Whether the first row names the columns.
    pub header: Option<bool>,
}

/// Opens the file as a sheet. The first rows can be read at once; call
/// [`Sheet::map`] on a thread of its own to learn how many there are.
pub fn open_delimited(path: &Path, options: DelimitedOptions) -> Result<Arc<dyn Sheet>> {
    Ok(Arc::new(DelimitedSheet::open(
        path,
        &options,
        Tuning::standard(),
    )?))
}

/// How far into a first row that outgrows the sample its fields are counted
/// at open, in units.
const WIDTH_BUDGET: u64 = 8 << 20;

pub(super) struct DelimitedSheet {
    source: Source,
    f: Format,
    tuning: Tuning,
    map: Map,
    layout: Arc<Layout>,
    /// The widest row seen so far.
    columns: AtomicU32,
    /// Rows and bytes of the sample read at open, to estimate the rows with.
    sample: (u64, u64),
    scratch: Mutex<Vec<Scratch>>,
    building: Mutex<()>,
}

impl DelimitedSheet {
    pub(super) fn open(path: &Path, options: &DelimitedOptions, tuning: Tuning) -> Result<Self> {
        let source = Source::open(path)?;
        let len = source.len();
        let mut sample =
            vec![0; usize::try_from(len).map_or(dialect::SAMPLE, |n| n.min(dialect::SAMPLE))];
        let got = source.read_at(0, &mut sample)?;
        sample.truncate(got);
        if let Some(separator) = options.separator
            && (!separator.is_ascii() || matches!(separator, b'"' | b'\r' | b'\n'))
        {
            return Err(Error::Unsupported(
                "the separator must be one plain character".into(),
            ));
        }
        let found = dialect::detect(&sample, len <= dialect::SAMPLE as u64, options);
        let unit = found.encoding.unit();
        let data_start = found.data_start.min(len);
        let f = Format {
            encoding: found.encoding,
            unit,
            data_start,
            data_end: data_start + (len - data_start) / unit * unit,
            separator: found.separator,
            cap: tuning.cap,
        };
        let tuning = tuning.for_input(f, &sample);
        let mut columns = found.columns.max(1);
        if found.sample_rows == 0 && len > dialect::SAMPLE as u64 {
            // The first row is longer than the sample, so its width is not
            // known yet. Count it, without reading all of a very long one.
            let mut scratch = Scratch::default();
            let mut cursor = Cursor::new(&source, f, f.offset(0), &mut scratch);
            columns = columns.max(cursor.count_fields(WIDTH_BUDGET).unwrap_or(0));
        }
        let layout = Layout {
            header: found.header,
            frozen: (Row::from(found.header), 0),
            grid_lines: true,
            ..Layout::default()
        };
        let sheet = Self {
            source,
            f,
            tuning,
            map: Map::new(data_start),
            layout: Arc::new(layout),
            columns: AtomicU32::new(columns),
            sample: (found.sample_rows, found.sample_bytes),
            scratch: Mutex::new(Vec::new()),
            building: Mutex::new(()),
        };
        // A file of one part is mapped before anyone asks.
        if f.units() <= tuning.part {
            sheet.map(&Cancel::default(), &mut |_| {})?;
        }
        Ok(sheet)
    }

    fn take_scratch(&self) -> Scratch {
        self.scratch
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop()
            .unwrap_or_default()
    }

    fn give_scratch(&self, scratch: Scratch) {
        let mut pool = self.scratch.lock().unwrap_or_else(PoisonError::into_inner);
        // As many as threads read at once; more would be memory kept for nothing.
        if pool.len() < 16 {
            pool.push(scratch);
        }
    }

    fn read_rows(
        &self,
        scratch: &mut Scratch,
        rows: &Range<Row>,
        columns: &Range<Column>,
        limit: usize,
        cancel: &Cancel,
        block: &mut Block,
    ) -> Result<()> {
        let mark = self.map.nearest(rows.start);
        let mut sink = match scratch.sink.take() {
            Some(sink) if sink.limit() == limit => sink,
            _ => Sink::new(limit),
        };
        let mut cursor = Cursor::new(&self.source, self.f, mark.offset, scratch);
        let mut row = mark.row;
        let result = (|| {
            while row < rows.start {
                if row.is_multiple_of(256) {
                    cancel.check()?;
                }
                if !cursor.skip_row()? {
                    return Ok(());
                }
                row += 1;
            }
            while row < rows.end && cursor.row_ready()? {
                if row.is_multiple_of(64) {
                    cancel.check()?;
                }
                let known = self.columns.load(Ordering::Relaxed);
                let count_all = columns.end >= known;
                let seen = cursor.read_row(row, columns, count_all, &mut sink, block)?;
                if count_all {
                    self.columns.fetch_max(seen, Ordering::Relaxed);
                }
                row += 1;
            }
            Ok(())
        })();
        // A larger one held long cells, which is memory not to keep.
        if limit == CELL_CHARS {
            scratch.sink = Some(sink);
        }
        block.finish(row);
        result
    }

    fn read_to(
        &self,
        rows: Range<Row>,
        columns: Range<Column>,
        limit: usize,
        cancel: &Cancel,
        block: &mut Block,
    ) -> Result<()> {
        block.begin(rows.start);
        self.source.check()?;
        if rows.is_empty() || columns.is_empty() {
            block.finish(rows.start);
            return Ok(());
        }
        let mut scratch = self.take_scratch();
        let result = self.read_rows(&mut scratch, &rows, &columns, limit, cancel, block);
        self.give_scratch(scratch);
        result
    }

    fn estimate(&self) -> Row {
        let data = self.f.data_end - self.f.data_start;
        let ended = self.map.rows_ended();
        let seen = self.map.scanned().saturating_sub(self.f.data_start);
        let rows = if ended > 0 && seen > 0 {
            u128::from(ended) * u128::from(data) / u128::from(seen)
        } else if self.sample.1 > 0 {
            u128::from(self.sample.0) * u128::from(data) / u128::from(self.sample.1)
        } else {
            0
        };
        // A file with data has a row, and the map may know of more already.
        let floor = ended + u64::from(data > 0);
        u64::try_from(rows).unwrap_or(u64::MAX).max(floor)
    }
}

impl Sheet for DelimitedSheet {
    fn shape(&self) -> Shape {
        let data = self.f.data_end - self.f.data_start;
        let (rows, progress) = match self.map.total() {
            Some(total) => (Count::Exact(total), 1.0),
            None => {
                let seen = self.map.scanned().saturating_sub(self.f.data_start);
                (
                    Count::Estimate(self.estimate()),
                    seen as f32 / data.max(1) as f32,
                )
            }
        };
        Shape {
            rows,
            columns: self.columns.load(Ordering::Relaxed),
            progress,
        }
    }

    fn layout(&self) -> Arc<Layout> {
        Arc::clone(&self.layout)
    }

    fn style(&self, _id: StyleId) -> Style {
        Style::default()
    }

    fn map(&self, cancel: &Cancel, progress: &mut dyn FnMut(&Shape)) -> Result<()> {
        let _building = self.building.lock().unwrap_or_else(PoisonError::into_inner);
        if self.map.total().is_some() {
            return Ok(());
        }
        self.source.check()?;
        map::build(
            &self.source,
            self.f,
            self.tuning,
            &self.map,
            cancel,
            &mut || {
                progress(&self.shape());
            },
        )?;
        self.source.check()?;
        progress(&self.shape());
        Ok(())
    }

    fn read(
        &self,
        rows: Range<Row>,
        columns: Range<Column>,
        cancel: &Cancel,
        block: &mut Block,
    ) -> Result<()> {
        self.read_to(rows, columns, CELL_CHARS, cancel, block)
    }

    fn read_whole(
        &self,
        rows: Range<Row>,
        columns: Range<Column>,
        cancel: &Cancel,
        block: &mut Block,
    ) -> Result<()> {
        self.read_to(rows, columns, WHOLE_CHARS, cancel, block)
    }

    fn find(&self, query: &Query, cancel: &Cancel, found: &mut dyn FnMut(&[Hit])) -> Result<()> {
        self.source.check()?;
        self.find_hits(query, cancel, found)
    }
}
