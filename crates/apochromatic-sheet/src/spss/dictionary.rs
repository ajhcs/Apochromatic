//! The first part of a `.sav` file, which describes the variables. Written
//! after the description of the format in PSPP's documentation.

use std::collections::HashMap;
use std::sync::Arc;

use super::variable::{Format, Labels, Missing, Variable, key, trimmed};
use crate::encoding::Text;
use crate::source::Source;
use crate::values::Window;
use crate::{Error, Result};

/// Variables of more than this are not from SPSS, and neither are records
/// larger than this.
const MAX_ELEMENTS: usize = 1 << 21;
const MAX_RECORD: u64 = 256 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Packing {
    None,
    /// One byte for a small number, the rest as they are.
    Bytes,
    /// The same, and compressed again with zlib.
    Zlib,
}

pub(super) struct Dictionary {
    pub variables: Vec<Variable>,
    /// Pieces of eight bytes in a row.
    pub elements: usize,
    pub packing: Packing,
    pub bias: f64,
    /// Numbers have their highest byte first.
    pub big: bool,
    pub text: Text,
    pub missing: f64,
    pub rows: Option<u64>,
    /// Where the rows begin.
    pub data: u64,
}

fn damaged(what: &str) -> Error {
    Error::Damaged(format!("the SPSS file is damaged: {what}"))
}

/// The records as they come, before the character set is known.
#[derive(Default)]
struct Raw {
    variables: Vec<RawVariable>,
    /// Which variable begins at each element; none for the rest of a text.
    starts: Vec<Option<usize>>,
    labels: Vec<RawLabels>,
    extensions: HashMap<i32, Vec<u8>>,
    /// Records 21 and 22 may come more than once.
    long_labels: Vec<Vec<u8>>,
    long_missing: Vec<Vec<u8>>,
}

struct RawVariable {
    width: usize,
    name: [u8; 8],
    label: Vec<u8>,
    format: Format,
    missing: Vec<[u8; 8]>,
    ranges: i32,
    element: usize,
}

struct RawLabels {
    values: Vec<([u8; 8], Vec<u8>)>,
    elements: Vec<usize>,
}

struct Reader<'a> {
    source: &'a Source,
    window: Window,
    at: u64,
    big: bool,
}

impl Reader<'_> {
    fn take(&mut self, size: u64) -> Result<&[u8]> {
        if size > MAX_RECORD {
            return Err(damaged("a record is too large"));
        }
        let at = self.at;
        self.at = at.saturating_add(size);
        self.window
            .get(self.source, at, size as usize)?
            .ok_or_else(|| damaged("it ends inside the list of variables"))
    }

    fn chunk<const N: usize>(&mut self) -> Result<[u8; N]> {
        let bytes = self.take(N as u64)?;
        bytes
            .first_chunk()
            .copied()
            .ok_or_else(|| damaged("it is cut short"))
    }

    fn int(&mut self) -> Result<i32> {
        let bytes = self.chunk()?;
        Ok(if self.big {
            i32::from_be_bytes(bytes)
        } else {
            i32::from_le_bytes(bytes)
        })
    }

    fn count(&mut self) -> Result<u64> {
        u64::try_from(self.int()?).map_err(|_| damaged("a count is below 0"))
    }
}

pub(super) fn double(bytes: [u8; 8], big: bool) -> f64 {
    if big {
        f64::from_be_bytes(bytes)
    } else {
        f64::from_le_bytes(bytes)
    }
}

pub(super) fn read(source: &Source) -> Result<Dictionary> {
    let mut r = Reader {
        source,
        window: Window::default(),
        at: 0,
        big: false,
    };
    let head = r.take(176)?.to_vec();
    if !head.starts_with(b"$FL2") && !head.starts_with(b"$FL3") {
        // The same letters in the characters of IBM's large computers.
        return Err(if head.starts_with(&[0x5B, 0xC6, 0xD3, 0xF2]) {
            Error::Unsupported("SPSS files in EBCDIC are not read".into())
        } else {
            Error::Damaged("this is not an SPSS file".into())
        });
    }
    let field = |at: usize| [head[at], head[at + 1], head[at + 2], head[at + 3]];
    r.big = !(1..=100).contains(&i32::from_le_bytes(field(64)));
    let big = r.big;
    let int = |at| {
        if big {
            i32::from_be_bytes(field(at))
        } else {
            i32::from_le_bytes(field(at))
        }
    };
    if !(1..=100).contains(&int(64)) {
        return Err(damaged("the order of its bytes is not known"));
    }
    let packing = match int(72) {
        0 => Packing::None,
        1 => Packing::Bytes,
        2 => Packing::Zlib,
        _ => {
            return Err(Error::Unsupported(
                "the SPSS file is compressed in a way that is not known".into(),
            ));
        }
    };
    let bias = double(*head[84..].first_chunk().unwrap_or(&[0; 8]), big);
    let raw = records(&mut r)?;
    let rows = u64::try_from(int(80)).ok();
    build(raw, r.at, packing, bias, big, rows)
}

fn records(r: &mut Reader<'_>) -> Result<Raw> {
    let mut raw = Raw::default();
    let mut waiting: Option<Vec<([u8; 8], Vec<u8>)>> = None;
    loop {
        match r.int()? {
            2 => variable(r, &mut raw)?,
            3 => {
                let mut values = Vec::new();
                for _ in 0..r.count()? {
                    let value = r.chunk::<8>()?;
                    let len = r.chunk::<1>()?[0];
                    let whole = (u64::from(len) + 1).next_multiple_of(8) - 1;
                    let label = r.take(whole)?[..usize::from(len)].to_vec();
                    values.push((value, label));
                }
                waiting = Some(values);
            }
            4 => {
                let mut elements = Vec::new();
                for _ in 0..r.count()? {
                    elements.push((r.count()? as usize).wrapping_sub(1));
                }
                if let Some(values) = waiting.take() {
                    raw.labels.push(RawLabels { values, elements });
                }
            }
            6 => {
                let lines = r.count()?;
                r.at = r.at.saturating_add(lines * 80);
            }
            7 => {
                let kind = r.int()?;
                let size = r.count()?;
                let size = size.saturating_mul(r.count()?);
                // What is not needed may be long and is passed over.
                if matches!(kind, 3 | 4 | 13 | 14 | 16 | 20 | 21 | 22) {
                    let bytes = r.take(size)?.to_vec();
                    match kind {
                        21 => raw.long_labels.push(bytes),
                        22 => raw.long_missing.push(bytes),
                        _ => {
                            raw.extensions.insert(kind, bytes);
                        }
                    }
                } else {
                    r.at = r.at.saturating_add(size);
                }
            }
            999 => {
                r.int()?;
                return Ok(raw);
            }
            _ => return Err(damaged("a record in it is of no known kind")),
        }
    }
}

fn variable(r: &mut Reader<'_>, raw: &mut Raw) -> Result<()> {
    let width = r.int()?;
    let labelled = r.int()?;
    let ranges = r.int()?;
    let format = Format::from_code(r.int()?);
    r.int()?;
    let name = r.chunk::<8>()?;
    let mut label = Vec::new();
    if labelled != 0 {
        let len = r.count()?;
        label = r.take(len.next_multiple_of(4))?[..len as usize].to_vec();
    }
    let mut missing = Vec::new();
    for _ in 0..ranges.unsigned_abs().min(3) {
        missing.push(r.chunk::<8>()?);
    }
    if raw.starts.len() >= MAX_ELEMENTS {
        return Err(damaged("it lists too many variables"));
    }
    if width < 0 {
        raw.starts.push(None);
        return Ok(());
    }
    raw.starts.push(Some(raw.variables.len()));
    raw.variables.push(RawVariable {
        width: usize::try_from(width.min(255)).unwrap_or(0),
        name,
        label,
        format,
        missing,
        ranges,
        element: raw.starts.len() - 1,
    });
    Ok(())
}

/// The character set, by its name or its number.
fn encoding(raw: &Raw, big: bool) -> Text {
    let named = raw
        .extensions
        .get(&20)
        .and_then(|name| Text::named(&String::from_utf8_lossy(name)));
    named.unwrap_or_else(|| {
        let info = raw.extensions.get(&3).map_or(&[][..], Vec::as_slice);
        let page = info.get(28..).and_then(|rest| rest.first_chunk::<4>());
        page.and_then(|page| {
            Text::page(if big {
                u32::from_be_bytes(*page)
            } else {
                u32::from_le_bytes(*page)
            })
        })
        .unwrap_or(Text::UNKNOWN)
    })
}

fn build(
    raw: Raw,
    data: u64,
    packing: Packing,
    bias: f64,
    big: bool,
    rows: Option<u64>,
) -> Result<Dictionary> {
    if raw.variables.is_empty() {
        return Err(damaged("it has no variables"));
    }
    let text = encoding(&raw, big);
    let numbers = |kind: i32| -> Vec<f64> {
        raw.extensions
            .get(&kind)
            .map(|bytes| bytes.as_chunks::<8>().0)
            .unwrap_or_default()
            .iter()
            .map(|&bytes| double(bytes, big))
            .collect()
    };
    let missing = numbers(4).first().copied().unwrap_or(-f64::MAX);
    // A 64-bit count for files of more rows than the head has room for.
    let long_rows = raw
        .extensions
        .get(&16)
        .and_then(|bytes| bytes.get(8..16)?.first_chunk::<8>())
        .map(|&bytes| {
            if big {
                u64::from_be_bytes(bytes)
            } else {
                u64::from_le_bytes(bytes)
            }
        });
    let mut variables: Vec<Variable> = raw
        .variables
        .iter()
        .map(|variable| {
            let short = text.decode(trimmed(&variable.name));
            Variable {
                name: short.clone(),
                short,
                label: text.decode(trimmed(&variable.label)),
                width: variable.width,
                at: variable.element * 8,
                format: variable.format,
                missing: missing_of(variable, big),
                labels: None,
            }
        })
        .collect();
    for set in &raw.labels {
        let whose = |element: &usize| raw.starts.get(*element).copied().flatten();
        let Some(first) = set.elements.iter().find_map(whose) else {
            continue;
        };
        let mut labels = Labels::default();
        for (value, label) in &set.values {
            let label = text.decode(trimmed(label));
            if variables[first].width > 0 {
                labels.texts.insert(trimmed(value).to_vec(), label);
            } else {
                labels.numbers.insert(key(double(*value, big)), label);
            }
        }
        let labels = Arc::new(labels);
        for at in set.elements.iter().filter_map(whose) {
            variables[at].labels = Some(Arc::clone(&labels));
        }
    }
    let elements = raw.starts.len();
    long_texts(&raw, text, &mut variables, elements);
    for record in &raw.long_missing {
        long_missing(record, text, big, &mut variables);
    }
    for record in &raw.long_labels {
        long_labels(record, text, big, &mut variables);
    }
    if let Some(names) = raw.extensions.get(&13) {
        let names = text.decode(names);
        let long: HashMap<&str, &str> = names
            .split('\t')
            .filter_map(|pair| pair.split_once('='))
            .collect();
        for variable in &mut variables {
            if let Some(name) = long.get(&*variable.short) {
                variable.name = name.trim_end_matches('\0').to_owned();
            }
        }
    }
    Ok(Dictionary {
        variables,
        elements,
        packing,
        bias,
        big,
        text,
        missing,
        rows: rows.or(long_rows),
        data,
    })
}

fn missing_of(variable: &RawVariable, big: bool) -> Missing {
    let mut missing = Missing::default();
    if variable.width > 0 {
        missing.texts = variable
            .missing
            .iter()
            .map(|text| trimmed(&text[..variable.width.min(8)]).to_vec())
            .collect();
        return missing;
    }
    let mut values = variable.missing.iter().map(|&bytes| double(bytes, big));
    if variable.ranges < 0
        && let (Some(low), Some(high)) = (values.next(), values.next())
    {
        missing.range = Some((low, high));
    }
    missing.numbers = values.collect();
    missing
}

/// Texts of more than 255 bytes are stored as several variables, which this
/// makes one again.
fn long_texts(raw: &Raw, text: Text, variables: &mut Vec<Variable>, elements: usize) {
    let Some(record) = raw.extensions.get(&14) else {
        return;
    };
    let record = text.decode(record);
    let widths: HashMap<&str, usize> = record
        .split('\t')
        .filter_map(|pair| pair.split_once('='))
        .filter_map(|(name, width)| {
            let width = width.trim_matches(|c: char| !c.is_ascii_digit());
            Some((name, width.parse().ok()?))
        })
        .collect();
    let mut kept: Vec<Variable> = Vec::with_capacity(variables.len());
    let mut skip = 0;
    for mut variable in variables.drain(..) {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        if let Some(&width) = widths.get(&*variable.short)
            && width > 255
            && variable.width > 0
        {
            // The pieces lie one after the other in a row.
            let room = (elements * 8 - variable.at) / 256 * 255 + 255;
            variable.width = width.min(room);
            skip = width.div_ceil(252) - 1;
        }
        kept.push(variable);
    }
    *variables = kept;
}

/// Fields of the records about long texts: numbers, and texts with their
/// length before them.
struct Fields<'a> {
    left: &'a [u8],
    big: bool,
}

impl<'a> Fields<'a> {
    fn int(&mut self) -> Option<usize> {
        let (bytes, left) = self.left.split_first_chunk::<4>()?;
        self.left = left;
        let value = if self.big {
            i32::from_be_bytes(*bytes)
        } else {
            i32::from_le_bytes(*bytes)
        };
        usize::try_from(value).ok()
    }

    fn take(&mut self, size: usize) -> Option<&'a [u8]> {
        let (bytes, left) = self.left.split_at_checked(size)?;
        self.left = left;
        Some(bytes)
    }

    fn text(&mut self) -> Option<&'a [u8]> {
        let size = self.int()?;
        self.take(size)
    }
}

fn named<'v>(variables: &'v mut [Variable], name: &str) -> Option<&'v mut Variable> {
    variables.iter_mut().find(|variable| variable.short == name)
}

fn long_labels(record: &[u8], text: Text, big: bool, variables: &mut [Variable]) {
    let mut fields = Fields { left: record, big };
    while let Some(name) = fields.text() {
        let name = text.decode(trimmed(name));
        let Some(count) = fields.int().and_then(|_| fields.int()) else {
            return;
        };
        let mut labels = Labels::default();
        for _ in 0..count {
            let (Some(value), Some(label)) = (fields.text(), fields.text()) else {
                break;
            };
            labels
                .texts
                .insert(trimmed(value).to_vec(), text.decode(trimmed(label)));
        }
        if let Some(variable) = named(variables, &name) {
            variable.labels = Some(Arc::new(labels));
        }
    }
}

fn long_missing(record: &[u8], text: Text, big: bool, variables: &mut [Variable]) {
    let mut fields = Fields { left: record, big };
    while let Some(name) = fields.text() {
        let name = text.decode(trimmed(name));
        let Some(count) = fields.take(1).map(|count| count[0]) else {
            return;
        };
        let Some(size) = fields.int() else { return };
        let mut texts = Vec::new();
        for _ in 0..count {
            let Some(value) = fields.take(size) else {
                return;
            };
            texts.push(trimmed(value).to_vec());
        }
        if let Some(variable) = named(variables, &name) {
            variable.missing.texts = texts;
        }
    }
}
