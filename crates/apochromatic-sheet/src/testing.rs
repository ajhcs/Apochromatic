//! What the tests of every dataset reader do with a sheet.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::{Block, Cancel, Column, Hit, Kind, NamedSheet, Query, Result, Row, Sheet};

pub(crate) type Cells = Vec<(Row, Column, Kind, String)>;

/// A file that is removed when the test is done.
pub(crate) struct Temp(pub PathBuf);

impl Temp {
    pub fn new(bytes: &[u8]) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("apochromatic-sheet-data-{}-{count}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, bytes).unwrap();
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        std::fs::remove_file(&self.0).ok();
    }
}

type Open = fn(&std::path::Path) -> Result<Vec<NamedSheet>>;

pub(crate) fn sheet(open: Open, bytes: &[u8]) -> (Arc<dyn Sheet>, Temp) {
    let file = Temp::new(bytes);
    let sheet = open(&file.0).unwrap().remove(0).sheet;
    (sheet, file)
}

pub(crate) fn cells(
    sheet: &dyn Sheet,
    rows: std::ops::Range<Row>,
    columns: std::ops::Range<Column>,
) -> Cells {
    let mut block = Block::default();
    sheet
        .read(rows, columns, &Cancel::default(), &mut block)
        .unwrap();
    let cell = |cell: &crate::Cell| {
        let text = block.text(cell).to_owned();
        (cell.row, cell.column, cell.kind, text)
    };
    block.cells().iter().map(cell).collect()
}

pub(crate) fn text(sheet: &dyn Sheet, row: Row, column: Column) -> String {
    cells(sheet, row..row + 1, column..column + 1)
        .pop()
        .map_or_else(|| "(none)".into(), |cell| cell.3)
}

/// Any part of the sheet reads the same alone as within the whole, before and
/// after it is mapped, and a search finds what is shown.
pub(crate) fn agrees_with_itself(open: Open, bytes: &[u8], queries: &[&str]) {
    let (whole, _file) = sheet(open, bytes);
    whole.map(&Cancel::default(), &mut |_| {}).unwrap();
    let shape = whole.shape();
    let (rows, columns) = (shape.rows.rows(), shape.columns);
    let all = cells(&*whole, 0..rows + 5, 0..columns + 5);
    for (first, count) in [
        (0, 1),
        (rows / 2, 7),
        (rows - 1, 9),
        (rows / 3, 1),
        (rows, 3),
    ] {
        for wide in [0..columns, columns / 2..columns, 1..2] {
            let expected: Cells = all
                .iter()
                .filter(|cell| (first..first + count).contains(&cell.0) && wide.contains(&cell.1))
                .cloned()
                .collect();
            let (fresh, _file) = sheet(open, bytes);
            for sheet in [&fresh, &whole] {
                assert_eq!(
                    cells(&**sheet, first..first + count, wide.clone()),
                    expected
                );
            }
        }
    }
    for query in queries {
        let mut hits = Vec::new();
        let query = Query {
            text: (*query).into(),
            match_case: false,
        };
        let add = &mut |batch: &[Hit]| hits.extend_from_slice(batch);
        whole.find(&query, &Cancel::default(), add).unwrap();
        let expected: Vec<Hit> = all
            .iter()
            .filter(|cell| cell.3.to_lowercase().contains(&query.text.to_lowercase()))
            .map(|cell| Hit {
                row: cell.0,
                column: cell.1,
            })
            .collect();
        assert_eq!(hits, expected, "{query:?}");
        assert!(!hits.is_empty(), "{query:?}");
    }
}

/// Opens and reads the file cut short and with bytes changed. Whatever comes
/// of it, nothing panics or runs on.
pub(crate) fn survives_harm(open: Open, bytes: &[u8]) {
    let try_it = |bytes: &[u8]| {
        let start = std::time::Instant::now();
        let file = Temp::new(bytes);
        let Ok(sheets) = open(&file.0) else {
            return;
        };
        for sheet in sheets.iter().take(3) {
            let sheet = &sheet.sheet;
            let mut block = Block::default();
            let cancel = Cancel::default();
            let _ = sheet.read(0..20, 0..12, &cancel, &mut block);
            let _ = sheet.map(&cancel, &mut |_| {});
            let end = sheet.shape().rows.rows();
            let _ = sheet.read(end.saturating_sub(9)..end, 0..12, &cancel, &mut block);
            let query = Query {
                text: "e".into(),
                match_case: false,
            };
            let _ = sheet.find(&query, &cancel, &mut |_| {});
        }
        assert!(start.elapsed().as_secs() < 20, "took too long");
    };
    // `HARM=20` tries twenty times as much.
    let more = std::env::var("HARM").map_or(1, |more| more.parse().unwrap_or(1));
    for at in 0..20 * more {
        try_it(&bytes[..bytes.len() * at / (20 * more)]);
    }
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut random = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    for turn in 0..150 * more {
        let mut harmed = bytes.to_vec();
        // Most of what matters is in the first or last part of a file.
        let span = [bytes.len(), 300, 2000][turn % 3].min(bytes.len());
        let start = if turn % 2 == 0 { 0 } else { bytes.len() - span };
        for _ in 0..1 + random(4) {
            let at = start + random(span);
            harmed[at] = match random(4) {
                0 => 0,
                1 => 0xFF,
                2 => harmed[at] ^ (1 << random(8)),
                _ => random(256) as u8,
            };
        }
        try_it(&harmed);
    }
}
