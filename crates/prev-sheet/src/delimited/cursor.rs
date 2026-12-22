//! Reading rows from a place in the file where one starts.
//!
//! The reader keeps a window of the file, moves it on as it is used up, and
//! keeps back only what a quoted field in progress may still need. The window
//! grows with a row only when the row is a quoted field running on without a
//! quote, never beyond the limit of the rules in `machine`.

use std::ops::Range;

use memchr::{memchr, memchr3};

use super::machine::{CR, LF, Machine, QUOTE, State, Step, advance};
use super::text::{Encoding, Sink, is_number};
use crate::source::Source;
use crate::{Block, Column, Error, Kind, Result, Row, StyleId};

/// How much is read at a time, in bytes.
const CHUNK: usize = 128 << 10;

/// Where the data lies and how to see its structure.
#[derive(Debug, Clone, Copy)]
pub(super) struct Format {
    pub encoding: Encoding,
    pub unit: u64,
    /// File offset of the first row, after any byte order mark.
    pub data_start: u64,
    /// File offset after the last whole unit.
    pub data_end: u64,
    pub separator: u8,
    /// The most units a quoted field runs without a quote; see `machine`.
    pub cap: u64,
}

impl Format {
    pub fn units(&self) -> u64 {
        (self.data_end - self.data_start) / self.unit
    }

    pub fn offset(&self, coord: u64) -> u64 {
        self.data_start + coord * self.unit
    }

    pub fn coord(&self, offset: u64) -> u64 {
        offset.saturating_sub(self.data_start) / self.unit
    }
}

/// Makes one unit of a UTF-16 text into a byte that is the unit itself if it
/// is ASCII and any other byte (not one that matters) otherwise.
pub(super) fn project(encoding: Encoding, raw: &[u8], out: &mut Vec<u8>) {
    let little = encoding == Encoding::Utf16Le;
    out.extend(raw.as_chunks::<2>().0.iter().map(|pair| {
        let (low, high) = if little {
            (pair[0], pair[1])
        } else {
            (pair[1], pair[0])
        };
        if high == 0 && low < 0x80 { low } else { b'x' }
    }));
}

/// Memory a reader reuses.
#[derive(Debug, Default)]
pub(super) struct Scratch {
    pub raw: Vec<u8>,
    pub proj: Vec<u8>,
    pub sink: Option<Sink>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Term {
    Separator,
    Row,
    /// The data ended in this field.
    End,
}

pub(super) struct Cursor<'a> {
    source: &'a Source,
    f: Format,
    raw: &'a mut Vec<u8>,
    proj: &'a mut Vec<u8>,
    /// Coordinate of the first unit of the window.
    win: u64,
    /// Next unit to read, as a place in the window.
    p: usize,
    eof: bool,
}

impl<'a> Cursor<'a> {
    /// At the row that starts at file offset `offset`.
    pub fn new(source: &'a Source, f: Format, offset: u64, scratch: &'a mut Scratch) -> Self {
        scratch.raw.clear();
        scratch.proj.clear();
        let win = f.coord(offset);
        Self {
            source,
            f,
            raw: &mut scratch.raw,
            proj: &mut scratch.proj,
            win,
            p: 0,
            eof: win >= f.units(),
        }
    }

    fn scan(&self) -> &[u8] {
        if self.f.unit == 1 {
            self.raw
        } else {
            self.proj
        }
    }

    fn units(&self) -> usize {
        self.scan().len()
    }

    /// Where the next unit to read is.
    pub fn at(&self) -> u64 {
        self.win + self.p as u64
    }

    /// Drops the units before `keep` and reads on. False when there is
    /// nothing more to read.
    fn fill(&mut self, keep: usize) -> Result<bool> {
        let unit = self.f.unit as usize;
        if keep > 0 {
            self.raw.drain(..keep * unit);
            if unit == 2 {
                self.proj.drain(..keep);
            }
            self.win += keep as u64;
            self.p = self.p.saturating_sub(keep);
        }
        if self.eof {
            return Ok(false);
        }
        let from = self.f.offset(self.win) + self.raw.len() as u64;
        let left = self.f.data_end.saturating_sub(from);
        if left == 0 {
            self.eof = true;
            return Ok(false);
        }
        let n = usize::try_from(left).map_or(CHUNK, |left| left.min(CHUNK));
        let old = self.raw.len();
        self.raw.resize(old + n, 0);
        if self.source.read_at(from, &mut self.raw[old..])? != n {
            return Err(Error::Changed);
        }
        if unit == 2 {
            project(self.f.encoding, &self.raw[old..], self.proj);
        }
        self.eof = n as u64 == left;
        Ok(true)
    }

    /// Whether there is another row, which there is not after the last row
    /// end.
    pub fn row_ready(&mut self) -> Result<bool> {
        while self.p >= self.units() {
            if !self.fill(self.p)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn emit(&self, sink: &mut Option<&mut Sink>, from: usize, to: usize) {
        if let Some(sink) = sink {
            let unit = self.f.unit as usize;
            sink.push(self.f.encoding, &self.raw[from * unit..to * unit]);
        }
    }

    /// The end of the window, or the start of its last character if the rest
    /// of that is still to be read.
    fn whole(&self) -> usize {
        let units = self.units();
        let held = match (self.f.encoding, self.raw.as_slice()) {
            (Encoding::Utf8, raw) => (1..=raw.len().min(3))
                .find(|&back| raw[raw.len() - back] & 0xC0 != 0x80)
                .filter(|&back| match raw[raw.len() - back] {
                    0xC2..=0xDF => back < 2,
                    0xE0..=0xEF => back < 3,
                    0xF0..=0xF4 => back < 4,
                    _ => false,
                }),
            (Encoding::Utf16Le, [.., high]) | (Encoding::Utf16Be, [.., high, _]) => {
                (high & 0xFC == 0xD8).then_some(1)
            }
            _ => None,
        };
        (units - held.unwrap_or(0)).max(self.p)
    }

    /// Past an LF that follows a CR just read.
    fn after_cr(&mut self) -> Result<()> {
        if self.p >= self.units() && !self.fill(self.p)? {
            return Ok(());
        }
        if self.p < self.units() && self.scan()[self.p] == LF {
            self.p += 1;
        }
        Ok(())
    }

    /// Reads one field, putting its text in `sink` if there is one.
    pub fn field(&mut self, mut sink: Option<&mut Sink>) -> Result<Term> {
        if !self.row_ready()? {
            return Ok(Term::End);
        }
        if self.scan()[self.p] == QUOTE {
            self.quoted(&mut sink)
        } else {
            self.text(&mut sink)
        }
    }

    /// The rest of a field in which quotes are not special.
    fn text(&mut self, sink: &mut Option<&mut Sink>) -> Result<Term> {
        loop {
            let from = self.p;
            let found = memchr3(self.f.separator, LF, CR, &self.scan()[from..]);
            let Some(at) = found else {
                let end = self.whole();
                self.emit(sink, from, end);
                self.p = end;
                if !self.fill(end)? {
                    self.emit(sink, self.p, self.units());
                    self.p = self.units();
                    return Ok(Term::End);
                }
                continue;
            };
            let index = from + at;
            let byte = self.scan()[index];
            self.emit(sink, from, index);
            self.p = index + 1;
            return Ok(if byte == self.f.separator {
                Term::Separator
            } else {
                if byte == CR {
                    self.after_cr()?;
                }
                Term::Row
            });
        }
    }

    fn quoted(&mut self, sink: &mut Option<&mut Sink>) -> Result<Term> {
        let mut open = self.at();
        let mut first = true;
        let mut mark = sink.as_deref().map(Sink::mark);
        self.p += 1;
        loop {
            let from = self.p;
            let found = memchr(QUOTE, &self.scan()[from..]);
            let units = self.units();
            let reach = match found {
                Some(at) => self.win + (from + at) as u64,
                None => self.win + units as u64 - 1,
            };
            if reach - open > self.f.cap {
                // The opening quote was text after all.
                if let (Some(sink), Some(mark)) = (sink.as_deref_mut(), mark) {
                    sink.truncate(mark);
                    if first {
                        sink.push_char('"');
                    }
                }
                self.p = (open - self.win) as usize + 1;
                return self.text(sink);
            }
            let Some(at) = found else {
                let end = self.whole();
                self.emit(sink, from, end);
                self.p = end;
                let keep = (open - self.win) as usize;
                if !self.fill(keep)? {
                    self.emit(sink, self.p, self.units());
                    self.p = self.units();
                    return Ok(Term::End);
                }
                continue;
            };
            let close = from + at;
            self.emit(sink, from, close);
            self.p = close + 1;
            if self.p >= self.units() {
                self.fill(self.p)?;
            }
            if self.p < self.units() && self.scan()[self.p] == QUOTE {
                if let Some(sink) = sink.as_deref_mut() {
                    sink.push_char('"');
                }
                open = self.at();
                first = false;
                mark = sink.as_deref().map(Sink::mark);
                self.p += 1;
                continue;
            }
            // Text right after the closing quote keeps it, so that what is
            // shown is stored as it is, quote and all.
            if self.p < self.units()
                && !matches!(self.scan()[self.p], LF | CR)
                && self.scan()[self.p] != self.f.separator
                && let Some(sink) = sink.as_deref_mut()
            {
                sink.push_char('"');
            }
            return self.text(sink);
        }
    }

    /// Goes on, from the start of a field, to the start of the next row.
    pub fn skip_rest(&mut self) -> Result<()> {
        let prev = match self.p {
            0 => LF,
            p => self.scan()[p - 1],
        };
        let mut machine = Machine::new(State::Start, self.at(), prev);
        loop {
            let (step, units) = {
                let data = self.scan();
                (
                    advance(
                        &mut machine,
                        data,
                        self.win,
                        data.len(),
                        self.f.separator,
                        self.f.cap,
                    ),
                    data.len(),
                )
            };
            match step {
                Step::Row { cr, .. } => {
                    self.p = (machine.pos - self.win) as usize;
                    if cr {
                        self.after_cr()?;
                    }
                    return Ok(());
                }
                Step::More => {
                    self.p = units;
                    let keep = machine
                        .open
                        .map_or(units, |open| (open - self.win) as usize);
                    if !self.fill(keep)? {
                        return Ok(());
                    }
                }
            }
        }
    }

    /// Past the row that starts here. False if there is none.
    pub fn skip_row(&mut self) -> Result<bool> {
        if !self.row_ready()? {
            return Ok(false);
        }
        self.skip_rest()?;
        Ok(true)
    }

    /// Where the row that starts here ends, as the places in the window of
    /// its start and of the start of the next, if it fits in `max` units. The
    /// cursor stays at the start of the row.
    pub fn row_extent(&mut self, max: usize) -> Result<Option<Range<usize>>> {
        let start = self.at();
        let mut machine = Machine::new(State::Start, start, LF);
        loop {
            let (step, units) = {
                let data = self.scan();
                (
                    advance(
                        &mut machine,
                        data,
                        self.win,
                        data.len(),
                        self.f.separator,
                        self.f.cap,
                    ),
                    data.len(),
                )
            };
            let first = (start - self.win) as usize;
            match step {
                Step::Row { cr, .. } => {
                    let mut end = machine.pos;
                    if cr {
                        if (end - self.win) as usize >= self.units() {
                            self.p = first;
                            self.fill(first)?;
                        }
                        let at = (end - self.win) as usize;
                        if at < self.units() && self.scan()[at] == LF {
                            end += 1;
                        }
                    }
                    let first = (start - self.win) as usize;
                    self.p = first;
                    return Ok(Some(first..(end - self.win) as usize));
                }
                Step::More => {
                    self.p = first;
                    if units - first > max {
                        return Ok(None);
                    }
                    if !self.fill(first)? {
                        let first = (start - self.win) as usize;
                        self.p = first;
                        return Ok(Some(first..self.units()));
                    }
                }
            }
        }
    }

    /// Moves to a place in the window, as `row_extent` gave it.
    pub fn set(&mut self, place: usize) {
        self.p = place;
    }

    /// The stored bytes of a stretch of the window.
    pub fn raw(&self, range: Range<usize>) -> &[u8] {
        let unit = self.f.unit as usize;
        &self.raw[range.start * unit..range.end * unit]
    }

    /// How many fields the row that starts here has, counting no further than
    /// about `budget` units into it.
    pub fn count_fields(&mut self, budget: u64) -> Result<Column> {
        let start = self.at();
        let mut count: Column = 0;
        while self.row_ready()? {
            let term = self.field(None)?;
            count = count.saturating_add(1);
            if term != Term::Separator || self.at() - start > budget {
                break;
            }
        }
        Ok(count)
    }

    /// Reads the cells of the row that starts here, those in `columns`, into
    /// `block`. Returns how many fields the row has when that is learned on
    /// the way, as it is when `columns` reach the last known column.
    pub fn read_row(
        &mut self,
        row: Row,
        columns: &Range<Column>,
        count_all: bool,
        sink: &mut Sink,
        block: &mut Block,
    ) -> Result<Column> {
        let mut column: Column = 0;
        loop {
            if column >= columns.end {
                if !count_all {
                    self.skip_rest()?;
                    return Ok(column);
                }
                let term = self.field(None)?;
                column = column.saturating_add(1);
                if term != Term::Separator {
                    return Ok(column);
                }
                continue;
            }
            let wanted = column >= columns.start;
            sink.reset();
            let term = self.field(wanted.then_some(&mut *sink))?;
            if wanted && (!sink.text.is_empty() || sink.cut) {
                let kind = if !sink.cut && is_number(sink.text.as_bytes()) {
                    Kind::Number
                } else {
                    Kind::Text
                };
                let text = sink.finish();
                block.push(row, column, kind, StyleId::default(), |out| {
                    out.push_str(text)
                });
            }
            column = column.saturating_add(1);
            if term != Term::Separator {
                return Ok(column);
            }
        }
    }
}
