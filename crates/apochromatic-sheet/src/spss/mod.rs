//! SPSS files: `.sav`, `.zsav`, and the older `.por`, which is text.
//!
//! Value labels are shown in place of the codes they stand for. A code that
//! stands for a missing answer keeps its label and is marked as missing.
//!
//! A `.sav` file is mostly packed: one byte for a small number, nine for any
//! other, so rows differ in size. Marks, places where a row is known to begin,
//! are kept every so many values, as for text files.

mod dictionary;
mod portable;
mod variable;

use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub use portable::open_por;

use dictionary::{Dictionary, Packing, double};

use crate::marks::{Marks, Walk};
use crate::records::{CHUNK, RecordSheet, Records, fixed_rows, too_few};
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
    codes: u64,
    next: u8,
    value: u64,
}

struct Sav {
    source: Source,
    about: Dictionary,
    data: Data,
    /// Not used by a file that is not packed, whose rows are of one size.
    marks: Marks<Place>,
    /// Rows of such a file.
    plain: Option<u64>,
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
        Ok(true)
    }

    fn pass(&mut self) -> Result<bool> {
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
        Ok(true)
    }
}

impl Sav {
    fn open(source: Source) -> Result<Self> {
        let about = dictionary::read(&source)?;
        let data = Data::open(&source, &about)?;
        let width = about.elements as u64 * 8;
        let plain = (about.packing == Packing::None).then(|| {
            // The file cannot hold more than its size allows.
            let fit = data.len / width;
            about.rows.map_or(fit, |rows| rows.min(fit))
        });
        let first = Place {
            codes: 0,
            next: 8,
            value: 0,
        };
        Ok(Self {
            marks: Marks::new(first, EVERY / about.elements as u64 + 1, data.len),
            source,
            about,
            data,
            plain,
        })
    }
}

impl Walk for Unpacker<'_> {
    type Place = Place;

    fn place(&self) -> Place {
        self.place
    }

    fn reached(&self) -> u64 {
        self.place.value
    }

    fn skip(&mut self) -> Result<bool> {
        self.pass()
    }

    fn read(&mut self, row: &mut [u8]) -> Result<bool> {
        self.row(row)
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
        match self.plain {
            Some(rows) => Count::Exact(rows),
            // Two bytes for each value until some rows have been seen.
            None => {
                let usual = self.about.elements as u64 * 2;
                self.marks.count(self.about.rows, usual)
            }
        }
    }

    fn progress(&self) -> f32 {
        self.plain.map_or_else(|| self.marks.progress(), |_| 1.0)
    }

    fn map(&self, cancel: &Cancel, tick: &mut dyn FnMut()) -> Result<()> {
        if self.plain.is_some() {
            return Ok(());
        }
        let walk = |place| Unpacker::new(self, place);
        self.marks.map(self.about.rows, cancel, tick, walk)
    }

    fn shortfall(&self) -> Option<String> {
        let Count::Exact(rows) = self.count() else {
            return None;
        };
        let said = self.about.rows.filter(|&said| said > rows)?;
        Some(too_few(rows, said))
    }

    fn rows(
        &self,
        rows: Range<Row>,
        cancel: &Cancel,
        each: &mut dyn FnMut(Row, &[u8]) -> Result<()>,
    ) -> Result<Row> {
        let width = self.width();
        if let Some(plain) = self.plain {
            let rows = rows.start..rows.end.min(plain);
            return fixed_rows(&self.source, self.data.start, width, rows, cancel, each);
        }
        let rows = rows.start..rows.end.min(self.about.rows.unwrap_or(u64::MAX));
        let walk = |place| Unpacker::new(self, place);
        self.marks.rows(rows, width, cancel, each, walk)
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
        self.marks.gap() * 4
    }
}

#[cfg(test)]
mod tests;
