//! Tables: cells are written one after the other, each saying how far it is
//! from the last in a grid 256 columns wide.

use std::collections::HashMap;

use super::File;
use super::look::Style;
use super::text;
use super::tree::El;
use crate::format::{Format, FormatKind};
use crate::model::{Cell, CellStyle, CellValue, Fill, LineRun, Lines, Merge, Stroke, Table};

const MAX_ROWS: usize = 1_000_000;
const MAX_COLUMNS: usize = 256;
const NONE: u32 = u32::MAX;

/// How a kind of value is shown, as cells and styles number it.
const AUTOMATIC: u32 = 255;

fn number_format(of: El<'_>) -> Format {
    let negative = of.count("format-negative-style").unwrap_or(0).min(3) as u8;
    // Accountants' brackets are only in the pattern.
    let pattern = of.attr("format-string").unwrap_or("");
    let brackets = negative == 0 && pattern.contains(";(");
    let mut format = Format {
        kind: match of.count("format-type") {
            Some(1) => FormatKind::Currency,
            Some(2) => FormatKind::Percent,
            Some(3) => FormatKind::Scientific,
            Some(4) => FormatKind::Fraction,
            Some(5) => FormatKind::Base,
            _ => FormatKind::Decimal,
        },
        currency: of.attr("format-currency-code").unwrap_or("").into(),
        negative: if brackets { 2 } else { negative },
        thousands: of.flag("format-show-thousands-separator") == Some(true),
        accounting: of.flag("format-use-accounting-style") == Some(true),
        ..Format::default()
    };
    // Larger numbers stand for as many as there are.
    format.decimals = of
        .count("format-decimal-places")
        .filter(|places| *places <= 30)
        .map(|places| places as usize);
    if let Some(fraction) = of.number("format-fraction-accuracy") {
        format.fraction = fraction as i32;
    }
    if let Some(base) = of.count("format-base") {
        format.base = base.clamp(2, 36);
        format.places = of.count("format-base-places").unwrap_or(0).min(100) as usize;
    }
    format
}

fn date_format(of: El<'_>) -> Format {
    Format {
        kind: FormatKind::Date,
        pattern: of.attr("fmt").unwrap_or("d MMM y").into(),
        ..Format::default()
    }
}

/// `hhh mmm` and the like: which units, and how long their names are.
fn duration_format(of: El<'_>) -> Format {
    let mut format = Format {
        kind: FormatKind::Duration,
        ..Format::default()
    };
    let pattern = of.attr("fmt").unwrap_or("");
    let units: Vec<(u32, usize)> = pattern
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter_map(|word| {
            let unit = match word.chars().next()? {
                'w' => 1,
                'd' => 2,
                'h' => 4,
                'm' => 8,
                's' => 16,
                'S' | 'f' => 32,
                _ => return None,
            };
            Some((unit, word.len()))
        })
        .collect();
    format.largest = units.iter().map(|unit| unit.0).min().unwrap_or(0);
    format.smallest = units.iter().map(|unit| unit.0).max().unwrap_or(0);
    format.duration = match units.iter().map(|unit| unit.1).max().unwrap_or(0) {
        0..=2 => 0,
        3 => 1,
        _ => 2,
    };
    format
}

/// The format a style, or a cell of its own, has for one kind of value.
fn format_of(kind: u32, from: impl Fn(&str) -> Option<Format>) -> Option<Format> {
    let checkbox = || Format {
        kind: FormatKind::Checkbox,
        ..Format::default()
    };
    match kind {
        256..=259 | 262 => from("number"),
        261 => from("date"),
        263 => Some(checkbox()),
        268 => from("duration"),
        _ => None,
    }
}

/// A table being read.
struct Making<'f> {
    file: &'f File,
    table: Table,
    /// Styles and formats read before, by where they are in the file.
    styles: HashMap<u32, u32>,
    formats: HashMap<(u32, u32), u32>,
    depth: usize,
}

impl<'f> Making<'f> {
    fn style(&mut self, style: Option<El<'f>>) -> u32 {
        let Some(style) = style else {
            return NONE;
        };
        let style = style.follow();
        if let Some(known) = self.styles.get(&style.at) {
            return *known;
        }
        let look = Style::of(Some(style));
        let layout = look
            .style("SFTCellStylePropertyLayoutStyle")
            .unwrap_or_default();
        let letters = look
            .get("SFTCellStylePropertyParagraphStyle")
            .filter(|style| style.name() != "null")
            .or_else(|| layout.get("layoutParagraphStyle"));
        let (para, text) = self.file.paragraph_style(letters);
        let (anchor, padding) = (text::anchor(&layout), text::padding(&layout));
        let made = CellStyle {
            fill: look.fill("fill").unwrap_or(Fill::None),
            wrap: look.flag("SFTCellTextWrapProperty").unwrap_or(true),
            anchor,
            padding,
            para,
            text,
        };
        let at = self.table.styles.len() as u32;
        self.table.styles.push(made);
        self.styles.insert(style.at, at);
        at
    }

    /// The format for `value`, of the cell or else of its style.
    fn format(&mut self, cell: El<'f>, style: Option<El<'f>>, value: CellValue) -> u32 {
        let usual = match value {
            CellValue::Number(_) => 256,
            CellValue::Date(_) => 261,
            CellValue::Duration(_) => 268,
            CellValue::Truth(_) if cell.name() == "cb" => 263,
            _ => return NONE,
        };
        let own = cell
            .child("cf")
            .or_else(|| cell.child("cf-ref"))
            .map(El::follow);
        let Some(from) = own.or(style.map(El::follow)) else {
            return if usual == 263 {
                self.keep((0, 263), format_of(263, |_| None))
            } else {
                NONE
            };
        };
        let key = (from.at, usual);
        if let Some(known) = self.formats.get(&key) {
            return *known;
        }
        let made = if own.is_some() {
            let kind = from.count("implicit-format-type").unwrap_or(usual);
            let part = |name: &str| {
                let part = from.children().map(El::follow);
                let mut part = part.filter(|part| part.name().starts_with(name));
                read_format(part.next()?)
            };
            format_of(kind, part)
        } else {
            let look = Style::of(Some(from));
            let asked = |name: &str| {
                let kind = look.number(name).unwrap_or(AUTOMATIC as f32) as u32;
                (kind != AUTOMATIC).then_some(kind)
            };
            let kind = asked("SFTCellStylePropertyFormatType")
                .or_else(|| asked("SFTCellStylePropertyImplicitFormatType"));
            // Numbers have several kinds, the others one each.
            let kind = match (usual, kind) {
                (256, Some(kind @ (256..=259 | 262))) => kind,
                (256, _) => 0,
                (usual, _) => usual,
            };
            format_of(kind, |name| {
                let name = match name {
                    "number" => "SFTCellStylePropertyNumberFormat",
                    "date" => "SFTCellStylePropertyDateTimeFormat",
                    _ => "SFTCellStylePropertyDurationFormat",
                };
                read_format(look.get(name)?)
            })
        };
        self.keep(key, made)
    }

    fn keep(&mut self, key: (u32, u32), format: Option<Format>) -> u32 {
        if let Some(known) = self.formats.get(&key) {
            return *known;
        }
        let at = format.map_or(NONE, |format| {
            self.table.formats.push(format);
            self.table.formats.len() as u32 - 1
        });
        self.formats.insert(key, at);
        at
    }

    fn string(&mut self, text: &str) -> CellValue {
        if text.is_empty() {
            return CellValue::Empty;
        }
        self.table.strings.push(text.to_owned());
        CellValue::Text(self.table.strings.len() as u32 - 1)
    }

    /// What a cell says, and the element that holds its own format.
    fn value(&mut self, cell: El<'f>, depth: usize) -> (CellValue, El<'f>) {
        let number = |name| cell.number(name).unwrap_or(0.0);
        let value = match cell.name() {
            "t" | "rt" => {
                let Some(text) = cell.child("ct") else {
                    return match cell.attr("s") {
                        // Results of formulas say it in place.
                        Some(text) if cell.name() == "rt" => (self.string(text), cell),
                        _ => (CellValue::Empty, cell),
                    };
                };
                match text.attr("s") {
                    Some(plain) => self.string(plain),
                    None => {
                        let holder = text
                            .below()
                            .find(|node| node.child("text-body").is_some())
                            .unwrap_or(text);
                        let story = self.file.story(holder, self.depth + 1);
                        if story.is_blank() {
                            CellValue::Empty
                        } else {
                            self.table.stories.push(story);
                            CellValue::Rich(self.table.stories.len() as u32 - 1)
                        }
                    }
                }
            }
            "d" | "rd" => {
                let date = cell.number("cell-date").or_else(|| cell.number("d"));
                CellValue::Date(date.unwrap_or(0.0))
            }
            "du" | "rdu" => CellValue::Duration(number("du")),
            "cb" | "rb" | "b" => CellValue::Truth(number("v") != 0.0),
            "n" | "rn" | "st" | "sl" | "ra" => CellValue::Number(number("v")),
            "f" => {
                let result = cell.child("r").and_then(El::first).map(El::follow);
                return match result {
                    Some(result) if depth < 4 => self.value(result, depth + 1),
                    _ => (CellValue::Error, cell),
                };
            }
            "pm" => {
                let chosen = cell
                    .child("proxied-cell-ref")
                    .or_else(|| cell.child("proxied-cell"))
                    .map(El::follow);
                return match chosen {
                    Some(chosen) if depth < 4 => self.value(chosen, depth + 1),
                    _ => (CellValue::Empty, cell),
                };
            }
            _ => CellValue::Empty,
        };
        (value, cell)
    }

    fn cells(&mut self, source: El<'f>, sheet: Option<usize>) {
        let (rows, columns) = (self.table.rows(), self.table.columns());
        let mut at = 0u64;
        let mut first = true;
        for cell in source.children() {
            let usual = u32::from(!first);
            first = false;
            at += u64::from(cell.count("ct").unwrap_or(usual));
            let Ok(row) = u32::try_from(at / 256) else {
                return;
            };
            let column = (at % 256) as u32;
            if row >= rows || column >= columns || cell.name() == "s" {
                continue;
            }
            let own = cell
                .attr("s")
                .and_then(|name| source.tree.style(name, sheet, None));
            let style = self.style(own);
            let (value, says) = self.value(cell, 0);
            let format = self.format(says, own, value);
            let across = cell.count("col-span").unwrap_or(1).min(columns - column);
            let down = cell.count("row-span").unwrap_or(1).min(rows - row);
            if across > 1 || down > 1 {
                self.table.merges.push(Merge {
                    row,
                    column,
                    rows: down.max(1),
                    columns: across.max(1),
                });
            }
            self.table.cells.push(Cell {
                row,
                column,
                value,
                style,
                format,
            });
        }
    }
}

fn read_format(of: El<'_>) -> Option<Format> {
    match of.name() {
        "date-format" => Some(date_format(of)),
        "duration-format" => Some(duration_format(of)),
        "null" => None,
        _ => Some(number_format(of)),
    }
}

/// Lines of cells of their own, under every row or beside every column.
fn own_lines(of: Option<El<'_>>, across: bool, into: &mut HashMap<u32, Vec<LineRun>>) {
    let runs = of.into_iter().flat_map(El::children);
    for run in runs.take(MAX_ROWS) {
        let Some(line) = run.count("gridline-index") else {
            continue;
        };
        let line = line.saturating_mul(2).saturating_add(u32::from(!across));
        let mut made: Vec<LineRun> = run
            .children()
            .take(MAX_ROWS)
            .filter_map(|part| {
                let stroke = Style::of(Some(part)).stroke("SFTStrokeProperty")?;
                Some(LineRun {
                    from: part.count("start-index")?,
                    to: part.count("stop-index")?,
                    stroke,
                })
            })
            .filter(|run| run.from < run.to)
            .collect();
        made.sort_by_key(|run| run.from);
        into.insert(line, made);
    }
}

fn sizes(of: Option<El<'_>>, name: &str, most: usize) -> Vec<f32> {
    let entries = of.into_iter().flat_map(El::children);
    entries
        .take(most)
        .map(|entry| {
            let hidden = entry
                .attr("hidden")
                .is_some_and(|h| h != "false" && h != "0");
            if hidden {
                0.0
            } else {
                entry.float(name).unwrap_or(20.0).clamp(1.0, 100_000.0)
            }
        })
        .collect()
}

impl File {
    /// The table of a `tabular-info`.
    pub fn table(&self, info: El<'_>, depth: usize) -> Option<Table> {
        let model = info.child("tabular-model")?;
        let grid = model.child("grid")?;
        let count = |name| model.count(name).unwrap_or(0);
        let look = Style::of(
            model
                .child("tabular-style-ref")
                .or_else(|| model.child("tabular-style"))
                .or_else(|| info.child("style").and_then(El::first)),
        );
        let stroke = |part: &str| -> Option<Stroke> {
            let line = look.style(&format!("SFTDefault{part}VectorStyleProperty"))?;
            line.stroke("SFTStrokeProperty").flatten()
        };
        let (body, header, footer) = (stroke("Body"), stroke("HeaderBody"), stroke("FooterBody"));
        let parts = [body, header.clone(), header, footer];
        let mut table = Table {
            name: model.attr("name").unwrap_or("").to_owned(),
            shows_name: model.flag("name-is-visible") == Some(true),
            widths: sizes(grid.child("columns"), "width", MAX_COLUMNS),
            heights: sizes(grid.child("rows"), "height", MAX_ROWS),
            lines: Lines {
                outer: stroke("Border"),
                rows: parts.clone(),
                columns: parts,
                below_header: stroke("HeaderSeparator"),
                after_header: stroke("HeaderSeparator"),
                above_footer: stroke("FooterSeparator"),
            },
            ..Table::default()
        };
        if table.widths.is_empty() || table.heights.is_empty() {
            return None;
        }
        table.header_rows = count("num-header-rows").min(table.rows());
        table.footer_rows = count("num-footer-rows").min(table.rows() - table.header_rows);
        table.header_columns = count("num-header-columns").min(table.columns());
        if look.flag("SFTTableBandedRowsProperty") == Some(true) {
            table.banding = look.color("SFTTableBandedCellFillProperty").flatten();
        }
        table.name_style = self
            .paragraph_style(look.get("SFTTableNameStylePropertyParagraphStyle"))
            .1;
        own_lines(
            grid.child("horizontal-gridline-styles"),
            true,
            &mut table.own_lines,
        );
        own_lines(
            grid.child("vertical-gridline-styles"),
            false,
            &mut table.own_lines,
        );
        let mut making = Making {
            file: self,
            table,
            styles: HashMap::new(),
            formats: HashMap::new(),
            depth,
        };
        let parts = ["Body", "HeaderRow", "HeaderColumn", "FooterRow"];
        making.table.parts =
            parts.map(|part| making.style(look.get(&format!("SFTDefault{part}CellStyleProperty"))));
        if let Some(source) = grid.child("datasource") {
            making.cells(source, None);
        }
        let mut table = making.table;
        table.cells.sort_by_key(|cell| (cell.row, cell.column));
        Some(table)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tree::Tree;
    use super::*;

    #[test]
    fn durations_say_their_units() {
        let tree = Tree::read("<f fmt='www ddd hhh'/>").unwrap();
        let format = duration_format(tree.root());
        assert_eq!(
            (format.largest, format.smallest, format.duration),
            (1, 4, 1)
        );
        let mut out = String::new();
        format.duration(788_400.0, &mut out);
        assert_eq!(out, "1w 2d 3h");
    }
}
