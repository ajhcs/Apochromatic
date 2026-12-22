//! What the datasets share: how dates, times and numbers are written, and a
//! column of cells made apart from the others.

use std::fmt::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::delimited::{CELL_CHARS, CUT};
use crate::source::Source;
use crate::{Cancel, Error, Kind, Result};

/// Seconds in a day.
pub(crate) const DAY: i64 = 86_400;

pub(crate) const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Year, month and day of a day counted from 1970-01-01, by the calendar of
/// today carried back without limit.
pub(crate) fn civil(days: i64) -> (i64, u32, u32) {
    let days = days.clamp(-1 << 40, 1 << 40) + 719_468;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let rest = day - (365 * year + year / 4 - year / 100);
    let month = (5 * rest + 2) / 153;
    let day = rest - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    (year, month as u32, day as u32)
}

/// The day a date falls on, counted from 1970-01-01.
pub(crate) fn days_of(year: i64, month: u32, day: u32) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let month = i64::from(month);
    let shifted = if month > 2 { month - 3 } else { month + 9 };
    let of_year = (153 * shifted + 2) / 5 + i64::from(day) - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// `2024-03-09`
pub(crate) fn write_date(days: i64, out: &mut String) {
    let (year, month, day) = civil(days);
    let _ = write!(out, "{year:04}-{month:02}-{day:02}");
}

/// `Mar 2024`
pub(crate) fn write_month(year: i64, month: u32, out: &mut String) {
    let _ = write!(out, "{} {year}", MONTHS[month.clamp(1, 12) as usize - 1]);
}

/// `13:45:10`, and the fraction with as many digits as it needs of 3, 6, 9.
pub(crate) fn write_time(seconds: i64, nanos: u32, out: &mut String) {
    let _ = write!(
        out,
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    );
    let _ = if nanos == 0 {
        Ok(())
    } else if nanos.is_multiple_of(1_000_000) {
        write!(out, ".{:03}", nanos / 1_000_000)
    } else if nanos.is_multiple_of(1000) {
        write!(out, ".{:06}", nanos / 1000)
    } else {
        write!(out, ".{nanos:09}")
    };
}

/// The shortest text that reads back as the same number.
pub(crate) fn write_f64(value: f64, out: &mut String) {
    let size = value.abs();
    let _ = if size.is_infinite() {
        out.write_str(if value > 0.0 { "∞" } else { "-∞" })
    } else if size != 0.0 && !(1e-5..1e17).contains(&size) && !value.is_nan() {
        write!(out, "{value:e}")
    } else {
        write!(out, "{value}")
    };
}

/// With `decimals` digits after the point, or more where the number has them,
/// up to the 15 digits a 64-bit float is good for. `group` goes between
/// thousands.
pub(crate) fn write_padded(value: f64, decimals: usize, group: Option<char>, out: &mut String) {
    let size = value.abs();
    if !size.is_finite() || size >= 1e17 || (size != 0.0 && size < 1e-5) {
        return write_f64(value, out);
    }
    // Adding nothing turns -0 into 0.
    let value: f64 = format!("{:.14e}", value + 0.0).parse().unwrap_or(value);
    let start = out.len();
    let _ = write!(out, "{value}");
    let point = out[start..].find('.').map_or(out.len(), |at| start + at);
    if decimals > 0 {
        if point == out.len() {
            out.push('.');
        }
        let have = out.len() - point - 1;
        out.extend(std::iter::repeat_n('0', decimals.saturating_sub(have)));
    }
    if let Some(group) = group {
        let first = start + usize::from(value < 0.0);
        let mut at = point;
        while at > first + 3 {
            at -= 3;
            out.insert(at, group);
        }
    }
}

pub(crate) fn write_f32(value: f32, out: &mut String) {
    let size = value.abs();
    if size.is_infinite() {
        return write_f64(f64::from(value), out);
    }
    let _ = if size != 0.0 && !(1e-5..1e9).contains(&size) && !value.is_nan() {
        write!(out, "{value:e}")
    } else {
        write!(out, "{value}")
    };
}

/// Holds the text from `start` on to the length of a cell.
pub(crate) fn cut(out: &mut String, start: usize) {
    if out.len() - start <= CELL_CHARS {
        return;
    }
    if let Some((at, _)) = out[start..].char_indices().nth(CELL_CHARS) {
        out.truncate(start + at);
        out.push(CUT);
    }
}

/// What to call the one sheet of a file: the file's name without its ending.
pub(crate) fn name_of(path: &Path) -> String {
    path.file_stem()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// As many threads as the other readers use: half the cores, eight at most.
pub(crate) fn workers() -> usize {
    match std::thread::available_parallelism().map_or(1, usize::from) {
        0..=2 => 1,
        cores => (cores / 2).min(8),
    }
}

/// Does `work` for 0 to `count`, on up to `threads` threads at once, and
/// returns the results in order. The first failure ends it.
pub(crate) fn in_parallel<T: Send>(
    count: usize,
    threads: usize,
    cancel: &Cancel,
    work: impl Fn(usize) -> Result<T> + Sync,
) -> Result<Vec<T>> {
    let threads = threads.min(count);
    if threads <= 1 {
        return (0..count)
            .map(|at| cancel.check().and_then(|()| work(at)))
            .collect();
    }
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let turn = || {
        let mut done = Vec::new();
        while !stop.load(Ordering::Relaxed) {
            let at = next.fetch_add(1, Ordering::Relaxed);
            if at >= count {
                break;
            }
            let result = cancel.check().and_then(|()| work(at));
            if result.is_err() {
                stop.store(true, Ordering::Relaxed);
            }
            done.push((at, result));
        }
        done
    };
    let mut all = std::thread::scope(|scope| {
        let others: Vec<_> = (1..threads).map(|_| scope.spawn(turn)).collect();
        let mut all = turn();
        for other in others {
            // A thread that panicked leaves a gap, which is noticed below.
            all.extend(other.join().unwrap_or_default());
        }
        all
    });
    all.sort_by_key(|(at, _)| *at);
    let results: Vec<T> = all
        .into_iter()
        .map(|(_, result)| result)
        .collect::<Result<_>>()?;
    if results.len() == count {
        Ok(results)
    } else {
        Err(Error::Damaged(
            "a part of the file could not be read".into(),
        ))
    }
}

/// Reads a file from front to back in small steps without asking the system
/// for each.
#[derive(Debug, Default)]
pub(crate) struct Window {
    start: u64,
    bytes: Vec<u8>,
}

impl Window {
    /// `size` bytes at `at`; none if the file ends before.
    pub fn get(&mut self, source: &Source, at: u64, size: usize) -> Result<Option<&[u8]>> {
        if at
            .checked_add(size as u64)
            .is_none_or(|end| end > source.len())
        {
            return Ok(None);
        }
        let inside = |window: &Self| {
            let from = usize::try_from(at.checked_sub(window.start)?).ok()?;
            let end = from.checked_add(size)?;
            (end <= window.bytes.len()).then_some(from..end)
        };
        let range = if let Some(range) = inside(self) {
            range
        } else {
            let left = source.len() - at;
            let whole = left.min(size.max(64 << 10) as u64) as usize;
            self.bytes.resize(whole, 0);
            self.start = at;
            source.read_at(at, &mut self.bytes)?;
            0..size
        };
        Ok(Some(&self.bytes[range]))
    }
}

/// Cells of one column, one for each row, to be joined into a block later.
#[derive(Debug, Default)]
pub(crate) struct Strip {
    text: String,
    cells: Vec<(Kind, usize)>,
}

impl Strip {
    /// Adds the next row's cell; `write` appends its text and says its kind.
    pub fn push(&mut self, write: impl FnOnce(&mut String) -> Kind) {
        let start = self.text.len();
        let kind = write(&mut self.text);
        cut(&mut self.text, start);
        self.cells.push((kind, self.text.len()));
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn get(&self, at: usize) -> Option<(Kind, &str)> {
        let &(kind, end) = self.cells.get(at)?;
        let start = at.checked_sub(1).map_or(0, |before| self.cells[before].1);
        Some((kind, &self.text[start..end]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_dates_agree() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(-141_428), (1582, 10, 14));
        assert_eq!(days_of(2024, 2, 29), 19_782);
        for days in (-1_000_000..1_000_000).step_by(997) {
            let (year, month, day) = civil(days);
            assert_eq!(days_of(year, month, day), days);
        }
    }

    #[test]
    fn numbers_are_short_and_exact() {
        let text = |value| {
            let mut out = String::new();
            write_f64(value, &mut out);
            out
        };
        assert_eq!(
            [0.1, 100.0, 1e300, 1.5e-9, -0.5, f64::NAN].map(text),
            ["0.1", "100", "1e300", "1.5e-9", "-0.5", "NaN"]
        );
        let mut out = String::new();
        write_f32(0.1, &mut out);
        write_time(3661, 410_000_000, &mut out);
        assert_eq!(out, "0.101:01:01.410");
    }
}
