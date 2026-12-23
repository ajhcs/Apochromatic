//! The file a sheet is read from, shared by every reader of that sheet.
//!
//! Facts for anyone using it (the delimited text and Excel readers do):
//!
//! - Reads are positional (`pread` on Unix, `ReadFile` with an offset on
//!   Windows). There is no cursor, so any number of threads read at once
//!   through a shared reference, without a lock.
//! - There is no memory mapping: a file cut short while open gives an error
//!   here instead of ending the program.
//! - The file is opened with the standard library's defaults, which on Windows
//!   share it for reading, writing and deleting. Other programs are not locked
//!   out, and may change it, which is what [`Error::Changed`] is for.
//! - The size and modification time are noted at open. A read does not look at
//!   them every time: it looks at most once per [`CHECK_EVERY`], and always
//!   when the file turns out shorter than it was. Call [`Source::check`] where
//!   an answer must be certain, such as at the start of a request.
//! - A read of a range inside the size noted at open fills the buffer or fails
//!   with `Changed`; it is never short. A range reaching past the end gets the
//!   bytes up to the noted end, so the caller can ask for a whole buffer
//!   without knowing the size.

use std::fs::File;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use crate::{Error, Result};

/// How often reads look at the file's size and time, at the most.
pub const CHECK_EVERY: Duration = Duration::from_millis(50);

#[derive(Debug)]
pub struct Source {
    file: File,
    len: u64,
    modified: Option<SystemTime>,
    opened: Instant,
    /// Milliseconds after `opened` of the last look at the file.
    checked: AtomicU64,
}

impl Source {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(Error::Unsupported("not a file".into()));
        }
        Ok(Self {
            file,
            len: meta.len(),
            modified: meta.modified().ok(),
            opened: Instant::now(),
            checked: AtomicU64::new(0),
        })
    }

    /// The size when the file was opened.
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Looks at the file now: `Changed` if its size or modification time
    /// differ from those at open.
    pub fn check(&self) -> Result<()> {
        let meta = self.file.metadata()?;
        self.checked.store(self.elapsed(), Ordering::Relaxed);
        if meta.len() != self.len || meta.modified().ok() != self.modified {
            return Err(Error::Changed);
        }
        Ok(())
    }

    /// Reads from `offset` as much of `buf` as lies inside the file, and
    /// returns how many bytes that is.
    pub fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        let wanted = usize::try_from(self.len.saturating_sub(offset))
            .map_or(buf.len(), |left| left.min(buf.len()));
        let mut done = 0;
        while done < wanted {
            // `done` is below the length of a slice, so the sum cannot wrap.
            match read_once(&self.file, &mut buf[done..wanted], offset + done as u64) {
                Ok(0) => {
                    // Shorter than at open.
                    return Err(Error::Changed);
                }
                Ok(n) => done += n,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error.into()),
            }
        }
        if self.due() {
            self.check()?;
        }
        Ok(done)
    }

    fn elapsed(&self) -> u64 {
        u64::try_from(self.opened.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn due(&self) -> bool {
        let every = u64::try_from(CHECK_EVERY.as_millis()).unwrap_or(50);
        self.elapsed()
            .saturating_sub(self.checked.load(Ordering::Relaxed))
            >= every
    }
}

#[cfg(unix)]
fn read_once(file: &File, buf: &mut [u8], offset: u64) -> std::io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buf, offset)
}

#[cfg(windows)]
fn read_once(file: &File, buf: &mut [u8], offset: u64) -> std::io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buf, offset)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("apochromatic-sheet-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn reads_anywhere_and_stops_at_the_end() {
        let path = temp("read", b"0123456789");
        let source = Source::open(&path).unwrap();
        let mut buf = [0u8; 4];
        assert_eq!(source.read_at(3, &mut buf).unwrap(), 4);
        assert_eq!(&buf, b"3456");
        assert_eq!(source.read_at(8, &mut buf).unwrap(), 2);
        assert_eq!(&buf[..2], b"89");
        assert_eq!(source.read_at(10, &mut buf).unwrap(), 0);
        assert_eq!(source.read_at(99, &mut buf).unwrap(), 0);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn a_file_that_grew_or_shrank_is_reported() {
        let path = temp("changed", b"0123456789");
        let source = Source::open(&path).unwrap();
        source.check().unwrap();
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"more")
            .unwrap();
        assert!(matches!(source.check(), Err(Error::Changed)));
        std::fs::write(&path, b"01234").unwrap();
        let mut buf = [0u8; 10];
        // Even when the periodic look has not come round, a short file shows.
        assert!(matches!(source.read_at(0, &mut buf), Err(Error::Changed)));
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn the_file_can_be_replaced_while_open() {
        let path = temp("share", b"abc");
        let source = Source::open(&path).unwrap();
        // Writing to a file another reader holds open must not be refused.
        std::fs::write(&path, b"abc").unwrap();
        drop(source);
        std::fs::remove_file(path).ok();
    }
}
