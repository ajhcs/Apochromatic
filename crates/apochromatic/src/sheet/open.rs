//! The one place a file becomes sheets: the engines of `apochromatic-sheet` for
//! delimited text, Excel, Numbers and datasets, and, for development, `APOCHROMATIC_FAKE_SHEET`, which
//! stands in for them with a made-up sheet (see `fake`).

use std::path::Path;
use std::sync::Arc;

use apochromatic_sheet::{
    DelimitedOptions, Error, NamedSheet, Result, Sheet, SheetKind, Unshown, Visibility,
    open_delimited, open_dta, open_numbers, open_parquet, open_por, open_sav, open_workbook,
};

use super::fake::{self, Fake};
use crate::filetype::Sheets;

type Opener = Box<dyn Fn(usize) -> Result<Arc<dyn Sheet>> + Send + Sync>;
type Counter = Box<dyn Fn(usize) -> Option<Unshown> + Send + Sync>;

/// A tab under the grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    pub name: String,
    /// It holds cells. A chart on a sheet of its own does not, and has a
    /// tab so that no one looks for it in vain.
    pub cells: bool,
}

impl Tab {
    fn cells(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            cells: true,
        }
    }
}

/// A file's sheets. Opening one reads from the file, so it is done on the
/// worker's thread.
pub struct Workbook {
    /// The sheets a person can see.
    pub tabs: Vec<Tab>,
    /// Sheets the file hides.
    pub hidden: usize,
    /// The tab to show first.
    pub first: usize,
    opener: Opener,
    counter: Counter,
}

impl Workbook {
    /// What is on a sheet and not in the grid. Reads from the file.
    pub fn unshown(&self, index: usize) -> Option<Unshown> {
        (self.counter)(index)
    }

    pub fn sheet(&self, index: usize) -> Result<Arc<dyn Sheet>> {
        (self.opener)(index)
    }
}

/// The row count asked for with `APOCHROMATIC_FAKE_SHEET`, if it is set.
fn fake_rows() -> Option<u64> {
    let value = std::env::var("APOCHROMATIC_FAKE_SHEET").ok()?;
    Some(value.trim().parse().unwrap_or(fake::ROWS))
}

pub fn open(path: &Path, kind: Sheets) -> Result<Workbook> {
    // The file must be there and readable even when a made-up sheet is
    // shown instead.
    std::fs::metadata(path)?;
    if let Some(rows) = fake_rows() {
        let sizes = [rows, 300, 5_000];
        return Ok(Workbook {
            tabs: ["Accounts", "Small", "Notes"].map(Tab::cells).to_vec(),
            hidden: 0,
            first: 0,
            counter: Box::new(|_| None),
            opener: Box::new(move |index| {
                let rows = sizes
                    .get(index)
                    .copied()
                    .ok_or_else(|| Error::Damaged("there is no such sheet".to_owned()))?;
                let fake = Fake::new(rows);
                // The last one is a dataset, whose names are not a row.
                Ok(Arc::new(if index == 2 { fake.with_fields() } else { fake }))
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
                tabs: vec![Tab::cells(name)],
                hidden: 0,
                first: 0,
                counter: Box::new(|_| None),
                opener: Box::new(move |_| Ok(Arc::clone(&sheet))),
            })
        }
        Sheets::Parquet => Ok(datasets(open_parquet(path)?)),
        Sheets::Spss => Ok(datasets(open_sav(path)?)),
        Sheets::SpssPortable => Ok(datasets(open_por(path)?)),
        Sheets::Stata => Ok(datasets(open_dta(path)?)),
        Sheets::Numbers => {
            let book = open_numbers(path)?
                .ok_or_else(|| Error::Unsupported("this is not a Numbers document".to_owned()))?;
            if book.names().is_empty() {
                return Err(Error::Unsupported(
                    "the document has no table that can be shown".to_owned(),
                ));
            }
            Ok(Workbook {
                tabs: book.names().iter().map(Tab::cells).collect(),
                hidden: 0,
                first: 0,
                counter: Box::new(|_| None),
                opener: Box::new(move |index| book.sheet(index)),
            })
        }
        Sheets::Excel => {
            let workbook = Arc::new(open_workbook(path)?);
            // Tabs for the sheets that are not hidden.
            let shown: Vec<usize> = workbook
                .sheets()
                .iter()
                .enumerate()
                .filter(|(_, info)| {
                    matches!(info.kind, SheetKind::Worksheet | SheetKind::Chart)
                        && info.visibility == Visibility::Visible
                })
                .map(|(at, _)| at)
                .collect();
            if shown.is_empty() {
                return Err(Error::Unsupported(
                    "the workbook has no sheet that can be shown".to_owned(),
                ));
            }
            let tabs: Vec<Tab> = shown
                .iter()
                .filter_map(|at| workbook.sheets().get(*at))
                .map(|info| Tab {
                    name: info.name.clone(),
                    cells: info.kind == SheetKind::Worksheet,
                })
                .collect();
            let hidden = workbook
                .sheets()
                .iter()
                .filter(|info| info.visibility != Visibility::Visible)
                .count();
            let first = workbook
                .first_visible()
                .and_then(|first| shown.iter().position(|at| *at == first))
                .filter(|at| tabs.get(*at).is_some_and(|tab| tab.cells))
                .or_else(|| tabs.iter().position(|tab| tab.cells))
                .unwrap_or(0);
            let (counted, places) = (Arc::clone(&workbook), shown.clone());
            Ok(Workbook {
                tabs,
                hidden,
                first,
                counter: Box::new(move |index| counted.unshown(*places.get(index)?).ok()),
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

/// A file whose sheets are open already, each with names of its own.
fn datasets(sheets: Vec<NamedSheet>) -> Workbook {
    Workbook {
        tabs: sheets
            .iter()
            .map(|sheet| Tab::cells(sheet.name.as_str()))
            .collect(),
        hidden: 0,
        first: 0,
        counter: Box::new(|_| None),
        opener: Box::new(move |index| {
            sheets
                .get(index)
                .map(|sheet| Arc::clone(&sheet.sheet))
                .ok_or_else(|| Error::Damaged("there is no such sheet".to_owned()))
        }),
    }
}
