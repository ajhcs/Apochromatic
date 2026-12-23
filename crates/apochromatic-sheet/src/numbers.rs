//! Tables of Apple's Numbers as sheets. `apochromatic-iwork` reads the files; every
//! table of every sheet is one here, as a sheet of theirs may hold several.

use std::collections::HashMap;
use std::fs::File;
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use apochromatic_iwork::model::{self, CellValue, Fill, Part, Table};
use apochromatic_iwork::{Book, Document, Package};

use crate::{
    Align, Block, Borders, Cancel, Column, Count, Edge, Error, Hit, Kind, Layout, Merged, Query,
    Result, Rgb, Row, Shape, Sheet, Style, StyleId, UsualText, VerticalAlign,
};

/// Logical pixels in a point.
const PIXELS: f32 = 96.0 / 72.0;
/// Hits are handed on in groups of this many.
const HITS: usize = 256;

/// An open document. Its tables are read when asked for.
pub struct NumbersBook {
    book: Book,
    names: Vec<String>,
    tables: Vec<OnceLock<Option<Arc<NumbersTable>>>>,
}

/// Opens a Numbers document, or returns `None` when the file is another kind.
pub fn open_numbers(path: &Path) -> Result<Option<NumbersBook>> {
    let file = File::open(path)?;
    let Ok(package) = Package::open(Box::new(file)) else {
        return Ok(None);
    };
    if !package.is_document() {
        return Ok(None);
    }
    let book = match Document::open(&Arc::new(package)) {
        Ok(Document::Numbers(book)) => book,
        Ok(_) => return Ok(None),
        Err(error @ apochromatic_iwork::Error::Encrypted) => {
            return Err(Error::Unsupported(error.to_string()));
        }
        Err(error) => return Err(Error::Damaged(error.to_string())),
    };
    let places = book.names();
    let names: Vec<String> = places
        .iter()
        .map(|(sheet, table)| {
            // A table alone on its sheet goes by the sheet's name.
            if places.iter().filter(|(other, _)| other == sheet).count() == 1 {
                sheet.to_string()
            } else {
                format!("{sheet} - {table}")
            }
        })
        .collect();
    Ok(Some(NumbersBook {
        tables: names.iter().map(|_| OnceLock::new()).collect(),
        names,
        book,
    }))
}

impl NumbersBook {
    /// The name of each table, in order: "Sheet - Table", or that of the
    /// sheet for a table alone on one.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn sheet(&self, index: usize) -> Result<Arc<dyn Sheet>> {
        let missing = || Error::Damaged("the table is damaged".into());
        let table = self.tables.get(index).ok_or_else(missing)?.get_or_init(|| {
            self.book
                .table(index)
                .map(|t| Arc::new(NumbersTable::new(t)))
        });
        match table {
            Some(table) => Ok(Arc::clone(table) as Arc<dyn Sheet>),
            None => Err(missing()),
        }
    }
}

struct NumbersTable {
    table: Table,
    layout: Arc<Layout>,
    /// The size of the text of an ordinary cell, which others are relative to.
    size: f32,
    /// The place in `table.merges` of the merge that starts at a cell.
    merges: HashMap<(u32, u32), usize>,
    looks: Mutex<Looks>,
}

/// The looks met so far, by what makes them.
#[derive(Default)]
struct Looks {
    known: HashMap<Key, StyleId>,
    list: Vec<Style>,
}

#[derive(PartialEq, Eq, Hash)]
struct Key {
    style: u32,
    band: bool,
    red: bool,
    /// Of styled text, which has looks of its own.
    story: Option<u32>,
    /// Left, right, top and bottom.
    lines: [Option<(u32, [u8; 3])>; 4],
}

fn named(font: &str) -> Option<Arc<str>> {
    (!font.is_empty()).then(|| font.into())
}

fn rgb(from: model::Color) -> Rgb {
    let on_white = |channel: f32| {
        let seen = channel * from.alpha + (1.0 - from.alpha);
        (seen.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    Rgb(
        on_white(from.red),
        on_white(from.green),
        on_white(from.blue),
    )
}

fn fill(from: &Fill) -> Option<Rgb> {
    let color = match from {
        Fill::Solid(color) => *color,
        Fill::Gradient(ramp) => ramp.stops.first()?.1,
        Fill::None | Fill::Picture(_) => return None,
    };
    // White is left to the program, so it follows the theme.
    Some(rgb(color)).filter(|fill| *fill != Rgb(255, 255, 255))
}

impl NumbersTable {
    fn new(table: Table) -> Self {
        let widths = table
            .widths
            .iter()
            .zip(0..)
            .map(|(width, column)| (column..column + 1, width * PIXELS))
            .collect();
        let merged = table
            .merges
            .iter()
            .map(|merge| Merged {
                row: Row::from(merge.row),
                column: merge.column,
                rows: merge.rows,
                columns: merge.columns,
            })
            .collect();
        let body = table.style(table.parts[Part::Body as usize]);
        let size = body.map_or(10.0, |style| style.text.size).max(1.0);
        let usual = UsualText {
            font: body.and_then(|style| named(&style.text.font)),
            size: size * PIXELS,
        };
        let layout = Layout {
            widths,
            text: Some(usual),
            frozen: (Row::from(table.header_rows), table.header_columns),
            merged,
            ..Layout::default()
        };
        let merges = table
            .merges
            .iter()
            .enumerate()
            .map(|(index, merge)| ((merge.row, merge.column), index))
            .collect();
        Self {
            table,
            layout: Arc::new(layout),
            size,
            merges,
            looks: Mutex::default(),
        }
    }

    fn look(&self, key: Key) -> StyleId {
        let mut looks = self.looks.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = looks.known.get(&key) {
            return *known;
        }
        if looks.list.is_empty() {
            // The first place stands for no look at all.
            looks.list.push(Style::default());
        }
        let id = StyleId(looks.list.len() as u32);
        looks.list.push(self.made(&key));
        looks.known.insert(key, id);
        id
    }

    fn made(&self, key: &Key) -> Style {
        let fallback = model::CellStyle::default();
        let own = self.table.style(key.style).unwrap_or(&fallback);
        let story = key.story.and_then(|at| self.table.stories.get(at as usize));
        let paragraph = story.and_then(|story| story.paragraphs.first());
        let text = paragraph
            .and_then(|paragraph| paragraph.runs.first())
            .map_or(&*own.text, |run| &run.1);
        let para = paragraph.map_or(&*own.para, |paragraph| &paragraph.style);
        let fill = match self.table.banding {
            Some(band) if key.band => fill(&Fill::Solid(band)),
            _ => fill(&own.fill),
        };
        let black = Rgb(0, 0, 0);
        let color = if key.red {
            Some(Rgb(0xd0, 0x21, 0x1c))
        } else {
            Some(rgb(text.color)).filter(|color| fill.is_some() || *color != black)
        };
        let edge = |line: Option<(u32, [u8; 3])>| {
            line.map(|(width, [red, green, blue])| Edge {
                width: width as f32 / 100.0,
                color: Some(Rgb(red, green, blue)).filter(|color| *color != black),
            })
        };
        let suffix = text.font.split_once('-').map_or("", |name| name.1);
        let suffix = suffix.to_ascii_lowercase();
        let scale = text.size / self.size;
        Style {
            bold: text.bold
                || ["bold", "heavy", "black"]
                    .iter()
                    .any(|w| suffix.contains(w)),
            italic: text.italic || suffix.contains("italic") || suffix.contains("oblique"),
            underline: text.underline > 0,
            strike: text.strike,
            font: named(&text.font),
            color,
            fill,
            scale: if (scale - 1.0).abs() < 0.01 {
                0.0
            } else {
                scale
            },
            align: match para.align {
                model::Align::Natural | model::Align::Justify => Align::General,
                model::Align::Left => Align::Left,
                model::Align::Center => Align::Center,
                model::Align::Right => Align::Right,
            },
            vertical: match own.anchor {
                model::Anchor::Top => VerticalAlign::Top,
                model::Anchor::Middle => VerticalAlign::Middle,
                model::Anchor::Bottom => VerticalAlign::Bottom,
            },
            wrap: own.wrap,
            indent: 0,
            borders: Borders {
                left: edge(key.lines[0]),
                right: edge(key.lines[1]),
                top: edge(key.lines[2]),
                bottom: edge(key.lines[3]),
            },
        }
    }

    fn cell_look(&self, row: u32, column: u32, cell: Option<&model::Cell>) -> StyleId {
        let table = &self.table;
        let part = table.part(row, column);
        let base = table.parts[part as usize];
        let style = cell.map_or(base, |cell| cell.style);
        let same_fill = || {
            let fill = |id| table.style(id).map(|style| &style.fill);
            matches!(fill(style), None | Some(Fill::None)) || fill(style) == fill(base)
        };
        let line = |stroke: Option<&model::Stroke>| {
            stroke.filter(|s| s.width > 0.0).map(|stroke| {
                let Rgb(red, green, blue) = rgb(stroke.color);
                ((stroke.width * 100.0) as u32, [red, green, blue])
            })
        };
        let (mut down, mut across) = (1, 1);
        if let Some(index) = self.merges.get(&(row, column)) {
            let merge = table.merges[*index];
            (down, across) = (merge.rows, merge.columns);
        }
        let (right, bottom) = (column.saturating_add(across), row.saturating_add(down));
        self.look(Key {
            style,
            band: part == Part::Body && table.band(row).is_some() && same_fill(),
            red: cell.is_some_and(|cell| {
                let reddens = |format: &apochromatic_iwork::format::Format| format.reddens();
                matches!(cell.value, CellValue::Number(value) if value < 0.0)
                    && table.formats.get(cell.format as usize).is_some_and(reddens)
            }),
            story: cell.and_then(|cell| match cell.value {
                CellValue::Rich(at) => Some(at),
                _ => None,
            }),
            lines: [
                line(table.column_line(column, row)),
                line(table.column_line(right, row)),
                line(table.row_line(row, column)),
                line(table.row_line(bottom, column)),
            ],
        })
    }
}

fn kind(value: &CellValue) -> Kind {
    match value {
        CellValue::Number(_) | CellValue::Date(_) | CellValue::Duration(_) => Kind::Number,
        CellValue::Truth(_) => Kind::Truth,
        CellValue::Error => Kind::Error,
        CellValue::Empty | CellValue::Text(_) | CellValue::Rich(_) => Kind::Text,
    }
}

impl Sheet for NumbersTable {
    fn shape(&self) -> Shape {
        Shape {
            rows: Count::Exact(Row::from(self.table.rows())),
            columns: self.table.columns(),
            progress: 1.0,
        }
    }

    fn layout(&self) -> Arc<Layout> {
        Arc::clone(&self.layout)
    }

    fn style(&self, id: StyleId) -> Style {
        let looks = self.looks.lock().unwrap_or_else(PoisonError::into_inner);
        looks.list.get(id.0 as usize).cloned().unwrap_or_default()
    }

    fn map(&self, _cancel: &Cancel, progress: &mut dyn FnMut(&Shape)) -> Result<()> {
        progress(&self.shape());
        Ok(())
    }

    fn read(
        &self,
        rows: Range<Row>,
        columns: Range<Column>,
        cancel: &Cancel,
        block: &mut Block,
    ) -> Result<()> {
        let count = Row::from(self.table.rows());
        let (first, end) = (rows.start.min(count), rows.end.min(count));
        let last = columns.end.min(self.table.columns());
        block.begin(rows.start);
        for row in first as u32..end as u32 {
            cancel.check()?;
            let mut cells = self.table.row_cells(row).iter().peekable();
            for column in columns.start..last {
                while cells.next_if(|cell| cell.column < column).is_some() {}
                let cell = cells.next_if(|cell| cell.column == column);
                let style = self.cell_look(row, column, cell);
                let kind = cell.map_or(Kind::Text, |cell| kind(&cell.value));
                block.push(Row::from(row), column, kind, style, |out| {
                    if let Some(cell) = cell {
                        self.table.write(cell, out);
                    }
                });
            }
            block.set_height(Row::from(row), self.table.heights[row as usize] * PIXELS);
        }
        block.finish(end.max(rows.start));
        Ok(())
    }

    fn find(&self, query: &Query, cancel: &Cancel, found: &mut dyn FnMut(&[Hit])) -> Result<()> {
        let fold = |text: &str| {
            if query.match_case {
                text.to_owned()
            } else {
                text.to_lowercase()
            }
        };
        let wanted = fold(&query.text);
        if wanted.is_empty() {
            return Ok(());
        }
        let mut hits = Vec::new();
        let mut text = String::new();
        for (index, cell) in self.table.cells.iter().enumerate() {
            if index % 1024 == 0 {
                cancel.check()?;
            }
            text.clear();
            self.table.write(cell, &mut text);
            if fold(&text).contains(&wanted) {
                hits.push(Hit {
                    row: Row::from(cell.row),
                    column: cell.column,
                });
                if hits.len() >= HITS {
                    found(&hits);
                    hits.clear();
                }
            }
        }
        if !hits.is_empty() {
            found(&hits);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use apochromatic_iwork::model::{Cell, CellStyle, Color, Merge};

    fn table() -> NumbersTable {
        let cell = |row, column, value| Cell {
            row,
            column,
            value,
            style: 0,
            format: u32::MAX,
        };
        let filled = CellStyle {
            fill: Fill::Solid(Color::grey(0.5)),
            ..CellStyle::default()
        };
        NumbersTable::new(Table {
            header_rows: 1,
            widths: vec![60.0, 30.0],
            heights: vec![20.0; 3],
            cells: vec![
                cell(0, 0, CellValue::Text(0)),
                cell(1, 1, CellValue::Number(2.5)),
                cell(2, 0, CellValue::Truth(true)),
            ],
            styles: vec![CellStyle::default(), filled],
            parts: [0, 1, 0, 0],
            strings: vec!["Name".into()],
            merges: vec![Merge {
                row: 2,
                column: 0,
                rows: 1,
                columns: 2,
            }],
            ..Table::default()
        })
    }

    #[test]
    fn a_table_reads_as_a_sheet() {
        let sheet = table();
        let mut block = Block::default();
        let all = Cancel::default();
        sheet.read(0..9, 0..9, &all, &mut block).unwrap();
        assert_eq!(block.rows(), 0..3);
        let texts: Vec<&str> = block.cells().iter().map(|cell| block.text(cell)).collect();
        assert_eq!(texts, ["Name", "", "", "2.5", "TRUE", ""]);
        assert_eq!(block.cells()[3].kind, Kind::Number);
        // The first place in the list is that of cells without a look.
        assert!(block.cells().iter().all(|cell| cell.style != StyleId(0)));
        // An empty cell of the header has the header's looks.
        let grey = Some(Rgb(128, 128, 128));
        assert_eq!(sheet.style(block.cells()[1].style).fill, grey);
        assert_eq!(sheet.style(block.cells()[2].style).fill, None);
        assert_eq!(block.height(1), Some(20.0 * PIXELS));
        assert_eq!(
            (sheet.layout().frozen, sheet.layout().merged.len()),
            ((1, 0), 1)
        );
    }

    #[test]
    fn a_search_looks_at_what_is_shown() {
        let sheet = table();
        let find = |text: &str, match_case| {
            let mut hits = Vec::new();
            let query = Query {
                text: text.into(),
                match_case,
            };
            sheet
                .find(&query, &Cancel::default(), &mut |found| {
                    hits.extend_from_slice(found)
                })
                .unwrap();
            hits
        };
        assert_eq!(find("true", false), [Hit { row: 2, column: 0 }]);
        assert!(find("true", true).is_empty() && find("", false).is_empty());
    }
}
