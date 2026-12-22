//! The blocks of cells the grid has, bounded by count. A block is a band of
//! columns of a run of rows, the unit the worker reads.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use apochromatic_sheet::{Block, Cell, Column, Row};

/// Rows in a block.
pub const ROW_BLOCK: u64 = 64;
/// Columns in a block.
pub const BAND: Column = 64;
/// Blocks kept: a few screens each way, more than a screen of a wide sheet.
const CAPACITY: usize = 72;
/// Blocks kept ready for the worker to fill again.
const SPARE: usize = 8;
/// Rows with a height of their own that are remembered.
const HEIGHTS: usize = 200_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    pub block: u64,
    pub band: u32,
}

impl Key {
    pub fn of(row: Row, column: Column) -> Self {
        Self {
            block: row / ROW_BLOCK,
            band: column / BAND,
        }
    }

    pub fn rows(self) -> Range<Row> {
        let start = self.block.saturating_mul(ROW_BLOCK);
        start..start.saturating_add(ROW_BLOCK)
    }

    pub fn columns(self, total: Column) -> Range<Column> {
        let start = self.band.saturating_mul(BAND).min(total);
        start..start.saturating_add(BAND).min(total)
    }

    fn distance(self, other: Key) -> u64 {
        self.block.abs_diff(other.block) + u64::from(self.band.abs_diff(other.band)) * 4
    }
}

#[derive(Default)]
pub struct Cache {
    blocks: HashMap<Key, Arc<Block>>,
    /// Heights the file gives rows, in logical pixels at 100%.
    heights: HashMap<Row, f32>,
    /// What the worker was last asked for and has not sent yet.
    outstanding: Vec<Key>,
    spare: Vec<Block>,
    /// Counts the blocks taken in, so a frame can tell it shows new ones.
    pub version: u64,
}

impl Cache {
    pub fn clear(&mut self) {
        self.blocks.clear();
        self.heights.clear();
        self.outstanding.clear();
        self.spare.clear();
    }

    pub fn has(&self, key: Key) -> bool {
        self.blocks.contains_key(&key)
    }

    pub fn block(&self, key: Key) -> Option<&Arc<Block>> {
        self.blocks.get(&key)
    }

    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    /// The cell at a place, if its block is here and holds one.
    pub fn cell(&self, row: Row, column: Column) -> Option<(&Block, &Cell)> {
        let block = self.blocks.get(&Key::of(row, column))?;
        let cells = block.row(row);
        let at = cells
            .binary_search_by_key(&column, |cell| cell.column)
            .ok()?;
        Some((block, &cells[at]))
    }

    pub fn text(&self, row: Row, column: Column) -> Option<&str> {
        self.cell(row, column).map(|(block, cell)| block.text(cell))
    }

    /// Whether the rows of this place were read, even if it holds nothing.
    pub fn knows(&self, row: Row, column: Column) -> bool {
        self.has(Key::of(row, column))
    }

    pub fn row_height(&self, row: Row) -> Option<f32> {
        self.heights.get(&row).copied()
    }

    pub fn insert(&mut self, key: Key, block: Arc<Block>, focus: Key) {
        self.version += 1;
        for row in block.rows() {
            if let Some(height) = block.height(row) {
                if self.heights.len() >= HEIGHTS {
                    self.heights.clear();
                }
                self.heights.insert(row, height);
            }
        }
        self.outstanding.retain(|wanted| *wanted != key);
        if let Some(old) = self.blocks.insert(key, block) {
            self.keep(old);
        }
        while self.blocks.len() > CAPACITY {
            let Some(far) = self
                .blocks
                .keys()
                .copied()
                .max_by_key(|candidate| candidate.distance(focus))
            else {
                break;
            };
            if let Some(old) = self.blocks.remove(&far) {
                self.keep(old);
            }
        }
    }

    fn keep(&mut self, block: Arc<Block>) {
        if self.spare.len() < SPARE
            && let Ok(block) = Arc::try_unwrap(block)
        {
            self.spare.push(block);
        }
    }

    pub fn take_spare(&mut self) -> Vec<Block> {
        std::mem::take(&mut self.spare)
    }

    /// The blocks of `wanted` that are not here, if they are not the ones
    /// already asked for: the new request, in the order they matter.
    pub fn missing_of(&mut self, wanted: &[Key]) -> Option<Vec<Key>> {
        let missing: Vec<Key> = wanted
            .iter()
            .copied()
            .filter(|key| !self.blocks.contains_key(key))
            .collect();
        if missing == self.outstanding {
            return None;
        }
        self.outstanding.clone_from(&missing);
        Some(missing)
    }

    /// Forgets what was asked for, so the next request is sent in full.
    pub fn forget_request(&mut self) {
        self.outstanding.clear();
    }
}

#[cfg(test)]
mod tests {
    use apochromatic_sheet::{Kind, StyleId};

    use super::*;

    fn block(key: Key, text: &str) -> Arc<Block> {
        let mut block = Block::default();
        let rows = key.rows();
        block.begin(rows.start);
        block.push(
            rows.start,
            key.band * BAND + 1,
            Kind::Text,
            StyleId(0),
            |out| out.push_str(text),
        );
        block.set_height(rows.start, 40.0);
        block.finish(rows.end);
        Arc::new(block)
    }

    #[test]
    fn a_cell_is_found_by_its_place() {
        let mut cache = Cache::default();
        let key = Key::of(130, 70);
        cache.insert(key, block(key, "x"), key);
        assert_eq!(cache.text(128, 65), Some("x"));
        assert_eq!(cache.text(128, 66), None);
        assert!(cache.knows(129, 66));
        assert!(!cache.knows(0, 0));
        assert_eq!(cache.row_height(128), Some(40.0));
    }

    #[test]
    fn the_farthest_blocks_go_first_and_memory_is_reused() {
        let mut cache = Cache::default();
        let focus = Key::of(0, 0);
        for index in 0..(CAPACITY as u64 + 10) {
            let key = Key {
                block: index,
                band: 0,
            };
            cache.insert(key, block(key, "x"), focus);
        }
        assert_eq!(cache.len(), CAPACITY);
        assert!(cache.has(Key { block: 0, band: 0 }));
        assert!(!cache.has(Key {
            block: CAPACITY as u64 + 9,
            band: 0
        }));
        assert!(!cache.take_spare().is_empty());
    }

    #[test]
    fn only_a_changed_want_makes_a_request() {
        let mut cache = Cache::default();
        let (a, b) = (Key::of(0, 0), Key::of(64, 0));
        assert_eq!(cache.missing_of(&[a, b]), Some(vec![a, b]));
        assert_eq!(cache.missing_of(&[a, b]), None);
        cache.insert(a, block(a, "x"), a);
        // `a` arrived: what is left is what was already asked for.
        assert_eq!(cache.missing_of(&[a, b]), None);
        assert_eq!(
            cache.missing_of(&[b, Key::of(128, 0)]),
            Some(vec![b, Key::of(128, 0)])
        );
    }

    #[test]
    fn blocks_cover_their_columns_within_the_sheet() {
        let key = Key { block: 1, band: 1 };
        assert_eq!(key.rows(), 64..128);
        assert_eq!(key.columns(100), 64..100);
        assert_eq!(key.columns(40), 40..40);
    }
}
