//! The readers of files that are not PDF. Each looks at the first bytes and
//! the name, and leaves a file that is not its own to the next.

use std::io::Read;
use std::path::Path;

use crate::engine::{Document, Error, Result};

/// Returns `None`, without reading further, when the file is not its own.
type Reader = fn(path: &Path, head: &[u8]) -> Result<Option<Box<dyn Document>>>;

const READERS: &[Reader] = &[
    crate::apple_engine::open_apple,
    crate::office_engine::open_presentation,
    crate::word_engine::open_word,
    crate::book::open_epub,
    crate::book::open_mobi,
    crate::book::open_fb2,
    crate::book::open_html,
    crate::djvu::open,
    crate::postscript::open,
    crate::dvi::open,
];

/// As much as any reader needs to know its files by.
const HEAD: u64 = 4096;

/// Opens `path` with the reader it belongs to, or returns `None` when there
/// is none, leaving it to the PDF reader.
pub(crate) fn open(path: &Path) -> Result<Option<Box<dyn Document>>> {
    let mut head = Vec::with_capacity(HEAD as usize);
    std::fs::File::open(path)
        .and_then(|file| file.take(HEAD).read_to_end(&mut head))
        .map_err(|error| Error::Open(error.to_string()))?;
    // Most files are PDFs, and no reader has to look at those.
    if head.starts_with(b"%PDF-") {
        return Ok(None);
    }
    for reader in READERS {
        if let Some(document) = reader(path, &head)? {
            return Ok(Some(document));
        }
    }
    Ok(None)
}
