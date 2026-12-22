//! What the two binary formats share: `.xls` (BIFF, Excel 5 to 2003) and
//! `.xlsb` (BIFF12). Both are lists of records, each with a kind and a size.
//! They differ in how those two are written and in what each kind holds.
//!
//! The scanner here does for them what `scan` does for XML: it cuts a sheet
//! into rows, for the same sinks. Written after Microsoft's descriptions,
//! MS-XLS and MS-XLSB.

use std::collections::BTreeMap;

use super::cells::Content;
use super::scan::{Body, Flow, MAX_COLUMNS, MAX_ROWS, RowHead, Sink};
use super::{xls, xlsb};
use crate::encoding::Text;
use crate::{Column, Error, Result, Row};

/// How a sheet and the shared strings are written.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Dialect {
    Xml,
    Xlsb,
    /// With the character set of the texts for Excel 5 and 95, which did not
    /// use Unicode.
    Xls(Option<Text>),
}

/// A row of 256 cells of long text, or of 16,384, is some megabytes.
const MAX_PENDING: usize = 64 << 20;

pub(crate) struct Record<'a> {
    pub kind: u16,
    pub data: &'a [u8],
    /// Where the next one begins.
    pub end: usize,
}

/// The record at `at`; none if `buf` does not hold all of it.
pub(crate) fn record(buf: &[u8], at: usize, dialect: Dialect) -> Option<Record<'_>> {
    let rest = buf.get(at..)?;
    let (kind, size, head) = match dialect {
        Dialect::Xlsb => {
            let first = *rest.first()?;
            let (kind, mut head) = if first < 0x80 {
                (u16::from(first), 1)
            } else {
                let second = *rest.get(1)?;
                (u16::from(first & 0x7F) | (u16::from(second & 0x7F) << 7), 2)
            };
            let mut size = 0_usize;
            for part in 0..4 {
                let byte = *rest.get(head)?;
                head += 1;
                size |= usize::from(byte & 0x7F) << (7 * part);
                if byte < 0x80 {
                    break;
                }
            }
            (kind, size, head)
        }
        _ => {
            let head = rest.first_chunk::<4>()?;
            let kind = u16::from_le_bytes([head[0], head[1]]);
            (kind, usize::from(u16::from_le_bytes([head[2], head[3]])), 4)
        }
    };
    Some(Record {
        kind,
        data: rest.get(head..head + size)?,
        end: at + head + size,
    })
}

pub(crate) fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

pub(crate) fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

pub(crate) fn f64_at(data: &[u8], at: usize) -> Option<f64> {
    Some(f64::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

/// A number in four bytes: a whole one or the front of a float, either of
/// them times 100 or not.
pub(crate) fn rk(value: u32) -> f64 {
    let number = if value & 2 != 0 {
        f64::from(value as i32 >> 2)
    } else {
        f64::from_bits(u64::from(value & !3) << 32)
    };
    if value & 1 != 0 {
        number / 100.0
    } else {
        number
    }
}

/// Appends UTF-16 text.
pub(crate) fn wide(bytes: &[u8], out: &mut String) {
    let units = bytes
        .as_chunks()
        .0
        .iter()
        .map(|&two| u16::from_le_bytes(two));
    for unit in char::decode_utf16(units) {
        out.push(unit.unwrap_or(char::REPLACEMENT_CHARACTER));
    }
}

/// Appends UTF-16 text whose upper bytes, all 0, are left out.
pub(crate) fn narrow(bytes: &[u8], out: &mut String) {
    match std::str::from_utf8(bytes) {
        Ok(text) if text.is_ascii() => out.push_str(text),
        _ => out.extend(bytes.iter().map(|&byte| char::from(byte))),
    }
}

pub(crate) fn error_name(code: u8) -> &'static str {
    match code {
        0x00 => "#NULL!",
        0x07 => "#DIV/0!",
        0x0F => "#VALUE!",
        0x17 => "#REF!",
        0x1D => "#NAME?",
        0x24 => "#NUM!",
        0x2A => "#N/A",
        0x2B => "#GETTING_DATA",
        _ => "#ERROR!",
    }
}

/// A cell in either format.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Cell<'a> {
    pub column: Column,
    pub style: u32,
    pub content: Content<'a>,
}

/// The cells of a row, whose records are `body`.
pub(crate) struct Cells<'a> {
    pub body: &'a [u8],
    pub at: usize,
    pub dialect: Dialect,
    /// The cells left in a record that holds several.
    pub many: Option<xls::Many<'a>>,
}

impl<'a> Iterator for Cells<'a> {
    type Item = Cell<'a>;

    fn next(&mut self) -> Option<Cell<'a>> {
        match self.dialect {
            Dialect::Xlsb => xlsb::next_cell(self),
            _ => xls::next_cell(self),
        }
    }
}

/// What a record in a sheet is for.
pub(crate) enum Role {
    /// Says how a row looks: its number and that. Its cells may follow later.
    Row(Row, Look),
    /// The first or only record of a cell in this row.
    Cell(Row),
    /// The rows are over.
    End,
    Other,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Look {
    /// In points.
    pub height: Option<f32>,
    pub custom_height: bool,
    pub hidden: bool,
    /// Where the scanner can start again, or 0.
    pub offset: u64,
}

pub(crate) struct Scanner {
    dialect: Dialect,
    /// Rows that were described and whose cells have not come yet. `.xls`
    /// describes up to 32 rows at once.
    waiting: BTreeMap<Row, Look>,
    last_row: Option<Row>,
    done: bool,
    /// The file ends before the rows do.
    cut: bool,
}

impl Scanner {
    /// Starts at the first row, or where one was said to begin.
    pub(crate) fn new(dialect: Dialect, first: Row) -> Self {
        Self {
            dialect,
            waiting: BTreeMap::new(),
            last_row: first.checked_sub(1),
            done: false,
            cut: false,
        }
    }

    pub(crate) fn is_done(&self) -> bool {
        self.done
    }

    pub(crate) fn is_cut(&self) -> bool {
        self.cut
    }

    /// Like that of `scan::Scanner`.
    pub(crate) fn feed<S: Sink>(
        &mut self,
        buf: &[u8],
        base: u64,
        last: bool,
        sink: &mut S,
    ) -> Result<(usize, bool)> {
        let mut at = 0;
        // Where the records of the row in hand begin.
        let mut open: Option<(Row, usize)> = None;
        while !self.done {
            let next = record(buf, at, self.dialect);
            let role = match &next {
                Some(record) => match self.dialect {
                    Dialect::Xlsb => xlsb::role(record, open.map(|(row, _)| row)),
                    _ => xls::role(record),
                },
                // What is cut off at the very end is given up.
                None if last => {
                    self.cut = true;
                    Role::End
                }
                None => {
                    let used = open.map_or(at, |(_, start)| start);
                    if buf.len() - used > MAX_PENDING {
                        return Err(Error::Damaged(
                            "a sheet holds a row that is too large".into(),
                        ));
                    }
                    return Ok((used, false));
                }
            };
            let same = match role {
                Role::Cell(row) => open.is_some_and(|(open, _)| open == row),
                Role::Other => true,
                _ => false,
            };
            if !same && let Some((row, start)) = open.take() {
                let body = &buf[start..at];
                if self.row(row, body, base + start as u64, sink) == Flow::Stop {
                    return Ok((start, true));
                }
            }
            match role {
                Role::Row(row, mut look) => {
                    let own = matches!(self.dialect, Dialect::Xlsb);
                    // Only where a group begins is all of it still to come.
                    if own || self.waiting.is_empty() {
                        look.offset = base + at as u64;
                    }
                    if row < MAX_ROWS && self.last_row.is_none_or(|last| row > last) {
                        self.waiting.insert(row, look);
                    }
                    if own {
                        open = Some((row, at));
                    }
                }
                Role::Cell(row) if open.is_none() => open = Some((row, at)),
                Role::End => {
                    self.done = true;
                    let rest = std::mem::take(&mut self.waiting);
                    if self.describe(rest, sink) == Flow::Stop {
                        return Ok((at, true));
                    }
                    if let Dialect::Xlsb = self.dialect {
                        return self.tail(buf, next.map_or(buf.len(), |r| r.end), sink);
                    }
                }
                _ => {}
            }
            at = next.map_or(buf.len(), |record| record.end);
        }
        if let Dialect::Xlsb = self.dialect {
            return self.tail(buf, 0, sink);
        }
        Ok((buf.len(), false))
    }

    /// Merged cells and the like, which `.xlsb` lists after the rows.
    fn tail<S: Sink>(&mut self, buf: &[u8], from: usize, sink: &mut S) -> Result<(usize, bool)> {
        self.done = true;
        let mut at = from;
        while let Some(record) = record(buf, at, self.dialect) {
            sink.record(record.kind, record.data);
            at = record.end;
        }
        if buf.len() - at > MAX_PENDING {
            return Err(Error::Damaged("a sheet holds a record too large".into()));
        }
        Ok((at, false))
    }

    /// Hands on rows without cells.
    fn describe<S: Sink>(&mut self, rows: BTreeMap<Row, Look>, sink: &mut S) -> Flow {
        for (row, look) in rows {
            self.last_row = Some(row);
            if sink.row(&self.head(row, look, &[])) == Flow::Stop {
                return Flow::Stop;
            }
        }
        Flow::Continue
    }

    fn head<'a>(&self, row: Row, look: Look, body: &'a [u8]) -> RowHead<'a> {
        RowHead {
            row,
            height: look.height,
            custom_height: look.custom_height,
            hidden: look.hidden,
            offset: look.offset,
            body: Body::Binary(body, self.dialect),
        }
    }

    fn row<S: Sink>(&mut self, row: Row, body: &[u8], at: u64, sink: &mut S) -> Flow {
        if row >= MAX_ROWS || self.last_row.is_some_and(|last| row <= last) {
            return Flow::Continue;
        }
        let rest = self.waiting.split_off(&row);
        let before = std::mem::replace(&mut self.waiting, rest);
        if self.describe(before, sink) == Flow::Stop {
            return Flow::Stop;
        }
        let look = self.waiting.remove(&row).unwrap_or(Look {
            offset: if self.waiting.is_empty() { at } else { 0 },
            ..Look::default()
        });
        self.last_row = Some(row);
        sink.row(&self.head(row, look, body))
    }
}

/// A column number that a sheet can have.
pub(crate) fn column(number: u32) -> Option<Column> {
    (number < MAX_COLUMNS).then_some(number)
}

/// The usual width of a column, from its number of digits. The space at the
/// sides takes 5 pixels, and Excel rounds up to 8.
pub(super) fn default_width(digits: u16) -> f32 {
    let pixels = (u32::from(digits.min(255)) * 7 + 5).next_multiple_of(8);
    pixels as f32 / 7.0
}
