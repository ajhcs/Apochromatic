//! The one place a file becomes sheets: the engines of `prev-sheet` for
//! delimited text and Excel, and, for development, `PREV_FAKE_SHEET`, which
//! stands in for them with a made-up sheet (see `fake`).

use std::path::Path;
use std::sync::Arc;

use prev_sheet::{
    DelimitedOptions, Error, Result, Sheet, SheetKind, Visibility, open_delimited, open_workbook,
};

use super::fake::{self, Fake};
use crate::filetype::Sheets;

type Opener = Box<dyn Fn(usize) -> Result<Arc<dyn Sheet>> + Send + Sync>;

/// A file's sheets. Opening one reads from the file, so it is done on the
/// worker's thread.
pub struct Workbook {
    /// The tabs: the sheets a person can see.
    pub names: Vec<String>,
    /// The tab to show first.
    pub first: usize,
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

pub fn open(path: &Path, kind: Sheets) -> Result<Workbook> {
    // The file must be there and readable even when a made-up sheet is
    // shown instead.
    std::fs::metadata(path)?;
    if let Some(rows) = fake_rows() {
        let sizes = [rows, 300, 5_000];
        return Ok(Workbook {
            names: ["Accounts", "Small", "Notes"]
                .map(str::to_owned)
                .to_vec(),
            first: 0,
            opener: Box::new(move |index| {
                let rows = sizes
                    .get(index)
                    .copied()
                    .ok_or_else(|| Error::Damaged("there is no such sheet".to_owned()))?;
                Ok(Arc::new(Fake::new(rows)))
            }),
        });
    }
    match kind {
        Sheets::Csv | Sheets::Tsv => {
            let options = DelimitedOptions {
                separator: (kind == Sheets::Tsv).then_some(b'\t'),
                ..DelimitedOptions::default()
            };
            let sheet = open_delimited(path, options)?;
            let name = path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            Ok(Workbook {
                names: vec![name],
                first: 0,
                opener: Box::new(move |_| Ok(Arc::clone(&sheet))),
            })
        }
        Sheets::Excel => {
            let workbook = Arc::new(open_workbook(path)?);
            // Tabs for the sheets that hold cells and are not hidden.
            let shown: Vec<usize> = workbook
                .sheets()
                .iter()
                .enumerate()
                .filter(|(_, info)| {
                    info.kind == SheetKind::Worksheet && info.visibility == Visibility::Visible
                })
                .map(|(at, _)| at)
                .collect();
            if shown.is_empty() {
                return Err(Error::Unsupported(
                    "the workbook has no sheet that can be shown".to_owned(),
                ));
            }
            let names = shown
                .iter()
                .filter_map(|at| workbook.sheets().get(*at))
                .map(|info| info.name.clone())
                .collect();
            let first = workbook
                .first_visible()
                .and_then(|first| shown.iter().position(|at| *at == first))
                .unwrap_or(0);
            Ok(Workbook {
                names,
                first,
                opener: Box::new(move |index| {
                    let at = shown
                        .get(index)
                        .copied()
                        .ok_or_else(|| Error::Damaged("there is no such sheet".to_owned()))?;
                    workbook.sheet(at)
                }),
            })
        }
    }
}
