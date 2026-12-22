//! Draws tables, whole or the rows of them that fit on a page.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use apochromatic_iwork::model::{
    Align, Anchor, Cell, CellStyle, CellValue, Columns, Fill, ParaStyle, Paragraph, Story, Stroke,
    Table,
};

use super::draw::Painter;
use crate::fills::seamless;
use crate::types::{Path, Rect};

/// Cells whose text is measured to find the height of rows.
const MAX_MEASURED: usize = 20_000;
/// Room under a table's name.
const NAME_GAP: f32 = 4.0;

/// Where the columns and rows of a table are.
pub struct Grid {
    pub columns: Vec<f32>,
    pub rows: Vec<f32>,
}

fn starts(lengths: impl Iterator<Item = f32>) -> Vec<f32> {
    let mut at = 0.0;
    std::iter::once(0.0)
        .chain(lengths.map(|length| {
            at += length.max(0.0);
            at
        }))
        .collect()
}

fn natural(value: &CellValue) -> Align {
    match value {
        CellValue::Number(_) | CellValue::Date(_) | CellValue::Duration(_) => Align::Right,
        CellValue::Truth(_) | CellValue::Error => Align::Center,
        _ => Align::Left,
    }
}

/// What a cell says, with its looks.
fn story<'t>(table: &'t Table, cell: &Cell, style: &CellStyle) -> Cow<'t, Story> {
    if let CellValue::Rich(at) = cell.value
        && let Some(story) = table.stories.get(at as usize)
    {
        return Cow::Borrowed(story);
    }
    let mut text = String::new();
    table.write(cell, &mut text);
    let para = if style.para.align == Align::Natural {
        Arc::new(ParaStyle {
            align: natural(&cell.value),
            ..(*style.para).clone()
        })
    } else {
        Arc::clone(&style.para)
    };
    let paragraphs = text
        .split('\n')
        .map(|line| Paragraph {
            text: line.to_owned(),
            runs: vec![(line.len(), Arc::clone(&style.text))],
            inlines: Vec::new(),
            style: Arc::clone(&para),
            lead: Arc::clone(&style.text),
            level: 0,
            label: None,
            before: Default::default(),
        })
        .collect();
    Cow::Owned(Story {
        paragraphs,
        footnotes: Vec::new(),
    })
}

fn name_story(table: &Table) -> Story {
    Story {
        paragraphs: vec![Paragraph {
            text: table.name.clone(),
            runs: vec![(table.name.len(), Arc::clone(&table.name_style))],
            inlines: Vec::new(),
            style: Arc::new(ParaStyle {
                align: Align::Center,
                ..ParaStyle::default()
            }),
            lead: Arc::clone(&table.name_style),
            level: 0,
            label: None,
            before: Default::default(),
        }],
        footnotes: Vec::new(),
    }
}

impl Painter<'_, '_> {
    /// Finds how tall the rows are. Files keep the height of each, which is
    /// too little for a row that grew with its text; `height` is that of the
    /// whole table if it is known.
    pub fn grid(&mut self, table: &Table, height: f32) -> Grid {
        let columns = starts(table.widths.iter().copied());
        let mut heights = table.heights.clone();
        let known = heights.iter().sum::<f32>();
        if (known - height).abs() > 1.0 || height <= 0.0 {
            for cell in table.cells.iter().take(MAX_MEASURED) {
                let Some(style) = table.style(cell.style).filter(|style| style.wrap) else {
                    continue;
                };
                if !matches!(cell.value, CellValue::Text(_) | CellValue::Rich(_)) {
                    continue;
                }
                let row = cell.row as usize;
                let merge = table
                    .merges
                    .iter()
                    .find(|merge| merge.row == cell.row && merge.column == cell.column);
                if merge.is_some_and(|merge| merge.rows > 1) {
                    continue;
                }
                let span = merge.map_or(1, |merge| merge.columns) as usize;
                let from = cell.column as usize;
                let (Some(left), Some(now)) = (columns.get(from), heights.get(row).copied()) else {
                    continue;
                };
                if now <= 0.0 {
                    continue;
                }
                let right = columns[(from + span).min(columns.len() - 1)];
                let [l, t, r, b] = style.padding;
                let story = story(table, cell, style);
                let tall = self.story_height(&story, (right - left - l - r).max(1.0));
                heights[row] = now.max(tall + t + b);
            }
        }
        Grid {
            columns,
            rows: starts(heights.into_iter()),
        }
    }

    pub fn table(&mut self, table: &Table, height: f32) {
        let mut top = 0.0;
        if table.shows_name && !table.name.is_empty() {
            top = self.table_name(table);
        }
        let grid = self.grid(table, height - top);
        self.rows(table, &grid, 0..table.rows(), (0.0, top));
    }

    pub fn name_height(&mut self, table: &Table) -> f32 {
        let width = table.widths.iter().sum::<f32>();
        self.story_height(&name_story(table), width) + NAME_GAP
    }

    /// Draws the name over a table and returns how much room it took.
    pub fn table_name(&mut self, table: &Table) -> f32 {
        let width = table.widths.iter().sum::<f32>();
        let story = name_story(table);
        let room = (width, f32::INFINITY);
        let (lines, tall) = self.set(&story, room, &Columns::default(), 1.0);
        self.lines(&story, lines, (0.0, 0.0), 1.0);
        tall + NAME_GAP
    }

    /// Draws these rows with the corner of the first at `at`.
    pub fn rows(&mut self, table: &Table, grid: &Grid, rows: Range<u32>, at: (f32, f32)) {
        let count = table.columns() as usize;
        let last = (rows.end as usize).min(grid.rows.len().saturating_sub(1));
        let first = (rows.start as usize).min(last);
        if count == 0 || first == last || grid.columns.len() <= count {
            return;
        }
        let up = at.1 - grid.rows[first];
        let x = |column: usize| at.0 + grid.columns[column.min(count)];
        let y = |row: usize| up + grid.rows[row.min(last)];
        let area = |row: usize, column: usize, down: usize, across: usize| Rect {
            x: x(column),
            y: y(row),
            width: x(column + across) - x(column),
            height: y(row + down) - y(row),
        };
        // What merged cells cover, so nothing is drawn under them.
        let mut covered = vec![0u32; (last - first).saturating_mul(count).min(4_000_000)];
        for (index, merge) in table.merges.iter().enumerate() {
            for row in merge.row..merge.row.saturating_add(merge.rows).min(last as u32) {
                for column in merge.column..merge.column.saturating_add(merge.columns) {
                    if row as usize >= first
                        && (column as usize) < count
                        && let Some(slot) =
                            covered.get_mut((row as usize - first) * count + column as usize)
                    {
                        *slot = index as u32 + 1;
                    }
                }
            }
        }
        let cover = |row: usize, column: usize| {
            covered
                .get((row - first) * count + column)
                .copied()
                .unwrap_or(0)
        };
        let (mut fills, mut paints) = (Vec::new(), Vec::new());
        for row in first..last {
            if y(row + 1) <= y(row) {
                continue;
            }
            let cells = table.row_cells(row as u32);
            let mut next = 0;
            for column in 0..count {
                while next < cells.len() && (cells[next].column as usize) < column {
                    next += 1;
                }
                let cell = cells
                    .get(next)
                    .filter(|cell| cell.column as usize == column);
                let merged = cover(row, column);
                let (mut down, mut across) = (1, 1);
                if merged > 0 {
                    let merge = &table.merges[merged as usize - 1];
                    if (merge.row as usize, merge.column as usize) != (row, column) {
                        continue;
                    }
                    (down, across) = (merge.rows as usize, merge.columns as usize);
                }
                let part = table.part(row as u32, column as u32) as usize;
                let style = table.style(cell.map_or(table.parts[part], |cell| cell.style));
                let area = area(row, column, down, across);
                let own = style.map_or(&Fill::None, |style| &style.fill);
                let band = Fill::Solid(match table.band(row as u32) {
                    Some(band) if part == 0 => band,
                    _ => apochromatic_iwork::model::Color {
                        alpha: 0.0,
                        ..apochromatic_iwork::model::Color::BLACK
                    },
                });
                let base = table.style(table.parts[part]).map(|style| &style.fill);
                let plain = *own == Fill::None || Some(own) == base;
                let banded = part == 0 && plain && table.band(row as u32).is_some();
                let fill = if banded { &band } else { own };
                if let Some(flat) = self.flat(area, fill) {
                    fills.push(flat);
                    paints.push((area, fill.clone()));
                }
            }
        }
        for (at, outline) in seamless(&fills) {
            let (area, fill) = &paints[at];
            self.fill(&outline, *area, fill, false);
        }
        self.grid_lines(table, &x, &y, first..last, &cover);
        for row in first..last {
            if y(row + 1) <= y(row) {
                continue;
            }
            let cells = table.row_cells(row as u32);
            for (index, cell) in cells.iter().enumerate() {
                let column = cell.column as usize;
                if cell.value == CellValue::Empty || column >= count {
                    continue;
                }
                let Some(style) = table.style(cell.style) else {
                    continue;
                };
                let merged = cover(row, column);
                let (mut down, mut across) = (1, 1);
                if merged > 0 {
                    let merge = &table.merges[merged as usize - 1];
                    if (merge.row as usize, merge.column as usize) != (row, column) {
                        continue;
                    }
                    (down, across) = (merge.rows as usize, merge.columns as usize);
                } else if !style.wrap && matches!(cell.value, CellValue::Text(_)) {
                    // Text runs on over the empty cells after it.
                    let next = cells[index + 1..]
                        .iter()
                        .find(|cell| cell.value != CellValue::Empty)
                        .map_or(count, |cell| cell.column as usize);
                    while column + across < next.min(count) && cover(row, column + across) == 0 {
                        across += 1;
                    }
                }
                let own = area(
                    row,
                    column,
                    down,
                    1.max(if merged > 0 { across } else { 1 }),
                );
                let seen = area(row, column, down, across);
                self.cell(table, cell, style, own, seen);
            }
        }
    }

    fn cell(&mut self, table: &Table, cell: &Cell, style: &CellStyle, own: Rect, seen: Rect) {
        let [left, top, right, bottom] = style.padding;
        let story = story(table, cell, style);
        let rich = matches!(cell.value, CellValue::Rich(_));
        let from_left = story
            .paragraphs
            .first()
            .is_none_or(|p| matches!(p.style.align, Align::Left | Align::Natural));
        let area = if from_left { seen } else { own };
        let wide = (area.width - left - right).max(1.0);
        let high = (area.height - top - bottom).max(0.0);
        // Numbers and dates never wrap.
        let wraps = style.wrap && matches!(cell.value, CellValue::Text(_)) || rich;
        let room = if wraps { wide } else { f32::MAX.sqrt() };
        let columns = Columns::default();
        let (lines, tall) = if wraps || !from_left {
            self.set(&story, (wide, high), &columns, 1.0)
        } else {
            self.set(&story, (room, high), &columns, 1.0)
        };
        let shift = match style.anchor {
            Anchor::Top => 0.0,
            Anchor::Middle => ((high - tall) / 2.0).max(0.0),
            Anchor::Bottom => (high - tall).max(0.0),
        };
        // Text that stays inside needs no clip, which most does.
        let widest = lines
            .iter()
            .flat_map(|set| &set.line.marks)
            .filter_map(|mark| match mark {
                crate::text::layout::Mark::Glyphs {
                    x, size, glyphs, ..
                } => Some(x + size * glyphs.iter().map(|glyph| glyph.advance).sum::<f32>()),
                _ => None,
            })
            .fold(0.0, f32::max);
        let clip = tall > area.height || widest > area.width - left;
        if clip {
            self.render.canvas.save();
            self.render.canvas.clip(&Path::rect(area));
        }
        self.lines(&story, lines, (area.x + left, area.y + top + shift), 1.0);
        if clip {
            self.render.canvas.restore();
        }
    }

    /// Lines between cells, equal neighbors drawn as one.
    fn grid_lines(
        &mut self,
        table: &Table,
        x: &dyn Fn(usize) -> f32,
        y: &dyn Fn(usize) -> f32,
        rows: Range<usize>,
        cover: &dyn Fn(usize, usize) -> u32,
    ) {
        let count = table.columns() as usize;
        let hides = |a: u32, b: u32| a > 0 && a == b;
        for line in rows.start..=rows.end {
            let inner = line > rows.start && line < rows.end;
            let stroke = |at: usize| {
                if inner && hides(cover(line - 1, at), cover(line, at)) {
                    return None;
                }
                table.row_line(line as u32, at as u32)
            };
            let mut from = 0;
            while from < count {
                let own = stroke(from);
                let mut to = from + 1;
                while to < count && same(own, stroke(to)) {
                    to += 1;
                }
                if let Some(own) = own {
                    self.rule((x(from), y(line)), (x(to), y(line)), own);
                }
                from = to;
            }
        }
        for line in 0..=count {
            let inner = line > 0 && line < count;
            let stroke = |at: usize| {
                if inner && hides(cover(at, line - 1), cover(at, line)) {
                    return None;
                }
                table.column_line(line as u32, at as u32)
            };
            let mut from = rows.start;
            while from < rows.end {
                let own = stroke(from);
                let mut to = from + 1;
                while to < rows.end && same(own, stroke(to)) {
                    to += 1;
                }
                if let Some(own) = own {
                    self.rule((x(line), y(from)), (x(line), y(to)), own);
                }
                from = to;
            }
        }
    }
}

fn same(a: Option<&Stroke>, b: Option<&Stroke>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => std::ptr::eq(a, b) || a == b,
        (None, None) => true,
        _ => false,
    }
}
