//! The one place a file becomes sheets. The engines in `prev-sheet` plug in
//! here; until they do, `PREV_FAKE_SHEET` stands in for them with a made-up
//! sheet (see `fake`).

use std::path::Path;
use std::sync::Arc;

use prev_sheet::{Error, Result, Sheet};

use super::fake::{self, Fake};

type Opener = Box<dyn Fn(usize) -> Result<Arc<dyn Sheet>> + Send + Sync>;

/// A file's sheets. Opening one reads from the file, so it is done on the
/// worker's thread.
pub struct Workbook {
    pub names: Vec<String>,
    opener: Opener,
}

impl Workbook {
    pub fn sheet(&self, index: usize) -> Result<Arc<dyn Sheet>> {
        (self.opener)(index)
    }
}

/// The row count asked for with `PREV_FAKE_SHEET`, if it is set.
fn fake_rows() -> Option<u64> {
    let value = std::env::var("PREV_FAKE_SHEET").ok()?;
    Some(value.trim().parse().unwrap_or(fake::ROWS))
}

/// Whether the grid is ready to show spreadsheets. Until the engines are
/// part of the build only the made-up sheet is.
pub fn available() -> bool {
    fake_rows().is_some()
}

pub fn open(path: &Path) -> Result<Workbook> {
    // The file must be there and readable even when a made-up sheet is
    // shown instead, so that opening behaves as it will with the engines.
    std::fs::metadata(path)?;
    if let Some(rows) = fake_rows() {
        let sizes = [rows, 300, 5_000];
        return Ok(Workbook {
            names: ["Accounts", "Small", "Notes"]
                .map(str::to_owned)
                .to_vec(),
            opener: Box::new(move |index| {
                let rows = sizes.get(index).copied().ok_or_else(|| {
                    Error::Damaged("there is no such sheet".to_owned())
                })?;
                Ok(Arc::new(Fake::new(rows)))
            }),
        });
    }
    Err(Error::Unsupported(
        "the spreadsheet engines are not part of this build".to_owned(),
    ))
}
