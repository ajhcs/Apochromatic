//! Tables: column widths, rows measured from their cells, borders, shading,
//! rows that split across pages, header rows that repeat, cells merged
//! across rows, and tables inside cells.

use std::sync::Arc;

use super::body::{MAX_COLUMNS, parse_row};
use super::columns::{Column, fit_columns};
use super::flow::{Engine, Forced, Placed, RowAt};
use super::frag::{Ctx, Frag, border_marks};
use super::marks::{Item, Mark};
use super::model::*;
use super::props::{Align, Border, TcPr, Turn, VMerge, Width};
use super::text::Shaped;
use super::xml::Reader;
use crate::types::{Affine, Rect};

/// Column widths are found from this many cells at the start of a table, so
/// that a table of any length starts to show at once.
const MEASURED_CELLS: usize = 2_000;

/// The most header rows a page repeats.
const MAX_HEADERS: usize = 40;

/// The room header rows must leave on a page for other rows.
const LEAST_BODY: f32 = 24.0;

pub(super) struct CellLay {
    pub column: usize,
    pub span: usize,
    pub x: f32,
    pub width: f32,
    pub frag: Frag,
    pub pr: TcPr,
    pub margins: [f32; 4],
    /// Rows the cell covers, counting its own.
    pub rows: usize,
    pub covered: bool,
    /// The length of the lines of turned text.
    pub length: f32,
}

impl CellLay {
    /// How much of the row's height the cell's content takes.
    fn content(&self) -> f32 {
        if self.pr.turn == Turn::None {
            self.frag.height + self.frag.tail
        } else {
            self.length
        }
    }
}

pub(super) struct RowLay {
    pub cells: Vec<CellLay>,
    pub height: f32,
    pub last: bool,
    pub exact: bool,
    pub cant_split: bool,
    /// Room at the top for the line between this row and the one above.
    pub rule: f32,
}

impl RowLay {
    /// How far down the row its text comes.
    fn text_end(&self) -> f32 {
        let cells = self.cells.iter().filter(|cell| !cell.covered);
        cells
            .map(|cell| self.rule + cell.margins[1] + cell.frag.height.max(cell.length))
            .fold(0.0, f32::max)
    }
}

/// The grid the file states, with what the cells of `rows` ask for where it
/// says nothing, brought to the table's width: for tables of fixed layout.
fn grid_widths(head: &TableHead, rows: &[Row], count: usize, available: f32) -> Vec<f32> {
    let mut widths = head.grid.clone();
    widths.resize(count.max(widths.len()), 0.0);
    for cell in rows.iter().flat_map(|row| &row.cells) {
        let stated = head.grid.get(cell.column).is_some_and(|width| *width > 0.0);
        if let (Width::Points(asked), 1, false) = (cell.pr.width, cell.span, stated)
            && let Some(width) = widths.get_mut(cell.column)
        {
            *width = width.max(asked.min(5000.0));
        }
    }
    let sum: f32 = widths.iter().sum();
    if sum <= 0.0 {
        let count = widths.len().max(1);
        return vec![(available / count as f32).max(5.0); count];
    }
    if let Some(target) = stated_width(head, available)
        && target - sum > 1.0
    {
        for width in &mut widths {
            *width *= target / sum;
        }
    }
    widths
}

fn stated_width(head: &TableHead, available: f32) -> Option<f32> {
    match head.pr.width {
        Width::Points(w) if w > 0.0 => Some(w.min(5000.0)),
        Width::Percent(p) if p > 0.0 => Some(p * available),
        _ => None,
    }
}

/// Which grid columns the rows use, counting those the grid leaves out.
fn column_count(head: &TableHead, rows: &[Row]) -> usize {
    rows.iter()
        .flat_map(|row| &row.cells)
        .map(|cell| cell.column + cell.span)
        .fold(head.grid.len().max(1), usize::max)
        .min(MAX_COLUMNS)
}

impl Engine<'_> {
    fn cell_margins(&self, head: &TableHead, pr: &TcPr) -> [f32; 4] {
        // Left, top, right, bottom.
        let own = |side: usize, fallback: f32| pr.margins[side].unwrap_or(fallback);
        [
            own(1, head.margins[1]),
            own(0, head.margins[0]),
            own(3, head.margins[3]),
            own(2, head.margins[2]),
        ]
    }

    /// The room a table of automatic layout may take in a column of text:
    /// before Word 2013 its cell margins stand outside the column.
    fn table_room(&self, head: &TableHead, available: f32) -> f32 {
        if self.sh.settings.compat_mode < 15 {
            available + head.margins[1] + head.margins[3]
        } else {
            available
        }
    }

    /// The widths of a table's columns, from what `rows` hold.
    pub(super) fn table_widths(
        &self,
        head: &TableHead,
        rows: &[Row],
        available: f32,
        ctx: &mut Ctx<'_>,
    ) -> Vec<f32> {
        let count = column_count(head, rows);
        let grid = grid_widths(head, rows, count, available);
        if head.pr.fixed {
            return grid;
        }
        let columns = self.measure_columns(head, rows, grid.len(), ctx);
        let wanted = stated_width(head, available);
        let room = self.table_room(head, available).max(10.0);
        // Word saves the widths it settled on. Where they hold the content
        // they are better than what other fonts than its own would give. A
        // grid of even columns with nothing asked is what other programs
        // write without working it out.
        let sum: f32 = grid.iter().sum();
        let even = grid.windows(2).all(|pair| (pair[0] - pair[1]).abs() < 0.2);
        let holds = grid.iter().zip(&columns).all(|(width, column)| {
            *width >= column.least - 0.5 && column.points.is_none_or(|p| (p - width).abs() < 1.0)
        });
        let settled = columns.iter().all(|c| c.points.is_some()) || !even;
        let right_size = wanted.is_none_or(|w| (w - sum).abs() < 1.0) && sum <= room + 1.0;
        if holds && settled && right_size && sum > 0.0 {
            return grid;
        }
        fit_columns(&columns, wanted, room)
    }

    fn measure_columns(
        &self,
        head: &TableHead,
        rows: &[Row],
        count: usize,
        ctx: &mut Ctx<'_>,
    ) -> Vec<Column> {
        let mut columns = vec![Column::default(); count];
        let mut spans: Vec<(usize, usize, Column)> = Vec::new();
        for cell in rows.iter().flat_map(|row| &row.cells) {
            if cell.column >= count {
                continue;
            }
            let margins = self.cell_margins(head, &cell.pr);
            let sides = margins[0] + margins[2];
            let mut asks = Column::default();
            match cell.pr.width {
                Width::Points(w) if w > 0.0 => asks.points = Some(w),
                Width::Percent(p) if p > 0.0 => asks.share = Some(p),
                _ => {}
            }
            let stated = asks.points.map(|w| w - sides);
            let (least, most) = if cell.pr.turn == Turn::None {
                self.extents(&cell.blocks, stated, ctx)
            } else {
                (12.0, 12.0)
            };
            asks.least = least + sides;
            asks.most = most + sides;
            if cell.pr.no_wrap {
                asks.least = asks.least.max(asks.points.unwrap_or(asks.most));
            }
            let last = (cell.column + cell.span).min(count);
            if last - cell.column > 1 {
                spans.push((cell.column, last, asks));
            } else {
                columns[cell.column].take(&asks);
            }
        }
        spans.sort_by_key(|(first, last, _)| last - first);
        for (first, last, asks) in spans {
            super::columns::widen(&mut columns[first..last], &asks);
        }
        columns
    }

    /// The narrowest and the widest that `blocks` can be. Where the width is
    /// `stated`, text that surely fits it is not measured.
    pub(super) fn extents(
        &self,
        blocks: &[Block],
        stated: Option<f32>,
        ctx: &mut Ctx<'_>,
    ) -> (f32, f32) {
        let (mut least, mut most) = (0.0f32, 0.0f32);
        for block in blocks {
            let (a, b) = match block {
                Block::Para(para) => {
                    if stated.is_some_and(|width| longest_word(para) <= width) {
                        continue;
                    }
                    let geom = ctx.geom(4000.0);
                    Shaped::new(ctx.shared, para, 0, None, &ctx.dynamic(&[]), &geom).extents()
                }
                Block::Table(table) => {
                    let count = column_count(&table.head, &table.rows);
                    let rows = first_rows(&table.rows);
                    let columns = self.measure_columns(&table.head, rows, count, ctx);
                    let most = stated_width(&table.head, 0.0)
                        .unwrap_or_else(|| columns.iter().map(|c| c.wants(0.0)).sum());
                    (columns.iter().map(|c| c.least).sum(), most)
                }
            };
            least = least.max(a);
            most = most.max(b);
        }
        (least, most.max(least))
    }

    /// Lays out the cells of rows that belong together (cells merged
    /// down join them) and finds the heights. `above` is the heaviest line
    /// the row before draws below itself.
    pub(super) fn layout_group(
        &self,
        rows: &[Row],
        head: &TableHead,
        widths: &[f32],
        above: f32,
        ctx: &mut Ctx<'_>,
    ) -> Vec<RowLay> {
        let mut out: Vec<RowLay> = Vec::with_capacity(rows.len());
        let mut above = above;
        for (at, row) in rows.iter().enumerate() {
            let made = self.layout_row(row, at == 0, head, widths, above, ctx);
            above = line_below(&made, head);
            out.push(made);
        }
        // Cells merged down: they cover the rows below that continue them.
        for i in 0..out.len() {
            for c in 0..out[i].cells.len() {
                if out[i].cells[c].pr.vmerge != Some(VMerge::Restart) {
                    continue;
                }
                let column = out[i].cells[c].column;
                let continues = |row: &&RowLay| {
                    row.cells
                        .iter()
                        .any(|cell| cell.column == column && cell.covered)
                };
                let covers = 1 + out[i + 1..].iter().take_while(continues).count();
                let rule = out[i].rule;
                let cell = &mut out[i].cells[c];
                cell.rows = covers;
                let need = cell.content() + cell.margins[1] + cell.margins[3] + rule;
                let have: f32 = out[i..i + covers].iter().map(|r| r.height).sum();
                let last = &mut out[i + covers - 1];
                if need > have && !last.exact {
                    last.height += need - have;
                }
            }
        }
        out
    }

    /// `first` in its group, a row has no cells that go on from above: those
    /// parted from the rest by the end of a page keep an empty box.
    fn layout_row(
        &self,
        row: &Row,
        first: bool,
        head: &TableHead,
        widths: &[f32],
        above: f32,
        ctx: &mut Ctx<'_>,
    ) -> RowLay {
        let weight =
            |border: Option<Border>| border.filter(Border::visible).map_or(0.0, |b| b.width);
        let mut cells = Vec::with_capacity(row.cells.len());
        let mut height = 0.0f32;
        // The line between two rows takes room at the top of the lower one,
        // as much as the heaviest of the lines that meet there.
        let mut rule = above;
        let mut foot = 0.0f32;
        for cell in &row.cells {
            let covered = cell.pr.vmerge == Some(VMerge::Continue) && !first;
            if !covered {
                let slot = if row.index == 0 { 0 } else { 4 };
                rule = rule.max(weight(cell.pr.borders[0].or(head.borders[slot])));
            }
            if row.last {
                foot = foot.max(weight(cell.pr.borders[2].or(head.borders[2])));
            }
            let start = cell.column.min(widths.len());
            let last = (cell.column + cell.span).min(widths.len());
            let width: f32 = widths[start..last].iter().sum();
            let margins = self.cell_margins(head, &cell.pr);
            let (frag, length) = if covered {
                (Frag::default(), 0.0)
            } else if cell.pr.turn == Turn::None {
                let inner = (width - margins[0] - margins[2]).max(1.0);
                (self.frag(&cell.blocks, inner, ctx), 0.0)
            } else {
                let stated = row.pr.height - margins[1] - margins[3];
                let length = if stated > 1.0 {
                    stated
                } else {
                    // A little more, so that adding up does not break the
                    // line that is measured here.
                    (self.extents(&cell.blocks, None, ctx).1 + 0.1).min(400.0)
                };
                (self.frag(&cell.blocks, length, ctx), length)
            };
            let mut pr = cell.pr.clone();
            if !covered && pr.vmerge.is_some() {
                pr.vmerge = Some(VMerge::Restart);
            }
            let made = CellLay {
                column: cell.column,
                span: cell.span,
                x: widths[..start].iter().sum(),
                width,
                frag,
                pr,
                margins,
                rows: 1,
                covered,
                length,
            };
            if !covered && made.pr.vmerge != Some(VMerge::Restart) {
                height = height.max(made.content() + margins[1] + margins[3]);
            }
            cells.push(made);
        }
        height += rule + foot;
        // A least height takes in the margins of the cells but not the line
        // above; an exact one leaves out the margin below (f-office's
        // quirks.rs, `ExactRowMargin`).
        let mut stated = row.pr.height;
        if stated > 0.0 && row.pr.exact {
            stated += cells.iter().map(|c| c.margins[3]).fold(0.0, f32::max);
            height = stated;
        } else if stated > 0.0 {
            stated += rule;
        }
        RowLay {
            cells,
            height: height.max(stated),
            last: row.last,
            exact: row.pr.exact,
            cant_split: row.pr.cant_split,
            rule,
        }
    }

    fn cell_side(
        &self,
        head: &TableHead,
        cell: &CellLay,
        last_row: bool,
        columns: usize,
        side: usize,
        first_row: bool,
    ) -> Option<Border> {
        let edge = match side {
            0 => first_row,
            1 => cell.column == 0,
            2 => last_row,
            _ => cell.column + cell.span >= columns,
        };
        let table = if edge {
            head.borders[side]
        } else {
            head.borders[if side.is_multiple_of(2) { 4 } else { 5 }]
        };
        cell.pr.borders[side].or(table)
    }

    /// The marks of one or more rows laid out together, the top left of
    /// the first at (`x`, `y`). For a row cut across pages, `window` is the
    /// part of its height shown.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_rows(
        &self,
        group: &[RowLay],
        head: &TableHead,
        widths: &[f32],
        (x, y): (f32, f32),
        window: Option<(f32, f32)>,
        first_row: bool,
        out: &mut Vec<Item>,
    ) {
        let total: f32 = widths.iter().sum();
        let mut shading = Vec::new();
        let mut content = Vec::new();
        let mut rules = Vec::new();
        let mut top = y;
        for (n, row) in group.iter().enumerate() {
            let (w0, w1) = window.unwrap_or((0.0, row.height));
            let chunk = (w1 - w0).max(0.0);
            for cell in &row.cells {
                if cell.covered {
                    continue;
                }
                let end = (n + cell.rows).min(group.len());
                let full: f32 = group[n..end].iter().map(|r| r.height).sum();
                // In a table that runs from the right the first column is
                // the rightmost.
                let cell_x = if head.pr.bidi {
                    x + total - cell.x - cell.width
                } else {
                    x + cell.x
                };
                let rect = Rect {
                    x: cell_x,
                    y: top,
                    width: cell.width,
                    height: if window.is_some() { chunk } else { full },
                };
                if let Some(color) = cell.pr.shade {
                    shading.push(Item {
                        top: rect.y,
                        bottom: rect.y + rect.height,
                        mark: Mark::Rect { rect, color },
                    });
                }
                paint_cell(cell, row.rule, full, rect, window, &mut content);
                let is_first = first_row && n == 0 && window.is_none_or(|w| w.0 <= 0.01);
                let is_last =
                    group[end - 1].last && window.is_none_or(|w| w.1 >= row.height - 0.01);
                for side in [0, 2, 1, 3] {
                    let border = self.cell_side(head, cell, is_last, widths.len(), side, is_first);
                    if let Some(border) = border {
                        cell_rule(&border, side, rect, is_last, head.pr.bidi, &mut rules);
                    }
                }
            }
            top += chunk;
        }
        out.extend(shading);
        out.extend(content);
        out.extend(rules);
    }

    fn table_x(&self, head: &TableHead, widths: &[f32], column: (f32, f32)) -> f32 {
        let total: f32 = widths.iter().sum();
        let width = column.1 - column.0;
        let indent = head.pr.indent.unwrap_or(0.0);
        // Before Word 2013 the table's edge sits a cell margin outside the
        // text.
        let shift = if self.sh.settings.compat_mode < 15 {
            head.margins[1]
        } else {
            0.0
        };
        match (head.pr.align, head.pr.bidi) {
            (Some(Align::Center), _) => column.0 + (width - total) / 2.0,
            // A table that runs from the right starts at the right.
            (Some(Align::Right), true) => column.0,
            (_, true) => column.1 - total - indent + shift,
            (Some(Align::Right), false) => column.1 - total,
            _ => column.0 + indent - shift,
        }
    }

    /// A table inside a box that has no pages.
    pub(super) fn frag_table(
        &self,
        table: &Table,
        width: f32,
        ctx: &mut Ctx<'_>,
        out: &mut Frag,
        y: &mut f32,
    ) -> (f32, f32) {
        let head = &table.head;
        let rows = &table.rows;
        let widths = self.table_widths(head, first_rows(rows), width, ctx);
        let x = self.table_x(head, &widths, (0.0, width));
        let mut above = 0.0;
        let mut at = 0;
        while at < rows.len() {
            let continues = |row: &&Row| {
                row.cells
                    .iter()
                    .any(|c| c.pr.vmerge == Some(VMerge::Continue))
            };
            let end = at + 1 + rows[at + 1..].iter().take_while(continues).count();
            let group = self.layout_group(&rows[at..end], head, &widths, above, ctx);
            above = group.last().map_or(0.0, |row| line_below(row, head));
            if ctx.emit {
                self.paint_rows(
                    &group,
                    head,
                    &widths,
                    (x, *y),
                    None,
                    at == 0,
                    &mut out.items,
                );
            }
            for row in &group {
                // The table may be cut inside a row too, between its lines.
                if group.len() == 1 && !row.cant_split && !row.exact {
                    out.cuts
                        .extend(row_cuts(row).into_iter().map(|cut| *y + cut));
                }
                *y += row.height;
            }
            out.cuts.push(*y);
            for cell in group.iter().flat_map(|row| &row.cells) {
                out.notes.extend(cell.frag.notes.iter().copied());
            }
            at = end;
        }
        (x, widths.iter().sum())
    }

    /// The widths of the columns of the table whose first row is at
    /// `rows_start`: found once, as every page of the table needs them.
    fn body_table_widths(
        &self,
        head: &TableHead,
        rows_start: usize,
        available: f32,
    ) -> Arc<Vec<f32>> {
        let key = (rows_start, self.in_notes(), available.to_bits());
        if let Some(found) = self.sh.widths_cached(key) {
            return found;
        }
        let mut rows = Vec::new();
        let mut cells = 0;
        let mut reader = Reader::from(self.text(), rows_start);
        while cells < MEASURED_CELLS
            && !(head.pr.fixed && rows.len() > 8)
            && let Some(row) = parse_row(&mut reader, &self.env, head, rows.len() as u32, 0)
        {
            cells += row.cells.len().max(1);
            rows.push(row);
        }
        let widths = self.table_widths(head, &rows, available, &mut self.ctx(false));
        let widths = Arc::new(widths);
        self.sh.widths_store(key, widths.clone());
        widths
    }

    /// Places a table, row by row, from where `row_at` says.
    pub(super) fn place_table(
        &mut self,
        head: TableHead,
        at: usize,
        row_at: Option<RowAt>,
    ) -> Placed {
        let table_at = row_at.as_ref().map_or(at, |r| r.table);
        let column = self.pg.cols[self.pg.col];
        let rows_start = self.reader.position();
        let widths = self.body_table_widths(&head, rows_start, column.1 - column.0);
        let x = self.table_x(&head, &widths, column);
        let mut ctx = self.ctx(self.emit);
        ctx.counters = self.st.counters.clone();
        let headers = self.header_rows(&head, rows_start, &widths);
        let (mut index, mut band, mut cut) = match &row_at {
            Some(r) => {
                self.reader = Reader::from(self.text(), r.offset);
                (r.index, r.band, r.cut)
            }
            None => (0, 0, 0.0),
        };
        let mut any = false;
        let mut above = 0.0;
        let mut y = self.pg.y;
        self.close_box();
        if row_at.is_none()
            && !self.pg.at_top
            && let Some(prev) = &self.pg.prev
        {
            y += prev.space();
        }
        // A table that continues starts with its header rows.
        if row_at.is_some() && index >= headers.len() as u32 && !headers.is_empty() {
            if self.emit {
                let items = &mut Vec::new();
                self.paint_rows(&headers, &head, &widths, (x, y), None, true, items);
                self.pg.items.append(items);
            }
            y += headers.iter().map(|r| r.height).sum::<f32>();
        }
        loop {
            let row_start = self.reader.position();
            let Some(mut row) = parse_row(&mut self.reader, &self.env, &head, index, band) else {
                break;
            };
            row.last = !self.more_rows();
            let mut rows = vec![row];
            let starts = self.merged_rows(&head, &mut rows, index, band);
            let mut group = self.layout_group(&rows, &head, &widths, above, &mut ctx);
            let mut height: f32 = group.iter().map(|r| r.height).sum();
            let limit = self.limit() - self.group_notes_height(&group);
            let avail = limit - y;
            // The header rows alone are no reason to leave a page.
            let begins = !any || index <= headers.len() as u32;
            let top_of_page = self.pg.at_top && begins;
            if top_of_page && group.len() > 1 && height > avail + 0.01 {
                // Rows that cells merged down join are parted if no page has
                // room for them all.
                let room = (above, avail);
                if let Some(part) = self.part_of_group(&rows, &head, &widths, room, &mut ctx) {
                    self.reader = Reader::from(self.text(), starts[part.len() - 1]);
                    rows.truncate(part.len());
                    height = part.iter().map(|r| r.height).sum();
                    group = part;
                }
            }
            let fits = height - cut <= avail + 0.01;
            // A row whose text all fits is only too high: it is not split.
            let splittable = group.len() == 1
                && (!group[0].cant_split || top_of_page)
                && !group[0].exact
                && (cut > 0.0 || group[0].text_end() > avail);
            let cut_at = if fits || !splittable {
                None
            } else {
                row_cut(&group[0], cut, avail + cut).filter(|at| *at > cut + 1.0)
            };
            // At the top of a page nothing more can be done for rows that do
            // not fit: they are shown as far as they go. One whose text fits
            // ends with the page, as in Word.
            let goes_on = fits || (top_of_page && cut_at.is_none());
            if goes_on && !fits && group.len() == 1 && cut == 0.0 && avail > 0.0 {
                height = avail;
                group[0].height = avail;
            }
            if self.emit && (goes_on || cut_at.is_some()) {
                let window = match cut_at {
                    Some(end) => Some((cut, end)),
                    None => (cut > 0.0).then_some((cut, height)),
                };
                let items = &mut Vec::new();
                self.paint_rows(&group, &head, &widths, (x, y), window, index == 0, items);
                self.pg.items.append(items);
            }
            if !goes_on {
                if let Some(end) = cut_at {
                    y += end - cut;
                    self.pg.at_top = false;
                }
                self.pg.y = y;
                self.pg.low = self.pg.low.max(y);
                self.pg.prev = None;
                return Placed::Break {
                    resume: 0,
                    row: Some(RowAt {
                        table: table_at,
                        offset: row_start,
                        index,
                        band,
                        cut: cut_at.unwrap_or(cut),
                    }),
                    any: any || cut_at.is_some(),
                    forced: Forced::No,
                };
            }
            y += height - cut;
            any = true;
            cut = 0.0;
            self.st.counters = ctx.counters.clone();
            for cell in group.iter().flat_map(|row| &row.cells) {
                for note in &cell.frag.notes {
                    self.add_note(*note);
                }
            }
            ctx.note_base = self.st.notes;
            above = group.last().map_or(0.0, |row| line_below(row, &head));
            band += rows.iter().filter(|row| !row.heads).count() as u32;
            index += rows.len() as u32;
        }
        self.pg.y = y;
        self.pg.low = self.pg.low.max(y);
        self.pg.at_top = false;
        self.pg.prev = None;
        Placed::Done
    }

    /// The rows at the start of a table that every page of it repeats: none
    /// if they would leave a page no room for others, or if there are no
    /// others.
    fn header_rows(&self, head: &TableHead, rows_start: usize, widths: &[f32]) -> Vec<RowLay> {
        let mut reader = Reader::from(self.text(), rows_start);
        let mut rows = Vec::new();
        let mut others = false;
        while rows.len() < MAX_HEADERS {
            let at = rows.len() as u32;
            match parse_row(&mut reader, &self.env, head, at, 0) {
                Some(row) if row.pr.header => rows.push(row),
                next => {
                    others = next.is_some();
                    break;
                }
            }
        }
        if !others {
            return Vec::new();
        }
        let mut ctx = self.ctx(self.emit);
        ctx.counters = self.st.counters.clone();
        let rows = self.layout_group(&rows, head, widths, 0.0, &mut ctx);
        let height: f32 = rows.iter().map(|row| row.height).sum();
        let room = self.pg.bottom - self.pg.body_top;
        if height < room - LEAST_BODY {
            rows
        } else {
            Vec::new()
        }
    }

    /// Reads on for as long as rows continue cells merged down, so that they
    /// are laid out together. Says where each of them starts in the text.
    fn merged_rows(
        &mut self,
        head: &TableHead,
        group: &mut Vec<Row>,
        index: u32,
        band: u32,
    ) -> Vec<usize> {
        let mut starts = Vec::new();
        while group.len() <= 48
            && group
                .last()
                .is_some_and(|r| !r.last && r.cells.iter().any(|c| c.pr.vmerge.is_some()))
        {
            let probe_at = self.reader.position();
            let done = group.len() as u32;
            let banded = group.iter().filter(|row| !row.heads).count() as u32;
            let next = parse_row(
                &mut self.reader,
                &self.env,
                head,
                index + done,
                band + banded,
            );
            let Some(mut next) = next else { return starts };
            let continues = next
                .cells
                .iter()
                .any(|c| c.pr.vmerge == Some(VMerge::Continue));
            if !continues {
                self.reader = Reader::from(self.text(), probe_at);
                return starts;
            }
            next.last = !self.more_rows();
            group.push(next);
            starts.push(probe_at);
        }
        starts
    }

    /// The most of a group that is higher than a page that `room` holds: how
    /// many of its rows, and those laid out by themselves.
    fn part_of_group(
        &self,
        rows: &[Row],
        head: &TableHead,
        widths: &[f32],
        (above, room): (f32, f32),
        ctx: &mut Ctx<'_>,
    ) -> Option<Vec<RowLay>> {
        (1..rows.len()).rev().find_map(|count| {
            ctx.counters = self.st.counters.clone();
            let part = self.layout_group(&rows[..count], head, widths, above, ctx);
            let height: f32 = part.iter().map(|row| row.height).sum();
            (height <= room).then_some(part)
        })
    }

    /// Whether another row follows in the table being read.
    fn more_rows(&self) -> bool {
        super::body::next_is_row(&mut Reader::from(self.text(), self.reader.position()))
    }

    fn group_notes_height(&self, group: &[RowLay]) -> f32 {
        let cells = group.iter().flat_map(|row| &row.cells);
        self.notes_height_of(cells.flat_map(|cell| &cell.frag.notes))
    }
}

/// The heaviest line a row draws below itself, for the row under it.
fn line_below(row: &RowLay, head: &TableHead) -> f32 {
    if row.last {
        return 0.0;
    }
    row.cells
        .iter()
        .filter_map(|cell| cell.pr.borders[2].or(head.borders[4]))
        .filter(Border::visible)
        .map(|border| border.width)
        .fold(0.0, f32::max)
}

/// The line on one side of a cell. Lines across stand at the top of the row
/// below them, and the table's last one inside its own row.
fn cell_rule(
    border: &Border,
    side: usize,
    rect: Rect,
    last_row: bool,
    mirrored: bool,
    out: &mut Vec<Item>,
) {
    let half = border.width / 2.0;
    let (left, right) = (rect.x, rect.x + rect.width);
    let (upper, lower) = (rect.y, rect.y + rect.height);
    let side = if mirrored && side % 2 == 1 {
        4 - side
    } else {
        side
    };
    let (from, to) = match side {
        0 => ((left, upper + half), (right, upper + half)),
        2 => {
            let y = if last_row { lower - half } else { lower + half };
            ((left, y), (right, y))
        }
        1 => ((left, upper), (left, lower)),
        _ => ((right, upper), (right, lower)),
    };
    border_marks(border, from, to, upper, lower, out);
}

/// The text of a cell whose rows are `full` high together, in `rect`.
fn paint_cell(
    cell: &CellLay,
    rule: f32,
    full: f32,
    rect: Rect,
    window: Option<(f32, f32)>,
    out: &mut Vec<Item>,
) {
    let [left, above, right, below] = cell.margins;
    let shift = |room: f32| match cell.pr.valign {
        Some(1) if window.is_none() => ((room - cell.frag.height) / 2.0).max(0.0),
        Some(2) if window.is_none() => (room - cell.frag.height).max(0.0),
        _ => 0.0,
    };
    if cell.pr.turn != Turn::None {
        if window.is_some_and(|w| w.0 > 0.01) || cell.frag.items.is_empty() {
            return;
        }
        // Turned text is aligned across the cell, not down it.
        let across = shift(cell.width - left - right);
        let (angle, at) = if cell.pr.turn == Turn::Right {
            let start = (rect.x + rect.width - right - across, rect.y + rule + above);
            (90.0, start)
        } else {
            (-90.0, (rect.x + left + across, rect.y + full - below))
        };
        out.push(Item {
            top: rect.y,
            bottom: rect.y + rect.height,
            mark: Mark::Placed {
                items: cell.frag.items.clone(),
                to: Affine::rotate(angle).then(Affine::translate(at.0, at.1)),
                cut: None,
            },
        });
        return;
    }
    let offset = rule + above + shift(full - above - below - rule);
    let start = window.map_or(0.0, |w| w.0);
    for item in &cell.frag.items {
        let mut moved = item.clone();
        moved.shift(rect.x + left, rect.y - start + offset);
        if window.is_none() || clip_to(&mut moved, rect.y, rect.y + rect.height) {
            out.push(moved);
        }
    }
}

/// The rows a nested table's columns are measured from.
fn first_rows(rows: &[Row]) -> &[Row] {
    let mut cells = 0;
    let within = |row: &&Row| {
        cells += row.cells.len().max(1);
        cells <= MEASURED_CELLS
    };
    let count = rows.iter().take_while(within).count();
    &rows[..count.max(1).min(rows.len())]
}

/// More than the widest word of a paragraph can take: every letter as wide
/// as its size.
fn longest_word(para: &Para) -> f32 {
    if !para.objects.is_empty() {
        return f32::MAX;
    }
    let size = para
        .styles
        .iter()
        .map(|s| s.size.max(s.size_cs) * s.scale.max(1.0) + s.spacing.max(0.0))
        .fold(0.0f32, f32::max);
    let letters = para
        .text
        .split([' ', TAB, BREAK])
        .map(|word| word.chars().count())
        .max()
        .unwrap_or(0);
    let props = &para.props;
    letters as f32 * size + props.ind_start.max(0.0) + props.ind_end.max(0.0)
}

/// Cuts a mark to the part between `top` and `bottom`; `false` when nothing
/// of it is there. Lines of text go where their top is; rules and fills are
/// cut.
fn clip_to(item: &mut Item, top: f32, bottom: f32) -> bool {
    match &mut item.mark {
        Mark::Rect { rect, .. } => {
            let upper = rect.y.max(top);
            let lower = (rect.y + rect.height).min(bottom);
            rect.y = upper;
            rect.height = lower - upper;
            rect.height > 0.01
        }
        Mark::Line { from, to, .. } if from.1 != to.1 => {
            from.1 = from.1.clamp(top, bottom);
            to.1 = to.1.clamp(top, bottom);
            (from.1 - to.1).abs() > 0.01
        }
        _ => item.top >= top - 0.01 && item.top < bottom - 0.01,
    }
}

/// How far down a row a page may end so that no line of any cell is cut.
fn row_cuts(row: &RowLay) -> Vec<f32> {
    let mut found: Vec<f32> = Vec::new();
    for cell in row.cells.iter().filter(|cell| !cell.covered) {
        for cut in &cell.frag.cuts {
            let at = row.rule + cell.margins[1] + cut;
            let whole = row_cut(row, 0.0, at).is_some_and(|c| (c - at).abs() < 0.01);
            if at < row.height && whole {
                found.push(at);
            }
        }
        if found.len() > 10_000 {
            break;
        }
    }
    found.sort_by(f32::total_cmp);
    found.dedup();
    found
}

/// Where in a row's height the page can end, at most `limit` from the
/// row's top and after `from`: between lines of every cell.
fn row_cut(row: &RowLay, from: f32, limit: f32) -> Option<f32> {
    let mut cut = limit;
    for _ in 0..16 {
        let mut lowest = cut;
        for cell in row.cells.iter().filter(|cell| !cell.covered) {
            let start = row.rule + cell.margins[1];
            if cut >= start + cell.frag.height.max(cell.length) {
                continue;
            }
            // Lines of one cell are in order, so the last that fits is found
            // by halves; long cells are cut on many pages. Turned text has no
            // place to cut.
            let cuts: &[f32] = if cell.pr.turn == Turn::None {
                &cell.frag.cuts
            } else {
                &[]
            };
            let count = cuts.partition_point(|c| c + start <= cut + 0.001);
            let best = count.checked_sub(1).map_or(0.0, |n| cuts[n] + start);
            lowest = lowest.min(best);
        }
        if lowest >= cut - 0.001 {
            return (cut > from + 0.5).then_some(cut);
        }
        cut = lowest;
    }
    None
}
