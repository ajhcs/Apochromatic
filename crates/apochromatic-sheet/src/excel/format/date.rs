//! Dates and times from serial numbers, in Excel's way, including its day 60,
//! 29 February 1900, which never was.

use std::fmt::Write;

use super::lex::Tok;

#[derive(Debug, Clone)]
enum Op {
    Lit(Box<str>),
    /// 2 or 4 digits.
    Year(u8),
    Month(u8),
    Day(u8),
    Hour(u8),
    Minute(u8),
    Second(u8),
    Sub(u8),
    AmPm(u8),
    Elapsed(u8, u8),
    EraName(u8),
    EraYear,
    JaWeekday(u8),
}

#[derive(Debug, Clone)]
pub(super) struct Date {
    ops: Vec<Op>,
    sub: u8,
    twelve: bool,
    japanese: bool,
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const JA_DAYS: [&str; 7] = ["日", "月", "火", "水", "木", "金", "土"];

/// Start of each era, newest first, and its names.
type EraRow = ((i32, u32, u32), &'static str, &'static str, &'static str);
const ERAS: [EraRow; 5] = [
    ((2019, 5, 1), "令和", "令", "R"),
    ((1989, 1, 8), "平成", "平", "H"),
    ((1926, 12, 25), "昭和", "昭", "S"),
    ((1912, 7, 30), "大正", "大", "T"),
    ((1868, 1, 25), "明治", "明", "M"),
];

impl Date {
    pub(super) fn new(toks: &[Tok], japanese: bool) -> Self {
        // `m` is minutes next to hours or seconds, and a month otherwise.
        let significant: Vec<usize> = toks
            .iter()
            .enumerate()
            .filter(|(_, tok)| !matches!(tok, Tok::Lit(_)))
            .map(|(at, _)| at)
            .collect();
        let minutes = |at: usize| {
            let Some(place) = significant.iter().position(|&i| i == at) else {
                return false;
            };
            let before = place.checked_sub(1).map(|p| &toks[significant[p]]);
            let after = significant.get(place + 1).map(|&i| &toks[i]);
            matches!(before, Some(Tok::Hour(_) | Tok::Elapsed(b'h', _)))
                || matches!(after, Some(Tok::Second(_) | Tok::Elapsed(b's', _)))
        };
        let mut ops = Vec::with_capacity(toks.len());
        let (mut sub, mut twelve) = (0, false);
        for (at, tok) in toks.iter().enumerate() {
            ops.push(match tok {
                Tok::Lit(text) => Op::Lit(text.as_str().into()),
                Tok::Year(n) => Op::Year(if *n <= 2 { 2 } else { 4 }),
                Tok::Month(n) if minutes(at) => Op::Minute(*n),
                Tok::Month(n) => Op::Month(*n),
                Tok::Day(n) => Op::Day(*n),
                Tok::Hour(n) => Op::Hour(*n),
                Tok::Second(n) => Op::Second(*n),
                Tok::Sub(n) => {
                    sub = sub.max(*n);
                    Op::Sub(*n)
                }
                Tok::AmPm(kind) => {
                    twelve = true;
                    Op::AmPm(*kind)
                }
                Tok::Elapsed(kind, n) => Op::Elapsed(*kind, *n),
                Tok::EraName(n) => Op::EraName(*n),
                Tok::EraYear => Op::EraYear,
                Tok::JaWeekday(n) => Op::JaWeekday(*n),
                Tok::Point => Op::Lit(".".into()),
                Tok::Comma => Op::Lit(",".into()),
                Tok::Slash => Op::Lit("/".into()),
                _ => continue,
            });
        }
        Self {
            ops,
            sub,
            twelve,
            japanese,
        }
    }

    pub(super) fn write(&self, serial: f64, date1904: bool, out: &mut String) {
        let last = if date1904 {
            2_957_003.0
        } else {
            super::LAST_SERIAL
        };
        if serial.is_nan() || serial < 0.0 || serial.floor() > last {
            out.push_str("########");
            return;
        }
        let mut day = serial.floor() as i64;
        let frac = serial - day as f64;
        let (mut secs, millis) = if self.sub > 0 {
            let total = (frac * 86_400_000.0).round() as i64;
            (total / 1000, total % 1000)
        } else {
            ((frac * 86_400.0).round() as i64, 0)
        };
        if secs >= 86_400 {
            day += 1;
            secs -= 86_400;
        }
        let (hour, minute, second) = (secs / 3600, secs / 60 % 60, secs % 60);
        let (year, month, mday, weekday) = civil(if date1904 { day + 1462 } else { day });
        for op in &self.ops {
            match op {
                Op::Lit(text) => out.push_str(text),
                Op::Year(2) => {
                    let _ = write!(out, "{:02}", year.rem_euclid(100));
                }
                Op::Year(_) => {
                    let _ = write!(out, "{year:04}");
                }
                Op::Month(1) => {
                    let _ = write!(out, "{month}");
                }
                Op::Month(2) => {
                    let _ = write!(out, "{month:02}");
                }
                Op::Month(n) => {
                    let name = MONTHS.get(month as usize - 1).copied().unwrap_or("");
                    match n {
                        3 => out.push_str(name.get(..3).unwrap_or(name)),
                        4 => out.push_str(name),
                        _ => out.push_str(name.get(..1).unwrap_or(name)),
                    }
                }
                Op::Day(1) => {
                    let _ = write!(out, "{mday}");
                }
                Op::Day(2) => {
                    let _ = write!(out, "{mday:02}");
                }
                Op::Day(n) => {
                    let name = DAYS.get(weekday as usize).copied().unwrap_or("");
                    out.push_str(if *n == 3 {
                        name.get(..3).unwrap_or(name)
                    } else {
                        name
                    });
                }
                Op::Hour(n) => {
                    let hour = if self.twelve {
                        if hour % 12 == 0 { 12 } else { hour % 12 }
                    } else {
                        hour
                    };
                    let _ = if *n >= 2 {
                        write!(out, "{hour:02}")
                    } else {
                        write!(out, "{hour}")
                    };
                }
                Op::Minute(n) => {
                    let _ = if *n >= 2 {
                        write!(out, "{minute:02}")
                    } else {
                        write!(out, "{minute}")
                    };
                }
                Op::Second(n) => {
                    let _ = if *n >= 2 {
                        write!(out, "{second:02}")
                    } else {
                        write!(out, "{second}")
                    };
                }
                Op::Sub(n) => {
                    let digits = format!("{millis:03}");
                    out.push('.');
                    out.push_str(digits.get(..usize::from(*n)).unwrap_or(&digits));
                }
                Op::AmPm(kind) => {
                    let pm = hour >= 12;
                    out.push_str(match (kind, pm) {
                        (0, false) => "AM",
                        (0, true) => "PM",
                        (1, false) => "am",
                        (1, true) => "pm",
                        (2, false) => "A",
                        (2, true) => "P",
                        (_, false) => "a",
                        (_, true) => "p",
                    });
                }
                Op::Elapsed(kind, width) => {
                    let total = match kind {
                        b'h' => day * 24 + hour,
                        b'm' => (day * 24 + hour) * 60 + minute,
                        _ => ((day * 24 + hour) * 60 + minute) * 60 + second,
                    };
                    let _ = write!(out, "{total:0width$}", width = usize::from(*width));
                }
                Op::EraName(n) => {
                    if let Some((names, _)) = era(year, month, mday) {
                        out.push_str(match n {
                            1 => names.2,
                            2 => names.1,
                            _ => names.0,
                        });
                    }
                }
                Op::EraYear => {
                    let shown = era(year, month, mday).map_or(year, |(_, start)| year - start + 1);
                    let _ = write!(out, "{shown}");
                }
                Op::JaWeekday(n) => {
                    let name = JA_DAYS.get(weekday as usize).copied().unwrap_or("");
                    out.push_str(name);
                    if *n >= 4 {
                        out.push_str("曜日");
                    }
                }
            }
        }
        let _ = self.japanese;
    }
}

fn era(
    year: i32,
    month: u32,
    day: u32,
) -> Option<((&'static str, &'static str, &'static str), i32)> {
    ERAS.iter()
        .find(|(start, ..)| (year, month, day) >= *start)
        .map(|(start, long, short, letter)| ((*long, *short, *letter), start.0))
}

/// Year, month, day and weekday (0 is Sunday) of an Excel day number in the
/// 1900 system.
fn civil(serial: i64) -> (i32, u32, u32, u32) {
    let weekday = (serial - 1).rem_euclid(7) as u32;
    match serial {
        ..=0 => (1900, 1, 0, weekday),
        60 => (1900, 2, 29, weekday),
        1..=59 => {
            let (y, m, d) = from_days(serial - 25_568);
            (y, m, d, weekday)
        }
        _ => {
            let (y, m, d) = from_days(serial - 25_569);
            (y, m, d, weekday)
        }
    }
}

/// Days since 1970-01-01 to a calendar date, for any date of the Gregorian
/// calendar.
fn from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = (year_of_era + era * 400 + i64::from(month <= 2)) as i32;
    (year, month, day)
}

/// Excel's serial number for a date and time, for ISO dates in cells.
pub(crate) fn serial_from_civil(
    year: i32,
    month: u32,
    day: u32,
    seconds: f64,
    date1904: bool,
) -> Option<f64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || !(1900..=9999).contains(&year) {
        return None;
    }
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (i64::from(month) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let mut serial = days + 25_569;
    if serial < 61 {
        serial -= 1;
    }
    if date1904 {
        serial -= 1462;
    }
    Some(serial as f64 + seconds / 86_400.0)
}
