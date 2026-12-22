//! Long texts, which Stata keeps after the rows, one after the other, each
//! with the row and variable that first used it.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Mutex, PoisonError};

use super::header::{Header, damaged, until_zero};
use crate::Result;
use crate::delimited::CELL_CHARS;
use crate::source::Source;
use crate::values::Window;

/// Of so many texts the place of one is kept.
const EVERY: u64 = 16;
/// Bytes of a text that are read: more characters than a cell shows.
const SHOWN: u64 = CELL_CHARS as u64 * 4 + 4;

/// The row and the variable, counted from 1, which is the order Stata writes.
type Key = (u64, u32);

#[derive(Debug, Clone, Copy)]
struct Entry {
    key: Key,
    binary: bool,
    text: u64,
    size: u64,
    next: u64,
}

pub(super) struct LongTexts(Mutex<Found>);

/// What is known of the list, which is read as far as is needed.
struct Found {
    window: Window,
    marks: Vec<(Key, u64)>,
    count: u64,
    last: Key,
    /// Where to read on; none at the end.
    next: Option<u64>,
    /// Every place, for a file that is not in order.
    all: Option<HashMap<Key, u64>>,
}

impl LongTexts {
    pub fn new(about: &Header) -> Self {
        Self(Mutex::new(Found {
            window: Window::default(),
            marks: Vec::new(),
            count: 0,
            last: (0, 0),
            next: about.long,
            all: None,
        }))
    }

    pub fn write(
        &self,
        source: &Source,
        about: &Header,
        cell: &[u8],
        out: &mut String,
    ) -> Result<()> {
        // How many of the eight bytes are the variable's.
        let split = match about.version {
            117 => 4,
            118 => 2,
            _ => 3,
        };
        let (variable, row) = cell.split_at_checked(split).unwrap_or_default();
        let key = (
            about.order.unsigned(row),
            about.order.unsigned(variable) as u32,
        );
        if key == (0, 0) {
            return Ok(());
        }
        let entry = {
            let mut found = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            found.find(source, about, key)?
        };
        let entry = entry.ok_or_else(|| damaged("a long text is not there"))?;
        let mut bytes = vec![0; entry.size.min(SHOWN) as usize];
        source.read_at(entry.text, &mut bytes)?;
        let shown = until_zero(&bytes);
        // Any bytes at all may be kept as a long text, such as a picture.
        if entry.binary && (shown.len() + 1 < bytes.len() || std::str::from_utf8(shown).is_err()) {
            let _ = write!(out, "({} bytes)", entry.size);
        } else {
            about.text.write(shown, out);
        }
        Ok(())
    }
}

impl Found {
    fn entry(&mut self, source: &Source, about: &Header, at: u64) -> Result<Option<Entry>> {
        // `GSO`, variable, row, kind, size.
        let row = if about.version == 117 { 4 } else { 8 };
        let Some(head) = self.window.get(source, at, 12 + row)? else {
            return Ok(None);
        };
        if !head.starts_with(b"GSO") {
            return Ok(None);
        }
        let text = at + 12 + row as u64;
        let size = about.order.unsigned(&head[8 + row..]);
        if size > source.len() - text {
            return Ok(None);
        }
        Ok(Some(Entry {
            key: (
                about.order.unsigned(&head[7..7 + row]),
                about.order.unsigned(&head[3..7]) as u32,
            ),
            binary: head[7 + row] == 129,
            text,
            size,
            next: text + size,
        }))
    }

    fn find(&mut self, source: &Source, about: &Header, key: Key) -> Result<Option<Entry>> {
        if self.all.is_none() && key <= self.last {
            let before = self.marks.partition_point(|(mark, _)| *mark <= key);
            let mut at = before.checked_sub(1).map(|mark| self.marks[mark].1);
            for _ in 0..EVERY {
                let Some(place) = at else { break };
                match self.entry(source, about, place)? {
                    Some(entry) if entry.key == key => return Ok(Some(entry)),
                    Some(entry) => at = Some(entry.next),
                    None => break,
                }
            }
            // It may still come later, out of order.
        }
        if let Some(&at) = self.all.as_ref().and_then(|all| all.get(&key)) {
            return self.entry(source, about, at);
        }
        while let Some(at) = self.next {
            let Some(entry) = self.entry(source, about, at)? else {
                self.next = None;
                break;
            };
            self.next = Some(entry.next);
            if self.all.is_none() && entry.key <= self.last {
                self.keep_all(source, about, at)?;
            }
            if let Some(all) = &mut self.all {
                all.insert(entry.key, at);
            } else {
                if self.count.is_multiple_of(EVERY) {
                    self.marks.push((entry.key, at));
                }
                self.count += 1;
                self.last = entry.key;
            }
            if entry.key == key {
                return Ok(Some(entry));
            }
        }
        Ok(None)
    }

    /// Goes through the list again up to `end`, keeping every place.
    fn keep_all(&mut self, source: &Source, about: &Header, end: u64) -> Result<()> {
        let mut all = HashMap::new();
        let mut at = about.long.unwrap_or(end);
        while at < end {
            let Some(entry) = self.entry(source, about, at)? else {
                break;
            };
            all.insert(entry.key, at);
            at = entry.next;
        }
        self.marks = Vec::new();
        self.all = Some(all);
        Ok(())
    }
}
