//! What a cell shows: its stored value put through the style's number format.

use std::sync::Arc;

use super::binary::{error_name, narrow, wide};
use super::format::{Format, serial_from_civil};
use super::scan::{CellType, RawCell, inline_text};
use super::strings::SharedStrings;
use super::styles::Styles;
use super::xml::{parse_f64, parse_u32, unescape_into};
use crate::encoding::Text;
use crate::{Cancel, Kind, Result};

/// Everything needed to turn stored cells into text. Cheap to clone.
#[derive(Clone)]
pub(crate) struct Ctx {
    pub styles: Arc<Styles>,
    pub strings: Arc<SharedStrings>,
    pub date1904: bool,
    iso_date: Arc<Format>,
    iso_time: Arc<Format>,
}

impl Ctx {
    pub(crate) fn new(styles: Arc<Styles>, strings: Arc<SharedStrings>, date1904: bool) -> Self {
        Self {
            styles,
            strings,
            date1904,
            iso_date: Arc::new(Format::compile("yyyy-mm-dd")),
            iso_time: Arc::new(Format::compile("yyyy-mm-dd hh:mm:ss")),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Content<'a> {
    Empty,
    Number(f64),
    Shared(u32),
    Text(&'a [u8]),
    Inline(&'a [u8]),
    Bool(bool),
    Error(&'a [u8]),
    Iso(&'a [u8]),
    /// UTF-16, from a binary workbook, and the same without its upper bytes.
    Wide(&'a [u8]),
    Narrow(&'a [u8]),
    Encoded(&'a [u8], Text),
    /// An error by its number.
    Code(u8),
}

impl<'a> Content<'a> {
    pub(crate) fn of(raw: &RawCell<'a>) -> Self {
        match raw.kind {
            CellType::Number if raw.value.is_empty() => Self::Empty,
            CellType::Number => parse_f64(raw.value).map_or(Self::Text(raw.value), Self::Number),
            CellType::Shared => parse_u32(raw.value.trim_ascii()).map_or(Self::Empty, Self::Shared),
            CellType::Text if raw.value.is_empty() => Self::Empty,
            CellType::Text => Self::Text(raw.value),
            CellType::Inline if !raw.inline.is_empty() => Self::Inline(raw.inline),
            CellType::Inline if !raw.value.is_empty() => Self::Text(raw.value),
            CellType::Inline => Self::Empty,
            CellType::Bool => Self::Bool(matches!(raw.value.trim_ascii(), b"1" | b"true")),
            CellType::Error => Self::Error(raw.value),
            CellType::Date if raw.value.is_empty() => Self::Empty,
            CellType::Date => Self::Iso(raw.value),
        }
    }

    pub(crate) fn kind(&self) -> Kind {
        match self {
            Self::Number(_) | Self::Iso(_) => Kind::Number,
            Self::Bool(_) => Kind::Truth,
            Self::Error(_) | Self::Code(_) => Kind::Error,
            _ => Kind::Text,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    /// Appends the text of a binary workbook as it is.
    pub(crate) fn write_plain(self, out: &mut String) {
        match self {
            Self::Wide(raw) => wide(raw, out),
            Self::Narrow(raw) => narrow(raw, out),
            Self::Encoded(raw, set) => set.write(raw, out),
            Self::Code(code) => out.push_str(error_name(code)),
            _ => {}
        }
    }
}

impl Ctx {
    /// Appends the text the cell shows.
    pub(crate) fn write(
        &self,
        content: Content<'_>,
        style: u32,
        cancel: &Cancel,
        out: &mut String,
    ) -> Result<()> {
        let format = self.styles.format(style);
        match content {
            Content::Empty => {}
            Content::Number(value) => {
                format.number(value, self.date1904, out);
            }
            Content::Shared(id) => {
                if format.has_text_section() {
                    let mut text = String::new();
                    self.strings.get(id, cancel, &mut text)?;
                    format.text(&text, out);
                } else {
                    self.strings.get(id, cancel, out)?;
                }
            }
            Content::Text(raw) | Content::Error(raw) => {
                through_text(format, raw, out, unescape_into)
            }
            Content::Inline(inner) => through_text(format, inner, out, inline_text),
            Content::Wide(_) | Content::Narrow(_) | Content::Encoded(..) => {
                through_text(format, content, out, Content::write_plain);
            }
            Content::Code(_) => content.write_plain(out),
            Content::Bool(truth) => out.push_str(if truth { "TRUE" } else { "FALSE" }),
            Content::Iso(raw) => self.write_iso(raw, format, out),
        }
        Ok(())
    }

    fn write_iso(&self, raw: &[u8], format: &Format, out: &mut String) {
        match parse_iso(raw, self.date1904) {
            Some((serial, has_time)) => {
                if format.is_date() {
                    format.number(serial, self.date1904, out);
                } else if has_time {
                    self.iso_time.number(serial, self.date1904, out);
                } else {
                    self.iso_date.number(serial, self.date1904, out);
                }
            }
            None => unescape_into(raw, out),
        }
    }
}

fn through_text<T>(format: &Format, raw: T, out: &mut String, read: fn(T, &mut String)) {
    if format.has_text_section() {
        let mut text = String::new();
        read(raw, &mut text);
        format.text(&text, out);
    } else {
        read(raw, out);
    }
}

/// `2024-03-09`, `2024-03-09T13:45:10.5Z` and the like, as a serial number.
fn parse_iso(raw: &[u8], date1904: bool) -> Option<(f64, bool)> {
    let text = std::str::from_utf8(raw).ok()?.trim();
    let digits = |from: usize, len: usize| -> Option<u32> {
        let part = text.get(from..from + len)?;
        part.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| part.parse().ok())
            .flatten()
    };
    let (year, month, day) = (digits(0, 4)?, digits(5, 2)?, digits(8, 2)?);
    if text.get(4..5)? != "-" || text.get(7..8)? != "-" {
        return None;
    }
    let mut seconds = 0.0;
    let mut has_time = false;
    if let Some(time) = text
        .get(10..)
        .filter(|rest| rest.len() >= 6 && (rest.starts_with('T') || rest.starts_with(' ')))
    {
        let time = time[1..].trim_end_matches('Z');
        let (hour, minute) = (
            time.get(0..2)?.parse::<u32>().ok()?,
            time.get(3..5)?.parse::<u32>().ok()?,
        );
        let second: f64 = time.get(6..).map_or(Some(0.0), |rest| {
            let rest = rest.split(['+', '-']).next().unwrap_or("");
            if rest.is_empty() {
                Some(0.0)
            } else {
                rest.parse().ok()
            }
        })?;
        seconds = f64::from(hour * 3600 + minute * 60) + second;
        has_time = true;
    }
    let serial = serial_from_civil(i32::try_from(year).ok()?, month, day, seconds, date1904)?;
    Some((serial, has_time))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_dates_become_serials() {
        let (serial, time) = parse_iso(b"2024-03-09T12:00:00Z", false).unwrap();
        assert!(time);
        assert!((serial - 45360.5).abs() < 1e-9, "{serial}");
        assert_eq!(parse_iso(b"1900-01-01", false), Some((1.0, false)));
        assert_eq!(parse_iso(b"1900-03-01", false), Some((61.0, false)));
        assert_eq!(parse_iso(b"1904-01-01", true), Some((0.0, false)));
        assert!(parse_iso(b"not a date", false).is_none());
    }
}
