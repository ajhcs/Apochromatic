//! Lists, records and maps, put together again from the columns their values
//! are stored in and written as JSON into one cell.
//!
//! Every value has two small numbers: at which level it repeats, 0 for the
//! start of a row, and how much of what may be missing around it is there.

use std::fmt::Write;
use std::sync::Arc;

use super::footer::{Node, Role, Shape};
use super::page::{Page, Spot};
use super::store::Store;
use super::value::{self, quote, quoted};
use crate::{Cancel, Error, Kind, Result};

/// A cell of this many bytes is longer than what is shown.
const FULL: usize = 5000;

fn damaged() -> Error {
    Error::Damaged("the parts of the column do not fit together".into())
}

/// One column of values, read from a row on.
struct Cursor<'a> {
    store: &'a Store,
    group: usize,
    leaf: usize,
    number: usize,
    page: Option<(Arc<Page>, Spot)>,
    /// The levels of the value the cursor is at, and which value of the page
    /// it is unless it is missing.
    ahead: Option<(u32, u32, Option<u32>)>,
}

impl Cursor<'_> {
    fn seek(&mut self, row: u64, cancel: &Cancel) -> Result<()> {
        let (number, place) = self
            .store
            .find(self.group, self.leaf, row, cancel)?
            .ok_or_else(damaged)?;
        let page = self.store.page(self.group, self.leaf, place, true)?;
        let spot = u32::try_from(row - place.first)
            .ok()
            .and_then(|row| page.spot(row))
            .ok_or_else(damaged)?;
        self.number = number;
        self.page = Some((page, spot));
        self.advance(cancel)
    }

    /// On to the next value, which may be in the next page.
    fn advance(&mut self, cancel: &Cancel) -> Result<()> {
        loop {
            let Some((page, spot)) = &mut self.page else {
                self.ahead = None;
                return Ok(());
            };
            self.ahead = page.next(spot);
            if self.ahead.is_some() {
                return Ok(());
            }
            self.number += 1;
            self.page = match self.store.nth(self.group, self.leaf, self.number, cancel)? {
                Some(place) => {
                    let page = self.store.page(self.group, self.leaf, place, true)?;
                    page.start_spot().map(|spot| (page, spot))
                }
                None => None,
            };
        }
    }
}

pub(super) struct Assembler<'a> {
    node: &'a Node,
    cursors: Vec<Cursor<'a>>,
    /// The first of the columns of values.
    base: usize,
    /// The row the cursors are at, if they are at one.
    row: Option<u64>,
    cancel: &'a Cancel,
    room: Vec<u8>,
    /// Where the cell began in the text, to stop when it is long enough.
    start: usize,
}

impl<'a> Assembler<'a> {
    pub fn new(store: &'a Store, group: usize, node: &'a Node, cancel: &'a Cancel) -> Self {
        let (base, end) = node.leaves();
        let cursors = (base..end)
            .map(|leaf| Cursor {
                store,
                group,
                leaf,
                number: 0,
                page: None,
                ahead: None,
            })
            .collect();
        Self {
            node,
            cursors,
            base,
            row: None,
            cancel,
            room: Vec::new(),
            start: 0,
        }
    }

    /// Writes the cell of a row, which is quickest for one row after another.
    pub fn write(&mut self, row: u64, out: &mut String) -> Result<Kind> {
        if self.row != Some(row) {
            for cursor in &mut self.cursors {
                cursor.seek(row, self.cancel)?;
            }
        }
        self.row = None;
        self.start = out.len();
        let node = self.node;
        // A value that is missing as a whole is not the text "null".
        let (_, def, _) = self.ahead(node)?;
        let kind = if def < u32::from(node.def) && node.optional {
            self.skip(node)?;
            Kind::Missing
        } else {
            self.any(node, out)?;
            Kind::Text
        };
        let fresh = |cursor: &Cursor<'_>| cursor.ahead.is_none_or(|(rep, ..)| rep == 0);
        if !self.full(out) && self.cursors.iter().all(fresh) {
            self.row = Some(row + 1);
        }
        Ok(kind)
    }

    fn full(&self, out: &str) -> bool {
        out.len() - self.start > FULL
    }

    fn ahead(&self, node: &Node) -> Result<(u32, u32, Option<u32>)> {
        self.cursors[node.leaves().0 - self.base]
            .ahead
            .ok_or_else(damaged)
    }

    /// Past something that is not there, for which every column under it has
    /// one mark.
    fn skip(&mut self, node: &Node) -> Result<()> {
        let (from, to) = node.leaves();
        for cursor in &mut self.cursors[from - self.base..to - self.base] {
            cursor.advance(self.cancel)?;
        }
        Ok(())
    }

    fn any(&mut self, node: &Node, out: &mut String) -> Result<()> {
        if node.repeated {
            return self.list(node, false, out);
        }
        let (_, def, _) = self.ahead(node)?;
        if def < u32::from(node.def) {
            out.push_str("null");
            return self.skip(node);
        }
        self.one(node, out)
    }

    /// Something that is there.
    fn one(&mut self, node: &Node, out: &mut String) -> Result<()> {
        match &node.shape {
            Shape::Leaf(leaf) => self.value(*leaf, out),
            Shape::Group(Role::List, nodes) => {
                let inner = &nodes[0];
                // Old writers left out the group around each item.
                let wrapped = matches!(&inner.shape, Shape::Group(_, items) if items.len() == 1)
                    && inner.name != "array"
                    && !inner.name.ends_with("_tuple");
                self.list(inner, wrapped, out)
            }
            Shape::Group(Role::Map, nodes) => self.map(&nodes[0], out),
            Shape::Group(Role::Record, nodes) => {
                out.push('{');
                for (at, node) in nodes.iter().enumerate() {
                    if self.full(out) {
                        break;
                    }
                    if at > 0 {
                        out.push_str(", ");
                    }
                    quote(&node.name, out);
                    out.push_str(": ");
                    self.any(node, out)?;
                }
                out.push('}');
                Ok(())
            }
        }
    }

    /// Calls `item` for each time `node` repeats.
    fn each(
        &mut self,
        node: &Node,
        out: &mut String,
        mut item: impl FnMut(&mut Self, &mut String) -> Result<()>,
    ) -> Result<()> {
        if self.ahead(node)?.1 < u32::from(node.def) {
            return self.skip(node);
        }
        let first = node.leaves().0 - self.base;
        let mut count = 0u32;
        loop {
            if count > 0 {
                out.push_str(", ");
            }
            item(self, out)?;
            count += 1;
            if count.is_multiple_of(256) {
                self.cancel.check()?;
            }
            let again = self.cursors[first].ahead.map(|(rep, ..)| rep);
            if again != Some(u32::from(node.rep)) || self.full(out) {
                return Ok(());
            }
        }
    }

    fn list(&mut self, node: &Node, wrapped: bool, out: &mut String) -> Result<()> {
        out.push('[');
        self.each(node, out, |this, out| match &node.shape {
            Shape::Group(_, items) if wrapped => this.any(&items[0], out),
            _ => this.one(node, out),
        })?;
        out.push(']');
        Ok(())
    }

    fn map(&mut self, node: &Node, out: &mut String) -> Result<()> {
        let Shape::Group(_, parts) = &node.shape else {
            return self.list(node, false, out);
        };
        out.push('{');
        self.each(node, out, |this, out| {
            let start = out.len();
            this.any(&parts[0], out)?;
            // Names are texts in JSON, so other keys get quotes.
            if !out[start..].starts_with('"') {
                let key = out.split_off(start);
                quote(&key, out);
            }
            for part in &parts[1..] {
                out.push_str(": ");
                this.any(part, out)?;
            }
            Ok(())
        })?;
        out.push('}');
        Ok(())
    }

    fn value(&mut self, leaf: usize, out: &mut String) -> Result<()> {
        let cursor = &mut self.cursors[leaf - self.base];
        let about = &cursor.store.footer.leaves[leaf];
        let (_, _, value) = cursor.ahead.ok_or_else(damaged)?;
        match (value, &mut cursor.page) {
            (Some(value), Some((page, spot))) => {
                let raw = page.get(value, spot, &mut self.room).ok_or_else(damaged)?;
                if quoted(about) {
                    let mut text = String::new();
                    value::write(about, raw, &mut text);
                    quote(&text, out);
                } else {
                    value::write(about, raw, out);
                }
            }
            _ => {
                let _ = out.write_str("null");
            }
        }
        cursor.advance(self.cancel)
    }
}
