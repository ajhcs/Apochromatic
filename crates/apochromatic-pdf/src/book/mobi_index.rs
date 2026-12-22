//! The records of a MOBI file, how its text is packed, and the tables it
//! keeps its contents and its parts in. The layout of these follows what
//! foliate-js and libmobi document.

use std::collections::HashMap;

/// Text a book may unpack to.
const MAX_TEXT: usize = 256 << 20;
/// Text of one record; the format has 4096 bytes, some writers more.
const MAX_RECORD: usize = 1 << 20;
const MAX_ROWS: usize = 500_000;

pub(super) fn u16_at(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(2)?)?;
    Some(usize::from(u16::from_be_bytes(bytes.try_into().ok()?)))
}

pub(super) fn u32_at(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_be_bytes(bytes.try_into().ok()?)).ok()
}

/// The records of a Palm database.
pub(super) struct Records {
    bytes: Vec<u8>,
    starts: Vec<usize>,
}

impl Records {
    pub(super) fn new(bytes: Vec<u8>) -> Option<Self> {
        let count = u16_at(&bytes, 76)?;
        let starts = (0..count)
            .map_while(|index| u32_at(&bytes, 78 + index * 8))
            .collect::<Vec<_>>();
        (!starts.is_empty()).then_some(Self { bytes, starts })
    }

    pub(super) fn len(&self) -> usize {
        self.starts.len()
    }

    pub(super) fn get(&self, index: usize) -> Option<&[u8]> {
        let start = *self.starts.get(index)?;
        let end = self
            .starts
            .get(index + 1)
            .map_or(self.bytes.len(), |end| (*end).min(self.bytes.len()));
        self.bytes.get(start..end)
    }
}

/// A number written seven bits to a byte, the last marked, and its length.
fn number(bytes: &[u8], at: usize) -> (usize, usize) {
    let mut value = 0;
    for length in 0..4 {
        let Some(byte) = bytes.get(at + length) else {
            return (value, length.max(1));
        };
        value = value << 7 | usize::from(byte & 0x7f);
        if byte & 0x80 != 0 {
            return (value, length + 1);
        }
    }
    (value, 4)
}

/// Such a number read from the end of `bytes`.
fn number_at_end(bytes: &[u8]) -> usize {
    let mut value = 0;
    for byte in &bytes[bytes.len().saturating_sub(4)..] {
        if byte & 0x80 != 0 {
            value = 0;
        }
        value = value << 7 | usize::from(byte & 0x7f);
    }
    value
}

/// A text record without the data some writers put after the text.
fn without_trailers(mut record: &[u8], flags: usize) -> &[u8] {
    for bit in 1..16 {
        if flags >> bit & 1 == 1 {
            let length = number_at_end(record);
            record = &record[..record.len().saturating_sub(length)];
        }
    }
    if flags & 1 == 1
        && let Some(last) = record.last()
    {
        let length = usize::from(last & 3) + 1;
        record = &record[..record.len().saturating_sub(length)];
    }
    record
}

/// Unpacks text repeated by distance and length, as PalmDOC has it.
fn unpack(record: &[u8], out: &mut Vec<u8>) {
    let start = out.len();
    let mut at = 0;
    while let Some(&byte) = record.get(at) {
        at += 1;
        match byte {
            1..=8 => {
                let end = (at + usize::from(byte)).min(record.len());
                out.extend(&record[at..end]);
                at = end;
            }
            0x80..=0xbf => {
                let Some(&next) = record.get(at) else {
                    break;
                };
                at += 1;
                let pair = usize::from(byte) << 8 | usize::from(next);
                let distance = (pair & 0x3fff) >> 3;
                for _ in 0..(pair & 7) + 3 {
                    match out.len().checked_sub(distance) {
                        Some(from) if distance > 0 && from >= start => out.push(out[from]),
                        _ => return,
                    }
                }
            }
            0xc0.. => out.extend([b' ', byte ^ 0x80]),
            _ => out.push(byte),
        }
        if out.len() - start > MAX_RECORD {
            return;
        }
    }
}

/// The Huffman codes and phrases some books are packed with.
struct Phrases {
    /// By a code's first eight bits: whether they are all of it, its
    /// length, and its highest value.
    short: Vec<(bool, u32, u32)>,
    /// By length: the lowest code of it, and its highest value.
    long: Vec<(u32, u32)>,
    phrases: Vec<(Vec<u8>, bool)>,
}

impl Phrases {
    fn new(records: &Records, first: usize, count: usize) -> Option<Self> {
        let codes = records.get(first)?;
        if !codes.starts_with(b"HUFF") {
            return None;
        }
        let (short_at, long_at) = (u32_at(codes, 8)?, u32_at(codes, 12)?);
        let short = (0..256)
            .map(|index| {
                let entry = u32_at(codes, short_at.checked_add(index * 4)?)? as u32;
                Some((entry & 0x80 != 0, entry & 0x1f, entry >> 8))
            })
            .collect::<Option<Vec<_>>>()?;
        let mut long = vec![(0, 0)];
        for index in 0..32 {
            let at = long_at.checked_add(index * 8)?;
            long.push((u32_at(codes, at)? as u32, u32_at(codes, at + 4)? as u32));
        }
        let mut phrases: Vec<(Vec<u8>, bool)> = Vec::new();
        for index in 1..count.min(4096) {
            let record = records.get(first.checked_add(index)?)?;
            if !record.starts_with(b"CDIC") {
                return None;
            }
            let (start, total, bits) =
                (u32_at(record, 4)?, u32_at(record, 8)?, u32_at(record, 12)?);
            let table = record.get(start..)?;
            let here = (1 << bits.min(16)).min(total.saturating_sub(phrases.len()));
            for entry in 0..here {
                let at = u16_at(table, entry * 2)?;
                let head = u16_at(table, at)?;
                let data = table.get(at + 2..at + 2 + (head & 0x7fff))?;
                phrases.push((data.to_vec(), head & 0x8000 != 0));
            }
        }
        Some(Self {
            short,
            long,
            phrases,
        })
    }

    fn unpack(&self, record: &[u8], out: &mut Vec<u8>, depth: usize, limit: usize) {
        let bits = record.len() * 8;
        let mut at = 0;
        while at < bits && out.len() < limit {
            let mut window = 0u64;
            for index in 0..5 {
                let byte = record.get(at / 8 + index).copied().unwrap_or(0);
                window = window << 8 | u64::from(byte);
            }
            let window = (window >> (8 - at % 8)) as u32;
            let (whole, mut length, mut highest) = self.short[(window >> 24) as usize];
            if !whole {
                while length < 32
                    && self
                        .long
                        .get(length as usize)
                        .is_some_and(|(lowest, _)| length == 0 || window >> (32 - length) < *lowest)
                {
                    length += 1;
                }
                highest = self.long.get(length as usize).map_or(0, |entry| entry.1);
            }
            if length == 0 {
                return;
            }
            at += length as usize;
            if at > bits {
                return;
            }
            let code = highest.wrapping_sub(window >> (32 - length)) as usize;
            let Some((phrase, plain)) = self.phrases.get(code) else {
                return;
            };
            if *plain {
                out.extend(phrase);
            } else if depth < 20 {
                // A phrase may be packed itself.
                self.unpack(phrase, out, depth + 1, limit);
            }
        }
    }
}

/// How the text of a book is packed, from its header.
pub(super) struct Packing {
    pub method: usize,
    pub records: usize,
    pub flags: usize,
    pub codes: usize,
    pub code_records: usize,
}

/// The whole text of the book whose header is record `base`.
pub(super) fn text(records: &Records, base: usize, packing: &Packing) -> Option<Vec<u8>> {
    let phrases = match packing.method {
        1 | 2 => None,
        17480 => Some(Phrases::new(
            records,
            base.checked_add(packing.codes)?,
            packing.code_records,
        )?),
        _ => return None,
    };
    let mut out = Vec::new();
    for index in 1..=packing.records {
        // Without its last records, the start of a book is still there.
        let Some(record) = records.get(base + index) else {
            break;
        };
        let record = without_trailers(record, packing.flags);
        match &phrases {
            Some(phrases) => {
                let limit = out.len() + MAX_RECORD;
                phrases.unpack(record, &mut out, 0, limit);
            }
            None if packing.method == 2 => unpack(record, &mut out),
            None => out.extend(record),
        }
        if out.len() > MAX_TEXT {
            break;
        }
    }
    Some(out)
}

/// A row of a table: its name, and the values it has for each tag.
pub(super) struct Row {
    pub name: String,
    tags: Vec<(u8, Vec<usize>)>,
}

impl Row {
    pub(super) fn value(&self, tag: u8, index: usize) -> Option<usize> {
        self.tags
            .iter()
            .find(|(other, _)| *other == tag)
            .and_then(|(_, values)| values.get(index))
            .copied()
    }
}

pub(super) struct Table {
    pub rows: Vec<Row>,
    /// Texts the rows lead to by number.
    pub labels: HashMap<usize, Vec<u8>>,
}

/// Reads the table that begins at record `first`.
pub(super) fn table(records: &Records, first: usize) -> Option<Table> {
    let head = records.get(first)?;
    if !head.starts_with(b"INDX") {
        return None;
    }
    let (tag_at, count, label_records) = (u32_at(head, 4)?, u32_at(head, 24)?, u32_at(head, 52)?);
    let tags = head.get(tag_at..)?;
    if !tags.starts_with(b"TAGX") {
        return None;
    }
    let controls = u32_at(tags, 8)?.min(64);
    let kinds: Vec<&[u8]> = tags
        .get(12..u32_at(tags, 4)?)?
        .as_chunks::<4>()
        .0
        .iter()
        .map(|kind| &kind[..])
        .collect();

    let mut labels = HashMap::new();
    for index in 0..label_records.min(1024) {
        let Some(record) = records.get(first + count + 1 + index) else {
            break;
        };
        let mut at = 0;
        while at < record.len() && labels.len() < MAX_ROWS {
            let (length, digits) = number(record, at);
            let start = at + digits;
            let end = (start + length).min(record.len());
            if let Some(label) = record.get(start..end) {
                labels.insert(index * 0x10000 + at, label.to_vec());
            }
            at = end.max(start);
        }
    }

    let mut rows = Vec::new();
    for index in 0..count.min(65_536) {
        let Some(record) = records.get(first + 1 + index) else {
            break;
        };
        if !record.starts_with(b"INDX") {
            break;
        }
        let (offsets, here) = (u32_at(record, 20)?, u32_at(record, 24)?);
        for row in 0..here {
            let Some(row) = u16_at(record, offsets.saturating_add(4 + 2 * row))
                .and_then(|at| read_row(record, at, controls, &kinds))
            else {
                break;
            };
            rows.push(row);
            if rows.len() >= MAX_ROWS {
                break;
            }
        }
    }
    Some(Table { rows, labels })
}

fn read_row(record: &[u8], at: usize, controls: usize, kinds: &[&[u8]]) -> Option<Row> {
    let length = usize::from(*record.get(at)?);
    let name = record.get(at + 1..at + 1 + length)?;
    let start = at + 1 + length;
    let mut at = start + controls;
    let mut control = 0;
    // How many values each tag has, or how many bytes of them.
    let mut wanted = Vec::new();
    for kind in kinds {
        let (tag, width, mask, end) = (kind[0], usize::from(kind[1]), kind[2], kind[3]);
        if end & 1 == 1 {
            control += 1;
            continue;
        }
        let value = record.get(start + control)? & mask;
        if value == 0 || mask == 0 {
            continue;
        }
        if value == mask && mask.count_ones() > 1 {
            let (bytes, digits) = number(record, at);
            at += digits;
            wanted.push((tag, None, bytes));
        } else {
            let count = usize::from(value >> mask.trailing_zeros());
            wanted.push((tag, Some(count * width), 0));
        }
    }
    let mut tags = Vec::new();
    for (tag, count, bytes) in wanted {
        let mut values = Vec::new();
        let end = at + bytes;
        while at < record.len()
            && match count {
                Some(count) => values.len() < count,
                None => at < end,
            }
        {
            let (value, digits) = number(record, at);
            at += digits;
            values.push(value);
        }
        tags.push((tag, values));
    }
    Some(Row {
        name: String::from_utf8_lossy(name).into_owned(),
        tags,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_text_unpacks() {
        let mut out = Vec::new();
        // "abc", then three bytes from three back, " d" in one byte.
        unpack(&[b'a', b'b', b'c', 0x80, 0x18, b'd' ^ 0x80], &mut out);
        assert_eq!(out, b"abcabc d");
        // A distance before the start ends the record.
        unpack(&[b'x', 0x80, 0x48, b'y'], &mut out);
        assert_eq!(out, b"abcabc dx");
    }

    #[test]
    fn trailers_come_off() {
        assert_eq!(without_trailers(b"text\x01\x00", 1), b"text\x01");
        assert_eq!(without_trailers(b"textab\x83", 2), b"text");
        assert_eq!(without_trailers(b"\xff\xff", 0xfffe), b"");
    }

    #[test]
    fn numbers_are_seven_bits_to_a_byte() {
        assert_eq!(number(&[0x11, 0x92], 0), (0x892, 2));
        assert_eq!(number(&[1], 0), (1, 1));
        assert_eq!(number(&[], 0), (0, 1));
    }
}
