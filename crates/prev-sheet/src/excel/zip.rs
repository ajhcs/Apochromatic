//! The central directory of a ZIP file, read with positional reads. Only the
//! directory is read; each part is read when it is asked for.

use std::collections::HashMap;
use std::sync::Arc;

use super::read_at::{ReadAt, read_exact_at, read_vec};
use crate::{Error, Result};

/// A real workbook has a few hundred entries. More than this is not one.
const MAX_ENTRIES: u64 = 200_000;
const MAX_DIRECTORY: u64 = 64 << 20;
/// Deflate cannot shrink data more than 1032 times; a part that claims more is
/// lying about its size.
const MAX_RATIO: u64 = 1100;

#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub name: String,
    pub method: u16,
    pub flags: u16,
    pub compressed: u64,
    pub size: u64,
    header: u64,
}

pub(crate) struct Archive {
    pub source: Arc<dyn ReadAt>,
    entries: Vec<Entry>,
    index: HashMap<String, usize>,
}

/// Where a part's bytes lie in the file.
#[derive(Debug, Clone)]
pub(crate) struct PartSpan {
    pub start: u64,
    pub compressed: u64,
    pub size: u64,
    pub stored: bool,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(at..at.checked_add(8)?)?.try_into().ok()?,
    ))
}

fn damaged(what: &str) -> Error {
    Error::Damaged(format!("the workbook's archive is damaged: {what}"))
}

pub(crate) fn key(name: &str) -> String {
    name.trim_start_matches('/')
        .replace('\\', "/")
        .to_ascii_lowercase()
}

impl Archive {
    pub(crate) fn open(source: Arc<dyn ReadAt>) -> Result<Self> {
        let len = source.len();
        let (entries_count, dir_size, dir_offset) = find_directory(source.as_ref(), len)?;
        if entries_count > MAX_ENTRIES || dir_size > MAX_DIRECTORY {
            return Err(damaged("the directory is too large"));
        }
        if dir_offset.checked_add(dir_size).is_none_or(|end| end > len) {
            return Err(damaged("the directory lies outside the file"));
        }
        let directory = read_vec(source.as_ref(), dir_offset, dir_size)?;
        let mut entries = Vec::new();
        let mut at = 0usize;
        for _ in 0..entries_count {
            let Some((entry, next)) = parse_entry(&directory, at) else {
                break;
            };
            entries.push(entry);
            at = next;
        }
        if entries.is_empty() {
            return Err(damaged("it has no entries"));
        }
        let mut index = HashMap::with_capacity(entries.len());
        for (i, entry) in entries.iter().enumerate() {
            index.entry(key(&entry.name)).or_insert(i);
        }
        Ok(Self {
            source,
            entries,
            index,
        })
    }

    /// For a workbook that is no archive.
    pub(crate) fn none(source: Arc<dyn ReadAt>) -> Self {
        Self {
            source,
            entries: Vec::new(),
            index: HashMap::new(),
        }
    }

    pub(crate) fn find(&self, name: &str) -> Option<usize> {
        self.index.get(&key(name)).copied()
    }

    pub(crate) fn entry(&self, index: usize) -> Option<&Entry> {
        self.entries.get(index)
    }

    /// Reads the local header to find where the data starts and checks that
    /// the part fits in the file.
    pub(crate) fn span(&self, index: usize) -> Result<PartSpan> {
        let entry = self
            .entries
            .get(index)
            .ok_or_else(|| damaged("no such part"))?;
        if entry.flags & 1 != 0 {
            return Err(Error::Unsupported("the workbook is encrypted".into()));
        }
        let stored = match entry.method {
            0 => true,
            8 => false,
            other => {
                return Err(Error::Unsupported(format!(
                    "compression method {other} is not read"
                )));
            }
        };
        let mut header = [0u8; 30];
        read_exact_at(self.source.as_ref(), entry.header, &mut header)?;
        if u32_at(&header, 0) != Some(0x0403_4b50) {
            return Err(damaged("a part's header is missing"));
        }
        let name = u64::from(u16_at(&header, 26).unwrap_or(0));
        let extra = u64::from(u16_at(&header, 28).unwrap_or(0));
        let start = entry
            .header
            .checked_add(30 + name + extra)
            .ok_or_else(|| damaged("a part lies outside the file"))?;
        let end = start
            .checked_add(entry.compressed)
            .ok_or_else(|| damaged("a part lies outside the file"))?;
        if end > self.source.len() {
            return Err(damaged("a part lies outside the file"));
        }
        let limit = entry
            .compressed
            .saturating_mul(MAX_RATIO)
            .saturating_add(4096);
        if (stored && entry.size != entry.compressed) || entry.size > limit {
            return Err(damaged("a part's size does not fit its stored size"));
        }
        Ok(PartSpan {
            start,
            compressed: entry.compressed,
            size: entry.size,
            stored,
        })
    }

    /// A whole part, for the small ones. `limit` bounds what it may expand to.
    pub(crate) fn read(&self, index: usize, limit: u64) -> Result<Vec<u8>> {
        let span = self.span(index)?;
        if span.size > limit {
            return Err(Error::Damaged("a part of the workbook is too large".into()));
        }
        super::inflate::read_whole(&self.source, &span)
    }

    pub(crate) fn read_named(&self, name: &str, limit: u64) -> Result<Option<Vec<u8>>> {
        match self.find(name) {
            Some(index) => self.read(index, limit).map(Some),
            None => Ok(None),
        }
    }
}

fn find_directory(source: &dyn ReadAt, len: u64) -> Result<(u64, u64, u64)> {
    if source.is_empty() || len < 22 {
        return Err(damaged("the file is too short"));
    }
    let tail_len = len.min(22 + 65_535 + 20);
    let tail_start = len - tail_len;
    let tail = read_vec(source, tail_start, tail_len)?;
    let mut at = tail.len().saturating_sub(22);
    loop {
        if u32_at(&tail, at) == Some(0x0605_4b50) {
            let comment = usize::from(u16_at(&tail, at + 20).unwrap_or(0));
            if at + 22 + comment <= tail.len() {
                break;
            }
        }
        if at == 0 {
            return Err(damaged("no end of directory"));
        }
        at -= 1;
    }
    let mut count = u64::from(u16_at(&tail, at + 10).unwrap_or(0));
    let mut size = u64::from(u32_at(&tail, at + 12).unwrap_or(0));
    let mut offset = u64::from(u32_at(&tail, at + 16).unwrap_or(0));
    let big = count == 0xFFFF || size == 0xFFFF_FFFF || offset == 0xFFFF_FFFF;
    if big && at >= 20 && u32_at(&tail, at - 20) == Some(0x0706_4b50) {
        let record = u64_at(&tail, at - 20 + 8).unwrap_or(u64::MAX);
        let mut head = [0u8; 56];
        if record.saturating_add(56) > len {
            return Err(damaged("the large-file directory is missing"));
        }
        read_exact_at(source, record, &mut head)?;
        if u32_at(&head, 0) != Some(0x0606_4b50) {
            return Err(damaged("the large-file directory is missing"));
        }
        count = u64_at(&head, 32).unwrap_or(0);
        size = u64_at(&head, 40).unwrap_or(0);
        offset = u64_at(&head, 48).unwrap_or(0);
    }
    Ok((count, size, offset))
}

fn parse_entry(directory: &[u8], at: usize) -> Option<(Entry, usize)> {
    if u32_at(directory, at)? != 0x0201_4b50 {
        return None;
    }
    let flags = u16_at(directory, at + 8)?;
    let method = u16_at(directory, at + 10)?;
    let mut compressed = u64::from(u32_at(directory, at + 20)?);
    let mut size = u64::from(u32_at(directory, at + 24)?);
    let name_len = usize::from(u16_at(directory, at + 28)?);
    let extra_len = usize::from(u16_at(directory, at + 30)?);
    let comment_len = usize::from(u16_at(directory, at + 32)?);
    let mut header = u64::from(u32_at(directory, at + 42)?);
    let name_at = at.checked_add(46)?;
    let extra_at = name_at.checked_add(name_len)?;
    let next = extra_at.checked_add(extra_len)?.checked_add(comment_len)?;
    let name = String::from_utf8_lossy(directory.get(name_at..extra_at)?).into_owned();
    let extra = directory.get(extra_at..extra_at + extra_len)?;
    let mut pos = 0usize;
    while pos + 4 <= extra.len() {
        let id = u16_at(extra, pos)?;
        let field = usize::from(u16_at(extra, pos + 2)?);
        let body = extra.get(pos + 4..(pos + 4).checked_add(field)?)?;
        if id == 1 {
            let mut at = 0;
            if size == 0xFFFF_FFFF {
                size = u64_at(body, at)?;
                at += 8;
            }
            if compressed == 0xFFFF_FFFF {
                compressed = u64_at(body, at)?;
                at += 8;
            }
            if header == 0xFFFF_FFFF {
                header = u64_at(body, at)?;
            }
        }
        pos += 4 + field;
    }
    if next > directory.len() {
        return None;
    }
    Some((
        Entry {
            name,
            method,
            flags,
            compressed,
            size,
            header,
        },
        next,
    ))
}
