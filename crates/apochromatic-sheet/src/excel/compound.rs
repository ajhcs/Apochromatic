//! Compound files, the small file system in which programs before 2007 kept
//! their documents. A stream inside one lies in sectors that need not follow
//! each other; here it is read as if they did.

use std::sync::Arc;

use super::read_at::{ReadAt, read_vec};
use crate::{Error, Result};

pub(crate) const SIGNATURE: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// Directory entries beyond this are not a document.
const MAX_ENTRIES: usize = 1 << 16;
/// Sector numbers from here on have a meaning of their own.
const FIRST_SPECIAL: u32 = 0xFFFF_FFFA;

fn damaged(what: &str) -> Error {
    Error::Damaged(format!("the workbook is damaged: {what}"))
}

struct Entry {
    name: String,
    stream: bool,
    start: u32,
    size: u64,
}

pub(crate) struct Compound {
    source: Arc<dyn ReadAt>,
    sector: u64,
    small_sector: u64,
    /// Streams below this size are kept in small sectors.
    small_below: u64,
    table: Vec<u32>,
    small_table: Vec<u32>,
    entries: Vec<Entry>,
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    let bytes = bytes.get(at..).and_then(|rest| rest.first_chunk());
    u16::from_le_bytes(*bytes.unwrap_or(&[0; 2]))
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    let bytes = bytes.get(at..).and_then(|rest| rest.first_chunk());
    u32::from_le_bytes(*bytes.unwrap_or(&[0; 4]))
}

fn numbers(bytes: &[u8]) -> impl Iterator<Item = u32> {
    bytes
        .as_chunks()
        .0
        .iter()
        .map(|&four| u32::from_le_bytes(four))
}

/// The sectors of a chain that begins at `start`, as far as it makes sense.
fn chain(table: &[u32], start: u32) -> Vec<u32> {
    let mut sectors = Vec::new();
    let mut at = start;
    // A chain that comes back to itself ends when it is as long as the table.
    while at < FIRST_SPECIAL && sectors.len() < table.len() {
        let Some(&next) = table.get(at as usize) else {
            break;
        };
        sectors.push(at);
        at = next;
    }
    sectors
}

impl Compound {
    pub(crate) fn open(source: Arc<dyn ReadAt>) -> Result<Self> {
        let head = read_vec(source.as_ref(), 0, 512)?;
        if head.len() < 512 || !head.starts_with(&SIGNATURE) {
            return Err(damaged("it does not begin as it should"));
        }
        let (shift, small_shift) = (u16_at(&head, 30), u16_at(&head, 32));
        if !(9..=16).contains(&shift) || !(4..=shift).contains(&small_shift) {
            return Err(damaged("its sectors are of no known size"));
        }
        let mut file = Self {
            sector: 1 << shift,
            small_sector: 1 << small_shift,
            small_below: u64::from(u32_at(&head, 56)),
            table: Vec::new(),
            small_table: Vec::new(),
            entries: Vec::new(),
            source,
        };
        let most = (file.source.len() / file.sector) as usize + 1;
        // Where the parts of the table are: 109 in the head, the rest in
        // sectors of their own, each of which ends with the next one.
        let mut parts: Vec<u32> = numbers(&head[76..]).collect();
        let mut next = u32_at(&head, 68);
        let mut seen = 0;
        while next < FIRST_SPECIAL && seen < most {
            let sector = file.read_sector(next)?;
            let Some((list, last)) = sector.split_last_chunk::<4>() else {
                break;
            };
            parts.extend(numbers(list));
            next = u32::from_le_bytes(*last);
            seen += 1;
        }
        parts.retain(|&part| part < FIRST_SPECIAL);
        for part in parts
            .into_iter()
            .take(most / (file.sector as usize / 4) + 1)
        {
            let sector = file.read_sector(part)?;
            file.table.extend(numbers(&sector));
        }
        file.table.truncate(most);
        for sector in chain(&file.table, u32_at(&head, 60)) {
            let sector = file.read_sector(sector)?;
            file.small_table.extend(numbers(&sector));
        }
        file.read_directory(u32_at(&head, 48))?;
        Ok(file)
    }

    fn read_directory(&mut self, start: u32) -> Result<()> {
        let old = self.sector == 512;
        for sector in chain(&self.table, start) {
            let sector = self.read_sector(sector)?;
            for entry in sector.as_chunks::<128>().0 {
                if self.entries.len() >= MAX_ENTRIES {
                    return Ok(());
                }
                let size = usize::from(u16_at(entry, 64)).clamp(2, 64) - 2;
                let units = entry[..size].as_chunks().0.iter();
                let units: Vec<u16> = units.map(|&two| u16::from_le_bytes(two)).collect();
                let (low, high) = (u32_at(entry, 120), u32_at(entry, 124));
                self.entries.push(Entry {
                    name: String::from_utf16_lossy(&units),
                    stream: entry[66] == 2,
                    start: u32_at(entry, 116),
                    // Files with small sectors may hold anything in the upper half.
                    size: u64::from(low) | if old { 0 } else { u64::from(high) << 32 },
                });
            }
        }
        Ok(())
    }

    fn place(&self, sector: u32) -> u64 {
        (u64::from(sector) + 1) * self.sector
    }

    /// The part of a sector that is in the file, as the last may be cut off.
    fn read_sector(&self, sector: u32) -> Result<Vec<u8>> {
        let bytes = read_vec(self.source.as_ref(), self.place(sector), self.sector)?;
        if bytes.is_empty() {
            return Err(damaged("a sector lies outside the file"));
        }
        Ok(bytes)
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    fn find(&self, name: &str) -> Option<&Entry> {
        let mut entries = self.entries.iter();
        entries.find(|entry| entry.stream && entry.name.eq_ignore_ascii_case(name))
    }

    /// The stream of this name, to be read like a file.
    pub(crate) fn stream(&self, name: &str) -> Option<Chained> {
        let entry = self.find(name)?;
        let mut runs = Runs::default();
        // What lies after the end of a file that was cut is left out.
        let file = self.source.len();
        if entry.size >= self.small_below {
            for sector in chain(&self.table, entry.start) {
                let place = self.place(sector);
                runs.push(place, self.sector.min(file.saturating_sub(place)));
                if place + self.sector > file {
                    break;
                }
            }
        } else {
            // Small sectors lie in a stream that belongs to the first entry.
            let within: Vec<u64> = chain(&self.table, self.entries.first()?.start)
                .into_iter()
                .map(|sector| self.place(sector))
                .collect();
            for small in chain(&self.small_table, entry.start) {
                let at = u64::from(small) * self.small_sector;
                let sector = usize::try_from(at / self.sector).ok()?;
                let Some(place) = within.get(sector) else {
                    break;
                };
                let place = place + at % self.sector;
                runs.push(place, self.small_sector.min(file.saturating_sub(place)));
                if place + self.small_sector > file {
                    break;
                }
            }
        }
        Some(Chained {
            // A size that is more than its sectors hold is cut to that.
            len: entry.size.min(runs.len),
            runs: runs.list,
            source: Arc::clone(&self.source),
        })
    }
}

/// Stretches of the file, those that touch joined into one.
#[derive(Default)]
struct Runs {
    /// Where each begins in the stream, and in the file.
    list: Vec<(u64, u64)>,
    len: u64,
}

impl Runs {
    fn push(&mut self, place: u64, size: u64) {
        let touches = self
            .list
            .last()
            .is_some_and(|&(start, at)| at + (self.len - start) == place);
        if !touches {
            self.list.push((self.len, place));
        }
        self.len += size;
    }
}

/// A stream, made of stretches of the file.
pub(crate) struct Chained {
    source: Arc<dyn ReadAt>,
    runs: Vec<(u64, u64)>,
    len: u64,
}

impl ReadAt for Chained {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        let left = self.len.saturating_sub(offset);
        let wanted = usize::try_from(left).map_or(buf.len(), |left| left.min(buf.len()));
        let mut done = 0;
        let mut run = self.runs.partition_point(|&(start, _)| start <= offset);
        while done < wanted {
            let at = offset + done as u64;
            let Some(&(start, place)) = run.checked_sub(1).and_then(|run| self.runs.get(run))
            else {
                break;
            };
            let end = self.runs.get(run).map_or(self.len, |&(next, _)| next);
            let size = usize::try_from(end - at).map_or(wanted - done, |n| n.min(wanted - done));
            let part = &mut buf[done..done + size];
            if self.source.read_at(place + (at - start), part)? != size {
                // The file ends before its last sector does.
                return Err(damaged("it is cut short"));
            }
            done += size;
            run += 1;
        }
        Ok(done)
    }

    fn check(&self) -> Result<()> {
        self.source.check()
    }
}

/// A sheet put together in memory.
pub(crate) struct Memory(pub Vec<u8>, pub Arc<dyn ReadAt>);

impl ReadAt for Memory {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        let start = usize::try_from(offset).map_or(self.0.len(), |at| at.min(self.0.len()));
        let size = buf.len().min(self.0.len() - start);
        buf[..size].copy_from_slice(&self.0[start..start + size]);
        Ok(size)
    }

    /// The file it came from must still be the same.
    fn check(&self) -> Result<()> {
        self.1.check()
    }
}
