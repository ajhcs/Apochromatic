//! Positional reads, so several threads share one file handle without a seek
//! position. Stands in for the shared `source.rs` until that lands.

use std::fs::File;
use std::io;
use std::path::Path;

use crate::{Error, Result};

pub(crate) trait ReadAt: Send + Sync {
    fn len(&self) -> u64;
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize>;
}

pub(crate) struct FileSource {
    file: File,
    len: u64,
}

impl FileSource {
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(Self { file, len })
    }
}

impl ReadAt for FileSource {
    fn len(&self) -> u64 {
        self.len
    }

    #[cfg(windows)]
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        std::os::windows::fs::FileExt::seek_read(&self.file, buf, offset)
    }

    #[cfg(unix)]
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        std::os::unix::fs::FileExt::read_at(&self.file, buf, offset)
    }
}

/// Fills `buf` or fails. A file that ends early after it was measured was cut
/// by another program, so that is `Changed` and not a damaged archive.
pub(crate) fn read_exact_at(
    source: &dyn ReadAt,
    mut offset: u64,
    mut buf: &mut [u8],
) -> Result<()> {
    while !buf.is_empty() {
        match source.read_at(offset, buf) {
            Ok(0) => return Err(Error::Changed),
            Ok(count) => {
                let rest = buf.get_mut(count..).ok_or(Error::Changed)?;
                buf = rest;
                offset = offset.checked_add(count as u64).ok_or(Error::Changed)?;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// A copy of up to `len` bytes at `offset`, shortened at the end of the file.
pub(crate) fn read_vec(source: &dyn ReadAt, offset: u64, len: u64) -> Result<Vec<u8>> {
    let end = offset.saturating_add(len).min(source.len());
    let want = end.saturating_sub(offset);
    let mut out = vec![0; usize::try_from(want).map_err(|_| Error::Changed)?];
    read_exact_at(source, offset, &mut out)?;
    Ok(out)
}
