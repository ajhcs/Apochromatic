//! What a Stata file says before its rows, and the value labels after them.
//! Written after Stata's own description of the format (`help dta`).

use std::collections::HashMap;
use std::sync::Arc;

use crate::encoding::Text;
use crate::source::Source;
use crate::values::Window;
use crate::{Error, Result};

/// More of anything than Stata allows is damage.
const MAX_VARIABLES: u64 = 1 << 17;
const MAX_PART: u64 = 256 << 20;

pub(super) type Labels = HashMap<i32, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Holds {
    Text(u16),
    LongText,
    Byte,
    Int,
    Long,
    Float,
    Double,
}

impl Holds {
    pub fn size(self) -> usize {
        match self {
            Self::Text(size) => usize::from(size),
            Self::Byte => 1,
            Self::Int => 2,
            Self::Long | Self::Float => 4,
            Self::LongText | Self::Double => 8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shown {
    /// As many digits as needed.
    General,
    /// Digits after the point, and whether thousands are parted.
    Fixed(u8, bool),
    Day,
    Time,
    /// Counts leap seconds.
    LeapTime,
    Week,
    Month,
    Quarter,
    Half,
}

impl Shown {
    fn of(format: &str) -> Self {
        let rest = format.trim_start_matches(['%', '-', '0']);
        let mut letters = rest.chars();
        match letters.next() {
            Some('d') => return Self::Day,
            Some('t') => {
                return match letters.next() {
                    Some('d') => Self::Day,
                    Some('c') => Self::Time,
                    Some('C') => Self::LeapTime,
                    Some('w') => Self::Week,
                    Some('m') => Self::Month,
                    Some('q') => Self::Quarter,
                    Some('h') => Self::Half,
                    _ => Self::General,
                };
            }
            _ => {}
        }
        let commas = rest.ends_with('c');
        // `%9,2f` writes a comma for the point.
        if let Some(number) = rest.trim_end_matches('c').strip_suffix('f')
            && let Some((_, decimals)) = number.split_once(['.', ','])
            && let Ok(decimals) = decimals.parse::<u8>()
        {
            return Self::Fixed(decimals.min(16), commas);
        }
        if commas {
            Self::Fixed(0, true)
        } else {
            Self::General
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Order {
    Little,
    Big,
}

impl Order {
    /// A whole number of up to eight bytes.
    pub fn unsigned(self, bytes: &[u8]) -> u64 {
        let add = |sum: u64, byte: &u8| (sum << 8) | u64::from(*byte);
        match self {
            Self::Little => bytes.iter().rev().fold(0, add),
            Self::Big => bytes.iter().fold(0, add),
        }
    }
}

#[derive(Debug)]
pub(super) struct Variable {
    pub name: String,
    pub label: String,
    pub format: String,
    pub holds: Holds,
    pub shown: Shown,
    pub at: usize,
    pub labels: Option<Arc<Labels>>,
}

pub(super) struct Header {
    pub version: u32,
    pub order: Order,
    pub text: Text,
    pub variables: Vec<Variable>,
    /// Bytes of a row.
    pub width: usize,
    pub rows: u64,
    /// As many as the file says, which may be more than it has.
    pub said: u64,
    pub data: u64,
    /// Where the first long text may be.
    pub long: Option<u64>,
}

pub(super) fn damaged(what: &str) -> Error {
    Error::Damaged(format!("the Stata file is damaged: {what}"))
}

struct Reader<'a> {
    source: &'a Source,
    window: Window,
    at: u64,
    order: Order,
}

impl Reader<'_> {
    fn take(&mut self, size: u64) -> Result<&[u8]> {
        if size > MAX_PART {
            return Err(damaged("a part of it is too large"));
        }
        let at = self.at;
        self.at = at.saturating_add(size);
        self.window
            .get(self.source, at, size as usize)?
            .ok_or_else(|| damaged("it ends too early"))
    }

    fn uint(&mut self, size: u64) -> Result<u64> {
        let order = self.order;
        Ok(order.unsigned(self.take(size)?))
    }

    /// Passes a tag of the newer versions, or says what is missing.
    fn tag(&mut self, tag: &str) -> Result<()> {
        if self.take(tag.len() as u64)? == tag.as_bytes() {
            Ok(())
        } else {
            Err(damaged(&format!("{tag} is not where it belongs")))
        }
    }

    fn is_next(&mut self, tag: &str) -> Result<bool> {
        let bytes = self.window.get(self.source, self.at, tag.len())?;
        Ok(bytes == Some(tag.as_bytes()))
    }

    /// `count` texts of `size` bytes each.
    fn texts(&mut self, count: u64, size: u64, text: Text) -> Result<Vec<String>> {
        let bytes = self.take(count * size)?;
        Ok(bytes
            .chunks_exact(size as usize)
            .map(|bytes| text.decode(until_zero(bytes)))
            .collect())
    }
}

pub(super) fn until_zero(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().position(|&byte| byte == 0);
    &bytes[..end.unwrap_or(bytes.len())]
}

pub(super) fn read(source: &Source) -> Result<Header> {
    let mut r = Reader {
        source,
        window: Window::default(),
        at: 0,
        order: Order::Little,
    };
    if r.is_next("<stata_dta>")? {
        newer(&mut r)
    } else {
        older(&mut r)
    }
}

/// The lists both kinds of file have, with one entry for each variable.
struct Lists {
    holds: Vec<Holds>,
    names: Vec<String>,
    formats: Vec<String>,
    label_names: Vec<String>,
    labels: Vec<String>,
}

impl Lists {
    fn join(self, tables: &HashMap<String, Arc<Labels>>) -> (Vec<Variable>, usize) {
        let mut at = 0;
        let mut variables = Vec::with_capacity(self.holds.len());
        let rest = self.names.into_iter().zip(self.formats);
        let rest = rest.zip(self.label_names).zip(self.labels);
        for (holds, (((name, format), label_name), label)) in self.holds.into_iter().zip(rest) {
            variables.push(Variable {
                name,
                label: label.trim_end().to_owned(),
                shown: Shown::of(&format),
                format,
                holds,
                at,
                labels: tables.get(&label_name).cloned(),
            });
            at += holds.size();
        }
        (variables, at)
    }

    fn width(&self) -> u64 {
        self.holds.iter().map(|holds| holds.size() as u64).sum()
    }
}

/// The rows there are, as the file may be cut short.
fn rows_that_fit(rows: u64, width: u64, room: u64) -> u64 {
    room.checked_div(width).map_or(0, |fit| rows.min(fit))
}

fn older(r: &mut Reader<'_>) -> Result<Header> {
    let head = r.take(4)?;
    let (version, order) = (u32::from(head[0]), head[1]);
    if !(104..=115).contains(&version) || !(1..=2).contains(&order) {
        return Err(if (100..104).contains(&version) && order <= 2 {
            Error::Unsupported("Stata files from before 1995 are not read".into())
        } else {
            Error::Damaged("this is not a Stata file".into())
        });
    }
    r.order = if order == 1 {
        Order::Big
    } else {
        Order::Little
    };
    let text = Text::UNKNOWN;
    let count = r.uint(2)?;
    let rows = r.uint(4)?;
    r.take(if version >= 108 { 81 } else { 32 })?;
    if version >= 105 {
        r.take(18)?;
    }
    let holds = r
        .take(count)?
        .iter()
        .map(|&code| old_type(version, code))
        .collect::<Result<Vec<_>>>()?;
    let name = if version >= 110 { 33 } else { 9 };
    let names = r.texts(count, name, text)?;
    r.take(2 * (count + 1))?;
    let format = match version {
        ..105 => 7,
        105..114 => 12,
        _ => 49,
    };
    let formats = r.texts(count, format, text)?;
    let label_names = r.texts(count, name, text)?;
    let labels = r.texts(count, if version >= 108 { 81 } else { 32 }, text)?;
    if version >= 105 {
        // Notes and the like.
        loop {
            let kind = r.uint(1)?;
            let size = r.uint(if version >= 110 { 4 } else { 2 })?;
            if kind == 0 && size == 0 {
                break;
            }
            r.at = r.at.saturating_add(size);
        }
    }
    let lists = Lists {
        holds,
        names,
        formats,
        label_names,
        labels,
    };
    let (data, width) = (r.at, lists.width());
    let said = rows;
    let rows = rows_that_fit(rows, width, r.source.len().saturating_sub(data));
    r.at = data + rows * width;
    let mut tables = HashMap::new();
    // Labels were kept in another way before version 108. The codes are shown.
    if version >= 108 {
        // A table that makes no sense ends the list and leaves the rest.
        while let Ok(size) = r.uint(4) {
            let Ok((name, labels)) = table(r, size, name, text) else {
                break;
            };
            tables.insert(name, labels);
        }
    }
    let (variables, width) = lists.join(&tables);
    Ok(Header {
        version,
        order: r.order,
        text,
        variables,
        width,
        rows,
        said,
        data,
        long: None,
    })
}

fn old_type(version: u32, code: u8) -> Result<Holds> {
    Ok(match (version, code) {
        (111.., 251) | (..111, b'b') => Holds::Byte,
        (111.., 252) | (..111, b'i') => Holds::Int,
        (111.., 253) | (..111, b'l') => Holds::Long,
        (111.., 254) | (..111, b'f') => Holds::Float,
        (111.., 255) | (..111, b'd') => Holds::Double,
        (111.., 1..=244) => Holds::Text(u16::from(code)),
        (..111, 128..) => Holds::Text(u16::from(code) - 127),
        _ => return Err(damaged("a variable is of no known type")),
    })
}

/// A table of value labels: its name, the codes and their texts.
fn table(r: &mut Reader<'_>, size: u64, name: u64, text: Text) -> Result<(String, Arc<Labels>)> {
    let name = text.decode(until_zero(r.take(name)?));
    r.take(3)?;
    let order = r.order;
    let bytes = r.take(size)?;
    let wrong = || damaged("a table of labels makes no sense");
    let int = |at: usize| {
        let bytes = bytes.get(at..at.checked_add(4)?)?;
        Some(order.unsigned(bytes) as usize)
    };
    let count = int(0).ok_or_else(wrong)?;
    // Eight bytes for each label, so there cannot be more than fit.
    if count > bytes.len() / 8 {
        return Err(wrong());
    }
    let texts = bytes.get(8 + count * 8..).unwrap_or_default();
    let mut labels = Labels::with_capacity(count);
    for at in 0..count {
        let (Some(from), Some(code)) = (int(8 + at * 4), int(8 + (count + at) * 4)) else {
            return Err(wrong());
        };
        if let Some(label) = texts.get(from..) {
            // Stata's longest label; without a limit a damaged table could
            // name one long text many times.
            let label = &label[..label.len().min(32_000)];
            labels.insert(code as u32 as i32, text.decode(until_zero(label)));
        }
    }
    Ok((name, Arc::new(labels)))
}

fn newer(r: &mut Reader<'_>) -> Result<Header> {
    r.tag("<stata_dta><header><release>")?;
    let version = std::str::from_utf8(r.take(3)?)
        .ok()
        .and_then(|version| version.parse().ok())
        .ok_or_else(|| damaged("its version is not a number"))?;
    if !(117..=119).contains(&version) {
        return Err(Error::Unsupported(format!(
            "version {version} of Stata's files is not read"
        )));
    }
    r.tag("</release><byteorder>")?;
    r.order = match r.take(3)? {
        b"MSF" => Order::Big,
        b"LSF" => Order::Little,
        _ => return Err(damaged("the order of its bytes is not known")),
    };
    // Newer versions have UTF-8 and room for longer names.
    let new = version >= 118;
    let pick = |newer: u64, older: u64| if new { newer } else { older };
    let text = if new { Text::UTF_8 } else { Text::UNKNOWN };
    let wide = if version == 119 { 4 } else { 2 };
    r.tag("</byteorder><K>")?;
    let count = r.uint(wide)?;
    if count > MAX_VARIABLES {
        return Err(damaged("it lists too many variables"));
    }
    r.tag("</K><N>")?;
    let rows = r.uint(pick(8, 4))?;
    r.tag("</N><label>")?;
    let size = r.uint(pick(2, 1))?;
    r.take(size)?;
    r.tag("</label><timestamp>")?;
    let size = r.uint(1)?;
    r.take(size)?;
    r.tag("</timestamp></header><map>")?;
    let order = r.order;
    // Where each part begins; only the labels are far enough to need it.
    let value_labels = order.unsigned(&r.take(14 * 8)?[11 * 8..12 * 8]);
    r.tag("</map><variable_types>")?;
    let holds = r
        .take(count * 2)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|code| {
            Ok(match order.unsigned(code) as u16 {
                size @ 1..=2045 => Holds::Text(size),
                32768 => Holds::LongText,
                65526 => Holds::Double,
                65527 => Holds::Float,
                65528 => Holds::Long,
                65529 => Holds::Int,
                65530 => Holds::Byte,
                _ => return Err(damaged("a variable is of no known type")),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    r.tag("</variable_types><varnames>")?;
    let name = pick(129, 33);
    let names = r.texts(count, name, text)?;
    r.tag("</varnames><sortlist>")?;
    r.take((count + 1) * wide)?;
    r.tag("</sortlist><formats>")?;
    let formats = r.texts(count, pick(57, 49), text)?;
    r.tag("</formats><value_label_names>")?;
    let label_names = r.texts(count, name, text)?;
    r.tag("</value_label_names><variable_labels>")?;
    let labels = r.texts(count, pick(321, 81), text)?;
    r.tag("</variable_labels><characteristics>")?;
    while r.is_next("<ch>")? {
        r.tag("<ch>")?;
        let size = r.uint(4)?;
        r.at = r.at.saturating_add(size);
        r.tag("</ch>")?;
    }
    r.tag("</characteristics><data>")?;
    let lists = Lists {
        holds,
        names,
        formats,
        label_names,
        labels,
    };
    let (data, width) = (r.at, lists.width());
    let fit = rows_that_fit(rows, width, r.source.len().saturating_sub(data));
    r.at = data + fit * width;
    let long = if r.is_next("</data><strls>")? {
        Some(r.at + 14)
    } else {
        None
    };
    let mut tables = HashMap::new();
    r.at = value_labels;
    if r.is_next("<value_labels>")? {
        r.tag("<value_labels>")?;
        while r.is_next("<lbl>")? {
            r.tag("<lbl>")?;
            let size = r.uint(4)?;
            let Ok((name, labels)) = table(r, size, name, text) else {
                break;
            };
            tables.insert(name, labels);
            if r.tag("</lbl>").is_err() {
                break;
            }
        }
    }
    let (variables, width) = lists.join(&tables);
    Ok(Header {
        version,
        order,
        text,
        variables,
        width,
        rows: fit,
        said: rows,
        data,
        long,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_say_how_a_number_is_shown() {
        for (format, shown) in [
            ("%9.0g", Shown::General),
            ("%9.2f", Shown::Fixed(2, false)),
            ("%-12.1fc", Shown::Fixed(1, true)),
            ("%8,0f", Shown::Fixed(0, false)),
            ("%10.0gc", Shown::Fixed(0, true)),
            ("%d", Shown::Day),
            ("%tdD_m_Y", Shown::Day),
            ("%tcCCYY", Shown::Time),
            ("%tC", Shown::LeapTime),
            ("%tq", Shown::Quarter),
            ("%ty", Shown::General),
            ("", Shown::General),
        ] {
            assert_eq!(Shown::of(format), shown, "{format}");
        }
    }
}
