//! Tables (the `TST` messages).

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use super::{Reader, look, text};
use crate::format::{Compare, Format, FormatKind};
use crate::model::{Cell, CellStyle, CellValue, Fill, LineRun, Lines, Merge, Stroke, Table};
use crate::objects::Object;
use crate::wire::Msg;

const MAX_ROWS: u32 = 1_000_000;
const MAX_COLUMNS: u32 = 1000;
const MAX_CELLS: usize = 20_000_000;
const NONE: u32 = u32::MAX;

/// The fields of a table that name the cell style and the text style of its
/// body, header rows, header columns and footers.
const PARTS: [(u32, u32); 4] = [(18, 24), (19, 25), (20, 26), (21, 27)];

/// What one stored cell says; keys lead to the table's lists.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Stored {
    kind: u8,
    number: Option<f64>,
    seconds: Option<f64>,
    string: Option<u32>,
    rich: Option<u32>,
    cell_style: Option<u32>,
    text_style: Option<u32>,
    format: Option<u32>,
    failed: bool,
}

/// A decimal number of 128 bits.
fn decimal(bytes: [u8; 16]) -> f64 {
    let bits = u128::from_le_bytes(bytes);
    let exponent = ((bits >> 113) & 0x3fff) as i32 - 6176;
    let digits = bits & ((1 << 113) - 1);
    let size = if digits < 1 << 53 && (-22..=22).contains(&exponent) {
        let power = 10f64.powi(exponent.abs());
        if exponent < 0 {
            digits as f64 / power
        } else {
            digits as f64 * power
        }
    } else {
        format!("{digits}e{exponent}").parse().unwrap_or(f64::NAN)
    };
    if bits >> 127 == 1 { -size } else { size }
}

/// Reads the parts of a cell in their order.
struct Parts<'a>(&'a [u8]);

impl Parts<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (found, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*found)
    }

    fn key(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }

    fn double(&mut self) -> Option<f64> {
        self.take().map(f64::from_le_bytes)
    }
}

impl Stored {
    fn read(data: &[u8]) -> Option<Self> {
        let word = |at: usize| Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?));
        let mut cell = Self::default();
        let mut parts = Parts(data.get(12..)?);
        if *data.first()? >= 5 {
            cell.kind = data[1];
            let flags = word(8)?;
            if flags & 0x1 != 0 {
                cell.number = Some(decimal(parts.take()?));
            }
            if flags & 0x2 != 0 {
                cell.number = Some(parts.double()?);
            }
            if flags & 0x4 != 0 {
                cell.seconds = Some(parts.double()?);
            }
            for bit in 3..20 {
                if flags & (1 << bit) == 0 {
                    continue;
                }
                let key = parts.key()?;
                match bit {
                    3 => cell.string = Some(key),
                    4 => cell.rich = Some(key),
                    5 => cell.cell_style = Some(key),
                    6 => cell.text_style = Some(key),
                    11 => cell.failed = true,
                    // The format last used for each kind of value is kept.
                    13 if cell.kind == 2 => cell.format = Some(key),
                    14 if cell.kind == 10 => cell.format = Some(key),
                    15 if cell.kind == 5 => cell.format = Some(key),
                    16 if cell.kind == 7 => cell.format = Some(key),
                    17 if matches!(cell.kind, 3 | 9) => cell.format = Some(key),
                    18 if cell.kind == 6 => cell.format = Some(key),
                    _ => {}
                }
            }
        } else {
            // Which of the two holds it depends on the version.
            cell.kind = if data[1] != 0 { data[1] } else { data[2] };
            let flags = word(4)?;
            for flag in [
                0x2, 0x80, 0x400, 0x800, 0x4, 0x8, 0x100, 0x200, 0x1000, 0x2000, 0x10,
            ] {
                if flags & flag == 0 {
                    continue;
                }
                let key = parts.key()?;
                match flag {
                    0x2 => cell.cell_style = Some(key),
                    0x80 => cell.text_style = Some(key),
                    0x4 => cell.format = Some(key),
                    0x100 => cell.failed = true,
                    0x200 => cell.rich = Some(key),
                    0x10 => cell.string = Some(key),
                    _ => {}
                }
            }
            if flags & 0x20 != 0 {
                cell.number = Some(parts.double()?);
            }
            if flags & 0x40 != 0 {
                cell.seconds = Some(parts.double()?);
            }
        }
        Some(cell)
    }
}

/// The places of a row's cells in its buffer.
fn offsets(bytes: &[u8], wide: bool) -> impl Iterator<Item = (u32, usize)> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .enumerate()
        .filter(|(_, at)| *at != u16::MAX)
        .map(move |(column, at)| (column as u32, usize::from(at) * if wide { 4 } else { 1 }))
}

fn format_kind(kind: u64) -> Option<FormatKind> {
    Some(match kind {
        1 => FormatKind::Truth,
        256 => FormatKind::Decimal,
        257 => FormatKind::Currency,
        258 => FormatKind::Percent,
        259 => FormatKind::Scientific,
        260 => FormatKind::Text,
        261 => FormatKind::Date,
        262 => FormatKind::Fraction,
        263 => FormatKind::Checkbox,
        267 => FormatKind::Rating,
        268 => FormatKind::Duration,
        269 => FormatKind::Base,
        270 | 274 => FormatKind::CustomNumber,
        271 => FormatKind::CustomText,
        272 => FormatKind::CustomDate,
        _ => return None,
    })
}

/// `TSK.FormatStructArchive`.
fn plain_format(msg: Msg<'_>) -> Format {
    let whole = |number: u32| msg.small(number).unwrap_or(0) as usize;
    let text = |number: u32| msg.text(number).filter(|t| !t.is_empty());
    let mut format = Format {
        kind: msg.int(1).and_then(format_kind).unwrap_or_default(),
        decimals: msg.small(2).filter(|n| *n <= 30).map(|n| n as usize),
        currency: text(3).unwrap_or("").into(),
        negative: msg.int(4).unwrap_or(0).min(3) as u8,
        thousands: msg.flag(5).unwrap_or(false),
        accounting: msg.flag(6).unwrap_or(false),
        duration: msg.int(7).unwrap_or(1).min(2) as u8,
        base: msg.small(8).unwrap_or(10).clamp(2, 36),
        places: whole(9).min(64),
        // Two's complement in a 32-bit field.
        fraction: msg.int(11).map_or(-1, |n| n as u32 as i32),
        pattern: text(18).or_else(|| text(14)).unwrap_or("").into(),
        scale: msg.double(19).unwrap_or(1.0),
        width: (whole(28).max(whole(29)).min(64), whole(29).min(64)),
        filled: (whole(27).max(whole(30)).min(64), whole(30).min(64)),
        ..Format::default()
    };
    if msg.flag(40) != Some(true) {
        format.largest = msg.small(15).unwrap_or(0);
        format.smallest = msg.small(16).unwrap_or(0);
    }
    format
}

/// A table's list from keys to values, `TST.TableDataList`.
#[derive(Default)]
struct List {
    parts: Vec<Object>,
    /// The part each key's entry is in, and where in it.
    at: HashMap<u32, (u32, Range<usize>)>,
}

impl List {
    fn entry(&self, key: u32) -> Option<Msg<'_>> {
        let (part, range) = self.at.get(&key)?;
        let part = self.parts.get(*part as usize)?;
        part.msg().0.get(range.clone()).map(Msg)
    }
}

/// A table while its cells are read: what lists have given so far.
struct Making<'r> {
    reader: &'r Reader,
    table: Table,
    strings: List,
    styles: List,
    rich: List,
    formats: List,
    old_formats: List,
    /// The table's own styles, by part.
    parts: [(Option<u64>, Option<u64>); 4],
    known_strings: HashMap<u32, u32>,
    known_rich: HashMap<u32, u32>,
    known_formats: HashMap<(u32, bool), u32>,
    known_styles: HashMap<(Option<u64>, Option<u64>, bool), u32>,
}

impl Making<'_> {
    /// The place of a style among the table's.
    fn style(&mut self, cell: Option<u64>, text: Option<u64>, red: bool) -> u32 {
        if let Some(known) = self.known_styles.get(&(cell, text, red)) {
            return *known;
        }
        let made = self.reader.cell_style(cell, text, red);
        let place = self.table.styles.len() as u32;
        self.table.styles.push(made);
        self.known_styles.insert((cell, text, red), place);
        place
    }

    fn string(&mut self, key: u32) -> CellValue {
        if let Some(known) = self.known_strings.get(&key) {
            return CellValue::Text(*known);
        }
        let Some(text) = self.strings.entry(key).and_then(|entry| entry.text(3)) else {
            return CellValue::Empty;
        };
        let place = self.table.strings.len() as u32;
        self.table.strings.push(text.to_owned());
        self.known_strings.insert(key, place);
        CellValue::Text(place)
    }

    fn rich(&mut self, key: u32) -> CellValue {
        if let Some(known) = self.known_rich.get(&key) {
            return CellValue::Rich(*known);
        }
        let payload = self.rich.entry(key).and_then(|entry| entry.id(9));
        let Some(payload) = payload.and_then(|id| self.reader.objects.get(id)) else {
            return CellValue::Empty;
        };
        let story = self.reader.story(payload.msg().id(1), 4);
        let place = self.table.stories.len() as u32;
        self.table.stories.push(story);
        self.known_rich.insert(key, place);
        CellValue::Rich(place)
    }

    fn format(&mut self, key: u32, old: bool) -> u32 {
        if let Some(known) = self.known_formats.get(&(key, old)) {
            return *known;
        }
        let list = if old {
            &self.old_formats
        } else {
            &self.formats
        };
        let Some(entry) = list.entry(key).and_then(|entry| entry.get(6)) else {
            return NONE;
        };
        let format = self.reader.format(entry);
        let place = self.table.formats.len() as u32;
        self.table.formats.push(format);
        self.known_formats.insert((key, old), place);
        place
    }

    fn cell(&mut self, row: u32, column: u32, data: &[u8]) {
        let Some(stored) = Stored::read(data) else {
            return;
        };
        let old = data[0] < 5;
        let part = self.parts[self.table.part(row, column) as usize];
        let style_id = |key: Option<u32>| {
            key.and_then(|key| self.styles.entry(key))
                .and_then(|entry| entry.id(4))
        };
        let cell_style = style_id(stored.cell_style).or(part.0);
        let text_style = style_id(stored.text_style).or(part.1);
        let format = stored.format.map_or(NONE, |key| self.format(key, old));
        let number = stored.number.unwrap_or(0.0);
        let value = match stored.kind {
            2 | 10 => CellValue::Number(number),
            3 => stored
                .string
                .map_or(CellValue::Empty, |key| self.string(key)),
            5 => CellValue::Date(stored.seconds.unwrap_or(0.0)),
            6 => CellValue::Truth(number != 0.0),
            7 => CellValue::Duration(stored.number.or(stored.seconds).unwrap_or(0.0)),
            8 => CellValue::Error,
            9 => stored.rich.map_or(CellValue::Empty, |key| self.rich(key)),
            _ if stored.failed => CellValue::Error,
            _ => CellValue::Empty,
        };
        let format_is = self.table.formats.get(format as usize);
        let red = matches!(value, CellValue::Number(n) if n < 0.0)
            && format_is.is_some_and(Format::reddens);
        let style = self.style(cell_style, text_style, red);
        self.table.cells.push(Cell {
            row,
            column,
            value,
            style,
            format,
        });
    }

    fn tile(&mut self, tile: Msg<'_>, first: u32) {
        let (rows, columns) = (self.table.rows(), self.table.columns());
        for info in tile.all(5) {
            let row = first.saturating_add(info.small(1).unwrap_or(0));
            if row >= rows || self.table.cells.len() >= MAX_CELLS {
                continue;
            }
            let wide = info.flag(8) == Some(true);
            let (buffer, places, wide) = match (info.bytes(6), info.bytes(7)) {
                (Some(buffer), Some(places)) if !buffer.is_empty() => (buffer, places, wide),
                _ => match (info.bytes(3), info.bytes(4)) {
                    (Some(buffer), Some(places)) => (buffer, places, false),
                    _ => continue,
                },
            };
            for (column, at) in offsets(places, wide) {
                if column < columns
                    && let Some(data) = buffer.get(at..).filter(|data| data.len() >= 12)
                {
                    self.cell(row, column, data);
                }
            }
        }
    }
}

/// Lays `run` over what is in `runs`, which stay in order and apart.
fn cover(runs: &mut Vec<LineRun>, run: LineRun) {
    let mut kept = Vec::with_capacity(runs.len() + 2);
    for old in runs.drain(..) {
        if old.from < run.from {
            kept.push(LineRun {
                to: old.to.min(run.from),
                ..old.clone()
            });
        }
        if old.to > run.to {
            kept.push(LineRun {
                from: old.from.max(run.to),
                ..old
            });
        }
    }
    let at = kept.partition_point(|old| old.from < run.from);
    kept.insert(at, run);
    *runs = kept;
}

/// Two numbers packed as column and row, or size in columns and rows.
fn packed(msg: Msg<'_>) -> Option<(u32, u32)> {
    let word = u32::from_le_bytes(*msg.bytes(1)?.first_chunk()?);
    Some((word >> 16, word & 0xffff))
}

impl Reader {
    fn list(&self, id: Option<u64>) -> List {
        let mut list = List::default();
        if let Some(object) = id.and_then(|id| self.objects.get(id)) {
            let more: Vec<u64> = object.msg().ids(4).take(100_000).collect();
            list.parts.push(object);
            let more = more.into_iter().filter_map(|id| self.objects.get(id));
            list.parts.extend(more);
        }
        for (part, object) in list.parts.iter().enumerate() {
            let whole = object.msg();
            for entry in whole.all(3) {
                if let Some(key) = entry.small(1) {
                    let from = (entry.0.as_ptr() as usize) - (whole.0.as_ptr() as usize);
                    let range = from..from + entry.0.len();
                    list.at.insert(key, (part as u32, range));
                }
            }
        }
        list
    }

    fn cell_style(&self, cell: Option<u64>, text: Option<u64>, red: bool) -> CellStyle {
        let (para, letters) = self.paragraph_style(text);
        let mut style = CellStyle {
            wrap: true,
            padding: [4.0; 4],
            para,
            text: letters,
            ..CellStyle::default()
        };
        for object in self.chain(cell, &[1]) {
            let props = object.msg().msg(11);
            if let Some(fill) = props.get(1) {
                style.fill = self.fill(fill);
            }
            style.wrap = props.flag(3).unwrap_or(style.wrap);
            if let Some(anchor) = props.int(8) {
                style.anchor = text::anchor_of(anchor);
            }
            if let Some(padding) = props.get(9) {
                style.padding = text::padding_of(padding);
            }
        }
        if red {
            Arc::make_mut(&mut style.text).color = crate::model::Color {
                red: 0.9,
                green: 0.1,
                blue: 0.1,
                alpha: 1.0,
            };
        }
        style
    }

    /// `TSK.FormatStructArchive`, which may name one of the document's own.
    fn format(&self, msg: Msg<'_>) -> Format {
        let own = msg.get(41).map(|id| (id.int(1), id.int(2)));
        if let Some(own) = own.and_then(|own| self.custom_formats().get(&own)) {
            return own.clone();
        }
        plain_format(msg)
    }

    fn custom_formats(&self) -> &HashMap<(Option<u64>, Option<u64>), Format> {
        self.custom.get_or_init(|| {
            let list = self.objects.get(1).and_then(|document| {
                let msg = document.msg();
                [8, 15, 3]
                    .into_iter()
                    .find_map(|number| msg.msg(number).id(12))
            });
            let Some(list) = self.objects.of(list, &[222]) else {
                return HashMap::new();
            };
            let list = list.msg();
            let ids = list.all(1).map(|id| (id.int(1), id.int(2)));
            let formats = list.all(2).map(|own| {
                let mut format = plain_format(own.msg(3));
                format.cases = own
                    .all(4)
                    .take(16)
                    .filter_map(|case| {
                        let compare = match case.int(1)? {
                            0 | 1 => Compare::Equal,
                            2 => Compare::Less,
                            3 => Compare::LessOrEqual,
                            4 => Compare::Greater,
                            _ => Compare::GreaterOrEqual,
                        };
                        let limit = case
                            .double(4)
                            .or_else(|| case.float(2).map(f64::from))
                            .unwrap_or(0.0);
                        Some((compare, limit, Arc::new(plain_format(case.msg(3)))))
                    })
                    .collect();
                format
            });
            ids.zip(formats).collect()
        })
    }

    /// The sizes of rows or columns, 0 for hidden ones.
    fn sizes(&self, buckets: &[u64], count: u32, usual: f32) -> Vec<f32> {
        let mut sizes = vec![usual.clamp(1.0, 5000.0); count as usize];
        for object in buckets.iter().filter_map(|id| self.objects.get(*id)) {
            for entry in object.msg().all(2) {
                let place = entry.int(1).and_then(|at| usize::try_from(at).ok());
                let Some(size) = place.and_then(|at| sizes.get_mut(at)) else {
                    continue;
                };
                if entry.int(3).unwrap_or(0) != 0 {
                    *size = 0.0;
                } else if let Some(own) = entry.float(2).filter(|own| *own > 0.0) {
                    *size = own.min(20_000.0);
                }
            }
        }
        sizes
    }

    fn lines(&self, style: Option<u64>) -> (Lines, Option<crate::model::Color>) {
        let mut strokes: [Option<Stroke>; 16] = Default::default();
        let mut shows = [true; 64];
        let mut banded = false;
        let mut band = Fill::None;
        for object in self.chain(style, &[1]) {
            let props = object.msg().msg(11);
            banded = props.flag(1).unwrap_or(banded);
            if let Some(fill) = props.get(2) {
                band = self.fill(fill);
            }
            for number in [33, 34, 38, 42, 43, 44] {
                shows[number] = props.flag(number as u32).unwrap_or(shows[number]);
            }
            for number in 46..62 {
                if let Some(stroke) = props.get(number) {
                    strokes[number as usize - 46] = look::stroke(stroke);
                }
            }
        }
        let get = |number: usize, visible: bool| strokes[number - 46].clone().filter(|_| visible);
        let lines = Lines {
            outer: get(47, shows[38]),
            // The order of `Part`: body, header row, header column, footer.
            rows: [
                get(60, shows[34]),
                get(57, true),
                get(52, shows[42]),
                get(49, true),
            ],
            columns: [
                get(61, shows[33]),
                get(56, shows[43]),
                get(53, true),
                get(48, shows[44]),
            ],
            below_header: get(54, true),
            after_header: get(51, true),
            above_footer: get(46, true),
        };
        let band = match band {
            Fill::Solid(color) if banded => Some(color),
            _ => None,
        };
        (lines, band)
    }

    /// Lines single cells have, over those of the table's style.
    fn own_lines(&self, sidecar: Option<u64>) -> HashMap<u32, Vec<LineRun>> {
        let mut found: Vec<(u64, u32, LineRun)> = Vec::new();
        let Some(sidecar) = self.objects.of(sidecar, &[6305]) else {
            return HashMap::new();
        };
        // Left and right of columns, above and below rows.
        for (field, across, after) in [(4, 1, 0), (5, 1, 1), (6, 0, 0), (7, 0, 1)] {
            for id in sidecar.msg().ids(field).take(100_000) {
                let Some(layer) = self.objects.of(Some(id), &[6306]) else {
                    continue;
                };
                let layer = layer.msg();
                let at = layer.small(1).unwrap_or(0).min(MAX_ROWS) + after;
                for run in layer.all(2).take(MAX_ROWS as usize) {
                    if found.len() >= 2_000_000 {
                        break;
                    }
                    let from = run.small(1).unwrap_or(0);
                    let to = from.saturating_add(run.small(2).unwrap_or(1));
                    let stroke = look::stroke(run.msg(3));
                    let line = LineRun { from, to, stroke };
                    found.push((run.int(4).unwrap_or(0), at * 2 + across, line));
                }
            }
        }
        found.sort_by_key(|(order, _, _)| *order);
        let mut lines: HashMap<u32, Vec<LineRun>> = HashMap::new();
        for (_, line, run) in found {
            let runs = lines.entry(line).or_default();
            // Runs seldom overlap; those that do stay few.
            match runs.last() {
                Some(last) if last.to > run.from && runs.len() < 4096 => cover(runs, run),
                Some(last) if last.to > run.from => {}
                _ => runs.push(run),
            }
        }
        lines
    }

    fn merges(&self, model: Msg<'_>, rows: u32, columns: u32) -> Vec<Merge> {
        let mut merges = Vec::new();
        let mut add = |column: u32, row: u32, wide: u32, high: u32| {
            if column < columns && row < rows && wide * high > 1 && merges.len() < 100_000 {
                merges.push(Merge {
                    row,
                    column,
                    rows: high.min(rows - row),
                    columns: wide.min(columns - column),
                });
            }
        };
        if let Some(map) = self.objects.of(model.msg(4).id(13), &[6144]) {
            for range in map.msg().all(1) {
                if let (Some((column, row)), Some((wide, high))) =
                    (packed(range.msg(1)), packed(range.msg(2)))
                {
                    add(column, row, wide, high);
                }
            }
        }
        // Newer files keep them as formulas that name a range.
        for formula in model.at(&[47, 2]).all(3) {
            for node in formula.at(&[2, 1]).all(1) {
                let Some(tract) = node.get(40) else {
                    continue;
                };
                let span = |field: u32| {
                    let span = tract.msg(field);
                    let from = span.small(1).unwrap_or(0);
                    let to = span.small(2).unwrap_or(from).max(from);
                    (from, (to - from).min(MAX_ROWS) + 1)
                };
                let ((column, wide), (row, high)) = (span(3), span(4));
                add(column, row, wide.min(MAX_COLUMNS), high);
            }
        }
        merges
    }

    /// `TST.TableInfoArchive`.
    pub fn table(&self, info: Msg<'_>) -> Option<Table> {
        let model = self.objects.of(info.id(2), &[6001])?;
        let model = model.msg();
        let store = model.msg(4);
        let rows = model.small(6).unwrap_or(0).min(MAX_ROWS);
        let columns = model.small(7).unwrap_or(0).min(MAX_COLUMNS);
        let parts = PARTS.map(|(cell, text)| (model.id(cell), model.id(text)));
        let (lines, banding) = self.lines(model.id(3));
        let row_buckets: Vec<u64> = store.msg(1).ids(2).take(100_000).collect();
        let column_bucket: Vec<u64> = store.id(2).into_iter().collect();
        let mut making = Making {
            reader: self,
            table: Table {
                name: model.text(8).unwrap_or("").to_owned(),
                shows_name: model.flag(22).unwrap_or(false),
                name_style: self.paragraph_style(model.id(30)).1,
                header_rows: model.small(9).unwrap_or(0).min(rows),
                header_columns: model.small(10).unwrap_or(0).min(columns),
                footer_rows: model.small(11).unwrap_or(0).min(rows),
                widths: self.sizes(&column_bucket, columns, model.float(17).unwrap_or(98.0)),
                heights: self.sizes(&row_buckets, rows, model.float(16).unwrap_or(20.0)),
                banding,
                lines,
                merges: self.merges(model, rows, columns),
                own_lines: self.own_lines(model.id(49)),
                ..Table::default()
            },
            strings: self.list(store.id(4)),
            styles: self.list(store.id(5)),
            rich: self.list(store.id(17)),
            formats: self.list(store.id(22)),
            old_formats: self.list(store.id(11)),
            parts,
            known_strings: HashMap::new(),
            known_rich: HashMap::new(),
            known_formats: HashMap::new(),
            known_styles: HashMap::new(),
        };
        making.table.parts = parts.map(|(cell, text)| making.style(cell, text, false));
        let tiles = store.msg(3);
        let size = tiles.small(2).unwrap_or(256).clamp(1, 1 << 16);
        for tile in tiles.all(1).take(100_000) {
            let first = tile.small(1).unwrap_or(0).saturating_mul(size);
            if let Some(tile) = self.objects.of(tile.id(2), &[6002]) {
                making.tile(tile.msg(), first);
            }
        }
        let mut table = making.table;
        table.cells.sort_by_key(|cell| (cell.row, cell.column));
        table.cells.dedup_by_key(|cell| (cell.row, cell.column));
        let groups = model.at(&[81, 2]);
        if groups.flag(6) == Some(true)
            && let Some(root) = groups.get(3)
        {
            group(&mut table, root);
        }
        Some(table)
    }
}

/// Puts the rows of a table with categories in their groups, each under a
/// row that names it.
fn group(table: &mut Table, root: Msg<'_>) {
    let last = table.rows() - table.footer_rows.min(table.rows());
    let mut plan: Vec<Planned> = (0..table.header_rows).map(Planned::Row).collect();
    let mut seen = vec![false; table.rows() as usize];
    plan_group(root, 0, table, &mut plan, &mut seen);
    if plan.len() == table.header_rows as usize {
        return;
    }
    // Rows in no group must not get lost.
    let rest = (table.header_rows..last).filter(|row| !seen[*row as usize]);
    plan.extend(rest.map(Planned::Row));
    plan.extend((last.max(table.header_rows)..table.rows()).map(Planned::Row));

    let head = table.parts[1];
    let mut cells = Vec::with_capacity(table.cells.len() + plan.len());
    let mut heights = Vec::with_capacity(plan.len());
    let mut places = vec![NONE; table.rows() as usize];
    for (row, planned) in plan.iter().enumerate() {
        let row = row as u32;
        match planned {
            Planned::Row(old) => {
                heights.push(table.heights[*old as usize]);
                places[*old as usize] = row;
                cells.extend(
                    table
                        .row_cells(*old)
                        .iter()
                        .map(|cell| Cell { row, ..*cell }),
                );
            }
            Planned::Group(name) => {
                heights.push(20.0);
                let place = table.strings.len() as u32;
                table.strings.push(name.clone());
                cells.extend((0..table.columns()).map(|column| Cell {
                    row,
                    column,
                    value: if column == 0 {
                        CellValue::Text(place)
                    } else {
                        CellValue::Empty
                    },
                    style: head,
                    format: NONE,
                }));
            }
        }
    }
    table.cells = cells;
    table.heights = heights;
    let place = |row: u32| places.get(row as usize).copied().filter(|at| *at != NONE);
    // Cells joined or framed across rows that are now apart are let go.
    table.merges.retain_mut(|merge| match place(merge.row) {
        Some(row) if merge.rows == 1 => {
            merge.row = row;
            true
        }
        _ => false,
    });
    table.own_lines.clear();
    table.banding = None;
}

enum Planned {
    Row(u32),
    Group(String),
}

fn plan_group(
    node: Msg<'_>,
    depth: usize,
    table: &Table,
    plan: &mut Vec<Planned>,
    seen: &mut [bool],
) {
    let mut children: Vec<Msg<'_>> = node.all(3).take(100_000).collect();
    children.sort_by(|a, b| {
        let key = |node: &Msg<'_>| {
            let value = node.msg(7);
            value
                .at(&[4])
                .double(1)
                .or_else(|| value.at(&[3]).double(1))
                .unwrap_or(0.0)
        };
        key(a).total_cmp(&key(b))
    });
    if children.is_empty() || depth > 8 {
        for range in node.msg(9).all(1) {
            let from = range.small(1).unwrap_or(0);
            let to = range
                .small(2)
                .unwrap_or(from)
                .min(table.rows().saturating_sub(1));
            for row in from..=to {
                if row >= table.header_rows
                    && let Some(seen) = seen.get_mut(row as usize)
                    && !std::mem::replace(seen, true)
                {
                    plan.push(Planned::Row(row));
                }
            }
        }
        return;
    }
    for child in children {
        let mut name = "\u{2003}".repeat(depth);
        group_name(child.msg(7), &mut name);
        plan.push(Planned::Group(name));
        plan_group(child, depth + 1, table, plan, seen);
    }
}

fn group_name(value: Msg<'_>, out: &mut String) {
    let at = out.len();
    if let Some(text) = value.get(5) {
        out.push_str(text.text(1).unwrap_or(""));
    } else if let Some(number) = value.get(4) {
        plain_format(number.msg(3)).number(number.double(1).unwrap_or(0.0), out);
    } else if let Some(date) = value.get(3) {
        plain_format(date.msg(2)).date(date.double(1).unwrap_or(0.0), out);
    } else if let Some(truth) = value.get(2) {
        out.push_str(if truth.flag(1) == Some(true) {
            "TRUE"
        } else {
            "FALSE"
        });
    }
    if out.len() == at {
        out.push_str("(none)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_numbers() {
        let make = |digits: u128, power: i32, minus: bool| {
            let bits = digits | (((power + 6176) as u128) << 113) | (u128::from(minus) << 127);
            decimal(bits.to_le_bytes())
        };
        assert_eq!(make(12345, -2, false), 123.45);
        assert_eq!(make(7, 3, true), -7000.0);
        assert_eq!(make(10u128.pow(33) / 3, -33, false), 1.0 / 3.0);
    }

    #[test]
    fn later_lines_cover_earlier_ones() {
        let run = |from, to| LineRun {
            from,
            to,
            stroke: None,
        };
        let mut runs = vec![run(0, 10)];
        cover(&mut runs, run(3, 5));
        assert_eq!(runs, [run(0, 3), run(3, 5), run(5, 10)]);
    }

    #[test]
    fn a_short_cell_is_no_cell() {
        let mut data = vec![5u8, 2, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0];
        data.extend(4.5f64.to_le_bytes());
        assert_eq!(Stored::read(&data).and_then(|c| c.number), Some(4.5));
        for end in 0..data.len() - 1 {
            if end > 0 {
                assert_eq!(Stored::read(&data[..end]), None);
            }
        }
    }
}
