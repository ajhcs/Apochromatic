//! Cells as they are handed to the grid: one buffer of text and one list, so a
//! screen of cells costs two allocations, kept for the next one.

use std::ops::Range;

use crate::{Column, Row, StyleId};

/// What a cell holds, which decides its alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Text,
    /// Numbers, dates and times.
    Number,
    Truth,
    Error,
    /// The file says there is no value. The text is empty, or the file's own
    /// code for why, such as Stata's `.a` or a label SPSS marks as missing.
    /// A cell that holds empty text is `Text`.
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub row: Row,
    pub column: Column,
    pub kind: Kind,
    pub style: StyleId,
    start: u32,
    end: u32,
}

/// The cells of a range of rows. Empty cells without a style are left out.
#[derive(Debug, Clone, Default)]
pub struct Block {
    rows: Range<Row>,
    text: String,
    /// In order of rows, then columns.
    cells: Vec<Cell>,
    /// Heights that differ from the default, for rows in the block.
    heights: Vec<(Row, f32)>,
}

impl Block {
    /// Empties the block and keeps its memory.
    pub fn begin(&mut self, first: Row) {
        self.rows = first..first;
        self.text.clear();
        self.cells.clear();
        self.heights.clear();
    }

    /// States how many rows were read, counting empty ones.
    pub fn finish(&mut self, end: Row) {
        self.rows.end = end.max(self.rows.start);
    }

    /// Adds a cell. Cells come in order; `write` appends the shown text.
    pub fn push(
        &mut self,
        row: Row,
        column: Column,
        kind: Kind,
        style: StyleId,
        write: impl FnOnce(&mut String),
    ) {
        debug_assert!(
            self.cells
                .last()
                .is_none_or(|last| (last.row, last.column) < (row, column))
        );
        let start = self.text.len();
        write(&mut self.text);
        // A block is a few screens. More than 4 GB of text in one is refused
        // by showing the cell empty.
        let (Ok(start), Ok(end)) = (u32::try_from(start), u32::try_from(self.text.len())) else {
            self.text.truncate(start);
            return;
        };
        self.cells.push(Cell {
            row,
            column,
            kind,
            style,
            start,
            end,
        });
    }

    /// Adds a cell without a style, whose kind is known once it is written.
    pub fn push_with(&mut self, row: Row, column: Column, write: impl FnOnce(&mut String) -> Kind) {
        let mut kind = Kind::Text;
        let count = self.cells.len();
        self.push(row, column, kind, StyleId::default(), |out| {
            kind = write(out);
        });
        if let Some(cell) = self.cells.get_mut(count) {
            cell.kind = kind;
        }
    }

    /// `height` is in logical pixels at 100%; 0 hides the row.
    pub fn set_height(&mut self, row: Row, height: f32) {
        self.heights.push((row, height));
    }

    pub fn rows(&self) -> Range<Row> {
        self.rows.clone()
    }

    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    pub fn row(&self, row: Row) -> &[Cell] {
        let start = self.cells.partition_point(|cell| cell.row < row);
        let end = self.cells.partition_point(|cell| cell.row <= row);
        &self.cells[start..end]
    }

    pub fn text(&self, cell: &Cell) -> &str {
        self.text
            .get(cell.start as usize..cell.end as usize)
            .unwrap_or_default()
    }

    pub fn height(&self, row: Row) -> Option<f32> {
        self.heights
            .binary_search_by_key(&row, |(row, _)| *row)
            .ok()
            .map(|at| self.heights[at].1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_is_found_among_others() {
        let mut block = Block::default();
        block.begin(10);
        for (row, column, text) in [(10, 0, "a"), (12, 1, "bc"), (12, 4, ""), (13, 0, "d")] {
            block.push(row, column, Kind::Text, StyleId::default(), |out| {
                out.push_str(text);
            });
        }
        block.set_height(12, 40.0);
        block.finish(14);
        let texts = |row| {
            block
                .row(row)
                .iter()
                .map(|cell| (cell.column, block.text(cell)))
                .collect::<Vec<_>>()
        };
        assert_eq!(texts(12), [(1, "bc"), (4, "")]);
        assert!(texts(11).is_empty());
        assert_eq!(block.rows(), 10..14);
        assert_eq!((block.height(12), block.height(13)), (Some(40.0), None));
        block.begin(0);
        assert!(block.cells().is_empty() && block.rows().is_empty());
    }
}
