//! Positional reads of the file, behind a trait so that tests can read from
//! memory. The file itself is `crate::source::Source`, shared with the
//! delimited text reader.

use crate::source::Source;
use crate::{Error, Result};

pub(crate) trait ReadAt: Send + Sync {
    fn len(&self) -> u64;

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Reads what lies inside the file of `buf`, as far as there is any.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize>;

    /// `Changed` if the file is no longer what it was. Called at the start of
    /// each request, since reads look only now and then.
    fn check(&self) -> Result<()> {
        Ok(())
    }
}

impl ReadAt for Source {
    fn len(&self) -> u64 {
        Source::len(self)
    }

    fn is_empty(&self) -> bool {
        Source::is_empty(self)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        Source::read_at(self, offset, buf)
    }

    fn check(&self) -> Result<()> {
        Source::check(self)
    }
}

/// Fills `buf` or fails. A file that ends early after it was measured was cut
/// by another program, so that is `Changed` and not a damaged archive.
pub(crate) fn read_exact_at(source: &dyn ReadAt, offset: u64, buf: &mut [u8]) -> Result<()> {
    let end = offset.checked_add(buf.len() as u64).ok_or(Error::Changed)?;
    if end > source.len() {
        return Err(Error::Changed);
    }
    match source.read_at(offset, buf)? {
        count if count == buf.len() => Ok(()),
        _ => Err(Error::Changed),
    }
}

/// A copy of up to `len` bytes at `offset`, shortened at the end of the file.
pub(crate) fn read_vec(source: &dyn ReadAt, offset: u64, len: u64) -> Result<Vec<u8>> {
    let end = offset.saturating_add(len).min(source.len());
    let want = end.saturating_sub(offset);
    let mut out = vec![0; usize::try_from(want).map_err(|_| Error::Changed)?];
    read_exact_at(source, offset, &mut out)?;
    Ok(out)
}
