//! `.xls`: one stream of records, with what the sheets share in front. Excel
//! 97 to 2003 wrote its eighth version, Excel 5 and 95 the fifth, which has
//! texts in the character set of its time.

use std::sync::Arc;

use super::binary::{
    Cell, Cells, Dialect, Look, Record, Role, column, default_width, f64_at, narrow, record, rk,
    u16_at, u32_at, wide,
};
use super::cells::Content;
use super::compound::Memory;
use super::read_at::{ReadAt, read_vec};
use super::scan::{ColumnSpec, Head};
use super::sheet::Unshown;
use super::strings::Collected;
use super::styles::{BorderSpec, Color, EdgeSpec, Font, Palette, Parser, Styles, Xf};
use super::zip::PartSpan;
use super::{SheetInfo, SheetKind, Visibility};
use crate::encoding::Text;
use crate::{Align, Column, Error, Merged, Result, Rgb, Row, VerticalAlign};

const FORMULA: u16 = 0x06;
const EOF: u16 = 0x0A;
const NOTE: u16 = 0x1C;
const DATE_1904: u16 = 0x22;
const PASSWORD: u16 = 0x2F;
const FONT: u16 = 0x31;
const CONTINUE: u16 = 0x3C;
const WINDOW: u16 = 0x3D;
const PANE: u16 = 0x41;
const CODE_PAGE: u16 = 0x42;
const DEFAULT_COLUMN: u16 = 0x55;
const OBJECT: u16 = 0x5D;
const COLUMNS: u16 = 0x7D;
const SHEET: u16 = 0x85;
const PALETTE: u16 = 0x92;
const STANDARD_WIDTH: u16 = 0x99;
const PIVOT_TABLE: u16 = 0xB0;
const MANY_NUMBERS: u16 = 0xBD;
const MANY_BLANKS: u16 = 0xBE;
const RICH_TEXT: u16 = 0xD6;
const BLOCK_END: u16 = 0xD7;
const STYLE: u16 = 0xE0;
const MERGED: u16 = 0xE5;
const DRAWING: u16 = 0xEC;
const STRINGS: u16 = 0xFC;
const SHARED_TEXT: u16 = 0xFD;
const CONDITIONAL: u16 = 0x1B0;
const VALIDATION: u16 = 0x1B2;
const DRAWN_TEXT: u16 = 0x1B6;
const DIMENSIONS: u16 = 0x200;
const BLANK: u16 = 0x201;
const NUMBER: u16 = 0x203;
const TEXT: u16 = 0x204;
const TRUTH: u16 = 0x205;
const TEXT_RESULT: u16 = 0x207;
const ROW: u16 = 0x208;
const INDEX: u16 = 0x20B;
const DEFAULT_ROW: u16 = 0x225;
const VIEW: u16 = 0x23E;
const SHORT_NUMBER: u16 = 0x27E;
const FORMAT: u16 = 0x41E;
const START: u16 = 0x809;

const MAX_MERGES: usize = 1 << 20;
/// A sheet whose cells are not in order is sorted in memory, up to this size.
const MAX_SORTED: u64 = 256 << 20;

fn damaged(what: &str) -> Error {
    Error::Damaged(format!("the workbook is damaged: {what}"))
}

/// Reads records one after the other.
struct Records<'a> {
    source: &'a dyn ReadAt,
    buf: Vec<u8>,
    start: u64,
    at: u64,
}

impl<'a> Records<'a> {
    fn new(source: &'a dyn ReadAt, at: u64) -> Self {
        Self {
            source,
            buf: Vec::new(),
            start: 0,
            at,
        }
    }

    /// The next record and where it is; none at the end.
    fn next(&mut self) -> Result<Option<(u64, Record<'_>)>> {
        let at = self.at;
        let dialect = Dialect::Xls(None);
        let inside = |records: &Self| {
            let from = usize::try_from(at.checked_sub(records.start)?).ok()?;
            Some((from, record(&records.buf, from, dialect)?.end))
        };
        let (from, end) = match inside(self) {
            Some(found) => found,
            None => {
                self.buf = read_vec(self.source, at, 256 << 10)?;
                self.start = at;
                match inside(self) {
                    Some(found) => found,
                    None => return Ok(None),
                }
            }
        };
        self.at = self.start + end as u64;
        Ok(record(&self.buf, from, dialect).map(|record| (at, record)))
    }
}

/// Text with its length, in two bytes or one, before it.
fn text(data: &[u8], at: usize, long: bool, set: Option<Text>) -> String {
    let mut out = String::new();
    if let Some(content) = content_of(data, at, long, set) {
        content.write_plain(&mut out);
    }
    out
}

fn content_of(data: &[u8], at: usize, long: bool, set: Option<Text>) -> Option<Content<'_>> {
    let (count, mut at) = if long {
        (usize::from(u16_at(data, at)?), at + 2)
    } else {
        (usize::from(*data.get(at)?), at + 1)
    };
    let is_wide = match set {
        Some(_) => false,
        None => {
            at += 1;
            *data.get(at - 1)? & 1 != 0
        }
    };
    let rest = data.get(at..)?;
    let size = if is_wide { count * 2 } else { count };
    // The rest of a very long one is in records that are not looked at.
    let bytes = &rest[..size.min(rest.len())];
    Some(match set {
        Some(set) => Content::Encoded(bytes, set),
        None if is_wide => Content::Wide(bytes),
        None => Content::Narrow(bytes),
    })
}

/// What the sheets share.
pub(super) struct Globals {
    pub sheets: Vec<(SheetInfo, Option<PartSpan>)>,
    pub active: usize,
    pub date1904: bool,
    pub styles: Styles,
    pub strings: Option<PartSpan>,
    pub dialect: Dialect,
}

pub(super) fn globals(source: &dyn ReadAt) -> Result<Globals> {
    let mut records = Records::new(source, 0);
    let version = match records.next()? {
        Some((_, first)) if first.kind == START => u16_at(first.data, 0).unwrap_or(0),
        Some((_, first)) if matches!(first.kind, 0x09 | 0x209 | 0x409) => {
            return Err(Error::Unsupported(
                "files of Excel 2, 3 and 4 are not read".into(),
            ));
        }
        _ => return Err(damaged("it does not begin as it should")),
    };
    let old = version < 0x600;
    let mut set = old.then_some(Text::UNKNOWN);
    let mut date1904 = false;
    let mut active = 0;
    let mut parser = Parser::default();
    let mut formats = Vec::new();
    let mut palette = Palette::default();
    let mut found = Vec::new();
    let mut strings = None;
    while let Some((at, record)) = records.next()? {
        let data = record.data;
        match record.kind {
            EOF => break,
            PASSWORD => {
                return Err(Error::Unsupported(
                    "the workbook is protected with a password".into(),
                ));
            }
            CODE_PAGE if old => {
                let page = u16_at(data, 0).unwrap_or(0);
                set = Text::page(u32::from(page)).or(set);
            }
            DATE_1904 => date1904 = u16_at(data, 0) == Some(1),
            WINDOW => active = usize::from(u16_at(data, 10).unwrap_or(0)),
            SHEET if found.len() < super::MAX_SHEETS => {
                let place = u64::from(u32_at(data, 0).unwrap_or(u32::MAX));
                let state = data.get(4).copied().unwrap_or(0);
                let kind = data.get(5).copied().unwrap_or(0);
                found.push((place, state, kind, text(data, 6, false, set)));
            }
            FONT => parser.fonts.push(font(data, set)),
            FORMAT => {
                if let Some(id) = u16_at(data, 0) {
                    parser
                        .custom
                        .insert(u32::from(id), text(data, 2, !old, set));
                }
            }
            STYLE => {
                // Fills and borders are inside the style, so each has its own.
                let at = parser.xfs.len() as u32;
                let (xf, format, fill, border) =
                    if old { old_style(data) } else { style(data) }.unwrap_or_default();
                parser.fills.push(fill);
                parser.borders.push(border);
                parser.xfs.push(Xf {
                    fill: at,
                    border: at,
                    ..xf
                });
                formats.push(format);
            }
            PALETTE => {
                let mut colors = Palette::default().first_indexed(8);
                let rest = data.get(2..).unwrap_or_default();
                let rgb = rest.as_chunks::<4>().0.iter().take(56);
                colors.extend(rgb.map(|&[red, green, blue, _]| Rgb(red, green, blue)));
                palette.read_indexed(colors);
            }
            STRINGS => {
                strings = Some(stored(at, source.len() - at));
                // Nothing that is needed comes after them.
                break;
            }
            _ => {}
        }
    }
    for (xf, id) in parser.xfs.iter_mut().zip(&formats) {
        xf.format = u32::from(*id);
    }
    parser.number_formats();
    let sheets = place_sheets(source, found)?;
    Ok(Globals {
        sheets,
        active,
        date1904,
        styles: parser.finish(palette),
        strings,
        dialect: Dialect::Xls(set),
    })
}

fn stored(start: u64, size: u64) -> PartSpan {
    PartSpan {
        start,
        compressed: size,
        size,
        stored: true,
    }
}

/// Where the records of each sheet are, without the one it starts with.
fn place_sheets(
    source: &dyn ReadAt,
    found: Vec<(u64, u8, u8, String)>,
) -> Result<Vec<(SheetInfo, Option<PartSpan>)>> {
    let mut starts: Vec<u64> = found.iter().map(|sheet| sheet.0).collect();
    starts.push(source.len());
    starts.sort_unstable();
    let mut sheets = Vec::new();
    for (place, state, kind, name) in found {
        let next = starts[starts
            .partition_point(|&start| start <= place)
            .min(starts.len() - 1)];
        let mut records = Records::new(source, place);
        let begins = place < source.len()
            && matches!(records.next()?, Some((_, first)) if first.kind == START);
        let span = begins.then(|| stored(records.at, next.saturating_sub(records.at)));
        let info = SheetInfo {
            name,
            tab_color: None,
            visibility: match state & 3 {
                0 => Visibility::Visible,
                1 => Visibility::Hidden,
                _ => Visibility::VeryHidden,
            },
            kind: match kind {
                0 => SheetKind::Worksheet,
                2 => SheetKind::Chart,
                _ => SheetKind::Macro,
            },
            part: None,
        };
        sheets.push((info, span));
    }
    Ok(sheets)
}

fn font(data: &[u8], set: Option<Text>) -> Font {
    let field = |at| u16_at(data, at).unwrap_or(0);
    let flags = field(2);
    Font {
        name: text(data, 14, false, set),
        scheme: None,
        family: None,
        size: f32::from(field(0)) / 20.0,
        italic: flags & 2 != 0,
        strike: flags & 8 != 0,
        color: Some(Color::numbered(field(4))),
        bold: field(6) >= 600,
        underline: data.get(10).is_some_and(|&kind| kind != 0),
    }
}

/// There is no font 4, and those after it are numbered as if there were.
fn font_number(number: u16) -> u32 {
    u32::from(if number > 4 { number - 1 } else { number })
}

fn edge(kind: u32, color: u32) -> Option<EdgeSpec> {
    let width = match kind {
        0 => return None,
        7 => 0.5,
        2 | 8 | 10 | 12 | 13 => 2.0,
        5 | 6 => 3.0,
        _ => 1.0,
    };
    Some(EdgeSpec {
        width,
        color: Some(Color::numbered(color as u16)),
    })
}

/// A pattern is shown as its own color. 17 is the faint one Excel puts in
/// every file.
fn fill(pattern: u32, color: u32) -> Option<Color> {
    (!matches!(pattern, 0 | 17)).then(|| Color::numbered(color as u16))
}

fn aligned(bits: u8, xf: &mut Xf) {
    xf.align = match bits & 7 {
        1 => Align::Left,
        2 | 6 => Align::Center,
        3 => Align::Right,
        _ => Align::General,
    };
    xf.wrap = bits & 8 != 0;
    xf.vertical = match (bits >> 4) & 7 {
        0 => VerticalAlign::Top,
        1 => VerticalAlign::Middle,
        _ => VerticalAlign::Bottom,
    };
}

type StyleParts = (Xf, u16, Option<Color>, BorderSpec);

fn style(data: &[u8]) -> Option<StyleParts> {
    let mut xf = Xf {
        font: font_number(u16_at(data, 0)?),
        indent: *data.get(8)? & 15,
        ..Xf::default()
    };
    aligned(*data.get(6)?, &mut xf);
    let (first, second) = (u32_at(data, 10)?, u32_at(data, 14)?);
    let bits = |from: u32, at: u32, count: u32| (from >> at) & ((1 << count) - 1);
    let border = BorderSpec {
        left: edge(bits(first, 0, 4), bits(first, 16, 7)),
        right: edge(bits(first, 4, 4), bits(first, 23, 7)),
        top: edge(bits(first, 8, 4), bits(second, 0, 7)),
        bottom: edge(bits(first, 12, 4), bits(second, 7, 7)),
    };
    let color = u32::from(u16_at(data, 18)? & 0x7F);
    Some((
        xf,
        u16_at(data, 2)?,
        fill(bits(second, 26, 6), color),
        border,
    ))
}

fn old_style(data: &[u8]) -> Option<StyleParts> {
    let mut xf = Xf {
        font: font_number(u16_at(data, 0)?),
        ..Xf::default()
    };
    aligned(*data.get(6)?, &mut xf);
    let (first, second) = (u32_at(data, 8)?, u32_at(data, 12)?);
    let bits = |from: u32, at: u32, count: u32| (from >> at) & ((1 << count) - 1);
    let border = BorderSpec {
        top: edge(bits(second, 0, 3), bits(second, 9, 7)),
        left: edge(bits(second, 3, 3), bits(second, 16, 7)),
        right: edge(bits(second, 6, 3), bits(second, 23, 7)),
        bottom: edge(bits(first, 22, 3), bits(first, 25, 7)),
    };
    let color = bits(first, 0, 7);
    Some((
        xf,
        u16_at(data, 2)?,
        fill(bits(first, 16, 6), color),
        border,
    ))
}

/// The row and the column of a record that holds a cell.
fn cell_place(kind: u16, data: &[u8]) -> Option<(Row, Column)> {
    matches!(
        kind,
        FORMULA
            | MANY_NUMBERS
            | MANY_BLANKS
            | RICH_TEXT
            | SHARED_TEXT
            | BLANK
            | NUMBER
            | TEXT
            | TRUTH
            | SHORT_NUMBER
    )
    .then(|| Some((Row::from(u16_at(data, 0)?), Column::from(u16_at(data, 2)?))))?
}

fn look(data: &[u8]) -> Look {
    let height = u16_at(data, 6).unwrap_or(0x8000);
    let flags = u16_at(data, 12).unwrap_or(0);
    Look {
        // Without the upper bit it is one that is not the usual height.
        height: (height & 0x8000 == 0).then_some(f32::from(height) / 20.0),
        custom_height: flags & 0x40 != 0 && height & 0x8000 == 0,
        hidden: flags & 0x20 != 0,
        offset: 0,
    }
}

pub(super) fn role(record: &Record<'_>) -> Role {
    match record.kind {
        ROW => u16_at(record.data, 0).map_or(Role::Other, |row| {
            Role::Row(Row::from(row), look(record.data))
        }),
        // Drawings come after all cells; the numbers in a chart look like
        // cells and are not.
        EOF | START | VIEW | OBJECT | DRAWING | DRAWN_TEXT | NOTE => Role::End,
        kind => cell_place(kind, record.data).map_or(Role::Other, |(row, _)| Role::Cell(row)),
    }
}

/// What is left of a record with one row's cells side by side.
pub(crate) struct Many<'a> {
    column: Column,
    left: &'a [u8],
    numbers: bool,
}

impl<'a> Many<'a> {
    fn next(&mut self) -> Option<Cell<'a>> {
        let size = if self.numbers { 6 } else { 2 };
        // The last two bytes are the number of the last column.
        let (cell, left) = self.left.split_at_checked(size)?;
        if left.len() < 2 {
            return None;
        }
        self.left = left;
        self.column += 1;
        Some(Cell {
            column: column(self.column - 1)?,
            style: u32::from(u16_at(cell, 0)?),
            content: u32_at(cell, 2).map_or(Content::Empty, |value| Content::Number(rk(value))),
        })
    }
}

pub(super) fn next_cell<'a>(cells: &mut Cells<'a>) -> Option<Cell<'a>> {
    let Dialect::Xls(set) = cells.dialect else {
        return None;
    };
    loop {
        if let Some(many) = &mut cells.many {
            if let Some(cell) = many.next() {
                return Some(cell);
            }
            cells.many = None;
        }
        let record = record(cells.body, cells.at, cells.dialect)?;
        cells.at = record.end;
        let data = record.data;
        let Some((_, at)) = cell_place(record.kind, data) else {
            continue;
        };
        if matches!(record.kind, MANY_NUMBERS | MANY_BLANKS) {
            cells.many = Some(Many {
                column: at,
                left: data.get(4..).unwrap_or_default(),
                numbers: record.kind == MANY_NUMBERS,
            });
            continue;
        }
        let (Some(column), Some(style)) = (column(at), u16_at(data, 4)) else {
            continue;
        };
        let content = match record.kind {
            NUMBER => f64_at(data, 6).map(Content::Number),
            SHORT_NUMBER => u32_at(data, 6).map(|value| Content::Number(rk(value))),
            SHARED_TEXT => u32_at(data, 6).map(Content::Shared),
            TEXT | RICH_TEXT => content_of(data, 6, true, set),
            TRUTH => data
                .get(6..8)
                .map(|value| truth_or_error(value[0], value[1])),
            FORMULA => data
                .get(6..14)
                .and_then(|result| result_of(result, cells, set)),
            _ => None,
        };
        return Some(Cell {
            column,
            style: u32::from(style),
            content: content.unwrap_or(Content::Empty),
        });
    }
}

fn truth_or_error<'a>(value: u8, is_error: u8) -> Content<'a> {
    if is_error == 0 {
        Content::Bool(value != 0)
    } else {
        Content::Code(value)
    }
}

/// The result of a formula, which Excel saves with it.
fn result_of<'a>(result: &[u8], cells: &Cells<'a>, set: Option<Text>) -> Option<Content<'a>> {
    if result[6..] != [0xFF, 0xFF] {
        return f64_at(result, 0).map(Content::Number);
    }
    match result[0] {
        // A text has its own record after this one.
        0 => {
            let mut at = cells.at;
            while let Some(next) = record(cells.body, at, cells.dialect) {
                if next.kind == TEXT_RESULT {
                    return content_of(next.data, 0, true, set);
                }
                if cell_place(next.kind, next.data).is_some() {
                    break;
                }
                at = next.end;
            }
            None
        }
        1 => Some(Content::Bool(result[2] != 0)),
        2 => Some(Content::Code(result[2])),
        _ => None,
    }
}

/// A sheet's own description, which is partly before its cells and partly
/// after, and its cells in order if they are not so in the file.
pub(super) fn read_head(
    source: &Arc<dyn ReadAt>,
    span: &PartSpan,
    dialect: Dialect,
) -> Result<(Head, Option<Vec<u8>>)> {
    let old = matches!(dialect, Dialect::Xls(Some(_)));
    let mut head = Head {
        grid_lines: true,
        ..Head::default()
    };
    head.unshown.complete = true;
    let end = span.start + span.size;
    let mut records = Records::new(source.as_ref(), span.start);
    let mut after_cells = None;
    let mut frozen = false;
    let mut pane = (0, 0);
    // The last cell, to see whether they are in order.
    let mut last = None;
    let mut in_order = true;
    let mut inside = 0;
    while records.at < end {
        let Some((_, record)) = records.next()? else {
            break;
        };
        let data = record.data;
        let field = |at| u16_at(data, at).unwrap_or(0);
        match record.kind {
            // A chart inside the sheet has records of the same kinds.
            START => inside += 1,
            EOF if inside == 0 => break,
            EOF => inside -= 1,
            _ if inside > 0 => {}
            INDEX => after_cells = last_block(data, old),
            ROW | BLOCK_END => {
                if let Some(place) = after_cells.take()
                    && place >= records.at
                    && place < end
                    && read_vec(source.as_ref(), place, 2)? == BLOCK_END.to_le_bytes()
                {
                    records.at = place;
                }
            }
            DIMENSIONS => {
                head.dimension = Some(if old {
                    (Row::from(field(2)), Column::from(field(6)))
                } else {
                    let rows = u32_at(data, 4).unwrap_or(0).min(65_536);
                    (Row::from(rows), Column::from(field(10)))
                });
            }
            DEFAULT_ROW => head.default_row_height = Some(f32::from(field(2)) / 20.0),
            DEFAULT_COLUMN if head.default_column_width.is_none() => {
                head.default_column_width = Some(default_width(field(0)));
            }
            STANDARD_WIDTH => head.default_column_width = Some(f32::from(field(0)) / 256.0),
            COLUMNS if head.columns.len() < 20_000 && field(0) <= field(2) => {
                head.columns.push(ColumnSpec {
                    first: Column::from(field(0)),
                    last: Column::from(field(2)),
                    width: f32::from(field(4)) / 256.0,
                    hidden: field(8) & 1 != 0,
                });
            }
            VIEW => {
                let flags = field(0);
                head.grid_lines = flags & 2 != 0;
                frozen = flags & 8 != 0;
                head.right_to_left = flags & 0x40 != 0;
            }
            PANE => pane = (Row::from(field(2)), Column::from(field(0))),
            MERGED => {
                for range in data.get(2..).unwrap_or_default().as_chunks::<8>().0 {
                    let [top, bottom, left, right] =
                        [0, 2, 4, 6].map(|at| u16_at(range, at).unwrap_or(0));
                    let one = (top, left) == (bottom, right);
                    if one || top > bottom || left > right || head.merged.len() >= MAX_MERGES {
                        continue;
                    }
                    head.merged.push(Merged {
                        row: Row::from(top),
                        column: Column::from(left),
                        rows: u32::from(bottom - top) + 1,
                        columns: u32::from(right - left) + 1,
                    });
                }
            }
            NOTE => head.unshown.comments += 1,
            OBJECT => count_object(field(4), &mut head.unshown),
            CONDITIONAL => head.unshown.conditional_formats = true,
            VALIDATION => {
                head.unshown.data_validations |= u32_at(data, 14).is_some_and(|count| count > 0);
            }
            PIVOT_TABLE => head.unshown.pivot_tables += 1,
            kind => {
                if let Some(place) = cell_place(kind, data) {
                    in_order &= last.is_none_or(|last| place > last);
                    last = Some(place);
                }
            }
        }
    }
    if frozen {
        head.frozen = pane;
    }
    head.merged
        .sort_unstable_by_key(|area| (area.row, area.column));
    let sorted = if in_order || span.size > MAX_SORTED {
        None
    } else {
        Some(sorted(&read_vec(source.as_ref(), span.start, span.size)?))
    };
    Ok((head, sorted))
}

/// Where the last block of cells ends, from the list of all of them.
fn last_block(data: &[u8], old: bool) -> Option<u64> {
    let blocks = data.get(if old { 12 } else { 16 }..)?;
    let last = blocks.as_chunks().0.last()?;
    Some(u64::from(u32::from_le_bytes(*last)))
}

fn count_object(kind: u16, unshown: &mut Unshown) {
    match kind {
        5 => unshown.charts += 1,
        8 => unshown.pictures += 1,
        // The arrow of a filter, and the box of a comment.
        0x14 | 0x19 => {}
        _ => unshown.shapes += 1,
    }
}

/// The rows and cells of a sheet put in order, each row before its cells.
/// Of two in one place the later one counts, as in Excel.
fn sorted(sheet: &[u8]) -> Vec<u8> {
    type Place = (Row, Option<Column>);
    let dialect = Dialect::Xls(None);
    let mut parts: Vec<(Place, std::ops::Range<usize>)> = Vec::new();
    let mut at = 0;
    let mut ended = false;
    while let Some(record) = record(sheet, at, dialect) {
        let range = at..record.end;
        at = record.end;
        match role(&record) {
            Role::Row(row, _) => parts.push(((row, None), range)),
            Role::Cell(_) => {
                if let Some((row, column)) = cell_place(record.kind, record.data) {
                    parts.push(((row, Some(column)), range));
                }
            }
            Role::End => {
                ended = true;
                break;
            }
            // What follows a cell, such as the text of a result, goes with it.
            _ => {
                if let Some((_, part)) = parts.last_mut()
                    && matches!(record.kind, TEXT_RESULT | CONTINUE)
                    && part.end == range.start
                {
                    part.end = range.end;
                }
            }
        }
    }
    parts.reverse();
    parts.sort_by_key(|(place, _)| *place);
    parts.dedup_by_key(|(place, _)| *place);
    let mut out = Vec::with_capacity(sheet.len());
    for (_, range) in parts {
        out.extend_from_slice(&sheet[range]);
    }
    if ended {
        out.extend([EOF as u8, 0, 0, 0]);
    }
    out
}

pub(super) fn in_memory(bytes: Vec<u8>, from: Arc<dyn ReadAt>) -> (Arc<dyn ReadAt>, PartSpan) {
    let span = stored(0, bytes.len() as u64);
    (Arc::new(Memory(bytes, from)), span)
}

/// Where the reader of the shared strings is: how much of the record in hand
/// is left.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct StringsState {
    left: usize,
    begun: bool,
}

/// Takes bytes that may go on in the next record.
struct Joined<'a> {
    buf: &'a [u8],
    at: usize,
    left: usize,
}

/// Why no more can be taken.
enum Short {
    /// The buffer ends here, and the file may not.
    Buffer,
    End,
}

impl<'a> Joined<'a> {
    /// Goes on to the next record if this one is used up. True if it did.
    fn turn(&mut self) -> std::result::Result<bool, Short> {
        if self.left > 0 {
            return Ok(false);
        }
        let head = self.buf.get(self.at..).and_then(|rest| rest.first_chunk());
        let &[a, b, c, d] = head.ok_or(Short::Buffer)?;
        if u16::from_le_bytes([a, b]) != CONTINUE {
            return Err(Short::End);
        }
        self.at += 4;
        self.left = usize::from(u16::from_le_bytes([c, d]));
        Ok(true)
    }

    /// Up to `size` bytes, as many as this record has.
    fn some(&mut self, size: usize) -> std::result::Result<&'a [u8], Short> {
        let size = size.min(self.left);
        let bytes = self.buf.get(self.at..self.at + size).ok_or(Short::Buffer)?;
        self.at += size;
        self.left -= size;
        Ok(bytes)
    }

    fn fixed<const N: usize>(&mut self) -> std::result::Result<[u8; N], Short> {
        let mut out = [0; N];
        let mut have = 0;
        while have < N {
            self.turn()?;
            let bytes = self.some(N - have)?;
            out[have..have + bytes.len()].copy_from_slice(bytes);
            have += bytes.len();
        }
        Ok(out)
    }

    fn skip(&mut self, mut size: usize) -> std::result::Result<(), Short> {
        while size > 0 {
            self.turn()?;
            size -= self.some(size)?.len();
        }
        Ok(())
    }

    fn string(&mut self, out: &mut String) -> std::result::Result<(), Short> {
        let mut count = usize::from(u16::from_le_bytes(self.fixed()?));
        let [flags] = self.fixed()?;
        let runs = if flags & 8 != 0 {
            usize::from(u16::from_le_bytes(self.fixed()?)) * 4
        } else {
            0
        };
        let sounds = if flags & 4 != 0 {
            u32::from_le_bytes(self.fixed()?) as usize
        } else {
            0
        };
        let mut is_wide = flags & 1 != 0;
        while count > 0 {
            // Letters that go on in another record say again how they are
            // written.
            if self.turn()? {
                is_wide = self.some(1)?.first().is_some_and(|flags| flags & 1 != 0);
                continue;
            }
            if is_wide {
                let bytes = self.some(count * 2)?;
                wide(bytes, out);
                count -= bytes.len().div_ceil(2);
            } else {
                let bytes = self.some(count)?;
                narrow(bytes, out);
                count -= bytes.len();
            }
        }
        self.skip(runs)?;
        self.skip(sounds)
    }
}

/// Cuts the shared strings out of what `buf` holds, as `strings` does for XML.
pub(super) fn parse_strings(
    buf: &[u8],
    last: bool,
    state: &mut StringsState,
    out: &mut Collected,
) -> (usize, bool) {
    let mut at = 0;
    if !state.begun {
        let Some(head) = buf.get(..12) else {
            return (if last { buf.len() } else { 0 }, last);
        };
        state.begun = true;
        // Two counts come first, of which one could be used.
        state.left = usize::from(u16_at(head, 2).unwrap_or(0)).saturating_sub(8);
        at = 12;
    }
    let mut text = String::new();
    loop {
        let mut joined = Joined {
            buf,
            at,
            left: state.left,
        };
        text.clear();
        match joined.string(&mut text) {
            Ok(()) => {}
            Err(Short::Buffer) if !last => return (at, false),
            Err(_) => return (buf.len(), true),
        }
        (at, state.left) = (joined.at, joined.left);
        out.push(|all| all.push_str(&text));
    }
}
