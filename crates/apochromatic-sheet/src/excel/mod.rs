//! Excel workbooks: `.xlsx` and its kin, `.xlsb` and `.xls`. The file is read
//! through its directory with positional reads; a sheet is never loaded whole.

mod binary;
mod cells;
mod compound;
mod format;
mod formula;
mod inflate;
mod read_at;
mod related;
mod scan;
mod sheet;
mod strings;
mod styles;
mod xls;
mod xlsb;
mod xml;
mod zip;

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

pub use sheet::Unshown;

use crate::source::Source;
use binary::Dialect;
use cells::Ctx;
use compound::Compound;
use read_at::{ReadAt, read_vec};
use sheet::ExcelSheet;
use strings::SharedStrings;
use styles::{Color, Palette, Styles};
use xml::{Next, attr, attr_local, parse_u32, unescape_into};
use zip::{Archive, PartSpan};

use crate::{Error, Result, Rgb, Sheet};

/// Parts that are read whole are held to this once expanded.
const MAX_SMALL_PART: u64 = 128 << 20;
/// Sheets whose tab color is looked up when the workbook opens. Reading each
/// one's first bytes is cheap, but a workbook can have thousands.
const EAGER_TAB_COLORS: usize = 128;
/// More than this is not a workbook anyone made.
const MAX_SHEETS: usize = 10_000;
/// Shared strings of more than this are also read by a thread of their own.
const BACKGROUND_STRINGS: u64 = 256 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    Visible,
    Hidden,
    /// Hidden, and not offered by Excel's own menu.
    VeryHidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetKind {
    Worksheet,
    /// A sheet that holds one chart.
    Chart,
    Dialog,
    /// An old macro sheet.
    Macro,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SheetInfo {
    pub name: String,
    pub tab_color: Option<Rgb>,
    pub visibility: Visibility,
    pub kind: SheetKind,
    part: Option<usize>,
}

/// What every sheet of a workbook shares.
pub(crate) struct Shared {
    pub(crate) archive: Archive,
    pub(crate) dialect: Dialect,
    date1904: bool,
    styles_part: Option<usize>,
    theme_part: Option<usize>,
    strings_part: Option<usize>,
    /// Where they are in an `.xls` file, which has no parts.
    strings_span: Option<PartSpan>,
    styles: OnceLock<Arc<Styles>>,
    strings: OnceLock<Arc<SharedStrings>>,
}

impl Shared {
    pub(crate) fn styles(&self) -> Arc<Styles> {
        Arc::clone(self.styles.get_or_init(|| {
            let mut palette = Palette::default();
            if let Some(Ok(theme)) = self
                .theme_part
                .map(|part| self.archive.read(part, MAX_SMALL_PART))
            {
                palette.read_theme(&theme);
            }
            let styles = match self
                .styles_part
                .map(|part| self.archive.read(part, MAX_SMALL_PART))
            {
                Some(Ok(part)) if matches!(self.dialect, Dialect::Xlsb) => {
                    xlsb::parse_styles(&part, palette)
                }
                Some(Ok(xml)) => Styles::parse(&xml, palette),
                // A workbook with broken styles is still worth reading.
                _ => Styles::empty(),
            };
            Arc::new(styles)
        }))
    }

    pub(crate) fn strings(&self) -> Arc<SharedStrings> {
        Arc::clone(self.strings.get_or_init(|| {
            let span = match (&self.strings_span, self.strings_part) {
                (Some(span), _) => Ok(span.clone()),
                (None, Some(part)) => self.archive.span(part),
                (None, None) => return Arc::new(SharedStrings::none()),
            };
            match span {
                Ok(span) => {
                    let big = span.size > BACKGROUND_STRINGS;
                    let strings = Arc::new(SharedStrings::new(
                        Arc::clone(&self.archive.source),
                        span,
                        self.dialect,
                    ));
                    if big {
                        SharedStrings::read_on(&strings);
                    }
                    strings
                }
                Err(error) => Arc::new(SharedStrings::failed(error.to_string())),
            }
        }))
    }

    pub(crate) fn ctx(&self) -> Ctx {
        Ctx::new(self.styles(), self.strings(), self.date1904)
    }
}

pub struct Workbook {
    shared: Arc<Shared>,
    sheets: Vec<SheetInfo>,
    /// Where the sheets of an `.xls` file are.
    spans: Vec<Option<PartSpan>>,
    active: usize,
    cache: Mutex<Vec<Option<Arc<ExcelSheet>>>>,
}

impl Workbook {
    /// Every sheet in the order of the tabs, hidden ones included and marked.
    pub fn sheets(&self) -> &[SheetInfo] {
        &self.sheets
    }

    /// The sheet shown first, which Excel saved as the selected one.
    pub fn active(&self) -> usize {
        self.active
    }

    /// The first sheet the user would see: the active one unless hidden.
    pub fn first_visible(&self) -> Option<usize> {
        let visible = |at: usize| {
            self.sheets.get(at).is_some_and(|sheet| {
                sheet.visibility == Visibility::Visible && sheet.kind == SheetKind::Worksheet
            })
        };
        if visible(self.active) {
            return Some(self.active);
        }
        (0..self.sheets.len()).find(|&at| visible(at))
    }

    pub fn date1904(&self) -> bool {
        self.shared.date1904
    }

    /// Whether the shared strings were cut short at the engine's bounds.
    pub fn strings_truncated(&self) -> bool {
        self.shared.strings().truncated()
    }

    fn open_sheet(&self, index: usize) -> Result<Arc<ExcelSheet>> {
        let info = self
            .sheets
            .get(index)
            .ok_or_else(|| Error::Damaged("there is no such sheet".into()))?;
        let placed = self.spans.get(index).cloned().flatten();
        let place = match (info.kind, info.part, placed) {
            (SheetKind::Worksheet, _, Some(span)) => Place::Span(span),
            (SheetKind::Worksheet, Some(part), None) => Place::Part(part),
            (SheetKind::Worksheet, None, None) => {
                return Err(Error::Damaged(format!(
                    "the sheet \"{}\" has no data",
                    info.name
                )));
            }
            (SheetKind::Chart, ..) => {
                return Err(Error::Unsupported(
                    "a sheet that holds only a chart is not shown".into(),
                ));
            }
            (SheetKind::Dialog, ..) => {
                return Err(Error::Unsupported("a dialog sheet is not shown".into()));
            }
            (SheetKind::Macro, ..) => {
                return Err(Error::Unsupported(
                    "an Excel 4 macro sheet is not shown".into(),
                ));
            }
        };
        let mut cache = self
            .cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(Some(sheet)) = cache.get(index) {
            return Ok(Arc::clone(sheet));
        }
        let (span, path) = match place {
            Place::Span(span) => (span, String::new()),
            Place::Part(part) => {
                let entry = self.shared.archive.entry(part);
                let path = entry.map(|entry| entry.name.clone());
                (self.shared.archive.span(part)?, path.unwrap_or_default())
            }
        };
        let sheet = Arc::new(ExcelSheet::open(Arc::clone(&self.shared), span, path)?);
        if let Some(slot) = cache.get_mut(index) {
            *slot = Some(Arc::clone(&sheet));
        }
        Ok(sheet)
    }

    /// The sheet at `index` of `sheets()`. Asking again gives the same sheet.
    pub fn sheet(&self, index: usize) -> Result<Arc<dyn Sheet>> {
        let sheet: Arc<dyn Sheet> = self.open_sheet(index)?;
        Ok(sheet)
    }

    /// What the sheet holds that is not shown: charts, pictures, comments,
    /// conditional formats. Some of it is listed at the end of the sheet and
    /// is only known once the map is finished (`complete`).
    pub fn unshown(&self, index: usize) -> Result<Unshown> {
        Ok(self.open_sheet(index)?.unshown())
    }
}

/// Where a sheet's data is.
enum Place {
    Part(usize),
    Span(PartSpan),
}

/// Opens a workbook. Only the directory of the archive, the list of sheets
/// and the first bytes of some sheets are read.
pub fn open_workbook(path: &Path) -> Result<Workbook> {
    refuse_by_name(path)?;
    open_source(Arc::new(Source::open(path)?))
}

fn open_source(source: Arc<dyn ReadAt>) -> Result<Workbook> {
    let start = read_vec(source.as_ref(), 0, 8)?;
    if start == compound::SIGNATURE {
        let file = Compound::open(source)?;
        // Of a file saved for both Excel 95 and 97, the newer half.
        if let Some(book) = file.stream("Workbook").or_else(|| file.stream("Book")) {
            return open_xls(Arc::new(book));
        }
        return Err(if file.has("EncryptedPackage") {
            Error::Unsupported("the workbook is protected with a password".into())
        } else {
            Error::Damaged("the file holds no workbook".into())
        });
    }
    // Excel 5 and those before it could write their records without a container.
    if let &[0x09, 0 | 2 | 4 | 8, 4..=16, 0, ..] = start.as_slice() {
        return open_xls(source);
    }
    let archive = match Archive::open(Arc::clone(&source)) {
        Ok(archive) => archive,
        Err(Error::Damaged(message)) => {
            let start = read_vec(source.as_ref(), 0, 64)?;
            return Err(
                if start.trim_ascii_start().starts_with(b"<?xml")
                    || start.trim_ascii_start().starts_with(b"<Workbook")
                {
                    Error::Unsupported("XML spreadsheets from Excel 2003 are not read".into())
                } else {
                    Error::Damaged(message)
                },
            );
        }
        Err(other) => return Err(other),
    };
    if archive.find("content.xml").is_some() && archive.find("mimetype").is_some() {
        return Err(Error::Unsupported(
            "OpenDocument spreadsheets (.ods) are not read".into(),
        ));
    }
    let book_path = workbook_path(&archive)?;
    let book = archive
        .read_named(&book_path, MAX_SMALL_PART)?
        .ok_or_else(|| Error::Damaged("the workbook has no list of sheets".into()))?;
    let rels = archive
        .read_named(&related::rels_path(&book_path), MAX_SMALL_PART)?
        .map(|bytes| related::parse_rels(&bytes))
        .unwrap_or_default();
    let dialect = if book_path.to_ascii_lowercase().ends_with(".bin") {
        Dialect::Xlsb
    } else {
        Dialect::Xml
    };
    let parsed = match dialect {
        Dialect::Xlsb => xlsb::parse_workbook(&book),
        _ => parse_workbook(&book),
    };
    let part_of = |kind: &str| {
        rels.iter()
            .find(|rel| rel.kind == kind && !rel.external)
            .and_then(|rel| archive.find(&related::resolve(&book_path, &rel.target)))
    };
    let shared = Arc::new(Shared {
        styles_part: part_of("styles"),
        theme_part: part_of("theme"),
        strings_part: part_of("sharedStrings"),
        strings_span: None,
        dialect,
        date1904: parsed.date1904,
        archive,
        styles: OnceLock::new(),
        strings: OnceLock::new(),
    });
    let mut sheets = Vec::with_capacity(parsed.sheets.len());
    for entry in &parsed.sheets {
        let rel = rels
            .iter()
            .find(|rel| rel.id == entry.rel_id && !rel.external);
        let kind = match rel.map(|rel| rel.kind.as_str()) {
            Some("chartsheet") => SheetKind::Chart,
            Some("dialogsheet") => SheetKind::Dialog,
            Some("macrosheet") => SheetKind::Macro,
            _ => SheetKind::Worksheet,
        };
        let part = rel.and_then(|rel| {
            shared
                .archive
                .find(&related::resolve(&book_path, &rel.target))
        });
        sheets.push(SheetInfo {
            name: entry.name.clone(),
            tab_color: None,
            visibility: entry.visibility,
            kind,
            part,
        });
    }
    if sheets.is_empty() {
        return Err(Error::Damaged("the workbook has no sheets".into()));
    }
    let palette_needed = sheets
        .iter()
        .take(EAGER_TAB_COLORS)
        .any(|sheet| sheet.part.is_some());
    if palette_needed {
        fill_tab_colors(&shared, &mut sheets);
    }
    let cache = Mutex::new(vec![None; sheets.len()]);
    let active = parsed.active.min(sheets.len() - 1);
    Ok(Workbook {
        shared,
        sheets,
        spans: Vec::new(),
        active,
        cache,
    })
}

/// Opens the stream of an `.xls` file that holds the workbook.
fn open_xls(source: Arc<dyn ReadAt>) -> Result<Workbook> {
    let found = xls::globals(source.as_ref())?;
    if found.sheets.is_empty() {
        return Err(Error::Damaged("the workbook has no sheets".into()));
    }
    let (sheets, spans): (Vec<_>, Vec<_>) = found.sheets.into_iter().unzip();
    let shared = Arc::new(Shared {
        archive: Archive::none(source),
        dialect: found.dialect,
        date1904: found.date1904,
        styles_part: None,
        theme_part: None,
        strings_part: None,
        strings_span: found.strings,
        styles: OnceLock::from(Arc::new(found.styles)),
        strings: OnceLock::new(),
    });
    Ok(Workbook {
        shared,
        active: found.active.min(sheets.len() - 1),
        cache: Mutex::new(vec![None; sheets.len()]),
        sheets,
        spans,
    })
}

fn fill_tab_colors(shared: &Arc<Shared>, sheets: &mut [SheetInfo]) {
    let mut palette = None;
    for info in sheets.iter_mut().take(EAGER_TAB_COLORS) {
        let (SheetKind::Worksheet, Some(part)) = (info.kind, info.part) else {
            continue;
        };
        let Ok(span) = shared.archive.span(part) else {
            continue;
        };
        let Ok(color) = sheet::tab_color(shared, &span) else {
            continue;
        };
        if let Some(color) = color {
            let palette = palette.get_or_insert_with(|| styles_palette(shared));
            info.tab_color = palette.resolve(color);
        }
    }
}

fn styles_palette(shared: &Arc<Shared>) -> Palette {
    let mut palette = Palette::default();
    if let Some(Ok(theme)) = shared
        .theme_part
        .map(|part| shared.archive.read(part, MAX_SMALL_PART))
    {
        palette.read_theme(&theme);
    }
    palette
}

fn refuse_by_name(path: &Path) -> Result<()> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match extension.as_str() {
        "ods" | "ots" | "fods" => Err(Error::Unsupported(
            "OpenDocument spreadsheets (.ods) are not read".into(),
        )),
        _ => Ok(()),
    }
}

fn workbook_path(archive: &Archive) -> Result<String> {
    if let Some(rels) = archive.read_named("_rels/.rels", MAX_SMALL_PART)? {
        for rel in related::parse_rels(&rels) {
            if rel.kind == "officeDocument" && !rel.external {
                let path = related::resolve("", &rel.target);
                if archive.find(&path).is_some() {
                    return Ok(path);
                }
            }
        }
    }
    for path in ["xl/workbook.xml", "xl/workbook.bin"] {
        if archive.find(path).is_some() {
            return Ok(path.into());
        }
    }
    Err(Error::Damaged("the archive holds no workbook".into()))
}

struct Parsed {
    sheets: Vec<SheetEntry>,
    date1904: bool,
    active: usize,
}

struct SheetEntry {
    name: String,
    rel_id: String,
    visibility: Visibility,
}

fn parse_workbook(xml_bytes: &[u8]) -> Parsed {
    let mut parsed = Parsed {
        sheets: Vec::new(),
        date1904: false,
        active: 0,
    };
    let mut at = 0usize;
    while let Next::Tag(tag) = xml::next_tag(xml_bytes, at) {
        at = tag.end;
        if tag.close {
            continue;
        }
        match tag.name {
            b"workbookPr" => {
                parsed.date1904 = matches!(attr(tag.attrs, b"date1904"), Some(b"1" | b"true"));
            }
            b"workbookView" => {
                parsed.active = attr(tag.attrs, b"activeTab")
                    .and_then(parse_u32)
                    .unwrap_or(0) as usize;
            }
            b"sheet" if parsed.sheets.len() < MAX_SHEETS => {
                let text = |value: Option<&[u8]>| {
                    let mut text = String::new();
                    unescape_into(value.unwrap_or_default(), &mut text);
                    text
                };
                parsed.sheets.push(SheetEntry {
                    name: text(attr(tag.attrs, b"name")),
                    rel_id: text(attr_local(tag.attrs, b"id")),
                    visibility: match attr(tag.attrs, b"state") {
                        Some(b"hidden") => Visibility::Hidden,
                        Some(b"veryHidden") => Visibility::VeryHidden,
                        _ => Visibility::Visible,
                    },
                });
            }
            _ => {}
        }
    }
    parsed
}

#[allow(dead_code)]
fn _color_is_used(_: Color) {}

#[cfg(test)]
mod binary_tests;
#[cfg(test)]
mod testing;

#[cfg(test)]
mod tests;
