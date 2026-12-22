//! Tables: column widths, rows measured from their cells, borders, shading,
//! rows that split across pages, header rows that repeat, cells merged
//! across rows, and tables inside cells.

use super::body::parse_row;
use super::flow::{Engine, Placed, RowAt};
use super::frag::{Ctx, Frag, border_marks};
use super::marks::{Item, Mark, shift_all};
use super::model::*;
use super::props::{Align, Border, TcPr, VMerge, Width};
use super::xml::Reader;
use crate::types::{Color, Rect};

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
}

pub(super) struct RowLay {
    pub cells: Vec<CellLay>,
    pub height: f32,
    pub last: bool,
    pub exact: bool,
    pub cant_split: bool,
}

/// The widths of the grid's columns in `available` points.
pub fn column_widths(head: &TableHead, available: f32) -> Vec<f32> {
    let mut widths = head.grid.clone();
    if widths.is_empty() || widths.iter().sum::<f32>() <= 0.0 {
        widths = vec![available.max(10.0)];
    }
    let sum: f32 = widths.iter().sum();
    let target = match head.pr.width {
        Width::Points(w) if w > 0.0 => Some(w),
        Width::Percent(p) if p > 0.0 => Some(p * available),
        _ => None,
    };
    let wanted = match target {
        Some(target) if !head.pr.fixed => target,
        Some(target) if (target - sum).abs() > 1.0 && sum < target => target,
        _ => sum,
    };
    if (wanted - sum).abs() > 0.5 && sum > 0.0 {
        let scale = wanted / sum;
        for width in &mut widths {
            *width *= scale;
        }
    }
    let total: f32 = widths.iter().sum();
    if !head.pr.fixed && total > available + 0.5 && available > 0.0 {
        let scale = available / total;
        for width in &mut widths {
            *width *= scale;
        }
    }
    widths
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

    /// Lays out the cells of rows that belong together (cells merged
    /// down join them) and finds the heights.
    pub(super) fn layout_group(
        &self,
        rows: &[Row],
        head: &TableHead,
        widths: &[f32],
        ctx: &mut Ctx<'_>,
    ) -> Vec<RowLay> {
        let mut out: Vec<RowLay> = Vec::with_capacity(rows.len());
        for row in rows {
            let mut cells = Vec::new();
            let mut height = 0.0f32;
            // The rules between rows take room too: the heaviest above the row.
            let mut rule = 0.0f32;
            for cell in &row.cells {
                let above = cell.pr.borders[0].or(head.borders[if row.index == 0 { 0 } else { 4 }]);
                let below = row
                    .last
                    .then(|| cell.pr.borders[2].or(head.borders[2]))
                    .flatten();
                for border in [above, below].into_iter().flatten().filter(|b| b.visible()) {
                    rule = rule.max(border.width);
                }
                let first = cell.column.min(widths.len());
                let last = (cell.column + cell.span).min(widths.len());
                let x: f32 = widths[..first].iter().sum();
                let width: f32 = widths[first..last].iter().sum();
                let margins = self.cell_margins(head, &cell.pr);
                let covered = cell.pr.vmerge == Some(VMerge::Continue);
                let inner = (width - margins[0] - margins[2]).max(1.0);
                let frag = if covered {
                    Frag::default()
                } else {
                    self.frag(&cell.blocks, inner, ctx)
                };
                let need = frag.height + margins[1] + margins[3];
                if !covered && cell.pr.vmerge != Some(VMerge::Restart) {
                    height = height.max(need);
                }
                cells.push(CellLay {
                    column: cell.column,
                    span: cell.span,
                    x,
                    width,
                    frag,
                    pr: cell.pr.clone(),
                    margins,
                    rows: 1,
                    covered,
                });
            }
            let mut height = height + rule;
            if row.pr.height > 0.0 {
                height = if row.pr.exact {
                    row.pr.height
                } else {
                    height.max(row.pr.height)
                };
            }
            out.push(RowLay {
                cells,
                height: height.max(0.0),
                last: row.last,
                exact: row.pr.exact,
                cant_split: row.pr.cant_split,
            });
        }
        // Cells merged down: they cover the rows below that continue them.
        for i in 0..out.len() {
            for c in 0..out[i].cells.len() {
                if out[i].cells[c].pr.vmerge != Some(VMerge::Restart) {
                    continue;
                }
                let column = out[i].cells[c].column;
                let mut rows_covered = 1;
                for later in &out[i + 1..] {
                    let continues = later
                        .cells
                        .iter()
                        .any(|cell| cell.column == column && cell.covered);
                    if !continues {
                        break;
                    }
                    rows_covered += 1;
                }
                out[i].cells[c].rows = rows_covered;
                let need = out[i].cells[c].frag.height
                    + out[i].cells[c].margins[1]
                    + out[i].cells[c].margins[3];
                let have: f32 = out[i..i + rows_covered].iter().map(|r| r.height).sum();
                if need > have {
                    out[i + rows_covered - 1].height += need - have;
                }
            }
        }
        out
    }

    fn cell_side(
        &self,
        head: &TableHead,
        cell: &CellLay,
        row: &RowLay,
        columns: usize,
        side: usize,
        first_row: bool,
    ) -> Option<Border> {
        let edge = match side {
            0 => first_row,
            1 => cell.column == 0,
            2 => row.last,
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
        columns: usize,
        x: f32,
        y: f32,
        window: Option<(f32, f32)>,
        first_row: bool,
        out: &mut Vec<Item>,
    ) {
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
                let height: f32 = group[n..n + cell.rows.min(group.len() - n)]
                    .iter()
                    .map(|r| r.height)
                    .sum::<f32>()
                    - w0
                    - (if window.is_some() {
                        row.height - w1
                    } else {
                        0.0
                    });
                let height = if window.is_some() { chunk } else { height };
                let rect = Rect {
                    x: x + cell.x,
                    y: top,
                    width: cell.width,
                    height,
                };
                let fill = cell.pr.shade.or(head.pr.shade);
                if let Some(color) = fill {
                    shading.push(Item {
                        top: rect.y,
                        bottom: rect.y + rect.height,
                        mark: Mark::Rect { rect, color },
                    });
                }
                // The cell's text.
                let inner_h = (row.height - cell.margins[1] - cell.margins[3]).max(0.0);
                let full = if cell.rows > 1 {
                    group[n..n + cell.rows.min(group.len() - n)]
                        .iter()
                        .map(|r| r.height)
                        .sum::<f32>()
                        - cell.margins[1]
                        - cell.margins[3]
                } else {
                    inner_h
                };
                let shift = match cell.pr.valign {
                    Some(1) => ((full - cell.frag.height) / 2.0).max(0.0),
                    Some(2) => (full - cell.frag.height).max(0.0),
                    _ => 0.0,
                };
                let offset = cell.margins[1] + shift;
                for item in &cell.frag.items {
                    let item_y = offset + item.top;
                    if window.is_some() && (item_y < w0 - 0.01 || item_y >= w1 - 0.01) {
                        continue;
                    }
                    let mut moved = item.clone();
                    moved.shift(x + cell.x + cell.margins[0], top - w0 + offset);
                    content.push(moved);
                }
                let sides = [
                    (0, (rect.x, rect.y), (rect.x + rect.width, rect.y)),
                    (
                        2,
                        (rect.x, rect.y + rect.height),
                        (rect.x + rect.width, rect.y + rect.height),
                    ),
                    (1, (rect.x, rect.y), (rect.x, rect.y + rect.height)),
                    (
                        3,
                        (rect.x + rect.width, rect.y),
                        (rect.x + rect.width, rect.y + rect.height),
                    ),
                ];
                let is_first = first_row && n == 0 && window.is_none_or(|w| w.0 <= 0.01);
                for (side, from, to) in sides {
                    if let Some(border) = self.cell_side(head, cell, row, columns, side, is_first) {
                        border_marks(&border, from, to, rect.y, rect.y + rect.height, &mut rules);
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
        match head.pr.align {
            Some(Align::Center) => column.0 + (width - total) / 2.0 + indent,
            Some(Align::Right) => column.1 - total + indent,
            _ => {
                // Before Word 2013 the table's edge sits a cell margin
                // outside the text.
                let shift = if self.sh.settings.compat_mode < 15 {
                    head.margins[1]
                } else {
                    0.0
                };
                column.0 + indent - shift
            }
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
    ) {
        let head = &table.head;
        let widths = column_widths(head, width);
        let x = self.table_x(head, &widths, (0.0, width));
        let rows: Vec<Row> = table.rows.clone();
        let columns = widths.len();
        let mut at = 0;
        let mut first = true;
        while at < rows.len() {
            let mut end = at + 1;
            while end < rows.len()
                && rows[end - 1].cells.iter().any(|c| c.pr.vmerge.is_some())
                && rows[end]
                    .cells
                    .iter()
                    .any(|c| c.pr.vmerge == Some(VMerge::Continue))
            {
                end += 1;
            }
            let group = self.layout_group(&rows[at..end], head, &widths, ctx);
            let height: f32 = group.iter().map(|r| r.height).sum();
            if ctx.emit {
                self.paint_rows(&group, head, columns, x, *y, None, first, &mut out.items);
            }
            *y += height;
            out.cuts.push(*y);
            first = false;
            at = end;
        }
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
        let widths = column_widths(&head, column.1 - column.0);
        let columns = widths.len();
        let x = self.table_x(&head, &widths, column);
        let rows_start = self.reader.position();
        let mut ctx = self.ctx(self.emit);
        ctx.counters = self.st.counters.clone();
        // Header rows come first on every page the table is on.
        let mut headers: Vec<RowLay> = Vec::new();
        {
            let mut index = 0u32;
            let mut band = 0u32;
            let first_is_header = head.pr.look.unwrap_or(0x04A0) & 0x20 != 0;
            let mut reader = Reader::from(&self.sh.text, rows_start);
            let mut rows = Vec::new();
            while headers.len() + rows.len() < 4 {
                let Some(row) = parse_row(&mut reader, &self.env, &head, index, band) else {
                    break;
                };
                if !row.pr.header {
                    break;
                }
                if !(first_is_header && index == 0) {
                    band += 1;
                }
                index += 1;
                rows.push(row);
            }
            if !rows.is_empty() {
                let mut header_ctx = self.ctx(self.emit);
                header_ctx.counters = self.st.counters.clone();
                headers = self.layout_group(&rows, &head, &widths, &mut header_ctx);
            }
        }
        let header_count = headers.len() as u32;
        let (mut index, mut band, mut cut) = match &row_at {
            Some(r) => {
                self.reader = Reader::from(&self.sh.text, r.offset);
                (r.index, r.band, r.cut)
            }
            None => (0, 0, 0.0),
        };
        let first_is_header = head.pr.look.unwrap_or(0x04A0) & 0x20 != 0;
        let mut any = false;
        let mut y = self.pg.y;
        if row_at.is_none()
            && !self.pg.at_top
            && let Some(prev) = &self.pg.prev
        {
            y += if prev.after_auto { 14.0 } else { prev.after };
        }
        // A table that continues starts with its header rows.
        let mut place_headers = row_at.is_some() && index >= header_count && !headers.is_empty();
        loop {
            if place_headers {
                place_headers = false;
                let height: f32 = headers.iter().map(|r| r.height).sum();
                if self.emit {
                    let mut items = Vec::new();
                    self.paint_rows(&headers, &head, columns, x, y, None, true, &mut items);
                    self.pg.items.extend(items);
                }
                y += height;
            }
            let row_start = self.reader.position();
            let Some(row) = parse_row(&mut self.reader, &self.env, &head, index, band) else {
                break;
            };
            let mut row = row;
            row.last = !self.more_rows();
            let mut group_rows = vec![row];
            // Rows joined by cells merged down are laid out together.
            loop {
                let last = group_rows.last();
                let more = last.is_some_and(|r| r.cells.iter().any(|c| c.pr.vmerge.is_some()))
                    && !last.is_some_and(|r| r.last);
                if !more || group_rows.len() > 48 {
                    break;
                }
                let probe_at = self.reader.position();
                let next_index = index + group_rows.len() as u32;
                let Some(mut next) = parse_row(
                    &mut self.reader,
                    &self.env,
                    &head,
                    next_index,
                    band + group_rows.len() as u32,
                ) else {
                    break;
                };
                next.last = !self.more_rows();
                if next
                    .cells
                    .iter()
                    .any(|c| c.pr.vmerge == Some(VMerge::Continue))
                {
                    group_rows.push(next);
                } else {
                    self.reader = Reader::from(&self.sh.text, probe_at);
                    break;
                }
            }
            let mut trial = ctx.counters.clone();
            std::mem::swap(&mut trial, &mut ctx.counters);
            let group = self.layout_group(&group_rows, &head, &widths, &mut ctx);
            let rows_in_group = group.len() as u32;
            let height: f32 = group.iter().map(|r| r.height).sum();
            let limit = self.pg.bottom - self.pg.notes_h;
            let avail = limit - y;
            let top_of_page = self.pg.at_top && !any;
            let single = group.len() == 1;
            let remaining_height = height - cut;
            if remaining_height <= avail + 0.01 || (top_of_page && !single) {
                if self.emit {
                    let mut items = Vec::new();
                    let window = (cut > 0.0).then_some((cut, height));
                    self.paint_rows(&group, &head, columns, x, y, window, index == 0, &mut items);
                    self.pg.items.extend(items);
                }
                y += remaining_height;
                any = true;
                self.st.counters = ctx.counters.clone();
                self.register_table_notes(&group);
                cut = 0.0;
                if !(first_is_header && index == 0) {
                    band += rows_in_group;
                } else {
                    band += rows_in_group - 1;
                }
                index += rows_in_group;
                continue;
            }
            // The row does not fit.
            let splittable = single && !group[0].cant_split && !group[0].exact;
            if splittable {
                let relative = avail + cut;
                if let Some(cut_at) = self.row_cut(&group[0], cut, relative)
                    && cut_at > cut + 1.0
                {
                    if self.emit {
                        let mut items = Vec::new();
                        self.paint_rows(
                            &group,
                            &head,
                            columns,
                            x,
                            y,
                            Some((cut, cut_at)),
                            index == 0,
                            &mut items,
                        );
                        self.pg.items.extend(items);
                    }
                    y += cut_at - cut;
                    self.pg.y = y;
                    self.pg.at_top = false;
                    self.pg.prev = None;
                    return Placed::Break {
                        resume: 0,
                        row: Some(RowAt {
                            table: table_at,
                            offset: row_start,
                            index,
                            band,
                            cut: cut_at,
                        }),
                        any: true,
                        forced: false,
                    };
                }
            }
            if top_of_page {
                // Nothing more can be done: show it and go on.
                if self.emit {
                    let mut items = Vec::new();
                    self.paint_rows(&group, &head, columns, x, y, None, index == 0, &mut items);
                    self.pg.items.extend(items);
                }
                y += height;
                any = true;
                self.st.counters = ctx.counters.clone();
                index += rows_in_group;
                band += rows_in_group;
                continue;
            }
            self.pg.y = y;
            self.pg.prev = None;
            return Placed::Break {
                resume: 0,
                row: Some(RowAt {
                    table: table_at,
                    offset: row_start,
                    index,
                    band,
                    cut,
                }),
                any,
                forced: false,
            };
        }
        self.pg.y = y;
        self.pg.at_top = false;
        self.pg.prev = None;
        Placed::Done
    }

    /// Whether another row follows in the table being read.
    fn more_rows(&self) -> bool {
        let mut probe = Reader::from(&self.sh.text, self.reader.position());
        loop {
            match probe.next() {
                super::xml::Event::Start(tag) | super::xml::Event::Empty(tag) => {
                    return tag.local() == "tr";
                }
                super::xml::Event::Text(_) => {}
                _ => return false,
            }
        }
    }

    fn register_table_notes(&mut self, group: &[RowLay]) {
        for row in group {
            for cell in &row.cells {
                for note in &cell.frag.notes {
                    let number = self.st.notes + 1;
                    let width = self.pg.cols[0].1 - self.pg.cols[0].0;
                    let height = self.note_height(note.id, note.end, number, width);
                    if self.pg.notes.is_empty() {
                        self.pg.notes_h += self.sep();
                    }
                    self.pg.notes_h += height;
                    self.pg.notes.push(super::flow::NoteSlot {
                        id: note.id,
                        end: note.end,
                        number,
                        height,
                    });
                    self.st.notes = number;
                }
            }
        }
    }

    /// Where in a row's height the page can end, at most `limit` from the
    /// row's top and after `from`: between lines of every cell.
    fn row_cut(&self, row: &RowLay, from: f32, limit: f32) -> Option<f32> {
        let mut cut = limit;
        for _ in 0..16 {
            let mut lowest = cut;
            for cell in &row.cells {
                if cell.covered {
                    continue;
                }
                let content_end = cell.margins[1] + cell.frag.height;
                if cut >= content_end {
                    continue;
                }
                let best = cell
                    .frag
                    .cuts
                    .iter()
                    .map(|c| c + cell.margins[1])
                    .filter(|c| *c <= cut + 0.001)
                    .fold(0.0f32, f32::max);
                lowest = lowest.min(best);
            }
            if lowest >= cut - 0.001 {
                return (cut > from + 0.5).then_some(cut);
            }
            cut = lowest;
        }
        None
    }
}

#[allow(dead_code)]
fn unused(_: Color, _: &mut [Item]) {
    let _ = shift_all;
}
