//! Stata files, `.dta`, of every version since 1995 or so: 104 to 119 as
//! Stata counts them.
//!
//! Rows are all of one size, so any of them is found at once. The one thing
//! kept elsewhere is long text (strL), of which a row has only the number.
//!
//! Stata has 27 missing values, `.` and `.a` to `.z`. The first is shown as
//! an empty cell and the others by their code or label, all marked missing.

mod header;
mod long;

use std::fmt::Write as _;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use header::{Header, Holds, Shown};
use long::LongTexts;

use crate::records::{RecordSheet, Records, fixed_rows, too_few};
use crate::source::Source;
use crate::values::{
    DAY, days_of, name_of, write_date, write_f32, write_f64, write_month, write_padded, write_time,
};
use crate::{Cancel, Count, Field, Kind, NamedSheet, Result, Row};

/// The day from which Stata counts, 1960-01-01, from 1970-01-01.
const FIRST_DAY: i64 = -3653;
/// The least whole number that is a missing value.
const MISSING: i32 = 2_147_483_621;

/// Opens a Stata file, which holds one sheet.
pub fn open_dta(path: &Path) -> Result<Vec<NamedSheet>> {
    let source = Source::open(path)?;
    let about = header::read(&source)?;
    let long = LongTexts::new(&about);
    let sheet = RecordSheet::new(Dta {
        source,
        about,
        long,
    });
    Ok(vec![NamedSheet {
        name: name_of(path),
        sheet: Arc::new(sheet),
    }])
}

struct Dta {
    source: Source,
    about: Header,
    long: LongTexts,
}

/// A number, or which of the missing values: 0 for `.`, 1 for `.a`.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Value {
    Whole(i32),
    Single(f32),
    Double(f64),
    Missing(i32),
}

impl Dta {
    fn value(&self, holds: Holds, cell: &[u8]) -> Value {
        // Before Stata 8 only the greatest value was missing.
        let old = self.about.version < 113;
        let whole = |value: i32, greatest: i32| {
            // The 27 greatest ones, from `.` up.
            let first = if old { greatest } else { greatest - 26 };
            if value >= first {
                Value::Missing(value - first)
            } else {
                Value::Whole(value)
            }
        };
        let bits = self.about.order.unsigned(cell);
        match holds {
            Holds::Byte => whole(i32::from(bits as u8 as i8), 127),
            Holds::Int => whole(i32::from(bits as u16 as i16), 32_767),
            Holds::Long => whole(bits as u32 as i32, i32::MAX),
            Holds::Float => {
                let bits = bits as u32;
                match bits.checked_sub(0x7F00_0000) {
                    Some(over) if bits < 1 << 31 => Value::Missing((over >> 11).min(26) as i32),
                    _ => Value::Single(f32::from_bits(bits)),
                }
            }
            _ => match bits.checked_sub(0x7FE0_0000_0000_0000) {
                Some(over) if bits < 1 << 63 => Value::Missing((over >> 40).min(26) as i32),
                _ => Value::Double(f64::from_bits(bits)),
            },
        }
    }
}

fn field(variable: &header::Variable) -> Field {
    let kind = match (variable.holds, variable.shown) {
        (Holds::Text(size), _) => format!("text (str{size})"),
        (Holds::LongText, _) => "text (strL)".into(),
        (holds, shown) => {
            let holds = match (shown, holds) {
                (Shown::Day | Shown::Week | Shown::Month | Shown::Quarter | Shown::Half, _) => {
                    "date"
                }
                (Shown::Time | Shown::LeapTime, _) => "date and time",
                (_, Holds::Byte) => "byte",
                (_, Holds::Int) => "int",
                (_, Holds::Long) => "long",
                (_, Holds::Float) => "float",
                _ => "double",
            };
            format!("{holds} ({})", variable.format)
        }
    };
    Field {
        name: variable.name.clone(),
        label: variable.label.clone(),
        kind,
    }
}

impl Records for Dta {
    fn source(&self) -> &Source {
        &self.source
    }

    fn fields(&self) -> Vec<Field> {
        self.about.variables.iter().map(field).collect()
    }

    fn width(&self) -> usize {
        self.about.width
    }

    fn count(&self) -> Count {
        Count::Exact(self.about.rows)
    }

    fn shortfall(&self) -> Option<String> {
        let (rows, said) = (self.about.rows, self.about.said);
        (rows < said && self.about.width > 0).then(|| too_few(rows, said))
    }

    fn rows(
        &self,
        rows: Range<Row>,
        cancel: &Cancel,
        each: &mut dyn FnMut(Row, &[u8]) -> Result<()>,
    ) -> Result<Row> {
        let about = &self.about;
        let rows = rows.start..rows.end.min(about.rows);
        fixed_rows(&self.source, about.data, about.width, rows, cancel, each)
    }

    fn write(&self, column: usize, row: &[u8], out: &mut String) -> Result<Kind> {
        let variable = &self.about.variables[column];
        let end = variable.at + variable.holds.size();
        let cell = row.get(variable.at..end).unwrap_or_default();
        match variable.holds {
            Holds::Text(_) => {
                self.about.text.write(header::until_zero(cell), out);
                return Ok(Kind::Text);
            }
            Holds::LongText => {
                self.long.write(&self.source, &self.about, cell, out)?;
                return Ok(Kind::Text);
            }
            _ => {}
        }
        let value = self.value(variable.holds, cell);
        let code = match value {
            Value::Whole(value) => Some(value),
            Value::Missing(which) => Some(MISSING + which),
            Value::Single(value) => whole(f64::from(value)),
            Value::Double(value) => whole(value),
        };
        let label = code.and_then(|code| variable.labels.as_ref()?.get(&code));
        if let Some(label) = label {
            out.push_str(label);
        }
        Ok(match (value, label) {
            (Value::Missing(which), None) => {
                if which > 0 {
                    out.push('.');
                    out.push(char::from(b'`' + which.min(26) as u8));
                }
                Kind::Missing
            }
            (Value::Missing(_), _) => Kind::Missing,
            (_, Some(_)) => Kind::Text,
            _ => {
                write(value, variable.shown, out);
                Kind::Number
            }
        })
    }
}

fn whole(value: f64) -> Option<i32> {
    let whole = value as i32;
    (f64::from(whole) == value).then_some(whole)
}

fn write(value: Value, shown: Shown, out: &mut String) {
    let number = match value {
        Value::Whole(value) => f64::from(value),
        // The digits the smaller number has, and no more.
        Value::Single(value) => value.to_string().parse().unwrap_or(f64::from(value)),
        Value::Double(value) => value,
        Value::Missing(_) => return,
    };
    let floor = number.floor() as i64;
    // The year, and the part of it, where each has so many parts.
    let year = |parts: i64| 1960 + floor.div_euclid(parts);
    let part = |parts: i64| floor.rem_euclid(parts) + 1;
    // Beyond this it is no date but a number with a wrong format.
    let dated = number.abs() < 1e8;
    let _ = match shown {
        Shown::Fixed(decimals, commas) => {
            let group = commas.then_some(',');
            write_padded(number, usize::from(decimals), group, out);
            Ok(())
        }
        Shown::Day if dated => {
            write_date(FIRST_DAY + floor, out);
            Ok(())
        }
        Shown::Time | Shown::LeapTime if number.abs() < 1e16 => {
            let millis = number.round() as i64;
            let mut seconds = millis.div_euclid(1000);
            if shown == Shown::LeapTime {
                seconds -= leap_seconds(seconds);
            }
            write_date(FIRST_DAY + seconds.div_euclid(DAY), out);
            out.push(' ');
            let nanos = millis.rem_euclid(1000) as u32 * 1_000_000;
            write_time(seconds.rem_euclid(DAY), nanos, out);
            Ok(())
        }
        // Stata's 52nd week lasts until the end of the year.
        Shown::Week if dated => write!(out, "{} W{}", year(52), part(52)),
        Shown::Month if dated => {
            write_month(year(12), part(12) as u32, out);
            Ok(())
        }
        Shown::Quarter if dated => write!(out, "{} Q{}", year(4), part(4)),
        Shown::Half if dated => write!(out, "{} H{}", year(2), part(2)),
        _ => {
            match value {
                Value::Single(value) => write_f32(value, out),
                _ => write_f64(number, out),
            }
            Ok(())
        }
    };
}

/// Seconds put in before the time `at`, which counts them, from 1960.
fn leap_seconds(at: i64) -> i64 {
    // The years with one at the end of June, and at the end of December.
    const JUNE: [i64; 11] = [
        1972, 1981, 1982, 1983, 1985, 1992, 1993, 1994, 1997, 2012, 2015,
    ];
    const DECEMBER: [i64; 16] = [
        1972, 1973, 1974, 1975, 1976, 1977, 1978, 1979, 1987, 1989, 1990, 1995, 1998, 2005, 2008,
        2016,
    ];
    let mut days = [0; 27];
    let june = JUNE.iter().map(|&year| days_of(year, 7, 1));
    let december = DECEMBER.iter().map(|&year| days_of(year + 1, 1, 1));
    for (day, put_in) in days.iter_mut().zip(june.chain(december)) {
        *day = put_in;
    }
    days.sort_unstable();
    let passed = |&(before, day): &(usize, &i64)| at > (day - FIRST_DAY) * DAY + before as i64;
    days.iter().enumerate().take_while(passed).count() as i64
}

#[cfg(test)]
mod tests;
