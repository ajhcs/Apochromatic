//! `.xlsb`: the parts of an `.xlsx` file written as records instead of XML.

use super::binary::{
    Cell, Cells, Dialect, Look, Record, Role, column, default_width, f64_at, rk, u16_at, u32_at,
    wide,
};
use super::cells::Content;
use super::scan::{ColumnSpec, Head, MAX_COLUMNS};
use super::strings::Collected;
use super::styles::{BorderSpec, Color, EdgeSpec, Font, Palette, Parser, Scheme, Styles, Xf};
use super::{Parsed, SheetEntry, Visibility};
use crate::{Align, Column, Merged, Rgb, Row, VerticalAlign};

const ROW: u16 = 0;
const BLANK: u16 = 1;
const SHORT_NUMBER: u16 = 2;
const ERROR: u16 = 3;
const TRUTH: u16 = 4;
const NUMBER: u16 = 5;
const TEXT: u16 = 6;
const SHARED_TEXT: u16 = 7;
const TEXT_RESULT: u16 = 8;
const NUMBER_RESULT: u16 = 9;
const TRUTH_RESULT: u16 = 10;
const ERROR_RESULT: u16 = 11;
const STRING: u16 = 19;
const FONT: u16 = 43;
const FORMAT: u16 = 44;
const FILL: u16 = 45;
const BORDER: u16 = 46;
const STYLE: u16 = 47;
const COLUMNS: u16 = 60;
const RICH_TEXT: u16 = 62;
const VIEW: u16 = 137;
const ROWS: u16 = 145;
const ROWS_END: u16 = 146;
const ABOUT_SHEET: u16 = 147;
const DIMENSIONS: u16 = 148;
const PANE: u16 = 151;
const ABOUT_BOOK: u16 = 153;
const SHEET: u16 = 156;
const WINDOW: u16 = 158;
const MERGED: u16 = 176;
const CONDITIONAL: u16 = 461;
const PALETTE_COLOR: u16 = 475;
const DEFAULTS: u16 = 485;
const VALIDATIONS: u16 = 573;
const STYLES: u16 = 617;
const STYLES_END: u16 = 618;

const DIALECT: Dialect = Dialect::Xlsb;

/// All records of a part held in memory.
fn records(part: &[u8]) -> impl Iterator<Item = Record<'_>> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let record = super::binary::record(part, at, DIALECT)?;
        at = record.end;
        Some(record)
    })
}

/// A text with its length in four bytes before it, and where it ends. One
/// that is not there has a length of its own.
fn text_at(data: &[u8], at: usize) -> Option<(&[u8], usize)> {
    let count = u32_at(data, at)?;
    if count == u32::MAX {
        return Some((&[], at + 4));
    }
    let end = (count as usize).checked_mul(2)?.checked_add(at + 4)?;
    Some((data.get(at + 4..end)?, end))
}

fn string(bytes: &[u8]) -> String {
    let mut out = String::new();
    wide(bytes, &mut out);
    out
}

pub(super) fn parse_workbook(part: &[u8]) -> Parsed {
    let mut parsed = Parsed {
        sheets: Vec::new(),
        date1904: false,
        active: 0,
    };
    for Record { kind, data, .. } in records(part) {
        match kind {
            ABOUT_BOOK => parsed.date1904 = u32_at(data, 0).is_some_and(|flags| flags & 1 != 0),
            WINDOW => parsed.active = u32_at(data, 24).unwrap_or(0) as usize,
            SHEET if parsed.sheets.len() < super::MAX_SHEETS => {
                let Some((id, end)) = text_at(data, 8) else {
                    continue;
                };
                let name = text_at(data, end).map_or(&[][..], |(name, _)| name);
                parsed.sheets.push(SheetEntry {
                    name: string(name),
                    rel_id: string(id),
                    visibility: match u32_at(data, 0) {
                        Some(1) => Visibility::Hidden,
                        Some(2) => Visibility::VeryHidden,
                        _ => Visibility::Visible,
                    },
                });
            }
            _ => {}
        }
    }
    parsed
}

fn color(data: &[u8], at: usize) -> Option<Color> {
    let color: &[u8; 8] = data.get(at..)?.first_chunk()?;
    let tint = f32::from(i16::from_le_bytes([color[2], color[3]])) / 32_767.0;
    Some(
        match color[0] >> 1 {
            1 => Color::numbered(u16::from(color[1])),
            2 => Color::exact(Rgb(color[4], color[5], color[6])),
            3 => Color::theme(color[1]),
            _ => return None,
        }
        .tinted(tint),
    )
}

pub(super) fn parse_styles(part: &[u8], mut palette: Palette) -> Styles {
    let mut parser = Parser::default();
    let mut colors = Vec::new();
    let mut in_styles = false;
    for Record { kind, data, .. } in records(part) {
        let field = |at| u16_at(data, at).unwrap_or(0);
        match kind {
            STYLES => in_styles = true,
            STYLES_END => in_styles = false,
            FORMAT => {
                if let Some((code, _)) = text_at(data, 2) {
                    parser.custom.insert(u32::from(field(0)), string(code));
                }
            }
            FONT => parser.fonts.push(Font {
                name: text_at(data, 21).map_or_else(String::new, |(name, _)| string(name)),
                scheme: match data.get(20) {
                    Some(1) => Some(Scheme::Major),
                    Some(2) => Some(Scheme::Minor),
                    _ => None,
                },
                family: None,
                size: f32::from(field(0)) / 20.0,
                italic: field(2) & 2 != 0,
                strike: field(2) & 8 != 0,
                bold: field(4) >= 600,
                underline: data.get(8).is_some_and(|&kind| kind != 0),
                color: color(data, 12),
            }),
            FILL => {
                let solid = !matches!(u32_at(data, 0), None | Some(0 | 17));
                let color = if solid { color(data, 4) } else { None };
                parser.fills.push(color);
            }
            BORDER => {
                let edge = |at: usize| {
                    let width = match *data.get(at)? {
                        0 => return None,
                        7 => 0.5,
                        2 | 8 | 10 | 12 | 13 => 2.0,
                        5 | 6 => 3.0,
                        _ => 1.0,
                    };
                    Some(EdgeSpec {
                        width,
                        color: color(data, at + 2),
                    })
                };
                parser.borders.push(BorderSpec {
                    top: edge(1),
                    bottom: edge(11),
                    left: edge(21),
                    right: edge(31),
                });
            }
            // The same kind describes the named styles, which come before.
            STYLE if in_styles => {
                let flags = field(12);
                parser.push_xf(Xf {
                    format: u32::from(field(2)),
                    font: u32::from(field(4)),
                    fill: u32::from(field(6)),
                    border: u32::from(field(8)),
                    indent: data.get(11).copied().unwrap_or(0),
                    align: match flags & 7 {
                        1 => Align::Left,
                        2 | 6 => Align::Center,
                        3 => Align::Right,
                        _ => Align::General,
                    },
                    vertical: match (flags >> 3) & 7 {
                        0 => VerticalAlign::Top,
                        1 => VerticalAlign::Middle,
                        _ => VerticalAlign::Bottom,
                    },
                    wrap: flags & 0x40 != 0,
                });
            }
            PALETTE_COLOR => {
                if let Some(&[red, green, blue]) = data.first_chunk() {
                    colors.push(Rgb(red, green, blue));
                }
            }
            _ => {}
        }
    }
    palette.read_indexed(colors);
    parser.number_formats();
    parser.finish(palette)
}

/// Reads one record of what a sheet says before its rows. True where they
/// begin.
pub(super) fn head_record(record: &Record<'_>, head: &mut Head) -> bool {
    let data = record.data;
    let int = |at| u32_at(data, at).unwrap_or(0);
    match record.kind {
        ROWS => return true,
        ABOUT_SHEET => head.tab_color = color(data, 3),
        DIMENSIONS => {
            let columns = int(12).saturating_add(1).min(MAX_COLUMNS);
            head.dimension = Some((Row::from(int(4)) + 1, columns));
        }
        VIEW => {
            let flags = int(0);
            head.grid_lines = flags & 4 != 0;
            head.right_to_left = flags & 0x20 != 0;
        }
        PANE if data.get(28).is_some_and(|flags| flags & 3 != 0) => {
            let split = |at| f64_at(data, at).unwrap_or(0.0).clamp(0.0, 1e6);
            head.frozen = (split(8) as Row, (split(0) as Column).min(MAX_COLUMNS));
        }
        DEFAULTS => {
            let width = int(0);
            head.default_column_width = Some(if width == u32::MAX {
                default_width(u16_at(data, 4).unwrap_or(8))
            } else {
                width.min(255 * 256) as f32 / 256.0
            });
            head.default_row_height = u16_at(data, 6).map(|height| f32::from(height) / 20.0);
        }
        COLUMNS if head.columns.len() < 20_000 => {
            let (first, last) = (int(0), int(4).min(MAX_COLUMNS - 1));
            if first <= last {
                head.columns.push(ColumnSpec {
                    first,
                    last,
                    width: int(8).min(255 * 256) as f32 / 256.0,
                    hidden: data.get(16).is_some_and(|flags| flags & 1 != 0),
                });
            }
        }
        _ => {}
    }
    false
}

pub(super) enum Late {
    Merged(Merged),
    Conditional,
    Validations,
}

/// What a record after the rows says, if that is of use.
pub(super) fn late(kind: u16, data: &[u8]) -> Option<Late> {
    match kind {
        MERGED => {
            let [top, bottom, left, right] = [0, 4, 8, 12].map(|at| u32_at(data, at));
            let rows = bottom?.checked_sub(top?)?.checked_add(1)?;
            let columns = right?.checked_sub(left?)?.checked_add(1)?;
            (rows > 1 || columns > 1).then_some(Late::Merged(Merged {
                row: Row::from(top?),
                column: left?,
                rows,
                columns,
            }))
        }
        CONDITIONAL => Some(Late::Conditional),
        VALIDATIONS => Some(Late::Validations),
        _ => None,
    }
}

pub(super) fn role(record: &Record<'_>, row: Option<Row>) -> Role {
    let data = record.data;
    match record.kind {
        ROW => {
            let Some(number) = u32_at(data, 0) else {
                return Role::Other;
            };
            let flags = data.get(11).copied().unwrap_or(0);
            let look = Look {
                height: u16_at(data, 8).map(|height| f32::from(height) / 20.0),
                hidden: flags & 0x10 != 0,
                custom_height: flags & 0x20 != 0,
                offset: 0,
            };
            Role::Row(Row::from(number), look)
        }
        BLANK..=ERROR_RESULT | RICH_TEXT => row.map_or(Role::Other, Role::Cell),
        ROWS_END => Role::End,
        _ => Role::Other,
    }
}

pub(super) fn next_cell<'a>(cells: &mut Cells<'a>) -> Option<Cell<'a>> {
    loop {
        let record = super::binary::record(cells.body, cells.at, DIALECT)?;
        cells.at = record.end;
        let data = record.data;
        let content = match record.kind {
            BLANK => Some(Content::Empty),
            SHORT_NUMBER => u32_at(data, 8).map(|value| Content::Number(rk(value))),
            NUMBER | NUMBER_RESULT => f64_at(data, 8).map(Content::Number),
            TRUTH | TRUTH_RESULT => data.get(8).map(|&value| Content::Bool(value != 0)),
            ERROR | ERROR_RESULT => data.get(8).map(|&code| Content::Code(code)),
            TEXT | TEXT_RESULT => text_at(data, 8).map(|(text, _)| Content::Wide(text)),
            SHARED_TEXT => u32_at(data, 8).map(Content::Shared),
            // One byte of flags comes before the text.
            RICH_TEXT => text_at(data, 9).map(|(text, _)| Content::Wide(text)),
            _ => continue,
        };
        let (Some(at), Some(style)) = (u32_at(data, 0).and_then(column), u32_at(data, 4)) else {
            continue;
        };
        return Some(Cell {
            column: at,
            style: style & 0xFF_FFFF,
            content: content.unwrap_or(Content::Empty),
        });
    }
}

/// Cuts the shared strings out of what `buf` holds.
pub(super) fn parse_strings(buf: &[u8], out: &mut Collected) -> usize {
    let mut at = 0;
    while let Some(record) = super::binary::record(buf, at, DIALECT) {
        at = record.end;
        if record.kind == STRING {
            let text = text_at(record.data, 1).map_or(&[][..], |(text, _)| text);
            out.push(|all| wide(text, all));
        }
    }
    at
}
