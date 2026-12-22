//! One page of a column: the values of some rows, compressed together. A page
//! is kept as its bytes and a few places in them, not as a list of values, so
//! that a row in it can be reached without making the others.

use std::sync::Arc;

use super::codec::expand;
use super::footer::{Leaf, Physical};
use super::levels::{Packed, Place, bits};
use super::thrift::{Fault, Reader, STRUCT, TRUE};
use crate::{Error, Result};

/// Levels between marks.
const EVERY: u32 = 1024;
/// A page of more values, or more bytes, is no page a program would write.
const MAX_VALUES: u32 = 1 << 26;
const MAX_BYTES: u32 = 1 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sort {
    Data,
    Dictionary,
    Other,
}

/// What stands before the bytes of a page.
#[derive(Debug, Clone, Copy)]
pub(super) struct Header {
    pub sort: Sort,
    /// Size of this header itself.
    pub size: usize,
    pub packed: u32,
    unpacked: u32,
    pub values: u32,
    encoding: u8,
    def_encoding: u8,
    rep_encoding: u8,
    /// The second form of data page: rows, and the bytes of the levels, which
    /// are not compressed.
    second: Option<Second>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Second {
    rows: u32,
    def_bytes: u32,
    rep_bytes: u32,
    plain: bool,
}

impl Header {
    pub fn parse(bytes: &[u8]) -> std::result::Result<Self, Fault> {
        let mut r = Reader::new(bytes);
        let mut header = Self {
            sort: Sort::Other,
            size: 0,
            packed: 0,
            unpacked: 0,
            values: 0,
            encoding: 0,
            def_encoding: 3,
            rep_encoding: 3,
            second: None,
        };
        let mut second = Second::default();
        let mut last = 0;
        while let Some((id, kind)) = r.field(&mut last)? {
            let small =
                |r: &mut Reader<'_>| r.size().and_then(|n| u32::try_from(n).or(Err(Fault::Bad)));
            match (id, kind) {
                (1, 5) => {
                    header.sort = match r.size()? {
                        0 | 3 => Sort::Data,
                        2 => Sort::Dictionary,
                        _ => Sort::Other,
                    }
                }
                (2, 5) => header.unpacked = small(&mut r)?,
                (3, 5) => header.packed = small(&mut r)?,
                (5 | 7 | 8, STRUCT) => {
                    let mut last = 0;
                    while let Some((field, kind)) = r.field(&mut last)? {
                        if (id, field) == (8, 7) && matches!(kind, 1 | 2) {
                            second.plain = kind != TRUE;
                            continue;
                        }
                        if kind != 5 {
                            r.skip(kind)?;
                            continue;
                        }
                        let number = small(&mut r)?;
                        let encoding = u8::try_from(number).unwrap_or(u8::MAX);
                        match (id, field) {
                            (_, 1) => header.values = number,
                            (5 | 7, 2) | (8, 4) => header.encoding = encoding,
                            (5, 3) => header.def_encoding = encoding,
                            (5, 4) => header.rep_encoding = encoding,
                            (8, 3) => second.rows = number,
                            (8, 5) => second.def_bytes = number,
                            (8, 6) => second.rep_bytes = number,
                            _ => {}
                        }
                    }
                    header.second = (id == 8).then_some(second);
                }
                _ => r.skip(kind)?,
            }
        }
        header.size = r.at;
        Ok(header)
    }

    /// How many rows the page says it begins; the old form does not say.
    pub fn rows(&self) -> Option<u32> {
        self.second.map(|second| second.rows)
    }
}

/// Where the values of a page or dictionary lie.
#[derive(Debug)]
enum Body {
    /// Values of one width, one after the other, from a place on.
    Fixed(usize, usize),
    /// The same with the first bytes of all values first, then the second
    /// ones and so on.
    Split(usize, usize, usize),
    /// Truth values, one bit each.
    Bits(usize),
    Runs(Packed),
    /// Places in the dictionary.
    Places(Packed, Arc<Dictionary>),
    Whole(Vec<i64>),
    /// Place and length of each value.
    Spans(Vec<(u32, u32)>),
}

#[derive(Debug)]
pub(super) struct Dictionary {
    data: Vec<u8>,
    body: Body,
    pub count: u32,
}

#[derive(Debug, Clone, Copy)]
struct Mark {
    /// Rows begun before the level at `index`, and values before it.
    row: u32,
    value: u32,
    rep: Place,
    def: Place,
}

/// A place among the levels of a page.
#[derive(Debug, Clone, Copy)]
pub(super) struct Spot {
    pub index: u32,
    value: u32,
    rep: Place,
    def: Place,
    /// The last place looked at among packed values, and which value it is.
    walk: Option<(u32, Place)>,
}

#[derive(Debug)]
pub(super) struct Page {
    /// Levels, which is values and nulls and empty lists.
    pub count: u32,
    /// Rows that begin in this page.
    pub rows: u32,
    data: Vec<u8>,
    rep: Option<Packed>,
    def: Option<Packed>,
    max_def: u32,
    marks: Vec<Mark>,
    body: Body,
    idle: Place,
}

fn damaged() -> Error {
    Error::Damaged("a page of the column is damaged".into())
}

fn width_of(max: u16) -> u32 {
    16 - max.leading_zeros()
}

impl Dictionary {
    pub fn build(header: &Header, leaf: &Leaf, codec: u8, bytes: &[u8]) -> Result<Self> {
        check(header)?;
        let data = expand(codec, bytes, header.unpacked as usize)?;
        let body = plain(&data, 0, leaf, header.values);
        Ok(Self {
            body,
            data,
            count: header.values,
        })
    }

    pub fn get(&self, at: u32) -> Option<&[u8]> {
        lookup(&self.body, &self.data, at)
    }

    pub fn weight(&self) -> usize {
        self.data.capacity() + self.body.weight()
    }
}

fn check(header: &Header) -> Result<()> {
    if header.values > MAX_VALUES || header.unpacked > MAX_BYTES {
        return Err(Error::Unsupported(
            "a page of the column is too large".into(),
        ));
    }
    Ok(())
}

/// Values stored as they are, up to `count` of them.
fn plain(data: &[u8], start: usize, leaf: &Leaf, count: u32) -> Body {
    match leaf.physical {
        Physical::Bool => Body::Bits(start),
        Physical::Bytes => {
            let mut spans = Vec::with_capacity((count as usize).min(data.len() / 4));
            let mut at = start;
            for _ in 0..count {
                let Some(head) = data.get(at..).and_then(|rest| rest.first_chunk::<4>()) else {
                    break;
                };
                let len = u32::from_le_bytes(*head);
                at += 4;
                if data.len() - at < len as usize {
                    break;
                }
                spans.push((at as u32, len));
                at += len as usize;
            }
            Body::Spans(spans)
        }
        _ => Body::Fixed(start, leaf.width),
    }
}

/// The value at `at` of the bodies that hold it in one piece.
fn lookup<'a>(body: &Body, data: &'a [u8], at: u32) -> Option<&'a [u8]> {
    match body {
        Body::Fixed(start, width) => {
            let start = start + at as usize * width;
            data.get(start..start + width)
        }
        Body::Spans(spans) => {
            let &(start, len) = spans.get(at as usize)?;
            data.get(start as usize..start as usize + len as usize)
        }
        _ => None,
    }
}

impl Body {
    fn weight(&self) -> usize {
        match self {
            Self::Whole(values) => values.capacity() * 8,
            Self::Spans(spans) => spans.capacity() * 8,
            Self::Runs(packed) | Self::Places(packed, _) => packed.weight(),
            _ => 0,
        }
    }
}

impl Page {
    /// Makes a page from its stored bytes, those after the header.
    pub fn build(
        header: &Header,
        leaf: &Leaf,
        codec: u8,
        bytes: &[u8],
        dictionary: Option<&Arc<Dictionary>>,
    ) -> Result<Self> {
        check(header)?;
        let count = header.values;
        let size = header.unpacked as usize;
        let (data, start, rep, def) = if let Some(second) = header.second {
            let (r, d) = (second.rep_bytes as usize, second.def_bytes as usize);
            let levels = r + d;
            if levels > bytes.len() || levels > size {
                return Err(damaged());
            }
            let codec = if second.plain { 0 } else { codec };
            let mut data = bytes[..levels].to_vec();
            // Without values there may be nothing at all to expand.
            if bytes.len() > levels {
                data.append(&mut expand(codec, &bytes[levels..], size - levels)?);
            }
            let level = |max: u16, start, end| {
                (max > 0)
                    .then(|| Packed::new(start, end, width_of(max)))
                    .flatten()
            };
            (
                data,
                levels,
                level(leaf.max_rep, 0, r),
                level(leaf.max_def, r, levels),
            )
        } else {
            let data = expand(codec, bytes, size)?;
            let mut at = 0;
            let mut level = |max: u16, encoding: u8| -> Result<Option<Packed>> {
                if max == 0 {
                    return Ok(None);
                }
                let width = width_of(max);
                if encoding == 4 {
                    let start = at;
                    at += (count as usize * width as usize).div_ceil(8);
                    return if at <= data.len() {
                        Ok(Packed::reversed(start, at, width, count))
                    } else {
                        Err(damaged())
                    };
                }
                let head = data.get(at..).and_then(|rest| rest.first_chunk::<4>());
                let len = u32::from_le_bytes(*head.ok_or_else(damaged)?) as usize;
                let start = at + 4;
                at = start + len;
                if at > data.len() {
                    return Err(damaged());
                }
                Ok(Packed::new(start, at, width))
            };
            let rep = level(leaf.max_rep, header.rep_encoding)?;
            let def = level(leaf.max_def, header.def_encoding)?;
            (data, at, rep, def)
        };
        let idle = Packed::new(0, 0, 0).ok_or_else(damaged)?.first();
        let mut page = Self {
            count,
            rows: count,
            data,
            rep,
            def,
            max_def: u32::from(leaf.max_def),
            marks: Vec::new(),
            body: Body::Bits(0),
            idle,
        };
        let present = page.mark();
        page.read_body(header.encoding, start, leaf, present, dictionary)?;
        Ok(page)
    }

    /// Goes through the levels once, to make the marks and count the rows.
    /// Returns how many values there are besides nulls.
    fn mark(&mut self) -> u32 {
        if self.rep.is_none() && self.def.is_none() {
            return self.count;
        }
        let mut spot = self.start();
        let mut rows = 0;
        let repeated = self.rep.is_some();
        while spot.index < self.count {
            self.marks.push(Mark {
                row: rows,
                value: spot.value,
                rep: spot.rep,
                def: spot.def,
            });
            let end = self.count.min(spot.index + EVERY);
            let before = spot.index;
            if repeated {
                while spot.index < end {
                    match self.next(&mut spot) {
                        Some((rep, ..)) => rows += u32::from(rep == 0),
                        None => break,
                    }
                }
            } else {
                self.pass(&mut spot, end);
                rows += spot.index - before;
            }
            if spot.index < end {
                // The levels end early; what is there can be read.
                self.count = spot.index;
            }
        }
        self.rows = rows;
        spot.value
    }

    fn start(&self) -> Spot {
        Spot {
            index: 0,
            value: 0,
            rep: self.rep.as_ref().map_or(self.idle, Packed::first),
            def: self.def.as_ref().map_or(self.idle, Packed::first),
            walk: None,
        }
    }

    /// The first level of the page, if it has any.
    pub fn start_spot(&self) -> Option<Spot> {
        (self.count > 0).then(|| self.start())
    }

    /// On to level `end`, for columns that do not repeat.
    fn pass(&self, spot: &mut Spot, end: u32) {
        let Some(def) = &self.def else {
            spot.value += end - spot.index;
            spot.index = end;
            return;
        };
        while spot.index < end {
            let from = spot.def;
            let most = end - spot.index;
            let Some((count, same)) = def.pass(&self.data, &mut spot.def, most) else {
                return;
            };
            match same {
                Some(level) if level == self.max_def => spot.value += count,
                Some(_) => {}
                None => {
                    let mut place = from;
                    for _ in 0..count {
                        let level = def.next(&self.data, &mut place);
                        spot.value += u32::from(level == Some(self.max_def));
                    }
                }
            }
            spot.index += count;
        }
    }

    /// Where row `row` of this page begins.
    pub fn spot(&self, row: u32) -> Option<Spot> {
        if row >= self.rows {
            return None;
        }
        if self.rep.is_none() && self.def.is_none() {
            return Some(Spot {
                index: row,
                value: row,
                ..self.start()
            });
        }
        let at = self.marks.partition_point(|mark| mark.row <= row) - 1;
        let mark = self.marks[at];
        let mut spot = Spot {
            index: at as u32 * EVERY,
            value: mark.value,
            rep: mark.rep,
            def: mark.def,
            walk: None,
        };
        if self.rep.is_none() {
            self.pass(&mut spot, row);
            return Some(spot);
        }
        let mut rows = mark.row;
        loop {
            if self.peek(&spot)?.0 == 0 {
                if rows == row {
                    return Some(spot);
                }
                rows += 1;
            }
            self.next(&mut spot)?;
        }
    }

    /// The levels at `spot`: how deep it repeats and how much of it is there.
    pub fn peek(&self, spot: &Spot) -> Option<(u32, u32)> {
        let mut copy = *spot;
        self.next(&mut copy).map(|(rep, def, _)| (rep, def))
    }

    /// The levels at `spot` and which value it has, if any, and on to the
    /// next.
    pub fn next(&self, spot: &mut Spot) -> Option<(u32, u32, Option<u32>)> {
        if spot.index >= self.count {
            return None;
        }
        let rep = match &self.rep {
            Some(rep) => rep.next(&self.data, &mut spot.rep)?,
            None => 0,
        };
        let def = match &self.def {
            Some(def) => def.next(&self.data, &mut spot.def)?,
            None => 0,
        };
        spot.index += 1;
        let value = (def == self.max_def).then_some(spot.value);
        spot.value += u32::from(value.is_some());
        Some((rep, def, value))
    }

    /// The place in the dictionary of a value, for pages that have one.
    pub fn place(&self, value: u32, spot: &mut Spot) -> Option<(u32, &Arc<Dictionary>)> {
        let Body::Places(packed, dictionary) = &self.body else {
            return None;
        };
        Some((self.unpack(packed, value, spot)?, dictionary))
    }

    fn unpack(&self, packed: &Packed, value: u32, spot: &mut Spot) -> Option<u32> {
        let mut place = packed.seek(&self.data, value, spot.walk)?;
        let found = packed.next(&self.data, &mut place)?;
        spot.walk = Some((value + 1, place));
        Some(found)
    }

    /// The bytes of a value as the plain encoding has them. `room` is used
    /// where they do not lie together.
    pub fn get<'a>(
        &'a self,
        value: u32,
        spot: &mut Spot,
        room: &'a mut Vec<u8>,
    ) -> Option<&'a [u8]> {
        room.clear();
        match &self.body {
            Body::Fixed(..) | Body::Spans(_) => return lookup(&self.body, &self.data, value),
            Body::Places(packed, dictionary) => {
                return dictionary.get(self.unpack(packed, value, spot)?);
            }
            Body::Split(start, width, count) => {
                if value as usize >= *count {
                    return None;
                }
                for byte in 0..*width {
                    room.push(*self.data.get(start + byte * count + value as usize)?);
                }
            }
            Body::Bits(start) => {
                let byte = self.data.get(start + value as usize / 8)?;
                room.push(byte >> (value % 8) & 1);
            }
            Body::Runs(packed) => room.push(self.unpack(packed, value, spot)? as u8),
            Body::Whole(values) => {
                room.extend_from_slice(&values.get(value as usize)?.to_le_bytes());
            }
        }
        Some(room)
    }

    pub fn weight(&self) -> usize {
        let levels = [&self.rep, &self.def].into_iter().flatten();
        size_of::<Self>()
            + self.data.capacity()
            + self.body.weight()
            + self.marks.capacity() * size_of::<Mark>()
            + levels.map(Packed::weight).sum::<usize>()
    }

    fn read_body(
        &mut self,
        encoding: u8,
        start: usize,
        leaf: &Leaf,
        present: u32,
        dictionary: Option<&Arc<Dictionary>>,
    ) -> Result<()> {
        let end = self.data.len();
        let whole = matches!(leaf.physical, Physical::Int32 | Physical::Int64);
        self.body = match encoding {
            0 => plain(&self.data, start, leaf, present),
            // A page of nulls needs no dictionary.
            2 | 8 if present == 0 => Body::Bits(end),
            2 | 8 => {
                let dictionary = dictionary.ok_or_else(|| {
                    Error::Damaged("the dictionary of the column is missing".into())
                })?;
                let width = u32::from(*self.data.get(start).ok_or_else(damaged)?);
                let mut packed = Packed::new(start + 1, end, width).ok_or_else(damaged)?;
                packed.mark(&self.data, present);
                Body::Places(packed, Arc::clone(dictionary))
            }
            3 if leaf.physical == Physical::Bool => {
                let head = self.data.get(start..).and_then(|rest| rest.first_chunk());
                let len = u32::from_le_bytes(*head.ok_or_else(damaged)?) as usize;
                let from = start + 4;
                let mut packed =
                    Packed::new(from, end.min(from.saturating_add(len)), 1).ok_or_else(damaged)?;
                packed.mark(&self.data, present);
                Body::Runs(packed)
            }
            5 if whole => Body::Whole(delta(&self.data, start, present).ok_or_else(damaged)?.0),
            6 if leaf.physical == Physical::Bytes => {
                let (lens, at) = delta(&self.data, start, present).ok_or_else(damaged)?;
                Body::Spans(spans(&lens, at, end))
            }
            7 if matches!(leaf.physical, Physical::Bytes | Physical::Fixed) => {
                let (text, spans) = shared(&self.data, start, present).ok_or_else(damaged)?;
                // The levels are still needed, so the values go after them.
                self.data.truncate(start);
                self.data.extend_from_slice(&text);
                let shift = u32::try_from(start).map_err(|_| damaged())?;
                Body::Spans(
                    spans
                        .into_iter()
                        .map(|(at, len)| (at + shift, len))
                        .collect(),
                )
            }
            9 if leaf.width > 0 && leaf.physical != Physical::Bool => {
                Body::Split(start, leaf.width, (end - start) / leaf.width)
            }
            _ => {
                return Err(Error::Unsupported(
                    "the column is stored in a way that is not known".into(),
                ));
            }
        };
        Ok(())
    }
}

/// Numbers stored as their differences, up to `most`, and where they end.
fn delta(data: &[u8], start: usize, most: u32) -> Option<(Vec<i64>, usize)> {
    let mut r = Reader::new(data);
    r.at = start;
    let block = r.varint().ok().filter(|&n| n <= 1 << 20)? as usize;
    let parts = r.varint().ok().filter(|&n| n > 0 && n <= block as u64)? as usize;
    let count = r.varint().ok()?.min(u64::from(most)) as usize;
    let per = block / parts;
    if !per.is_multiple_of(8) || per == 0 || per * parts != block {
        return None;
    }
    let mut value = r.int().ok()?;
    // Grown as it is filled: the count is only what the file says.
    let mut values = Vec::with_capacity(count.min(1 << 16));
    if count > 0 {
        values.push(value);
    }
    while values.len() < count {
        let least = r.int().ok()?;
        let widths = r.at..r.at + parts;
        data.get(widths.clone())?;
        r.at = widths.end;
        for at in widths {
            if values.len() >= count {
                break;
            }
            let width = u32::from(data[at]);
            if width > 64 {
                return None;
            }
            let bytes = per / 8 * width as usize;
            let from = r.at as u64 * 8;
            for place in 0..per.min(count - values.len()) as u64 {
                let step = bits(data, from + place * u64::from(width), width);
                value = value.wrapping_add(least).wrapping_add(step as i64);
                values.push(value);
            }
            // The last part may be cut after the values that count.
            r.at = (r.at + bytes).min(data.len());
        }
    }
    Some((values, r.at))
}

fn spans(lens: &[i64], start: usize, end: usize) -> Vec<(u32, u32)> {
    let mut at = start;
    let mut spans = Vec::with_capacity(lens.len());
    for &len in lens {
        match usize::try_from(len) {
            Ok(len) if len <= end - at => {
                spans.push((at as u32, len as u32));
                at += len;
            }
            _ => break,
        }
    }
    spans
}

type Spans = Vec<(u32, u32)>;

/// Texts that share their beginning with the one before.
fn shared(data: &[u8], start: usize, most: u32) -> Option<(Vec<u8>, Spans)> {
    let (same, at) = delta(data, start, most)?;
    let (lens, at) = delta(data, at, most)?;
    let mut text = Vec::new();
    let mut spans: Spans = Vec::with_capacity(same.len());
    let mut from = at;
    for (&same, &len) in same.iter().zip(&lens) {
        let (same, len) = (usize::try_from(same).ok()?, usize::try_from(len).ok()?);
        let (before, whole) = spans.last().copied().unwrap_or((0, 0));
        let rest = data.get(from..from.checked_add(len)?)?;
        // A few bytes can ask for a long text again and again.
        if same > whole as usize || text.len() + same + len > MAX_BYTES as usize / 4 {
            return None;
        }
        from += len;
        let start = text.len();
        text.extend_from_within(before as usize..before as usize + same);
        text.extend_from_slice(rest);
        spans.push((start as u32, (same + len) as u32));
    }
    Some((text, spans))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn differences_are_added_up() {
        // The specification's example: 7, 5, 3, 1, 2, 3, 4, 5.
        let mut data = vec![0x80, 1, 4, 8, 14, 3, 2, 0, 0, 0, 0b11_00_00_00, 0x3F];
        data.extend([0; 6]);
        let (values, end) = delta(&data, 0, 8).unwrap();
        assert_eq!(values, [7, 5, 3, 1, 2, 3, 4, 5]);
        assert_eq!(end, data.len());
        assert!(delta(&[0x80, 1, 0, 8, 14], 0, 8).is_none());
        assert!(delta(&[], 0, 8).is_none());
    }

    #[test]
    fn a_header_that_ends_early_asks_for_more() {
        let header = [0x15, 0, 0x15, 20, 0x15, 20, 0x2C, 0x15, 4, 0x15, 0, 0, 0];
        let read = Header::parse(&header).unwrap();
        assert_eq!((read.values, read.packed, read.size), (2, 10, 13));
        for end in 0..header.len() {
            assert_eq!(Header::parse(&header[..end]).unwrap_err(), Fault::Short);
        }
    }
}
