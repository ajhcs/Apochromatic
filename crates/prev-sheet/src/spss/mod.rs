//! SPSS files: `.sav`, `.zsav`, and the older `.por`, which is text.
//!
//! Value labels are shown in place of the codes they stand for. A code that
//! stands for a missing answer keeps its label and is marked as missing.
//!
//! A `.sav` file is mostly packed: one byte for a small number, nine for any
//! other, so rows differ in size. Marks, places where a row is known to begin,
//! are kept every so many values, as for text files.

mod dictionary;
mod variable;

use std::ops::Range;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use dictionary::{Dictionary, Packing, double};

use crate::records::{CHUNK, RecordSheet, Records};
use crate::source::Source;
use crate::values::name_of;
use crate::{Cancel, Count, Error, Field, Kind, NamedSheet, Result, Row};

/// Values between marks. Passing over them takes less than a millisecond.
const EVERY: u64 = if cfg!(test) { 200 } else { 1 << 18 };
/// Bytes of a block of a `.zsav` file; SPSS and others write 4 MB.
const MAX_BLOCK: u32 = 64 << 20;
/// Blocks kept unpacked.
const KEPT: usize = 4;

/// Opens an SPSS file, `.sav` or `.zsav`, which holds one sheet.
pub fn open_sav(path: &Path) -> Result<Vec<NamedSheet>> {
    let sheet = RecordSheet::new(Sav::open(Source::open(path)?)?);
    Ok(vec![NamedSheet {
        name: name_of(path),
        sheet: Arc::new(sheet),
    }])
}

/// A place in the packed data: the eight codes in progress, which of them is
/// next, and where the next value that is not in a code lies.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Place {
    row: Row,
    codes: u64,
    next: u8,
    value: u64,
}

struct Sav {
    source: Source,
    about: Dictionary,
    data: Data,
    marks: RwLock<Vec<Place>>,
    /// Rows once they are counted, else `u64::MAX`.
    total: AtomicU64,
    /// How far into the data the map reaches.
    reached: AtomicU64,
    building: Mutex<()>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Block {
    /// Place and size before compressing, and in the file.
    start: u64,
    size: u32,
    at: u64,
    packed: u32,
}

/// A stretch of the data and where it begins.
type Piece = (u64, Arc<Vec<u8>>);

/// The rows as one run of bytes, whether compressed with zlib or not.
struct Data {
    /// Where the bytes begin in the file, if they are there as they are.
    start: u64,
    len: u64,
    blocks: Option<Vec<Block>>,
    kept: Mutex<Vec<Piece>>,
}

impl Data {
    fn open(source: &Source, about: &Dictionary) -> Result<Self> {
        let mut data = Self {
            start: about.data,
            len: source.len().saturating_sub(about.data),
            blocks: None,
            kept: Mutex::default(),
        };
        if about.packing == Packing::Zlib {
            let blocks = zlib_blocks(source, about)?;
            data.len = blocks
                .last()
                .map_or(0, |block| block.start + u64::from(block.size));
            data.blocks = Some(blocks);
        }
        Ok(data)
    }

    /// Bytes from `at` on, as many as are at hand; none at the end.
    fn piece(&self, source: &Source, at: u64) -> Result<Piece> {
        if at >= self.len {
            return Ok((at, Arc::default()));
        }
        let Some(blocks) = &self.blocks else {
            let size = (self.len - at).min(CHUNK as u64) as usize;
            let mut bytes = vec![0; size];
            source.read_at(self.start + at, &mut bytes)?;
            return Ok((at, Arc::new(bytes)));
        };
        let number = blocks.partition_point(|block| block.start <= at) - 1;
        let block = &blocks[number];
        let mut kept = lock(&self.kept);
        if let Some(found) = kept.iter().position(|(start, _)| *start == block.start) {
            let piece = kept.remove(found);
            kept.push(piece.clone());
            return Ok(piece);
        }
        drop(kept);
        let mut packed = vec![0; block.packed as usize];
        source.read_at(block.at, &mut packed)?;
        let mut bytes = Vec::new();
        let stream = flate2::bufread::ZlibDecoder::new(&*packed);
        std::io::Read::read_to_end(
            &mut std::io::Read::take(stream, u64::from(block.size)),
            &mut bytes,
        )
        .ok()
        .filter(|&size| size == block.size as usize)
        .ok_or_else(|| Error::Damaged("a compressed part of the file is damaged".into()))?;
        let piece = (block.start, Arc::new(bytes));
        kept = lock(&self.kept);
        if kept.len() >= KEPT {
            kept.remove(0);
        }
        kept.push(piece.clone());
        Ok(piece)
    }
}

/// The list of blocks, which is at the end of the file.
fn zlib_blocks(source: &Source, about: &Dictionary) -> Result<Vec<Block>> {
    let damaged = || Error::Damaged("the SPSS file is damaged: its blocks are not listed".into());
    let long = |bytes: &[u8]| {
        let bytes = bytes.first_chunk().copied().unwrap_or_default();
        if about.big {
            u64::from_be_bytes(bytes)
        } else {
            u64::from_le_bytes(bytes)
        }
    };
    let int = |bytes: &[u8]| {
        let bytes = bytes.first_chunk().copied().unwrap_or_default();
        if about.big {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        }
    };
    let mut head = [0; 24];
    if source.read_at(about.data, &mut head)? != 24 {
        return Err(damaged());
    }
    let (at, size) = (long(&head[8..]), long(&head[16..]));
    if size > source.len() || at > source.len() - size || size < 24 {
        return Err(damaged());
    }
    let mut list = vec![0; size as usize];
    source.read_at(at, &mut list)?;
    let mut blocks = Vec::new();
    let mut start = 0;
    for entry in list[24..].as_chunks::<24>().0 {
        let block = Block {
            start,
            at: long(&entry[8..]),
            size: int(&entry[16..]),
            packed: int(&entry[20..]),
        };
        let end = block.at.checked_add(u64::from(block.packed));
        if block.size == 0
            || block.size > MAX_BLOCK
            || block.packed > MAX_BLOCK
            || end.is_none_or(|end| end > source.len())
        {
            return Err(damaged());
        }
        start += u64::from(block.size);
        blocks.push(block);
    }
    Ok(blocks)
}

/// Goes through packed data.
struct Unpacker<'a> {
    sav: &'a Sav,
    piece: Piece,
    codes: [u8; 8],
    place: Place,
}

impl<'a> Unpacker<'a> {
    fn new(sav: &'a Sav, place: Place) -> Result<Self> {
        let mut unpacker = Self {
            sav,
            piece: (0, Arc::default()),
            codes: [0; 8],
            place,
        };
        if place.next < 8 {
            unpacker.codes = unpacker.get(place.codes)?.unwrap_or([252; 8]);
        }
        Ok(unpacker)
    }

    /// Eight bytes at `at`, or none at the end.
    fn get(&mut self, at: u64) -> Result<Option<[u8; 8]>> {
        if let Some(from) = at.checked_sub(self.piece.0)
            && let Some(bytes) = self.piece.1.get(from as usize..)
            && let Some(bytes) = bytes.first_chunk()
        {
            return Ok(Some(*bytes));
        }
        let mut bytes = [0; 8];
        let mut have = 0;
        while have < 8 {
            let from = at + have as u64;
            let piece = self.sav.data.piece(&self.sav.source, from)?;
            let rest = piece.1.get((from - piece.0) as usize..).unwrap_or_default();
            if rest.is_empty() {
                return Ok(None);
            }
            let size = rest.len().min(8 - have);
            bytes[have..have + size].copy_from_slice(&rest[..size]);
            have += size;
            self.piece = piece;
        }
        Ok(Some(bytes))
    }

    /// The next code that stands for a value; none at the end.
    fn code(&mut self) -> Result<Option<u8>> {
        loop {
            if self.place.next == 8 {
                let Some(codes) = self.get(self.place.value)? else {
                    return Ok(None);
                };
                self.codes = codes;
                self.place.codes = self.place.value;
                self.place.value += 8;
                self.place.next = 0;
            }
            match self.codes[usize::from(self.place.next)] {
                0 => self.place.next += 1,
                252 => return Ok(None),
                code => {
                    self.place.next += 1;
                    return Ok(Some(code));
                }
            }
        }
    }

    /// Reads a row into `row`. False if there is no whole one.
    fn row(&mut self, row: &mut [u8]) -> Result<bool> {
        let about = &self.sav.about;
        for element in row.as_chunks_mut::<8>().0 {
            let Some(code) = self.code()? else {
                return Ok(false);
            };
            let number = |value: f64| {
                if about.big {
                    value.to_be_bytes()
                } else {
                    value.to_le_bytes()
                }
            };
            *element = match code {
                253 => {
                    let Some(bytes) = self.get(self.place.value)? else {
                        return Ok(false);
                    };
                    self.place.value += 8;
                    bytes
                }
                254 => [b' '; 8],
                255 => number(about.missing),
                code => number(f64::from(code) - about.bias),
            };
        }
        self.place.row += 1;
        Ok(true)
    }

    /// Passes over a row.
    fn skip(&mut self) -> Result<bool> {
        let mut left = self.sav.about.elements;
        while left > 0 {
            // Eight codes at once where that fits.
            if self.place.next == 8
                && left >= 8
                && let Some(codes) = self.get(self.place.value)?
                && codes.iter().all(|&code| !matches!(code, 0 | 252))
            {
                let stored = codes.iter().filter(|&&code| code == 253).count() as u64;
                self.place.value += 8 + stored * 8;
                left -= 8;
                continue;
            }
            match self.code()? {
                Some(253) => self.place.value += 8,
                Some(_) => {}
                None => return Ok(false),
            }
            left -= 1;
        }
        // The last value may lie past the end of a file cut short.
        if self.place.value > self.sav.data.len {
            return Ok(false);
        }
        self.place.row += 1;
        Ok(true)
    }
}

impl Sav {
    fn open(source: Source) -> Result<Self> {
        let about = dictionary::read(&source)?;
        let data = Data::open(&source, &about)?;
        let width = about.elements as u64 * 8;
        let total = if about.packing == Packing::None {
            // The file cannot hold more than its size allows.
            let fit = data.len / width;
            about.rows.map_or(fit, |rows| rows.min(fit))
        } else {
            u64::MAX
        };
        Ok(Self {
            source,
            about,
            data,
            marks: RwLock::new(vec![Place {
                row: 0,
                codes: 0,
                next: 8,
                value: 0,
            }]),
            total: AtomicU64::new(total),
            reached: AtomicU64::new(0),
            building: Mutex::new(()),
        })
    }

    fn counted(&self) -> Option<u64> {
        Some(self.total.load(Ordering::Acquire)).filter(|&total| total != u64::MAX)
    }

    fn nearest(&self, row: Row) -> Place {
        let marks = self.marks.read().unwrap_or_else(PoisonError::into_inner);
        marks[marks.partition_point(|mark| mark.row <= row).max(1) - 1]
    }

    /// Rows between marks, one at least.
    fn gap(&self) -> u64 {
        EVERY / self.about.elements as u64 + 1
    }

    fn plain_rows(
        &self,
        rows: Range<Row>,
        cancel: &Cancel,
        each: &mut dyn FnMut(Row, &[u8]) -> Result<()>,
    ) -> Result<Row> {
        let width = self.width();
        let end = rows.end.min(self.counted().unwrap_or(0));
        let mut bytes = Vec::new();
        let mut row = rows.start;
        while row < end {
            cancel.check()?;
            let count = (end - row).min((CHUNK / width).max(1) as u64);
            bytes.resize(count as usize * width, 0);
            let at = self.data.start + row * width as u64;
            if self.source.read_at(at, &mut bytes)? != bytes.len() {
                return Err(Error::Changed);
            }
            for bytes in bytes.chunks_exact(width) {
                each(row, bytes)?;
                row += 1;
            }
        }
        Ok(end)
    }
}

impl Records for Sav {
    fn source(&self) -> &Source {
        &self.source
    }

    fn fields(&self) -> Vec<Field> {
        self.about.variables.iter().map(|v| v.field()).collect()
    }

    fn width(&self) -> usize {
        self.about.elements * 8
    }

    fn count(&self) -> Count {
        if let Some(total) = self.counted() {
            return Count::Exact(total);
        }
        let last = self.nearest(Row::MAX);
        let guess = self.about.rows.unwrap_or_else(|| {
            // Two bytes for each value until some rows have been seen.
            let reached = self.reached.load(Ordering::Relaxed);
            if last.row > 0 && reached > 0 {
                let rows = u128::from(last.row) * u128::from(self.data.len);
                (rows / u128::from(reached)) as u64
            } else {
                self.data.len / (self.about.elements as u64 * 2)
            }
        });
        Count::Estimate(guess.max(last.row))
    }

    fn progress(&self) -> f32 {
        if self.counted().is_some() {
            return 1.0;
        }
        self.reached.load(Ordering::Relaxed) as f32 / self.data.len.max(1) as f32
    }

    fn map(&self, cancel: &Cancel, tick: &mut dyn FnMut()) -> Result<()> {
        let _building = lock(&self.building);
        if self.counted().is_some() {
            return Ok(());
        }
        let gap = self.gap();
        let limit = self.about.rows.unwrap_or(u64::MAX);
        let mut unpacker = Unpacker::new(self, self.nearest(Row::MAX))?;
        let mut last = std::time::Instant::now();
        while unpacker.place.row < limit && unpacker.skip()? {
            let place = unpacker.place;
            if place.row.is_multiple_of(gap) {
                cancel.check()?;
                self.marks
                    .write()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(place);
                self.reached.store(place.value, Ordering::Relaxed);
                if last.elapsed().as_millis() >= 100 {
                    last = std::time::Instant::now();
                    tick();
                }
            }
        }
        self.total.store(unpacker.place.row, Ordering::Release);
        Ok(())
    }

    fn rows(
        &self,
        rows: Range<Row>,
        cancel: &Cancel,
        each: &mut dyn FnMut(Row, &[u8]) -> Result<()>,
    ) -> Result<Row> {
        if self.about.packing == Packing::None {
            return self.plain_rows(rows, cancel, each);
        }
        let known = self.counted().or(self.about.rows).unwrap_or(u64::MAX);
        let end = rows.end.min(known);
        if rows.start >= end {
            return Ok(end);
        }
        let mut unpacker = Unpacker::new(self, self.nearest(rows.start))?;
        let mut row = vec![0; self.width()];
        while unpacker.place.row < end {
            let at = unpacker.place.row;
            if at.is_multiple_of(64) {
                cancel.check()?;
            }
            if at < rows.start {
                if !unpacker.skip()? {
                    return Ok(at);
                }
            } else if unpacker.row(&mut row)? {
                each(at, &row)?;
            } else {
                return Ok(at);
            }
        }
        Ok(end)
    }

    fn write(&self, column: usize, row: &[u8], out: &mut String) -> Result<Kind> {
        let variable = &self.about.variables[column];
        if variable.width > 0 {
            return Ok(variable.text(row, self.about.text, out));
        }
        let bytes = row.get(variable.at..).and_then(|rest| rest.first_chunk());
        let value = double(*bytes.unwrap_or(&[0; 8]), self.about.big);
        let value = (value != self.about.missing && !value.is_nan()).then_some(value);
        Ok(variable.number(value, out))
    }

    fn piece(&self) -> u64 {
        // Marks lie at multiples of the gap.
        self.gap() * 4
    }
}

#[cfg(test)]
mod tests;
