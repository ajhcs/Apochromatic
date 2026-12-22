//! How numbers, dates and durations are written out.

use std::fmt::Write;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FormatKind {
    #[default]
    Automatic,
    Truth,
    Decimal,
    Currency,
    Percent,
    Scientific,
    Text,
    Date,
    Fraction,
    Checkbox,
    Rating,
    Duration,
    Base,
    CustomNumber,
    CustomText,
    CustomDate,
}

/// The mark a custom format puts where the text of the cell goes.
const ENTERED: char = '\u{e421}';

#[derive(Debug, Clone, PartialEq)]
pub struct Format {
    pub kind: FormatKind,
    /// `None` shows as many as there are.
    pub decimals: Option<usize>,
    pub currency: Arc<str>,
    /// 0 a minus, 1 red, 2 brackets, 3 red brackets.
    pub negative: u8,
    pub thousands: bool,
    pub accounting: bool,
    pub base: u32,
    pub places: usize,
    /// Below zero, the most digits of the denominator; above, the
    /// denominator.
    pub fraction: i32,
    /// An ICU pattern, or the pattern of a custom number or text.
    pub pattern: Arc<str>,
    /// 0 `1:02`, 1 `1h 2m`, 2 `1 hour 2 minutes`.
    pub duration: u8,
    /// Units from 1 for weeks to 32 for milliseconds; 0 as the value needs.
    pub largest: u32,
    pub smallest: u32,
    pub scale: f64,
    /// Places before the point always filled, and how many with zeros.
    pub width: (usize, usize),
    /// The same after the point.
    pub filled: (usize, usize),
    /// Other patterns, for numbers that compare to a value as said.
    pub cases: Vec<(Compare, f64, Arc<Format>)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compare {
    Equal,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

impl Default for Format {
    fn default() -> Self {
        Self {
            kind: FormatKind::Automatic,
            decimals: None,
            currency: "".into(),
            negative: 0,
            thousands: false,
            accounting: false,
            base: 10,
            places: 0,
            fraction: -1,
            pattern: "".into(),
            duration: 1,
            largest: 0,
            smallest: 0,
            scale: 1.0,
            width: (0, 0),
            filled: (0, 0),
            cases: Vec::new(),
        }
    }
}

fn currency_sign(code: &str) -> &str {
    match code {
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" => "¥",
        "CNY" => "CN¥",
        "INR" => "₹",
        "KRW" => "₩",
        "AUD" => "A$",
        "CAD" => "CA$",
        "NZD" => "NZ$",
        "HKD" => "HK$",
        "BRL" => "R$",
        "MXN" => "MX$",
        "ILS" => "₪",
        "VND" => "₫",
        "TWD" => "NT$",
        code => code,
    }
}

/// The digits of `value`, which is not negative, with `decimals` places.
fn digits(value: f64, decimals: usize) -> String {
    // Halves go up, as people expect of 0.125 to two places; the nearest
    // binary number may lie just under.
    let decimals = decimals.min(30);
    let nudged = value * (1.0 + 4.0 * f64::EPSILON);
    format!("{nudged:.decimals$}")
}

fn group(whole: &str, out: &mut String) {
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
}

/// A number with as many places as it has, up to what is meaningful.
pub fn automatic(value: f64, thousands: bool, out: &mut String) {
    if !value.is_finite() {
        out.push_str(if value.is_nan() { "–" } else { "∞" });
        return;
    }
    let size = value.abs();
    if value < 0.0 {
        out.push('-');
    }
    if size >= 1e15 || (size > 0.0 && size < 1e-9) {
        let text = format!("{size:.9e}");
        let (digits, power) = text.split_once('e').unwrap_or((&text, "0"));
        out.push_str(digits.trim_end_matches('0').trim_end_matches('.'));
        let _ = write!(out, "E{:+}", power.parse::<i32>().unwrap_or(0));
        return;
    }
    let whole = if size >= 1.0 {
        size.log10() as usize + 1
    } else {
        0
    };
    let text = digits(size, 15usize.saturating_sub(whole).min(13));
    let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
    if thousands {
        group(whole, out);
    } else {
        out.push_str(whole);
    }
    let part = part.trim_end_matches('0');
    if !part.is_empty() {
        out.push('.');
        out.push_str(part);
    }
}

impl Format {
    pub fn is_checkbox(&self) -> bool {
        self.kind == FormatKind::Checkbox
    }

    /// Whether a number below zero is red.
    pub fn reddens(&self) -> bool {
        self.negative & 1 == 1
    }

    pub fn number(&self, value: f64, out: &mut String) {
        match self.kind {
            FormatKind::Percent => {
                self.signed(value * 100.0, out, |size, out| {
                    self.plain(size, out);
                    out.push('%');
                });
            }
            FormatKind::Currency => {
                let sign = currency_sign(&self.currency);
                self.signed(value, out, |size, out| {
                    out.push_str(sign);
                    if self.accounting {
                        out.push(' ');
                    } else if sign.len() == 3 && sign.chars().all(|c| c.is_ascii_alphabetic()) {
                        out.push('\u{a0}');
                    }
                    self.plain(size, out);
                });
            }
            FormatKind::Scientific => self.scientific(value, out),
            FormatKind::Fraction => self.signed(value, out, |size, out| self.parts(size, out)),
            FormatKind::Base => self.based(value, out),
            FormatKind::Rating => {
                let stars = value.round().clamp(0.0, 5.0) as usize;
                out.extend(std::iter::repeat_n('★', stars));
                out.extend(std::iter::repeat_n('☆', 5 - stars));
            }
            FormatKind::CustomNumber => self.custom(value, out),
            FormatKind::Date | FormatKind::CustomDate => self.date(value, out),
            FormatKind::Duration => self.duration(value, out),
            _ => self.signed(value, out, |size, out| self.plain(size, out)),
        }
    }

    fn signed(&self, value: f64, out: &mut String, write: impl FnOnce(f64, &mut String)) {
        let at = out.len();
        write(value.abs(), out);
        let shows = out[at..].chars().any(|c| ('1'..='9').contains(&c));
        if value < 0.0 && shows {
            match self.negative {
                0 => out.insert(at, '-'),
                1 => {}
                _ => {
                    out.insert(at, '(');
                    out.push(')');
                }
            }
        }
    }

    fn plain(&self, value: f64, out: &mut String) {
        match self.decimals {
            Some(decimals) if value.is_finite() && value < 1e21 => {
                let text = digits(value, decimals);
                let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
                if self.thousands {
                    group(whole, out);
                } else {
                    out.push_str(whole);
                }
                if !part.is_empty() {
                    out.push('.');
                    out.push_str(part);
                }
            }
            _ => automatic(value, self.thousands, out),
        }
    }

    fn scientific(&self, value: f64, out: &mut String) {
        if !value.is_finite() {
            return automatic(value, false, out);
        }
        let text = format!("{value:.*e}", self.decimals.unwrap_or(5).min(30));
        let (digits, power) = text.split_once('e').unwrap_or((&text, "0"));
        if self.decimals.is_none() && digits.contains('.') {
            out.push_str(digits.trim_end_matches('0').trim_end_matches('.'));
        } else {
            out.push_str(digits);
        }
        let _ = write!(out, "E{:+}", power.parse::<i32>().unwrap_or(0));
    }

    fn parts(&self, value: f64, out: &mut String) {
        if !value.is_finite() || value >= 1e15 {
            return automatic(value, false, out);
        }
        let mut whole = value.floor();
        let rest = value - whole;
        let (mut top, bottom) = if self.fraction > 0 {
            let bottom = f64::from(self.fraction);
            ((rest * bottom).round(), bottom)
        } else {
            let most = 10i64.pow(self.fraction.unsigned_abs().clamp(1, 3)) - 1;
            nearest(rest, most)
        };
        if top >= bottom {
            whole += 1.0;
            top = 0.0;
        }
        if whole > 0.0 || top == 0.0 {
            let _ = write!(out, "{whole}");
        }
        if top > 0.0 {
            if whole > 0.0 {
                out.push(' ');
            }
            let _ = write!(out, "{top}/{bottom}");
        }
    }

    fn based(&self, value: f64, out: &mut String) {
        let base = self.base.clamp(2, 36);
        let rounded = value.round();
        if !rounded.is_finite() || rounded.abs() > 9e18 {
            return automatic(value, false, out);
        }
        let mut left = rounded.abs() as u64;
        let mut text = Vec::new();
        while left > 0 || text.is_empty() {
            let digit = char::from_digit((left % u64::from(base)) as u32, base).unwrap_or('0');
            text.push(digit.to_ascii_uppercase());
            left /= u64::from(base);
        }
        while text.len() < self.places.min(64) {
            text.push('0');
        }
        if rounded < 0.0 {
            out.push('-');
        }
        out.extend(text.iter().rev());
    }

    /// A pattern such as `#,##0.00` with other text around it.
    fn custom(&self, value: f64, out: &mut String) {
        for (compare, limit, format) in &self.cases {
            let holds = match compare {
                Compare::Equal => value == *limit,
                Compare::Less => value < *limit,
                Compare::LessOrEqual => value <= *limit,
                Compare::Greater => value > *limit,
                Compare::GreaterOrEqual => value >= *limit,
            };
            if holds {
                return format.custom(value, out);
            }
        }
        let pattern = &*self.pattern;
        // The digits are the first run of their marks outside quotes.
        let mut quoted = false;
        let mut span: Option<(usize, usize)> = None;
        for (at, c) in pattern.char_indices() {
            if c == '\'' {
                quoted = !quoted;
            }
            if !quoted && matches!(c, '#' | '0' | '.' | ',') {
                match &mut span {
                    None => span = Some((at, at + 1)),
                    Some((_, end)) if *end == at => *end = at + 1,
                    Some(_) => {}
                }
            }
        }
        let Some((from, to)) = span.filter(|&(a, b)| pattern[a..b].contains(['#', '0'])) else {
            return literal(pattern, &self.currency, out);
        };
        let (_, part) = pattern[from..to]
            .split_once('.')
            .unwrap_or((&pattern[from..to], ""));
        let percent = if pattern[to..].contains('%') {
            100.0
        } else {
            1.0
        };
        let value = value * percent * self.scale;
        if !value.is_finite() {
            return automatic(value, false, out);
        }
        if value < 0.0 {
            out.push('-');
        }
        literal(&pattern[..from], &self.currency, out);
        let places = part.chars().filter(|c| matches!(c, '#' | '0')).count();
        let text = digits(value.abs(), places);
        let (number, fraction) = text.split_once('.').unwrap_or((&text, ""));
        let bare = pattern[from..to].starts_with('.');
        // Without places before the point, those after it are never spaces,
        // and there is at least one.
        let zeros = if bare {
            self.filled.0.max(1)
        } else {
            self.filled.1
        };
        let kept = fraction.trim_end_matches('0').len();
        let end = kept.max(zeros).min(fraction.len());
        // Zero alone gives way to the spaces its place is filled with.
        let spaced = self.width.0 > 0 || self.filled.0 > self.filled.1;
        let number = if number == "0" && spaced { "" } else { number };
        let mut shown = String::new();
        let zeros = self.width.1.min(64).saturating_sub(number.len());
        let padded: String = std::iter::repeat_n('0', zeros)
            .chain(number.chars())
            .collect();
        let mut places = self.width.0.min(64);
        if self.thousands {
            group(&padded, &mut shown);
            places += places.saturating_sub(1) / 3;
        } else {
            shown.push_str(&padded);
        }
        let missing = places.saturating_sub(shown.len());
        out.extend(std::iter::repeat_n(' ', missing));
        out.push_str(&shown);
        if end > 0 || self.filled.0 > 0 {
            out.push('.');
            out.push_str(&fraction[..end]);
            let spaces = self.filled.0.min(64).saturating_sub(end);
            out.extend(std::iter::repeat_n(' ', spaces));
        }
        literal(&pattern[to..], &self.currency, out);
    }

    pub fn text(&self, text: &str, out: &mut String) {
        if self.kind != FormatKind::CustomText || !self.pattern.contains(ENTERED) {
            out.push_str(text);
            return;
        }
        for (index, part) in self.pattern.split(ENTERED).enumerate() {
            if index > 0 {
                out.push_str(text);
            }
            literal(part, "", out);
        }
    }

    pub fn date(&self, seconds: f64, out: &mut String) {
        let pattern = if self.pattern.is_empty() {
            "d MMM y"
        } else {
            &self.pattern
        };
        date(seconds, pattern, out);
    }

    pub fn duration(&self, seconds: f64, out: &mut String) {
        const UNITS: [(u32, u64, &str, &str); 6] = [
            (1, 604_800_000, "w", "week"),
            (2, 86_400_000, "d", "day"),
            (4, 3_600_000, "h", "hour"),
            (8, 60_000, "m", "minute"),
            (16, 1000, "s", "second"),
            (32, 1, "ms", "millisecond"),
        ];
        if !seconds.is_finite() || seconds.abs() > 1e15 {
            return automatic(seconds, false, out);
        }
        let mut left = (seconds.abs() * 1000.0).round() as u64;
        if seconds < 0.0 && left > 0 {
            out.push('-');
        }
        // The units that have something in them.
        let mut parts = left;
        let mut needed: Option<(usize, usize)> = None;
        for (index, unit) in UNITS.iter().enumerate() {
            if parts / unit.1 > 0 {
                needed = Some((needed.map_or(index, |n| n.0), index));
            }
            parts %= unit.1;
        }
        let needed = needed.unwrap_or((4, 4));
        let place = |unit: u32| UNITS.iter().position(|u| u.0 == unit);
        let first = place(self.largest).unwrap_or(needed.0);
        let last = place(self.smallest).unwrap_or(needed.1).max(first);
        for (index, (_, size, short, long)) in UNITS.iter().enumerate() {
            if !(first..=last).contains(&index) {
                continue;
            }
            let count = left / size;
            left %= size;
            if self.duration == 0 {
                if index > first {
                    out.push(if index == 5 { '.' } else { ':' });
                }
                let width = match index {
                    5 => 3,
                    _ if index == first => 1,
                    _ => 2,
                };
                let _ = write!(out, "{count:0width$}");
                continue;
            }
            if index > first {
                out.push(' ');
            }
            let _ = if self.duration == 1 {
                write!(out, "{count}{short}")
            } else {
                write!(out, "{count} {long}{}", if count == 1 { "" } else { "s" })
            };
        }
    }
}

/// The fraction nearest `value`, from 0 to 1, with a denominator up to `most`.
fn nearest(value: f64, most: i64) -> (f64, f64) {
    let mut best = (value.round(), 1.0);
    let mut distance = (value - best.0).abs();
    for bottom in 2..=most {
        let bottom = bottom as f64;
        let top = (value * bottom).round();
        let off = (value - top / bottom).abs();
        if off + 1e-12 < distance {
            (best, distance) = ((top, bottom), off);
        }
    }
    best
}

/// Text of a pattern without its quotes.
fn literal(text: &str, currency: &str, out: &mut String) {
    let mut letters = text.chars().peekable();
    while let Some(c) = letters.next() {
        match c {
            '\'' if letters.next_if_eq(&'\'').is_some() => out.push('\''),
            '\'' => {}
            '¤' => out.push_str(currency_sign(currency)),
            c => out.push(c),
        }
    }
}

/// The day of a count of days since 1 January 1970, as year, month and day.
fn civil(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day = shifted.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let in_year = day - (365 * year + year / 4 - year / 100);
    let month = (5 * in_year + 2) / 153;
    let day = (in_year - (153 * month + 2) / 5 + 1) as u32;
    let month = if month < 10 { month + 3 } else { month - 9 } as u32;
    (year + era * 400 + i64::from(month <= 2), month, day)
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

fn name(names: &[&'static str], at: usize, count: usize) -> &'static str {
    let name = names.get(at).copied().unwrap_or_default();
    let length = match count {
        4 => name.len(),
        5 => 1,
        6 => 2,
        _ => 3,
    };
    &name[..length.min(name.len())]
}

/// `seconds` since the start of 2001 in an ICU pattern.
pub fn date(seconds: f64, pattern: &str, out: &mut String) {
    if !seconds.is_finite() || seconds.abs() > 3e12 {
        return;
    }
    let millis = (seconds * 1000.0).round() as i64;
    let total = millis.div_euclid(1000);
    let days = total.div_euclid(86_400) + 11_323;
    let clock = total.rem_euclid(86_400);
    let (hour, minute, second) = (clock / 3600, clock / 60 % 60, clock % 60);
    let (year, month, day) = civil(days);
    let weekday = (days + 4).rem_euclid(7) as usize;
    let mut letters = pattern.chars().peekable();
    while let Some(c) = letters.next() {
        if c == '\'' {
            if letters.next_if_eq(&'\'').is_some() {
                out.push('\'');
                continue;
            }
            while let Some(c) = letters.next() {
                if c != '\'' {
                    out.push(c);
                } else if letters.next_if_eq(&'\'').is_some() {
                    out.push('\'');
                } else {
                    break;
                }
            }
            continue;
        }
        if !c.is_ascii_alphabetic() {
            out.push(c);
            continue;
        }
        let mut count = 1;
        while letters.next_if_eq(&c).is_some() {
            count += 1;
        }
        let width = count.min(9);
        let number = match c {
            'y' | 'Y' | 'u' if count == 2 => year.rem_euclid(100),
            'y' | 'Y' | 'u' => year,
            'M' | 'L' if count <= 2 => i64::from(month),
            'd' => i64::from(day),
            'D' => days - days_before(year),
            'h' => (hour + 11) % 12 + 1,
            'H' => hour,
            'k' => (hour + 23) % 24 + 1,
            'K' => hour % 12,
            'm' => minute,
            's' => second,
            'Q' | 'q' if count <= 2 => i64::from(month - 1) / 3 + 1,
            'W' | 'F' => i64::from(day.div_ceil(7)),
            'w' => (days - days_before(year) + 6) / 7,
            _ => {
                match c {
                    'M' | 'L' => out.push_str(name(&MONTHS, month as usize - 1, count)),
                    'E' | 'c' | 'e' => out.push_str(name(&DAYS, weekday, count)),
                    'a' => out.push_str(if hour < 12 { "AM" } else { "PM" }),
                    'S' => {
                        let text = format!("{:03}000000", millis.rem_euclid(1000));
                        out.push_str(&text[..width.min(text.len())]);
                    }
                    'Q' | 'q' if count == 3 => {
                        let _ = write!(out, "Q{}", month.div_ceil(3));
                    }
                    'Q' | 'q' if count <= 2 => {
                        const QUARTERS: [&str; 4] = ["1st", "2nd", "3rd", "4th"];
                        out.push_str(QUARTERS[(month as usize).div_ceil(3) - 1]);
                        out.push_str(" quarter");
                    }
                    'G' => out.push_str(if year > 0 { "AD" } else { "BC" }),
                    _ => {}
                }
                continue;
            }
        };
        let _ = write!(out, "{number:0width$}");
    }
}

/// Days from 1970 to the day before `year` starts.
fn days_before(year: i64) -> i64 {
    let past = year - 1;
    past * 365 + past.div_euclid(4) - past.div_euclid(100) + past.div_euclid(400) - 719_163
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(format: &Format, value: f64) -> String {
        let mut out = String::new();
        format.number(value, &mut out);
        out
    }

    fn of(kind: FormatKind) -> Format {
        Format {
            kind,
            ..Format::default()
        }
    }

    #[test]
    fn custom_patterns_fill_places_with_zeros_or_spaces() {
        let make = |pattern: &str, width, filled, thousands| Format {
            kind: FormatKind::CustomNumber,
            pattern: pattern.into(),
            width,
            filled,
            thousands,
            ..Format::default()
        };
        assert_eq!(number(&make(".#", (0, 0), (0, 0), false), 23.0), "23.0");
        assert_eq!(number(&make("#.##", (0, 0), (0, 0), false), 0.23), "0.23");
        assert_eq!(number(&make("#.00", (0, 0), (2, 2), false), 2.3), "2.30");
        assert_eq!(number(&make("0,000", (4, 0), (0, 0), true), 23.0), "   23");
        assert_eq!(number(&make("0,000", (4, 4), (0, 0), true), 23.0), "0,023");
        assert_eq!(
            number(&make("#.0000", (0, 0), (4, 0), false), 0.23),
            ".23  "
        );
    }

    #[test]
    fn numbers_without_a_format_show_what_they_have() {
        let show = |value| number(&Format::default(), value);
        assert_eq!(show(0.1 + 0.2), "0.3");
        assert_eq!(show(-1234.5), "-1234.5");
        assert_eq!(show(1e20), "1E+20");
        assert_eq!(show(0.0), "0");
    }

    #[test]
    fn money_percents_and_brackets() {
        let mut money = of(FormatKind::Currency);
        money.currency = "EUR".into();
        money.decimals = Some(2);
        money.thousands = true;
        money.negative = 2;
        assert_eq!(number(&money, -2575.9), "(€2,575.90)");
        let mut percent = of(FormatKind::Percent);
        percent.decimals = Some(1);
        assert_eq!(number(&percent, 0.125), "12.5%");
        let mut rounded = of(FormatKind::Decimal);
        rounded.decimals = Some(0);
        assert_eq!(number(&rounded, -0.2), "0");
    }

    #[test]
    fn fractions_and_bases() {
        let mut parts = of(FormatKind::Fraction);
        assert_eq!(number(&parts, 1.75), "1 3/4");
        parts.fraction = 8;
        assert_eq!(number(&parts, 0.5), "4/8");
        let mut hex = of(FormatKind::Base);
        hex.base = 16;
        hex.places = 4;
        assert_eq!(number(&hex, 255.0), "00FF");
    }

    #[test]
    fn dates_in_patterns() {
        let mut out = String::new();
        // 29 February 2020, 15:04:05.
        date(604_681_445.0, "EEEE, d MMM yyyy 'at' h:mm:ss a", &mut out);
        assert_eq!(out, "Saturday, 29 Feb 2020 at 3:04:05 PM");
        out.clear();
        date(-1.0, "dd/MM/yy HH:mm D", &mut out);
        assert_eq!(out, "31/12/00 23:59 366");
    }

    #[test]
    fn durations_by_their_units() {
        let show = |duration, largest, smallest, seconds| {
            let mut out = String::new();
            let format = Format {
                duration,
                largest,
                smallest,
                ..Format::default()
            };
            format.duration(seconds, &mut out);
            out
        };
        assert_eq!(show(0, 4, 16, 3725.0), "1:02:05");
        assert_eq!(show(1, 0, 0, 7260.0), "2h 1m");
        assert_eq!(show(2, 8, 16, 61.0), "1 minute 1 second");
    }
}
