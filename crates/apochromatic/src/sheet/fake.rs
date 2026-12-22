//! A sheet of 26 million rows made up on the spot, to try the grid against
//! before (and beside) the real engines: mixed kinds, styled, merged and
//! wrapped cells, a frozen row and column, hidden and sized columns, and a
//! row count that is only an estimate while the map "runs".
//!
//! Chosen by setting `APOCHROMATIC_FAKE_SHEET` (to a row count, or to anything for
//! 26 million) when a spreadsheet or CSV file is opened.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use apochromatic_sheet::{
    Align, Borders, Cancel, Column, Count, Edge, Error, Hit, Kind, Layout, Merged, Query, Result,
    Rgb, Row, Shape, Sheet, Style, StyleId, VerticalAlign,
};

pub const ROWS: Row = 26_000_000;
pub const COLUMNS: Column = 40;

const FIRST: &[&str] = &[
    "Kestrel", "Marlow", "Quill", "Ardent", "Basalt", "Cinder", "Dovetail", "Ember", "Fjord",
    "Garnet", "Harbor", "Indigo", "Juniper", "Kelp", "Lumen", "Meridian",
];
const SECOND: &[&str] = &[
    "Holdings",
    "Partners",
    "Logistics",
    "Systems",
    "Works",
    "Trading",
    "Labs",
    "Group",
    "Industries",
    "Freight",
];
const WORDS: &[&str] = &[
    "quarterly",
    "review",
    "pending",
    "approved",
    "shipment",
    "delayed",
    "invoice",
    "renewal",
    "escalated",
    "forecast",
    "variance",
    "reconciled",
    "backlog",
    "supplier",
    "audit",
    "export",
];

fn mix(mut value: u64) -> u64 {
    value = value.wrapping_add(0x9e37_79b9_7f4a_7c15);
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

fn seed(row: Row, column: Column) -> u64 {
    mix(row
        .wrapping_mul(0x1000_0001)
        .wrapping_add(u64::from(column)))
}

pub struct Fake {
    rows: Row,
    mapped: AtomicU64,
    done: AtomicBool,
    layout: Arc<Layout>,
}

impl Fake {
    pub fn new(rows: Row) -> Self {
        let rows = rows.max(100);
        let merged = |row, column, rows, columns| Merged {
            row,
            column,
            rows,
            columns,
        };
        let layout = Layout {
            fields: Default::default(),
            column_width: None,
            row_height: None,
            digit_width: None,
            text: None,
            widths: vec![
                (0..1, 76.0),
                (1..2, 190.0),
                (2..3, 104.0),
                (3..4, 116.0),
                (6..7, 280.0),
                (13..14, 0.0),
            ],
            frozen: (1, 1),
            header: true,
            right_to_left: false,
            grid_lines: true,
            merged: vec![
                merged(2, 2, 2, 3),
                merged(6, 8, 1, 4),
                merged(100_000, 4, 3, 2),
                merged(rows.saturating_sub(4), 1, 1, 5),
            ],
        };
        Self {
            rows,
            mapped: AtomicU64::new(0),
            done: AtomicBool::new(false),
            layout: Arc::new(layout),
        }
    }

    /// As a dataset has it: names, descriptions and kinds beside the rows.
    pub fn with_fields(mut self) -> Self {
        let named = |name: &str, label: &str, kind: &str| apochromatic_sheet::Field {
            name: name.to_owned(),
            label: label.to_owned(),
            kind: kind.to_owned(),
        };
        let mut layout = Layout::clone(&self.layout);
        layout.header = false;
        layout.frozen = (0, 1);
        layout.fields = [
            named("id", "Identifier", "whole number"),
            named("account_name", "Name the account was opened under", "text"),
            named("opened", "Day of opening", "date"),
            named("balance", "", "number, 2 decimals"),
            named("a_name_much_longer_than_its_column", "", "truth value"),
        ]
        .into();
        self.layout = Arc::new(layout);
        self
    }

    fn covered(&self, row: Row, column: Column) -> bool {
        self.layout.merged.iter().any(|merged| {
            (row, column) != (merged.row, merged.column)
                && row >= merged.row
                && row < merged.row + u64::from(merged.rows)
                && column >= merged.column
                && column < merged.column + merged.columns
        })
    }

    fn height(row: Row) -> Option<f32> {
        (row > 0 && row.is_multiple_of(5)).then_some(56.0)
    }

    /// What the cell holds, if anything. `write` gets the text.
    fn cell(&self, row: Row, column: Column) -> Option<(Kind, StyleId, String)> {
        if self.covered(row, column) {
            return None;
        }
        let hash = seed(row, column);
        if row == 0 {
            let name = match column % 8 {
                0 => "Id".to_owned(),
                1 => "Account".to_owned(),
                2 => "Opened".to_owned(),
                3 => "Balance".to_owned(),
                4 => "Active".to_owned(),
                5 => "Share".to_owned(),
                6 => "Notes".to_owned(),
                _ => "Check".to_owned(),
            };
            let name = if column >= 8 {
                format!("{name} {}", column / 8 + 1)
            } else {
                name
            };
            return Some((Kind::Text, StyleId(1), name));
        }
        let style = |default: u32| StyleId(default);
        let some = match column % 8 {
            0 => (
                Kind::Number,
                if column == 0 { style(10) } else { style(0) },
                (row + 1 + u64::from(column) * 1000).to_string(),
            ),
            1 => {
                let name = format!(
                    "{} {} {}",
                    FIRST[(hash % FIRST.len() as u64) as usize],
                    SECOND[((hash >> 8) % SECOND.len() as u64) as usize],
                    (hash >> 20) % 1000
                );
                let style = match (row.is_multiple_of(97), row.is_multiple_of(1013)) {
                    (_, true) => style(4),
                    (true, _) => style(3),
                    _ => style(0),
                };
                (Kind::Text, style, name)
            }
            2 => {
                let day = (hash >> 4) % 28 + 1;
                let month = (hash >> 12) % 12 + 1;
                let year = 2000 + (hash >> 20) % 26;
                (
                    Kind::Number,
                    style(0),
                    format!("{year}-{month:02}-{day:02}"),
                )
            }
            3 => {
                let cents = (hash >> 6) % 20_000_000;
                let whole = super::text::Separators::ENGLISH.grouped(cents / 100);
                let sign = if hash & 1 == 0 { "" } else { "-" };
                let style = if hash & 1 == 0 { style(0) } else { style(2) };
                (
                    Kind::Number,
                    style,
                    format!("{sign}{whole}.{:02}", cents % 100),
                )
            }
            4 => (
                Kind::Truth,
                style(5),
                if hash & 4 == 0 { "TRUE" } else { "FALSE" }.to_owned(),
            ),
            5 => (
                Kind::Number,
                style(0),
                format!("{}.{}%", (hash >> 9) % 100, (hash >> 17) % 10),
            ),
            6 => {
                let count = 3 + (hash >> 5) % 5;
                let mut text = String::new();
                for step in 0..count {
                    if step > 0 {
                        text.push(' ');
                    }
                    text.push_str(WORDS[((hash >> (step * 4)) % WORDS.len() as u64) as usize]);
                }
                let wrapped = row.is_multiple_of(5) && column == 6;
                (Kind::Text, if wrapped { style(6) } else { style(0) }, text)
            }
            _ => match hash % 9 {
                0 => (Kind::Error, style(0), "#DIV/0!".to_owned()),
                1 | 2 => return None,
                3 => (Kind::Text, style(7), "see note".to_owned()),
                4 => (Kind::Text, style(8), "superseded".to_owned()),
                5 => (Kind::Text, style(9), "stated colors".to_owned()),
                _ => (Kind::Text, style(0), format!("ok {}", hash % 100)),
            },
        };
        // A scattering of empty cells, where text overflows into.
        if hash.is_multiple_of(11) && !column.is_multiple_of(8) && column != 1 {
            return None;
        }
        Some(some)
    }
}

impl Sheet for Fake {
    fn shape(&self) -> Shape {
        let done = self.done.load(Ordering::Relaxed);
        let mapped = self.mapped.load(Ordering::Relaxed);
        Shape {
            rows: if done {
                Count::Exact(self.rows)
            } else {
                Count::Estimate(self.rows - self.rows / 50 + mapped / 1000)
            },
            columns: COLUMNS,
            progress: if done {
                1.0
            } else {
                mapped as f32 / self.rows as f32
            },
        }
    }

    fn layout(&self) -> Arc<Layout> {
        Arc::clone(&self.layout)
    }

    fn style(&self, id: StyleId) -> Style {
        let edge = |color| Some(Edge { width: 1.0, color });
        match id.0 {
            1 => Style {
                bold: true,
                borders: Borders {
                    bottom: edge(None),
                    ..Borders::default()
                },
                ..Style::default()
            },
            2 => Style {
                color: Some(Rgb(192, 0, 0)),
                ..Style::default()
            },
            3 => Style {
                fill: Some(Rgb(255, 242, 153)),
                ..Style::default()
            },
            4 => Style {
                fill: Some(Rgb(31, 56, 100)),
                bold: true,
                ..Style::default()
            },
            5 => Style {
                align: Align::Center,
                bold: true,
                ..Style::default()
            },
            6 => Style {
                wrap: true,
                vertical: VerticalAlign::Top,
                ..Style::default()
            },
            7 => Style {
                italic: true,
                color: Some(Rgb(110, 110, 110)),
                ..Style::default()
            },
            8 => Style {
                strike: true,
                underline: true,
                ..Style::default()
            },
            // Dark text stated on the sheet's own background: unreadable in
            // the dark theme unless the grid sees to it.
            9 => Style {
                color: Some(Rgb(40, 40, 60)),
                ..Style::default()
            },
            10 => Style {
                align: Align::Right,
                color: Some(Rgb(90, 90, 90)),
                ..Style::default()
            },
            _ => Style::default(),
        }
    }

    fn map(&self, cancel: &Cancel, progress: &mut dyn FnMut(&Shape)) -> Result<()> {
        const STEPS: u64 = 24;
        for step in 1..=STEPS {
            cancel.check()?;
            std::thread::sleep(Duration::from_millis(50));
            self.mapped
                .store(self.rows / STEPS * step, Ordering::Relaxed);
            progress(&self.shape());
        }
        self.done.store(true, Ordering::Relaxed);
        progress(&self.shape());
        Ok(())
    }

    fn read(
        &self,
        rows: Range<Row>,
        columns: Range<Column>,
        cancel: &Cancel,
        block: &mut apochromatic_sheet::Block,
    ) -> Result<()> {
        cancel.check()?;
        let end = rows.end.min(self.rows);
        block.begin(rows.start);
        for row in rows.start..end {
            if let Some(height) = Self::height(row) {
                block.set_height(row, height);
            }
            for column in columns.start..columns.end.min(COLUMNS) {
                if let Some((kind, style, text)) = self.cell(row, column) {
                    block.push(row, column, kind, style, |out| out.push_str(&text));
                }
            }
        }
        block.finish(end);
        Ok(())
    }

    fn find(&self, query: &Query, cancel: &Cancel, found: &mut dyn FnMut(&[Hit])) -> Result<()> {
        if query.text.is_empty() {
            return Err(Error::Cancelled);
        }
        let needle = if query.match_case {
            query.text.clone()
        } else {
            query.text.to_lowercase()
        };
        let mut batch = Vec::new();
        for row in 0..self.rows {
            if row % 256 == 0 {
                cancel.check()?;
            }
            for column in 0..COLUMNS {
                let Some((_, _, text)) = self.cell(row, column) else {
                    continue;
                };
                let hit = if query.match_case {
                    text.contains(&needle)
                } else {
                    text.to_lowercase().contains(&needle)
                };
                if hit {
                    batch.push(Hit { row, column });
                }
            }
            if batch.len() >= 64 {
                found(&batch);
                batch.clear();
            }
        }
        if !batch.is_empty() {
            found(&batch);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_read_in_order_with_their_heights() {
        let sheet = Fake::new(1000);
        let mut block = apochromatic_sheet::Block::default();
        sheet
            .read(0..12, 0..COLUMNS, &Cancel::default(), &mut block)
            .unwrap();
        assert_eq!(block.rows(), 0..12);
        assert_eq!(block.height(5), Some(56.0));
        assert_eq!(block.height(6), None);
        let covered = block.row(3).iter().any(|cell| cell.column == 3);
        assert!(!covered, "a cell under a merged one is not given");
        assert!(block.row(0).iter().all(|cell| cell.style == StyleId(1)));
    }

    #[test]
    fn rows_past_the_end_are_left_out() {
        let sheet = Fake::new(100);
        let mut block = apochromatic_sheet::Block::default();
        sheet
            .read(90..200, 0..4, &Cancel::default(), &mut block)
            .unwrap();
        assert_eq!(block.rows(), 90..100);
    }

    #[test]
    fn the_count_is_an_estimate_until_mapped() {
        let sheet = Fake::new(10_000);
        assert!(matches!(sheet.shape().rows, Count::Estimate(_)));
        sheet.map(&Cancel::default(), &mut |_| {}).unwrap();
        assert_eq!(sheet.shape().rows, Count::Exact(10_000));
    }
}
