//! Finding, reading and keeping pages.
//!
//! Where the pages of a column lie is in the file's page index if it has one.
//! Otherwise the headers are read one after the other, up to the page that is
//! wanted, and their places are remembered. A few pages stay in memory, the
//! last used ones, because the next rows asked for are mostly near.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::footer::{Chunk, Footer};
use super::page::{Dictionary, Header, Page, Sort};
use super::thrift::{Fault, Reader};
use crate::source::Source;
use crate::{Cancel, Error, Result};

/// Memory for pages that are kept.
const KEPT: usize = 24 << 20;
/// The largest header of a page: it may hold the least and greatest value.
const MAX_HEADER: usize = 16 << 20;
const MAX_INDEX: u32 = 256 << 20;

#[derive(Debug, Clone, Copy)]
pub(super) struct Spot {
    offset: u64,
    /// Bytes of the header and the page.
    size: u64,
    /// Row of the group the page begins at, and rows that begin in it.
    pub first: u64,
    pub rows: u64,
}

/// By row group and column of values.
type Directories = HashMap<(usize, usize), Arc<Mutex<Directory>>>;

/// What is known of the pages of one column in one row group.
#[derive(Debug, Default)]
struct Directory {
    pages: Vec<Spot>,
    dictionary: Option<(u64, u64)>,
    /// Where to read on, and the rows and values before that.
    next: u64,
    row: u64,
    values: u64,
    done: bool,
}

#[derive(Debug, Clone)]
enum Kept {
    Page(Arc<Page>),
    Dictionary(Arc<Dictionary>),
}

#[derive(Default)]
struct Cache {
    /// By place in the file, with the time of the last use.
    pages: HashMap<u64, (Kept, usize, u64)>,
    weight: usize,
    clock: u64,
}

pub(super) struct Store {
    pub source: Source,
    pub footer: Footer,
    directories: Mutex<Directories>,
    cache: Mutex<Cache>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn damaged(what: &str) -> Error {
    Error::Damaged(what.into())
}

impl Store {
    pub fn new(source: Source, footer: Footer) -> Self {
        Self {
            source,
            footer,
            directories: Mutex::default(),
            cache: Mutex::default(),
        }
    }

    fn chunk(&self, group: usize, leaf: usize) -> Result<&Chunk> {
        let chunk = &self.footer.groups[group].chunks[leaf];
        match chunk.problem {
            Some(problem) => Err(Error::Unsupported(problem.into())),
            None => Ok(chunk),
        }
    }

    fn directory(&self, group: usize, leaf: usize) -> Arc<Mutex<Directory>> {
        Arc::clone(lock(&self.directories).entry((group, leaf)).or_default())
    }

    /// The page row `row` of the group begins in, with its number; `None`
    /// past the last.
    pub fn find(
        &self,
        group: usize,
        leaf: usize,
        row: u64,
        cancel: &Cancel,
    ) -> Result<Option<(usize, Spot)>> {
        let directory = self.directory(group, leaf);
        let mut directory = lock(&directory);
        self.extend(&mut directory, group, leaf, cancel, |directory| {
            directory.row > row
        })?;
        let at = directory
            .pages
            .partition_point(|page| page.first + page.rows <= row);
        Ok(directory
            .pages
            .get(at)
            .filter(|page| page.first <= row)
            .map(|page| (at, *page)))
    }

    /// The page with this number.
    pub fn nth(
        &self,
        group: usize,
        leaf: usize,
        number: usize,
        cancel: &Cancel,
    ) -> Result<Option<Spot>> {
        let directory = self.directory(group, leaf);
        let mut directory = lock(&directory);
        self.extend(&mut directory, group, leaf, cancel, |directory| {
            directory.pages.len() > number
        })?;
        Ok(directory.pages.get(number).copied())
    }

    /// Whether reading this row needs no page that is not in memory.
    pub fn ready(&self, group: usize, leaf: usize, row: u64) -> bool {
        let directory = self.directory(group, leaf);
        // Held by another thread that is reading it: then it is not ready.
        let Ok(directory) = directory.try_lock() else {
            return false;
        };
        let at = directory
            .pages
            .partition_point(|page| page.first + page.rows <= row);
        directory
            .pages
            .get(at)
            .is_some_and(|page| lock(&self.cache).pages.contains_key(&page.offset))
    }

    /// Reads headers until `enough`, or the end of the column.
    fn extend(
        &self,
        directory: &mut Directory,
        group: usize,
        leaf: usize,
        cancel: &Cancel,
        enough: impl Fn(&Directory) -> bool,
    ) -> Result<()> {
        if directory.done {
            return Ok(());
        }
        let chunk = self.chunk(group, leaf)?;
        let mut window = Window::default();
        if directory.next == 0 {
            directory.next = chunk.start;
            if self.take_index(directory, chunk, group, &mut window) {
                return Ok(());
            }
        }
        let repeats = self.footer.leaves[leaf].max_rep > 0;
        while !directory.done && !enough(directory) {
            cancel.check()?;
            if directory.values >= chunk.values || directory.next >= self.source.len() {
                directory.done = true;
                break;
            }
            let offset = directory.next;
            let header = window.header(&self.source, offset)?;
            let size = header.size as u64 + u64::from(header.packed);
            match header.sort {
                Sort::Dictionary => directory.dictionary = Some((offset, size)),
                Sort::Data if header.values > 0 => {
                    let mut spot = Spot {
                        offset,
                        size,
                        first: directory.row,
                        rows: u64::from(header.values),
                    };
                    if repeats {
                        // Only the levels tell how many rows there are.
                        spot.rows = match header.rows() {
                            Some(rows) => u64::from(rows),
                            None => {
                                let page =
                                    self.load(leaf, chunk, directory.dictionary, spot, true)?;
                                u64::from(page.rows)
                            }
                        };
                    }
                    directory.row += spot.rows;
                    directory.values += u64::from(header.values);
                    directory.pages.push(spot);
                }
                _ => {}
            }
            directory.next += size;
        }
        Ok(())
    }

    /// Takes the places of the pages from the file's own list. False if there
    /// is none or it makes no sense.
    fn take_index(
        &self,
        directory: &mut Directory,
        chunk: &Chunk,
        group: usize,
        window: &mut Window,
    ) -> bool {
        let rows = self.footer.groups[group].rows;
        let Some(pages) = self.read_index(chunk, rows) else {
            return false;
        };
        let start = pages.first().map_or(chunk.start, |page| page.offset);
        if chunk.start < start {
            let Ok(header) = window.header(&self.source, chunk.start) else {
                return false;
            };
            if header.sort == Sort::Dictionary {
                let size = header.size as u64 + u64::from(header.packed);
                directory.dictionary = Some((chunk.start, size));
            }
        }
        directory.pages = pages;
        directory.row = rows;
        directory.done = true;
        true
    }

    fn read_index(&self, chunk: &Chunk, rows: u64) -> Option<Vec<Spot>> {
        let (offset, size) = chunk.index.filter(|&(_, size)| size <= MAX_INDEX)?;
        if offset.checked_add(u64::from(size))? > self.source.len() {
            return None;
        }
        let mut bytes = vec![0; size as usize];
        self.source.read_at(offset, &mut bytes).ok()?;
        let mut pages: Vec<Spot> = Vec::new();
        let mut r = Reader::new(&bytes);
        let mut last = 0;
        while let Some((id, kind)) = r.field(&mut last).ok()? {
            if id != 1 {
                r.skip(kind).ok()?;
                continue;
            }
            for _ in 0..r.structs(kind).ok()? {
                let mut page = Spot {
                    offset: 0,
                    size: 0,
                    first: 0,
                    rows: 0,
                };
                let mut last = 0;
                while let Some((id, kind)) = r.field(&mut last).ok()? {
                    match (id, kind) {
                        (1, 6) => page.offset = r.size().ok()?,
                        (2, 5) => page.size = r.size().ok()?,
                        (3, 6) => page.first = r.size().ok()?,
                        _ => r.skip(kind).ok()?,
                    }
                }
                if let Some(before) = pages.last_mut() {
                    before.rows = page
                        .first
                        .checked_sub(before.first)
                        .filter(|&rows| rows > 0)?;
                } else if page.first != 0 {
                    return None;
                }
                pages.push(page);
            }
        }
        let last = pages.last_mut()?;
        last.rows = rows.checked_sub(last.first).filter(|&rows| rows > 0)?;
        Some(pages)
    }

    pub fn page(&self, group: usize, leaf: usize, spot: Spot, keep: bool) -> Result<Arc<Page>> {
        let dictionary = lock(&self.directory(group, leaf)).dictionary;
        self.load(leaf, self.chunk(group, leaf)?, dictionary, spot, keep)
    }

    fn load(
        &self,
        leaf: usize,
        chunk: &Chunk,
        dictionary: Option<(u64, u64)>,
        spot: Spot,
        keep: bool,
    ) -> Result<Arc<Page>> {
        if let Some(Kept::Page(page)) = self.kept(spot.offset) {
            return Ok(page);
        }
        let (header, bytes) = self.bytes(spot.offset, spot.size)?;
        if header.sort != Sort::Data {
            return Err(damaged("a page of the column is not where it should be"));
        }
        let dictionary = match dictionary {
            Some((offset, size)) => Some(self.dictionary(leaf, chunk, offset, size)?),
            None => None,
        };
        let page = Arc::new(Page::build(
            &header,
            &self.footer.leaves[leaf],
            chunk.codec,
            &bytes[header.size..],
            dictionary.as_ref(),
        )?);
        if keep {
            self.keep(spot.offset, Kept::Page(Arc::clone(&page)), page.weight());
        }
        Ok(page)
    }

    fn dictionary(
        &self,
        leaf: usize,
        chunk: &Chunk,
        offset: u64,
        size: u64,
    ) -> Result<Arc<Dictionary>> {
        if let Some(Kept::Dictionary(dictionary)) = self.kept(offset) {
            return Ok(dictionary);
        }
        let (header, bytes) = self.bytes(offset, size)?;
        let leaf = &self.footer.leaves[leaf];
        let dictionary = Arc::new(Dictionary::build(
            &header,
            leaf,
            chunk.codec,
            &bytes[header.size..],
        )?);
        self.keep(
            offset,
            Kept::Dictionary(Arc::clone(&dictionary)),
            dictionary.weight(),
        );
        Ok(dictionary)
    }

    /// The bytes of a page with its header.
    fn bytes(&self, offset: u64, size: u64) -> Result<(Header, Vec<u8>)> {
        let outside = || damaged("a page of the column lies outside the file");
        if offset.checked_add(size).ok_or_else(outside)? > self.source.len() {
            return Err(outside());
        }
        let mut bytes = vec![0; usize::try_from(size).map_err(|_| outside())?];
        self.source.read_at(offset, &mut bytes)?;
        let header =
            Header::parse(&bytes).map_err(|_| damaged("the head of a page cannot be read"))?;
        let end = header.size + header.packed as usize;
        if end > bytes.len() {
            return Err(damaged("a page of the column ends too early"));
        }
        bytes.truncate(end);
        Ok((header, bytes))
    }

    fn kept(&self, offset: u64) -> Option<Kept> {
        let mut cache = lock(&self.cache);
        cache.clock += 1;
        let clock = cache.clock;
        let (kept, _, used) = cache.pages.get_mut(&offset)?;
        *used = clock;
        Some(kept.clone())
    }

    fn keep(&self, offset: u64, kept: Kept, weight: usize) {
        let mut cache = lock(&self.cache);
        cache.clock += 1;
        let clock = cache.clock;
        if let Some((_, old, _)) = cache.pages.insert(offset, (kept, weight, clock)) {
            cache.weight -= old;
        }
        cache.weight += weight;
        while cache.weight > KEPT && cache.pages.len() > 1 {
            let oldest = cache
                .pages
                .iter()
                .min_by_key(|(_, (_, _, used))| *used)
                .map(|(&offset, _)| offset);
            let Some((_, weight, _)) = oldest.and_then(|offset| cache.pages.remove(&offset)) else {
                break;
            };
            cache.weight -= weight;
        }
    }
}

/// A stretch of the file read ahead, because small pages have their headers
/// close together.
#[derive(Default)]
struct Window {
    bytes: Vec<u8>,
    start: u64,
    last: u64,
}

impl Window {
    fn header(&mut self, source: &Source, offset: u64) -> Result<Header> {
        let cannot = || damaged("the head of a page cannot be read");
        let near = offset.saturating_sub(self.last) < 8 << 10;
        self.last = offset;
        let mut size = if near { 64 << 10 } else { 512 };
        loop {
            let at = offset
                .checked_sub(self.start)
                .and_then(|at| usize::try_from(at).ok())
                .filter(|&at| at < self.bytes.len());
            if let Some(at) = at {
                match Header::parse(&self.bytes[at..]) {
                    Ok(header) => return Ok(header),
                    Err(Fault::Bad) => return Err(cannot()),
                    Err(Fault::Short) => {}
                }
            }
            if size > MAX_HEADER || (self.start == offset && self.bytes.len() >= size) {
                return Err(cannot());
            }
            self.bytes.resize(size, 0);
            let got = source.read_at(offset, &mut self.bytes)?;
            self.bytes.truncate(got);
            self.start = offset;
            if got == 0 {
                return Err(cannot());
            }
            // The next turn reads more if this was too little.
            if got < size && matches!(Header::parse(&self.bytes), Err(Fault::Short)) {
                return Err(cannot());
            }
            size *= 8;
        }
    }
}
