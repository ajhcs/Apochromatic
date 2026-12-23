//! The XML of one sheet, cut into the pieces the reader needs. The part comes
//! in chunks of any size; whatever is not complete at the end of a chunk is
//! given back, and the caller offers it again with more after it.
//!
//! Granularity is the row: a row is looked at when all of it is in hand, which
//! lets cells be found with plain slice searches and no state between chunks.

use memchr::{memchr, memmem};

use super::binary::{self, Dialect};
use super::cells::Content;
use super::formula::RawFormula;
use super::sheet::Unshown;
use super::styles::Color;
use super::xml::{self, Next, Tag, attr, parse_f64, parse_u32, parse_u64};
use crate::{Column, Error, Merged, Result, Row};

pub(crate) const MAX_ROWS: Row = 1_048_576;
pub(crate) const MAX_COLUMNS: Column = 16_384;
/// A row of 16,384 cells of long text is some megabytes. Past this, the file
/// is not a sheet.
const MAX_PENDING: usize = 64 << 20;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ColumnSpec {
    pub first: Column,
    pub last: Column,
    /// In characters of the default font's digit.
    pub width: f32,
    pub hidden: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Head {
    pub tab_color: Option<Color>,
    /// Rows and columns the sheet says it uses.
    pub dimension: Option<(Row, Column)>,
    pub right_to_left: bool,
    pub grid_lines: bool,
    pub frozen: (Row, Column),
    /// In points.
    pub default_row_height: Option<f32>,
    /// In digits, like the columns' own widths.
    pub default_column_width: Option<f32>,
    pub columns: Vec<ColumnSpec>,
    /// What only `.xls` can say before the rows are read, as it is found
    /// without reading them.
    pub merged: Vec<Merged>,
    pub unshown: Unshown,
}

pub(crate) struct RowHead<'a> {
    pub row: Row,
    /// In points, as the file states it.
    pub height: Option<f32>,
    pub custom_height: bool,
    pub hidden: bool,
    /// Where `<row` starts in the part's output.
    pub offset: u64,
    pub body: Body<'a>,
}

/// The cells of a row as the file has them.
#[derive(Clone, Copy)]
pub(crate) enum Body<'a> {
    Xml(&'a [u8], &'a Names),
    Binary(&'a [u8], Dialect),
}

pub(crate) enum RowCells<'a> {
    Xml(Cells<'a>),
    Binary(binary::Cells<'a>),
}

impl<'a> Body<'a> {
    pub(crate) fn cells(self) -> RowCells<'a> {
        match self {
            Self::Xml(body, names) => RowCells::Xml(Cells::new(body, names)),
            Self::Binary(body, dialect) => RowCells::Binary(binary::Cells {
                body,
                at: 0,
                dialect,
                many: None,
            }),
        }
    }

    pub(crate) fn last_column(self) -> Option<Column> {
        match self {
            Self::Xml(body, names) => last_column(body, names),
            Self::Binary(..) => self.cells().map(|cell| cell.column).max(),
        }
    }
}

impl<'a> Iterator for RowCells<'a> {
    type Item = binary::Cell<'a>;

    fn next(&mut self) -> Option<binary::Cell<'a>> {
        match self {
            Self::Xml(cells) => cells.next().map(|raw| binary::Cell {
                column: raw.column,
                style: raw.style,
                content: Content::of(&raw),
            }),
            Self::Binary(cells) => cells.next(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    Continue,
    Stop,
}

pub(crate) trait Sink {
    /// Called once, when the rows begin. May stop there.
    fn head(&mut self, _head: &Head) -> Flow {
        Flow::Continue
    }
    fn row(&mut self, row: &RowHead<'_>) -> Flow;
    /// Every start tag after the rows.
    fn tail(&mut self, _name: &[u8], _attrs: &[u8]) {}
    /// Every record after the rows of a binary workbook.
    fn record(&mut self, _kind: u16, _data: &[u8]) {}
}

/// The element names with the file's prefix, built once.
#[derive(Debug, Clone, Default)]
pub(crate) struct Names {
    close_row: Vec<u8>,
    close_cell: Vec<u8>,
    open_cell: Vec<u8>,
}

impl Names {
    pub(crate) fn new(prefix: &[u8]) -> Self {
        let make = |head: &[u8], name: &[u8], tail: &[u8]| {
            let mut out = head.to_vec();
            out.extend_from_slice(prefix);
            out.extend_from_slice(name);
            out.extend_from_slice(tail);
            out
        };
        Self {
            close_row: make(b"</", b"row", b">"),
            close_cell: make(b"</", b"c", b">"),
            open_cell: make(b"<", b"c", b""),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Head,
    Rows,
    Tail,
    Done,
}

/// The scanner for a sheet of any kind.
pub(crate) enum AnyScanner {
    Xml(Scanner),
    Binary(binary::Scanner),
}

impl AnyScanner {
    pub(crate) fn is_done(&self) -> bool {
        match self {
            Self::Xml(scanner) => scanner.is_done(),
            Self::Binary(scanner) => scanner.is_done(),
        }
    }

    pub(crate) fn is_cut(&self) -> bool {
        match self {
            Self::Xml(scanner) => scanner.cut,
            Self::Binary(scanner) => scanner.is_cut(),
        }
    }

    pub(crate) fn feed<S: Sink>(
        &mut self,
        buf: &[u8],
        base: u64,
        last: bool,
        sink: &mut S,
    ) -> Result<(usize, bool)> {
        match self {
            Self::Xml(scanner) => scanner.feed(buf, base, last, sink),
            Self::Binary(scanner) => scanner.feed(buf, base, last, sink),
        }
    }
}

pub(crate) struct Scanner {
    phase: Phase,
    names: Names,
    prefix: Vec<u8>,
    /// The next row when a row names none, and the last one given.
    next_row: Row,
    last_row: Option<Row>,
    /// How far into a row that did not end in the last chunk is known to hold
    /// no end, so a long row is not searched again from its start.
    searched: usize,
    /// The part ended before its rows did.
    cut: bool,
}

impl Scanner {
    pub(crate) fn new() -> Self {
        Self {
            phase: Phase::Head,
            names: Names::new(b""),
            prefix: Vec::new(),
            next_row: 0,
            last_row: None,
            searched: 0,
            cut: false,
        }
    }

    /// Starts in the rows, exactly at the start of row `first`.
    pub(crate) fn resume(prefix: &[u8], first: Row) -> Self {
        Self {
            phase: Phase::Rows,
            names: Names::new(prefix),
            prefix: prefix.to_vec(),
            next_row: first,
            last_row: first.checked_sub(1),
            searched: 0,
            cut: false,
        }
    }

    pub(crate) fn prefix(&self) -> &[u8] {
        &self.prefix
    }

    pub(crate) fn is_done(&self) -> bool {
        self.phase == Phase::Done
    }

    /// Looks at `buf`, which begins `base` bytes into the part, and returns
    /// how much of it is used up, and whether the sink wants no more.
    pub(crate) fn feed<S: Sink>(
        &mut self,
        buf: &[u8],
        base: u64,
        last: bool,
        sink: &mut S,
    ) -> Result<(usize, bool)> {
        let mut at = 0usize;
        loop {
            let step = match self.phase {
                Phase::Head => self.head(buf, at, last, sink)?,
                Phase::Rows => self.rows(buf, at, base, last, sink)?,
                Phase::Tail => self.tail(buf, at, last, sink)?,
                Phase::Done => Step::Used(buf.len()),
            };
            match step {
                Step::Used(used) => {
                    at = used.min(buf.len());
                    if self.phase == Phase::Done || at >= buf.len() {
                        return Ok((at, false));
                    }
                }
                Step::Wait(used) => {
                    if buf.len().saturating_sub(used) > MAX_PENDING {
                        return Err(Error::Damaged(
                            "a sheet holds an element that is too large".into(),
                        ));
                    }
                    return Ok((used, false));
                }
                Step::Stop => return Ok((at, true)),
            }
        }
    }

    fn head<S: Sink>(&mut self, buf: &[u8], from: usize, last: bool, sink: &mut S) -> Result<Step> {
        let rest = buf.get(from..).unwrap_or_default();
        let Some((lt, prefix_len)) = find_sheet_data(rest) else {
            if last {
                let stop = sink.head(&parse_head(rest)) == Flow::Stop;
                self.phase = Phase::Tail;
                return Ok(if stop {
                    Step::Stop
                } else {
                    Step::Used(buf.len())
                });
            }
            return Ok(Step::Wait(from));
        };
        let Some(end) = xml::tag_end(rest, lt) else {
            return Ok(Step::Wait(from));
        };
        let stop = sink.head(&parse_head(rest.get(..lt).unwrap_or_default())) == Flow::Stop;
        self.prefix = rest
            .get(lt + 1..lt + 1 + prefix_len)
            .unwrap_or_default()
            .to_vec();
        self.names = Names::new(&self.prefix);
        let empty = end > 0 && rest.get(end - 1) == Some(&b'/');
        self.phase = if empty { Phase::Tail } else { Phase::Rows };
        if stop {
            return Ok(Step::Stop);
        }
        Ok(Step::Used(from + end + 1))
    }

    fn rows<S: Sink>(
        &mut self,
        buf: &[u8],
        from: usize,
        base: u64,
        last: bool,
        sink: &mut S,
    ) -> Result<Step> {
        let names = self.names.clone();
        let mut at = from;
        loop {
            let tag = match xml::next_tag(buf, at) {
                Next::Tag(tag) => tag,
                Next::Incomplete(start) => {
                    if last {
                        return Ok(self.break_off(buf));
                    }
                    return Ok(Step::Wait(start));
                }
                Next::End if last => return Ok(self.break_off(buf)),
                Next::End => return Ok(Step::Used(buf.len())),
            };
            if tag.name == b"sheetData" {
                if tag.close {
                    self.phase = Phase::Tail;
                    return Ok(Step::Used(tag.end));
                }
                at = tag.end;
                continue;
            }
            if tag.close || tag.name != b"row" {
                at = tag.end;
                continue;
            }
            let body_end = if tag.empty {
                None
            } else {
                let skip = self.searched.min(buf.len() - tag.end);
                let found = memmem::find(&buf[tag.end + skip..], &self.names.close_row);
                match found {
                    Some(hit) => Some(tag.end + skip + hit),
                    None => {
                        if last {
                            return Ok(self.break_off(buf));
                        }
                        self.searched =
                            (buf.len() - tag.end).saturating_sub(self.names.close_row.len());
                        return Ok(Step::Wait(tag.start));
                    }
                }
            };
            self.searched = 0;
            let (body, after) = match body_end {
                Some(end) => (
                    buf.get(tag.end..end).unwrap_or_default(),
                    end + self.names.close_row.len(),
                ),
                None => (&[][..], tag.end),
            };
            at = after;
            let Some(head) = self.row_head(&tag, body, base, &names) else {
                continue;
            };
            if sink.row(&head) == Flow::Stop {
                return Ok(Step::Stop);
            }
        }
    }

    /// The part ends among the rows. Those before stay readable.
    fn break_off(&mut self, buf: &[u8]) -> Step {
        self.cut = true;
        self.phase = Phase::Done;
        Step::Used(buf.len())
    }

    fn row_head<'a>(
        &mut self,
        tag: &Tag<'a>,
        body: &'a [u8],
        base: u64,
        names: &'a Names,
    ) -> Option<RowHead<'a>> {
        let row = match attr(tag.attrs, b"r").and_then(parse_u64) {
            Some(number) => number.checked_sub(1)?,
            None => self.next_row,
        };
        if row >= MAX_ROWS || self.last_row.is_some_and(|last| row <= last) {
            return None;
        }
        self.last_row = Some(row);
        self.next_row = row + 1;
        let flag = |name: &[u8]| attr(tag.attrs, name).is_some_and(|v| v == b"1" || v == b"true");
        Some(RowHead {
            row,
            height: attr(tag.attrs, b"ht")
                .and_then(parse_f64)
                .map(|h| h as f32)
                .filter(|h| *h >= 0.0),
            custom_height: flag(b"customHeight"),
            hidden: flag(b"hidden"),
            offset: base + tag.start as u64,
            body: Body::Xml(body, names),
        })
    }

    fn tail<S: Sink>(&mut self, buf: &[u8], from: usize, last: bool, sink: &mut S) -> Result<Step> {
        let mut at = from;
        loop {
            match xml::next_tag(buf, at) {
                Next::Tag(tag) => {
                    if !tag.close {
                        sink.tail(tag.name, tag.attrs);
                    } else if tag.name == b"worksheet" {
                        self.phase = Phase::Done;
                        return Ok(Step::Used(buf.len()));
                    }
                    at = tag.end;
                }
                Next::Incomplete(start) => {
                    return Ok(if last {
                        Step::Used(buf.len())
                    } else {
                        Step::Wait(start)
                    });
                }
                Next::End => return Ok(Step::Used(buf.len())),
            }
        }
    }
}

enum Step {
    Used(usize),
    Wait(usize),
    Stop,
}

/// The `<sheetData` start tag: where it begins and how long its prefix is.
fn find_sheet_data(buf: &[u8]) -> Option<(usize, usize)> {
    let mut from = 0usize;
    while let Some(hit) = memmem::find(buf.get(from..)?, b"sheetData") {
        let at = from + hit;
        from = at + 1;
        let before = buf.get(..at)?;
        let Some(lt) = memchr::memrchr(b'<', before) else {
            continue;
        };
        let name = before.get(lt + 1..)?;
        let after = buf.get(at + 9).copied();
        let tidy = name
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b':');
        let ends = matches!(after, Some(b' ' | b'>' | b'/' | b'\t' | b'\r' | b'\n'));
        if tidy && ends && !name.starts_with(b"/") {
            return Some((lt, name.len()));
        }
    }
    None
}

fn flag(value: Option<&[u8]>, default: bool) -> bool {
    match value {
        Some(b"1" | b"true") => true,
        Some(b"0" | b"false") => false,
        _ => default,
    }
}

pub(crate) fn parse_head(buf: &[u8]) -> Head {
    let mut head = Head {
        grid_lines: true,
        ..Head::default()
    };
    let mut views = 0;
    let mut at = 0usize;
    while let Next::Tag(tag) = xml::next_tag(buf, at) {
        at = tag.end;
        if tag.close {
            continue;
        }
        match tag.name {
            b"tabColor" => head.tab_color = Color::from_attrs(tag.attrs),
            b"dimension" => {
                head.dimension = attr(tag.attrs, b"ref")
                    .and_then(parse_range)
                    .map(|r| (r.row + r.rows, r.column + r.columns));
            }
            b"sheetView" if views == 0 => {
                views += 1;
                head.right_to_left = flag(attr(tag.attrs, b"rightToLeft"), false);
                head.grid_lines = flag(attr(tag.attrs, b"showGridLines"), true);
            }
            b"pane" => {
                let frozen = matches!(attr(tag.attrs, b"state"), Some(b"frozen" | b"frozenSplit"));
                if frozen && head.frozen == (0, 0) {
                    let split =
                        |key: &[u8]| attr(tag.attrs, key).and_then(parse_f64).unwrap_or(0.0);
                    let (x, y) = (split(b"xSplit"), split(b"ySplit"));
                    head.frozen = (
                        y.clamp(0.0, 1_000_000.0) as Row,
                        x.clamp(0.0, f64::from(MAX_COLUMNS)) as Column,
                    );
                }
            }
            b"sheetFormatPr" => {
                head.default_column_width = attr(tag.attrs, b"defaultColWidth")
                    .and_then(parse_f64)
                    .map(|value| value as f32)
                    .filter(|width| (0.0..=255.0).contains(width));
                head.default_row_height = attr(tag.attrs, b"defaultRowHeight")
                    .and_then(parse_f64)
                    .map(|h| h as f32);
            }
            b"col" if head.columns.len() < 20_000 => {
                let first = attr(tag.attrs, b"min").and_then(parse_u32);
                let last = attr(tag.attrs, b"max").and_then(parse_u32);
                let hidden = flag(attr(tag.attrs, b"hidden"), false);
                // A hidden column need not say how wide it would be.
                let width = attr(tag.attrs, b"width")
                    .and_then(parse_f64)
                    .or(hidden.then_some(0.0));
                if let (Some(first), Some(last), Some(width)) = (first, last, width)
                    && first >= 1
                    && last >= first
                    && first <= MAX_COLUMNS
                {
                    head.columns.push(ColumnSpec {
                        first: first - 1,
                        last: last.min(MAX_COLUMNS) - 1,
                        width: width as f32,
                        hidden,
                    });
                }
            }
            _ => {}
        }
    }
    head
}

/// A range or one cell, from `A1:C3` or `B2`, zero based.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Range {
    pub row: Row,
    pub column: Column,
    pub rows: Row,
    pub columns: Column,
}

pub(crate) fn parse_range(text: &[u8]) -> Option<Range> {
    let (first, second) = match memchr(b':', text) {
        Some(colon) => (text.get(..colon)?, text.get(colon + 1..)?),
        None => (text, text),
    };
    let (column, row) = parse_ref(first)?;
    let (column2, row2) = parse_ref(second)?;
    let (last_column, last_row) = (column2.max(column), row2.max(row));
    Some(Range {
        row,
        column,
        rows: last_row - row + 1,
        columns: last_column - column + 1,
    })
}

/// `XFD1048576` as a column and a row, both from 0. Rows may be left out
/// (whole columns), then they are 0.
pub(crate) fn parse_ref(text: &[u8]) -> Option<(Column, Row)> {
    let text = text.trim_ascii();
    let letters = text
        .iter()
        .take_while(|byte| byte.is_ascii_alphabetic())
        .count();
    if letters == 0 || letters > 3 {
        return None;
    }
    let mut column = 0u32;
    for &byte in &text[..letters] {
        column = column * 26 + u32::from(byte.to_ascii_uppercase() - b'A' + 1);
    }
    if column == 0 || column > MAX_COLUMNS {
        return None;
    }
    let digits = &text[letters..];
    let row = if digits.is_empty() {
        0
    } else {
        parse_u64(digits)?.checked_sub(1)?
    };
    (row < MAX_ROWS).then_some((column - 1, row))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CellType {
    Number,
    Shared,
    Text,
    Inline,
    Bool,
    Error,
    Date,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct RawCell<'a> {
    pub column: Column,
    pub style: u32,
    pub kind: CellType,
    /// Text of the `<v>` element, still escaped.
    pub value: &'a [u8],
    /// The inside of the `<is>` element.
    pub inline: &'a [u8],
    pub formula: Option<RawFormula<'a>>,
}

pub(crate) struct Cells<'a> {
    body: &'a [u8],
    at: usize,
    names: &'a Names,
    next_column: Column,
}

impl<'a> Cells<'a> {
    pub(crate) fn new(body: &'a [u8], names: &'a Names) -> Self {
        Self {
            body,
            at: 0,
            names,
            next_column: 0,
        }
    }
}

impl<'a> Iterator for Cells<'a> {
    type Item = RawCell<'a>;

    fn next(&mut self) -> Option<RawCell<'a>> {
        loop {
            let tag = match xml::next_tag(self.body, self.at) {
                Next::Tag(tag) => tag,
                _ => return None,
            };
            self.at = tag.end;
            if tag.close || tag.name != b"c" {
                continue;
            }
            let column = attr(tag.attrs, b"r")
                .and_then(parse_ref)
                .map_or(self.next_column, |(column, _)| column);
            self.next_column = column.saturating_add(1);
            let (value, inline, formula) = if tag.empty {
                (&[][..], &[][..], None)
            } else {
                let end = memmem::find(self.body.get(tag.end..)?, &self.names.close_cell)
                    .map_or(self.body.len(), |hit| tag.end + hit);
                let inside = self.body.get(tag.end..end).unwrap_or_default();
                self.at = (end + self.names.close_cell.len()).min(self.body.len());
                cell_parts(inside)
            };
            if column >= MAX_COLUMNS {
                continue;
            }
            let kind = match attr(tag.attrs, b"t") {
                Some(b"s") => CellType::Shared,
                Some(b"str") => CellType::Text,
                Some(b"inlineStr") => CellType::Inline,
                Some(b"b") => CellType::Bool,
                Some(b"e") => CellType::Error,
                Some(b"d") => CellType::Date,
                _ => CellType::Number,
            };
            return Some(RawCell {
                column,
                style: attr(tag.attrs, b"s").and_then(parse_u32).unwrap_or(0),
                kind,
                value,
                inline,
                formula,
            });
        }
    }
}

/// The `<v>` text, the `<is>` inside and the `<f>` of a cell's body.
fn cell_parts(body: &[u8]) -> (&[u8], &[u8], Option<RawFormula<'_>>) {
    let (mut value, mut inline, mut formula) = (&[][..], &[][..], None);
    let mut at = 0usize;
    while let Next::Tag(tag) = xml::next_tag(body, at) {
        at = tag.end;
        if tag.close {
            continue;
        }
        if tag.name == b"f" {
            let mut text = &[][..];
            if !tag.empty {
                let end = memchr(b'<', body.get(tag.end..).unwrap_or_default())
                    .map_or(body.len(), |hit| tag.end + hit);
                text = body.get(tag.end..end).unwrap_or_default();
                at = end;
            }
            formula = Some(RawFormula {
                attrs: tag.attrs,
                text,
            });
            continue;
        }
        if tag.empty {
            continue;
        }
        match tag.name {
            b"v" => {
                let end = memchr(b'<', body.get(tag.end..).unwrap_or_default())
                    .map_or(body.len(), |hit| tag.end + hit);
                value = body.get(tag.end..end).unwrap_or_default();
                at = end;
            }
            b"is" => {
                let close = find_close(body, tag.end, b"is").unwrap_or(body.len());
                inline = body.get(tag.end..close).unwrap_or_default();
                at = close;
            }
            _ => {}
        }
    }
    (value, inline, formula)
}

/// The offset of the `</name>` (any prefix) at or after `from`.
fn find_close(buf: &[u8], from: usize, name: &[u8]) -> Option<usize> {
    let mut at = from;
    while let Next::Tag(tag) = xml::next_tag(buf, at) {
        if tag.close && tag.name == name {
            return Some(tag.start);
        }
        at = tag.end;
    }
    None
}

/// The last column of a row without reading every cell: from the last cell's
/// reference.
pub(crate) fn last_column(body: &[u8], names: &Names) -> Option<Column> {
    let mut end = body.len();
    while let Some(at) = memmem::rfind(body.get(..end)?, &names.open_cell) {
        end = at;
        let after = body.get(at + names.open_cell.len()).copied();
        if !matches!(after, Some(b' ' | b'>' | b'/' | b'\t' | b'\r' | b'\n')) {
            continue;
        }
        let tag_end = xml::tag_end(body, at)?;
        let attrs = body.get(at + names.open_cell.len()..tag_end)?;
        return match attr(attrs, b"r").and_then(parse_ref) {
            Some((column, _)) => Some(column),
            None => Cells::new(body, names).map(|cell| cell.column).last(),
        };
    }
    None
}

/// Text of an inline string: every `<t>` outside of phonetic runs.
pub(crate) fn inline_text(inner: &[u8], out: &mut String) {
    let mut at = 0usize;
    let mut phonetic = 0u32;
    while let Next::Tag(tag) = xml::next_tag(inner, at) {
        at = tag.end;
        match tag.name {
            b"rPh" => {
                if tag.close {
                    phonetic = phonetic.saturating_sub(1);
                } else if !tag.empty {
                    phonetic += 1;
                }
            }
            b"t" if !tag.close && !tag.empty && phonetic == 0 => {
                let end = memchr(b'<', inner.get(tag.end..).unwrap_or_default())
                    .map_or(inner.len(), |hit| tag.end + hit);
                xml::unescape_into(inner.get(tag.end..end).unwrap_or_default(), out);
                at = end;
            }
            _ => {}
        }
    }
}
