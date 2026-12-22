//! Datasets stored row after row, as SPSS and Stata do. A reader says how the
//! bytes of a row are found and what a cell in them shows; the rest of what a
//! sheet does is here.

use std::ops::Range;
use std::sync::Arc;

use crate::delimited::Matcher;
use crate::source::Source;
use crate::values::{cut, in_parallel, workers};
use crate::{
    Block, Cancel, Column, Count, Error, Field, Hit, Kind, Layout, Query, Result, Row, Shape,
    Sheet, Style, StyleId,
};

/// Bytes of rows read at a time, about.
pub(crate) const CHUNK: usize = 256 << 10;

pub(crate) trait Records: Send + Sync {
    fn source(&self) -> &Source;

    fn fields(&self) -> Vec<Field>;

    /// Bytes of a row as `rows` hands it over.
    fn width(&self) -> usize;

    fn count(&self) -> Count;

    /// How much of the file has been looked through, from 0 to 1.
    fn progress(&self) -> f32 {
        1.0
    }

    /// Finds where rows are, if that takes reading the file.
    fn map(&self, _cancel: &Cancel, _tick: &mut dyn FnMut()) -> Result<()> {
        Ok(())
    }

    /// What to say if there are fewer rows than there should be, once they are
    /// counted.
    fn shortfall(&self) -> Option<String> {
        None
    }

    /// Calls `each` with the rows of `rows` in order and returns the row after
    /// the last there is.
    fn rows(
        &self,
        rows: Range<Row>,
        cancel: &Cancel,
        each: &mut dyn FnMut(Row, &[u8]) -> Result<()>,
    ) -> Result<Row>;

    /// Writes the text of a cell. `row` has `width` bytes.
    fn write(&self, column: usize, row: &[u8], out: &mut String) -> Result<Kind>;

    /// Rows searched as one piece, best begun where a mark is.
    fn piece(&self) -> u64 {
        (4 << 20) / self.width().max(1) as u64 + 1
    }
}

pub(crate) fn too_few(rows: u64, said: u64) -> String {
    format!("the file is damaged: it should have {said} rows and has {rows}")
}

/// The rows of a file where each has `width` bytes and the first is at
/// `start`. All of `rows` are known to be there.
pub(crate) fn fixed_rows(
    source: &Source,
    start: u64,
    width: usize,
    rows: Range<Row>,
    cancel: &Cancel,
    each: &mut dyn FnMut(Row, &[u8]) -> Result<()>,
) -> Result<Row> {
    let mut bytes = Vec::new();
    let mut row = rows.start;
    while row < rows.end {
        cancel.check()?;
        let count = (rows.end - row).min((CHUNK / width.max(1)).max(1) as u64);
        bytes.resize(count as usize * width, 0);
        let at = start + row * width as u64;
        if source.read_at(at, &mut bytes)? != bytes.len() {
            return Err(Error::Changed);
        }
        for bytes in bytes.chunks_exact(width.max(1)) {
            each(row, bytes)?;
            row += 1;
        }
    }
    Ok(rows.end)
}

pub(crate) struct RecordSheet<R> {
    records: R,
    layout: Arc<Layout>,
}

impl<R: Records> RecordSheet<R> {
    pub fn new(records: R) -> Self {
        let layout = Layout {
            grid_lines: true,
            fields: records.fields().into(),
            ..Layout::default()
        };
        Self {
            layout: Arc::new(layout),
            records,
        }
    }

    fn search(
        &self,
        rows: Range<Row>,
        matcher: &Matcher,
        cancel: &Cancel,
    ) -> Result<(Vec<Hit>, Row)> {
        let mut hits = Vec::new();
        let (mut text, mut folded) = (String::new(), String::new());
        let end = self.records.rows(rows, cancel, &mut |row, bytes| {
            for column in 0..self.layout.fields.len() {
                text.clear();
                self.records.write(column, bytes, &mut text)?;
                cut(&mut text, 0);
                if matcher.is_match(&text, &mut folded) {
                    hits.push(Hit {
                        row,
                        column: column as Column,
                    });
                }
            }
            Ok(())
        })?;
        Ok((hits, end))
    }
}

impl<R: Records> Sheet for RecordSheet<R> {
    fn shape(&self) -> Shape {
        Shape {
            rows: self.records.count(),
            columns: Column::try_from(self.layout.fields.len()).unwrap_or(Column::MAX),
            progress: self.records.progress(),
        }
    }

    fn layout(&self) -> Arc<Layout> {
        Arc::clone(&self.layout)
    }

    fn style(&self, _id: StyleId) -> Style {
        Style::default()
    }

    fn map(&self, cancel: &Cancel, progress: &mut dyn FnMut(&Shape)) -> Result<()> {
        self.records.source().check()?;
        self.records.map(cancel, &mut || progress(&self.shape()))?;
        progress(&self.shape());
        // The rows there are can still be read.
        self.records
            .shortfall()
            .map_or(Ok(()), |what| Err(Error::Damaged(what)))
    }

    fn read(
        &self,
        rows: Range<Row>,
        columns: Range<Column>,
        cancel: &Cancel,
        block: &mut Block,
    ) -> Result<()> {
        block.begin(rows.start);
        self.records.source().check()?;
        let columns = columns.start..columns.end.min(self.layout.fields.len() as Column);
        let mut failure = None;
        let start = rows.start;
        let end = self.records.rows(rows, cancel, &mut |row, bytes| {
            for column in columns.clone() {
                block.push_with(row, column, |out| {
                    let from = out.len();
                    let kind = match self.records.write(column as usize, bytes, out) {
                        Ok(kind) => kind,
                        // One value that cannot be read is no reason to show
                        // nothing.
                        Err(Error::Damaged(what)) => {
                            out.truncate(from);
                            out.push_str("cannot be read: ");
                            out.push_str(&what);
                            Kind::Error
                        }
                        Err(error) => {
                            failure = Some(error);
                            Kind::Error
                        }
                    };
                    cut(out, from);
                    kind
                });
            }
            failure.take().map_or(Ok(()), Err)
        })?;
        block.finish(end.max(start));
        Ok(())
    }

    fn find(&self, query: &Query, cancel: &Cancel, found: &mut dyn FnMut(&[Hit])) -> Result<()> {
        self.records.source().check()?;
        let Some(matcher) = Matcher::new(&query.text, query.match_case, false) else {
            return Ok(());
        };
        let piece = self.records.piece();
        let threads = workers();
        let mut start = 0;
        loop {
            // A few pieces for each thread, then their hits, in order. While
            // the number of rows is not known the end is found on the way.
            let mut count = threads * 2;
            if let Count::Exact(rows) = self.records.count() {
                let left = rows.saturating_sub(start).div_ceil(piece);
                count = count.min(left.max(1) as usize);
            }
            let results = in_parallel(count, threads, cancel, |at| {
                let from = start + at as u64 * piece;
                match self.records.count() {
                    Count::Exact(rows) if from >= rows => Ok((Vec::new(), from)),
                    _ => match self.search(from..from + piece, &matcher, cancel) {
                        // A value that cannot be read holds nothing to find.
                        Err(Error::Damaged(_)) => Ok((Vec::new(), from + piece)),
                        other => other,
                    },
                }
            })?;
            for (hits, _) in &results {
                for batch in hits.chunks(4096) {
                    found(batch);
                }
            }
            start += count as u64 * piece;
            let last = matches!(self.records.count(), Count::Exact(rows) if rows <= start);
            if last || results.last().is_none_or(|(_, end)| *end < start) {
                return Ok(());
            }
        }
    }
}
