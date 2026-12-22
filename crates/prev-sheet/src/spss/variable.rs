//! A variable of an SPSS file: its names, how its values are shown, which of
//! them have labels and which stand for a missing answer.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Arc;

use crate::encoding::Text;
use crate::values::{DAY, write_date, write_f64, write_padded, write_time};
use crate::{Field, Kind};

/// Days from 1970-01-01 back to 1582-10-14, where SPSS counts seconds from.
const FIRST_DAY: i64 = -141_428;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// How SPSS shows a number, by its number in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Format {
    pub kind: u8,
    pub width: u8,
    pub decimals: u8,
}

impl Format {
    pub fn from_code(code: i32) -> Self {
        let [decimals, width, kind, _] = code.to_le_bytes();
        Self {
            kind,
            width,
            decimals,
        }
    }

    fn name(self) -> &'static str {
        match self.kind {
            1 => "A",
            2 => "AHEX",
            3 => "COMMA",
            4 => "DOLLAR",
            6 => "IB",
            7 => "PIBHEX",
            8 => "P",
            9 => "PIB",
            10 => "PK",
            11 => "RB",
            12 => "RBHEX",
            15 => "Z",
            16 => "N",
            17 => "E",
            20 => "DATE",
            21 => "TIME",
            22 => "DATETIME",
            23 => "ADATE",
            24 => "JDATE",
            25 => "DTIME",
            26 => "WKDAY",
            27 => "MONTH",
            28 => "MOYR",
            29 => "QYR",
            30 => "WKYR",
            31 => "PCT",
            32 => "DOT",
            33 => "CCA",
            34 => "CCB",
            35 => "CCC",
            36 => "CCD",
            37 => "CCE",
            38 => "EDATE",
            39 => "SDATE",
            40 => "MTIME",
            41 => "YMDHMS",
            _ => "F",
        }
    }

    /// Writes a number that is not missing. Dates are written the way they
    /// are everywhere in the program and not in SPSS's eight ways.
    pub fn write(self, value: f64, out: &mut String) {
        let decimals = usize::from(self.decimals.min(16));
        match self.kind {
            // Beyond this a date is no date: some 300,000 years.
            20..=30 | 38..=41 if value.abs() < 1e13 => self.time(value, out),
            3 => write_padded(value, decimals, Some(','), out),
            4 => {
                out.push_str(if value < 0.0 { "-$" } else { "$" });
                write_padded(value.abs(), decimals, Some(','), out);
            }
            31 => {
                write_padded(value, decimals, None, out);
                out.push('%');
            }
            16 if value >= 0.0 && value.fract() == 0.0 && value < 1e17 => {
                let _ = write!(out, "{:0>1$}", value, usize::from(self.width.min(40)));
            }
            _ => write_padded(value, decimals, None, out),
        }
    }

    fn time(self, value: f64, out: &mut String) {
        // To the billionth, which is finer than SPSS keeps.
        let whole = value.floor();
        let nanos = ((value - whole) * 1e6).round() as u32 * 1000;
        let (seconds, nanos) = (
            whole as i64 + i64::from(nanos == 1_000_000_000),
            nanos % 1_000_000_000,
        );
        let days = seconds.div_euclid(DAY) + FIRST_DAY;
        let of_day = seconds.rem_euclid(DAY);
        let (year, month, _) = crate::values::civil(days);
        let month_name = MONTHS[(month as usize).clamp(1, 12) - 1];
        match self.kind {
            21 | 25 | 40 => {
                // A stretch of time, which may be below nothing or over a day.
                let size = value.abs();
                let mut seconds = size.floor() as i64;
                let nanos = ((size - size.floor()) * 1e6).round() as u32 * 1000;
                if value < 0.0 {
                    out.push('-');
                }
                if self.kind == 25 && seconds >= DAY {
                    let _ = write!(out, "{} ", seconds / DAY);
                    seconds %= DAY;
                }
                write_time(seconds, nanos.min(999_999_000), out);
            }
            22 | 41 => {
                write_date(days, out);
                out.push(' ');
                write_time(of_day, nanos, out);
            }
            26 if (1.0..8.0).contains(&value) => out.push_str(WEEKDAYS[value as usize - 1]),
            27 if (1.0..13.0).contains(&value) => out.push_str(MONTHS[value as usize - 1]),
            26 | 27 => write_f64(value, out),
            28 => {
                let _ = write!(out, "{month_name} {year}");
            }
            29 => {
                let _ = write!(out, "{year} Q{}", month.div_ceil(3));
            }
            30 => {
                let first = crate::values::days_of(year, 1, 1);
                let _ = write!(out, "{year} W{}", (days - first) / 7 + 1);
            }
            _ => write_date(days, out),
        }
    }
}

/// The least and greatest numbers, which SPSS writes for "and everything
/// below" and "and everything above".
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Missing {
    pub range: Option<(f64, f64)>,
    pub numbers: Vec<f64>,
    /// Texts as they are stored, without the spaces at the end.
    pub texts: Vec<Vec<u8>>,
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Labels {
    pub numbers: HashMap<u64, String>,
    pub texts: HashMap<Vec<u8>, String>,
}

/// One key for all the ways to write zero.
pub(super) fn key(value: f64) -> u64 {
    if value == 0.0 { 0 } else { value.to_bits() }
}

pub(super) fn trimmed(text: &[u8]) -> &[u8] {
    let end = text
        .iter()
        .rposition(|&byte| !matches!(byte, b' ' | 0))
        .map_or(0, |at| at + 1);
    &text[..end]
}

#[derive(Debug, Clone, Default)]
pub(super) struct Variable {
    /// The name of eight letters by which parts of the file refer to it.
    pub short: String,
    pub name: String,
    pub label: String,
    /// Bytes of a text, 0 for a number.
    pub width: usize,
    /// Where its value is in a row.
    pub at: usize,
    pub format: Format,
    pub missing: Missing,
    pub labels: Option<Arc<Labels>>,
}

impl Variable {
    pub fn field(&self) -> Field {
        let format = self.format;
        let kind = match (self.width, format.kind) {
            (1.., _) => format!("text (A{})", self.width),
            (_, 20 | 23 | 24 | 28..=30 | 38 | 39) => {
                format!("date ({}{})", format.name(), format.width)
            }
            (_, 22 | 41) => format!("date and time ({}{})", format.name(), format.width),
            (_, 21 | 25 | 40) => format!("time ({}{})", format.name(), format.width),
            _ if format.decimals > 0 => {
                format!(
                    "number ({}{}.{})",
                    format.name(),
                    format.width,
                    format.decimals
                )
            }
            _ => format!("number ({}{})", format.name(), format.width),
        };
        Field {
            name: self.name.clone(),
            label: self.label.clone(),
            kind,
        }
    }

    /// Writes a number; `None` is SPSS's own missing value.
    pub fn number(&self, value: Option<f64>, out: &mut String) -> Kind {
        let Some(value) = value else {
            return Kind::Missing;
        };
        let missing = self.missing.numbers.contains(&value)
            || self
                .missing
                .range
                .is_some_and(|(low, high)| (low..=high).contains(&value));
        let label = self
            .labels
            .as_ref()
            .and_then(|labels| labels.numbers.get(&key(value)));
        match label {
            Some(label) => out.push_str(label),
            None => self.format.write(value, out),
        }
        match (missing, label) {
            (true, _) => Kind::Missing,
            (_, Some(_)) => Kind::Text,
            _ => Kind::Number,
        }
    }

    /// Writes a text. In a row the 255 bytes of each piece of a long one are
    /// followed by a byte that is not used.
    pub fn text(&self, row: &[u8], encoding: Text, out: &mut String) -> Kind {
        let stored = row.get(self.at..).unwrap_or_default();
        let bytes: Cow<'_, [u8]> = if self.width <= 255 {
            stored.get(..self.width).unwrap_or(stored).into()
        } else {
            let mut whole = Vec::with_capacity(self.width);
            for piece in stored.chunks(256) {
                let left = self.width - whole.len();
                whole.extend_from_slice(&piece[..piece.len().min(255).min(left)]);
                if whole.len() == self.width {
                    break;
                }
            }
            whole.into()
        };
        let bytes = trimmed(&bytes);
        let label = self
            .labels
            .as_ref()
            .and_then(|labels| labels.texts.get(bytes));
        match label {
            Some(label) => out.push_str(label),
            None => encoding.write(bytes, out),
        }
        if self.missing.texts.iter().any(|missing| missing == bytes) {
            Kind::Missing
        } else {
            Kind::Text
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(kind: u8, decimals: u8, value: f64) -> String {
        let mut out = String::new();
        Format {
            kind,
            width: 8,
            decimals,
        }
        .write(value, &mut out);
        out
    }

    #[test]
    fn numbers_follow_their_format_and_lose_nothing() {
        assert_eq!(shown(5, 2, 3.0), "3.00");
        assert_eq!(shown(5, 0, 3.7), "3.7");
        assert_eq!(shown(5, 2, 0.125), "0.125");
        assert_eq!(shown(3, 1, -1234567.5), "-1,234,567.5");
        assert_eq!(shown(4, 2, -5.0), "-$5.00");
        assert_eq!(shown(31, 1, 12.5), "12.5%");
        assert_eq!(shown(16, 0, 42.0), "00000042");
        assert_eq!(shown(5, 2, 1e200), "1e200");
    }

    #[test]
    fn dates_are_written_one_way() {
        let day = 86_400.0 * (141_428 + 19_791) as f64;
        assert_eq!(shown(20, 0, day), "2024-03-09");
        assert_eq!(shown(22, 0, day + 3661.5), "2024-03-09 01:01:01.500");
        assert_eq!(shown(28, 0, day), "Mar 2024");
        assert_eq!(shown(29, 0, day), "2024 Q1");
        assert_eq!(shown(30, 0, day), "2024 W10");
        assert_eq!(shown(21, 0, -90_061.0), "-25:01:01");
        assert_eq!(shown(25, 0, 90_061.0), "1 01:01:01");
        assert_eq!(shown(26, 0, 1.0), "Sunday");
        assert_eq!(shown(22, 0, 59.999_999_9), "1582-10-14 00:01:00");
        for value in [f64::NAN, f64::INFINITY, -1e300, 1e12] {
            for kind in 0..=45 {
                shown(kind, 255, value);
            }
        }
    }
}
