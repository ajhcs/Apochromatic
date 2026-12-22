//! Parquet files. The end of the file says where each column's values lie, so
//! a screen of cells needs only the pages of the columns and rows on it.
//!
//! The reader is ours and not the `parquet` crate: that one decodes the
//! dictionary of every column again for each jump, brings a zstd in C and
//! adds 3.4 MB to the program.
//!
//! A column that cannot be read says so in its cells and the others are
//! shown.

mod codec;
mod footer;
mod levels;
mod nested;
mod page;
mod store;
#[cfg(test)]
mod tests;
mod thrift;
mod value;

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use footer::{Leaf, Meaning, Node, Physical, Role, Shape as Form};
use nested::Assembler;
use page::Dictionary;
use store::Store;

use crate::delimited::Matcher;
use crate::source::Source;
use crate::values::{Strip, in_parallel, name_of, workers};
use crate::{
    Block, Cancel, Column, Count, Error, Field, Hit, Kind, Layout, NamedSheet, Query, Result, Row,
    Shape, Sheet, Style, StyleId,
};

/// Rows searched before their hits are handed over.
const STRIPE: u64 = 1 << 20;

/// Opens a Parquet file, which holds one sheet.
pub fn open_parquet(path: &Path) -> Result<Vec<NamedSheet>> {
    let sheet = ParquetSheet::open(Source::open(path)?)?;
    Ok(vec![NamedSheet {
        name: name_of(path),
        sheet: Arc::new(sheet),
    }])
}

struct ParquetSheet {
    store: Store,
    layout: Arc<Layout>,
}

fn describe(node: &Node, leaves: &[Leaf]) -> String {
    let one = match &node.shape {
        Form::Leaf(leaf) => leaves[*leaf].describe(),
        Form::Group(Role::Record, _) => "record".into(),
        Form::Group(Role::Map, _) => "map".into(),
        Form::Group(Role::List, nodes) => {
            let mut inner = &nodes[0];
            if let Form::Group(_, items) = &inner.shape
                && let [item] = items.as_slice()
            {
                inner = item;
            }
            return match &inner.shape {
                Form::Leaf(leaf) => format!("list of {}", leaves[*leaf].describe()),
                Form::Group(Role::Record, _) => "list of records".into(),
                Form::Group(Role::Map, _) => "list of maps".into(),
                Form::Group(Role::List, _) => "list of lists".into(),
            };
        }
    };
    if node.repeated {
        format!("list of {one}")
    } else {
        one
    }
}

/// Whether a cell of this type could hold the text looked for, so that a word
/// is not sought among numbers.
fn may_hold(leaf: &Leaf, needle: &str) -> bool {
    let letters = match (leaf.meaning, leaf.physical) {
        (Meaning::Decimal { .. } | Meaning::Unsigned, _)
        | (Meaning::Plain, Physical::Int32 | Physical::Int64) => "0123456789.-",
        (Meaning::Date | Meaning::Time { .. } | Meaning::Stamp { .. }, _)
        | (Meaning::Plain, Physical::Int96) => "0123456789.-: zZ",
        (Meaning::Plain, Physical::Float | Physical::Double) => "0123456789.-eENnAa∞",
        _ => return true,
    };
    needle.chars().all(|c| letters.contains(c))
}

impl ParquetSheet {
    fn open(source: Source) -> Result<Self> {
        let footer = footer::read(&source)?;
        let fields = footer
            .nodes
            .iter()
            .map(|node| Field {
                name: node.name.clone(),
                label: String::new(),
                kind: describe(node, &footer.leaves),
            })
            .collect();
        Ok(Self {
            store: Store::new(source, footer),
            layout: Arc::new(Layout {
                grid_lines: true,
                fields,
                ..Layout::default()
            }),
        })
    }

    /// The row groups that `rows` touch, each with the part of it.
    fn groups(&self, rows: &Range<Row>) -> impl Iterator<Item = (usize, Range<u64>)> {
        let groups = &self.store.footer.groups;
        let rows = rows.clone();
        let first = groups.partition_point(|group| group.first + group.rows <= rows.start);
        groups[first..]
            .iter()
            .enumerate()
            .take_while(move |(_, group)| group.first < rows.end)
            .map(move |(at, group)| {
                let start = rows.start.max(group.first) - group.first;
                let end = rows.end.min(group.first + group.rows) - group.first;
                (first + at, start..end)
            })
            .filter(|(_, part)| !part.is_empty())
    }

    /// The cells of one column. What cannot be read is said in the cells.
    fn column(&self, node: &Node, rows: &Range<Row>, cancel: &Cancel) -> Result<Strip> {
        let mut strip = Strip::default();
        let mut wanted = 0;
        for (group, part) in self.groups(rows) {
            wanted += part.end - part.start;
            let result = match &node.shape {
                Form::Leaf(leaf) if !node.repeated => {
                    self.flat(group, *leaf, part, cancel, &mut strip)
                }
                _ => self.nested(group, node, part, cancel, &mut strip),
            };
            match result {
                Ok(()) => {}
                Err(Error::Damaged(what) | Error::Unsupported(what)) => {
                    while (strip.len() as u64) < wanted {
                        strip.push(|out| {
                            out.push_str("cannot be read: ");
                            out.push_str(&what);
                            Kind::Error
                        });
                    }
                }
                Err(other) => return Err(other),
            }
        }
        Ok(strip)
    }

    fn flat(
        &self,
        group: usize,
        leaf: usize,
        rows: Range<u64>,
        cancel: &Cancel,
        strip: &mut Strip,
    ) -> Result<()> {
        let short = || Error::Damaged("the column ends too early".into());
        let about = &self.store.footer.leaves[leaf];
        let mut room = Vec::new();
        let mut row = rows.start;
        while row < rows.end {
            cancel.check()?;
            let (_, place) = self
                .store
                .find(group, leaf, row, cancel)?
                .ok_or_else(short)?;
            let page = self.store.page(group, leaf, place, true)?;
            let mut spot = u32::try_from(row - place.first)
                .ok()
                .and_then(|row| page.spot(row))
                .ok_or_else(short)?;
            while row < rows.end.min(place.first + place.rows) {
                let (.., value) = page.next(&mut spot).ok_or_else(short)?;
                match value {
                    None => strip.push(|_| Kind::Missing),
                    Some(value) => {
                        let raw = page.get(value, &mut spot, &mut room).ok_or_else(short)?;
                        strip.push(|out| value::write(about, raw, out));
                    }
                }
                row += 1;
            }
        }
        Ok(())
    }

    fn nested(
        &self,
        group: usize,
        node: &Node,
        rows: Range<u64>,
        cancel: &Cancel,
        strip: &mut Strip,
    ) -> Result<()> {
        let mut assembler = Assembler::new(&self.store, group, node, cancel);
        for row in rows {
            cancel.check()?;
            let mut text = String::new();
            let kind = assembler.write(row, &mut text)?;
            strip.push(|out| {
                out.push_str(&text);
                kind
            });
        }
        Ok(())
    }

    /// A small file is read sooner than threads are started.
    fn threads(&self) -> usize {
        if self.store.source.len() < 1 << 20 {
            1
        } else {
            workers()
        }
    }

    /// Whether reading this column takes more than looking into memory.
    fn cold(&self, node: &Node, rows: &Range<Row>) -> bool {
        let (from, to) = node.leaves();
        self.groups(rows).next().is_some_and(|(group, part)| {
            !(from..to).all(|leaf| self.store.ready(group, leaf, part.start))
        })
    }

    fn search(
        &self,
        node: &Node,
        column: Column,
        rows: &Range<Row>,
        matcher: &Matcher,
        cancel: &Cancel,
    ) -> Result<Vec<Hit>> {
        let mut hits = Vec::new();
        for (group, part) in self.groups(rows) {
            let first = self.store.footer.groups[group].first;
            let result = match &node.shape {
                Form::Leaf(leaf) if !node.repeated => {
                    self.search_flat(group, *leaf, part, matcher, cancel, &mut |row| {
                        hits.push(Hit {
                            row: first + row,
                            column,
                        });
                    })
                }
                _ => self.search_nested(group, node, part, matcher, cancel, &mut |row| {
                    hits.push(Hit {
                        row: first + row,
                        column,
                    });
                }),
            };
            match result {
                // Cells that cannot be read hold nothing to find.
                Ok(()) | Err(Error::Damaged(_) | Error::Unsupported(_)) => {}
                Err(other) => return Err(other),
            }
        }
        Ok(hits)
    }

    fn search_flat(
        &self,
        group: usize,
        leaf: usize,
        rows: Range<u64>,
        matcher: &Matcher,
        cancel: &Cancel,
        found: &mut dyn FnMut(u64),
    ) -> Result<()> {
        let short = || Error::Damaged("the column ends too early".into());
        let about = &self.store.footer.leaves[leaf];
        let (mut room, mut text, mut folded) = (Vec::new(), String::new(), String::new());
        // Every entry of a dictionary is looked at once.
        let mut known: Option<(Arc<Dictionary>, Vec<Option<bool>>)> = None;
        let mut row = rows.start;
        while row < rows.end {
            cancel.check()?;
            let (_, place) = self
                .store
                .find(group, leaf, row, cancel)?
                .ok_or_else(short)?;
            let page = self.store.page(group, leaf, place, false)?;
            let mut spot = u32::try_from(row - place.first)
                .ok()
                .and_then(|row| page.spot(row))
                .ok_or_else(short)?;
            while row < rows.end.min(place.first + place.rows) {
                if row.is_multiple_of(1 << 16) {
                    cancel.check()?;
                }
                let (.., value) = page.next(&mut spot).ok_or_else(short)?;
                let mut test = |raw: &[u8]| {
                    text.clear();
                    value::write(about, raw, &mut text);
                    crate::values::cut(&mut text, 0);
                    matcher.is_match(&text, &mut folded)
                };
                if let Some(value) = value {
                    let hit = if let Some((at, dictionary)) = page.place(value, &mut spot) {
                        if known
                            .as_ref()
                            .is_none_or(|(kept, _)| !Arc::ptr_eq(kept, dictionary))
                        {
                            let size = dictionary.count as usize;
                            known = Some((Arc::clone(dictionary), vec![None; size]));
                        }
                        match known.as_mut().and_then(|(_, all)| all.get_mut(at as usize)) {
                            Some(Some(hit)) => *hit,
                            Some(slot) => {
                                let hit = dictionary.get(at).is_some_and(&mut test);
                                *slot = Some(hit);
                                hit
                            }
                            None => false,
                        }
                    } else {
                        page.get(value, &mut spot, &mut room).is_some_and(test)
                    };
                    if hit {
                        found(row);
                    }
                }
                row += 1;
            }
        }
        Ok(())
    }

    fn search_nested(
        &self,
        group: usize,
        node: &Node,
        rows: Range<u64>,
        matcher: &Matcher,
        cancel: &Cancel,
        found: &mut dyn FnMut(u64),
    ) -> Result<()> {
        let mut assembler = Assembler::new(&self.store, group, node, cancel);
        let (mut text, mut folded) = (String::new(), String::new());
        for row in rows {
            if row.is_multiple_of(256) {
                cancel.check()?;
            }
            text.clear();
            assembler.write(row, &mut text)?;
            crate::values::cut(&mut text, 0);
            if matcher.is_match(&text, &mut folded) {
                found(row);
            }
        }
        Ok(())
    }
}

impl Sheet for ParquetSheet {
    fn shape(&self) -> Shape {
        Shape {
            rows: Count::Exact(self.store.footer.rows),
            columns: Column::try_from(self.store.footer.nodes.len()).unwrap_or(Column::MAX),
            progress: 1.0,
        }
    }

    fn layout(&self) -> Arc<Layout> {
        Arc::clone(&self.layout)
    }

    fn style(&self, _id: StyleId) -> Style {
        Style::default()
    }

    /// There is nothing to map: the file says where everything is.
    fn map(&self, _cancel: &Cancel, progress: &mut dyn FnMut(&Shape)) -> Result<()> {
        self.store.source.check()?;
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
        block.begin(rows.start);
        self.store.source.check()?;
        let nodes = &self.store.footer.nodes;
        let rows = rows.start..rows.end.min(self.store.footer.rows);
        let columns = (columns.start as usize)..(columns.end as usize).min(nodes.len());
        if rows.is_empty() || columns.is_empty() {
            block.finish(rows.end);
            return Ok(());
        }
        let nodes = &nodes[columns.clone()];
        let cold = nodes.iter().filter(|node| self.cold(node, &rows)).count();
        let strips = in_parallel(nodes.len(), self.threads().min(cold), cancel, |at| {
            self.column(&nodes[at], &rows, cancel)
        })?;
        for (at, row) in rows.clone().enumerate() {
            for (column, strip) in columns.clone().zip(&strips) {
                if let Some((kind, text)) = strip.get(at) {
                    block.push(row, column as Column, kind, StyleId::default(), |out| {
                        out.push_str(text);
                    });
                }
            }
        }
        block.finish(rows.end);
        Ok(())
    }

    fn find(&self, query: &Query, cancel: &Cancel, found: &mut dyn FnMut(&[Hit])) -> Result<()> {
        self.store.source.check()?;
        let Some(matcher) = Matcher::new(&query.text, query.match_case, false) else {
            return Ok(());
        };
        let footer = &self.store.footer;
        let nodes: Vec<(Column, &Node)> = (0..)
            .zip(&footer.nodes)
            .filter(|(_, node)| match &node.shape {
                Form::Leaf(leaf) if !node.repeated => may_hold(&footer.leaves[*leaf], &query.text),
                _ => true,
            })
            .collect();
        let mut start = 0;
        while start < footer.rows && !nodes.is_empty() {
            let rows = start..footer.rows.min(start + STRIPE);
            let hits = in_parallel(nodes.len(), self.threads(), cancel, |at| {
                let (column, node) = nodes[at];
                self.search(node, column, &rows, &matcher, cancel)
            })?;
            let mut hits: Vec<Hit> = hits.into_iter().flatten().collect();
            hits.sort_unstable();
            for batch in hits.chunks(4096) {
                found(batch);
            }
            start = rows.end;
        }
        Ok(())
    }
}
