//! Number formats as Excel writes them: what a value reads as on an axis or
//! beside a bar. Covers what charts use; fractions and conditions are left
//! out, and a format this cannot read shows the plain number.

/// `value` as `code` shows it.
pub fn format_number(code: &str, value: f64) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let code = code.trim();
    if code.is_empty() || code.eq_ignore_ascii_case("general") {
        return general(value);
    }
    let sections = split_sections(code);
    let (section, show_sign) = pick(&sections, value);
    let tokens = tokenize(section);
    let magnitude = if show_sign { value } else { value.abs() };
    if tokens.iter().any(|token| matches!(token, Token::Date(_))) {
        return date(&tokens, value);
    }
    if tokens.iter().all(|token| !matches!(token, Token::Digit(_))) {
        return plain(&tokens, magnitude);
    }
    number(&tokens, magnitude)
}

/// How a value with no format at all reads: up to ten digits, trimmed.
pub fn general(value: f64) -> String {
    if !value.is_finite() {
        return String::new();
    }
    if value == 0.0 {
        return "0".into();
    }
    let magnitude = value.abs();
    if !(1e-4..1e11).contains(&magnitude) {
        return scientific(value, 5, 2);
    }
    let whole = magnitude.log10().floor() as i32 + 1;
    let decimals = (10 - whole).clamp(0, 15) as usize;
    let mut text = format!("{:.*}", decimals, round_to(value, decimals));
    trim_zeros(&mut text);
    text
}

fn trim_zeros(text: &mut String) {
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
}

/// Rounds halves away from zero, as spreadsheets do, where `format!` would
/// round them to even.
fn round_to(value: f64, decimals: usize) -> f64 {
    let scale = 10f64.powi(decimals as i32);
    let scaled = value * scale;
    if !scaled.is_finite() || scaled.abs() > 1e15 {
        return value;
    }
    (scaled * (1.0 + 1e-15)).round() / scale
}

fn scientific(value: f64, decimals: usize, exponent_digits: usize) -> String {
    let magnitude = value.abs();
    let mut exponent = magnitude.log10().floor() as i32;
    let mut mantissa = magnitude / 10f64.powi(exponent);
    if round_to(mantissa, decimals) >= 10.0 {
        mantissa /= 10.0;
        exponent += 1;
    }
    let mut digits = format!("{:.*}", decimals, round_to(mantissa, decimals));
    if decimals > 0 {
        trim_zeros(&mut digits);
    }
    let sign = if value < 0.0 { "-" } else { "" };
    let exponent_sign = if exponent < 0 { '-' } else { '+' };
    format!(
        "{sign}{digits}E{exponent_sign}{:0width$}",
        exponent.abs(),
        width = exponent_digits
    )
}

/// Splits at `;` outside quotes, brackets and escapes.
fn split_sections(code: &str) -> Vec<&str> {
    let mut sections = Vec::new();
    let (mut start, mut quoted, mut bracket, mut escaped) = (0, false, false, false);
    for (at, character) in code.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match character {
            '\\' | '_' | '*' if !quoted => escaped = true,
            '"' if !bracket => quoted = !quoted,
            '[' if !quoted => bracket = true,
            ']' if !quoted => bracket = false,
            ';' if !quoted && !bracket => {
                sections.push(&code[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    sections.push(&code[start..]);
    sections
}

/// The section for `value`, and whether a minus sign is still to be shown.
fn pick<'a>(sections: &[&'a str], value: f64) -> (&'a str, bool) {
    match sections {
        [only] => (only, true),
        [positive, negative] => {
            if value < 0.0 {
                (negative, false)
            } else {
                (positive, false)
            }
        }
        [positive, negative, zero, ..] => {
            if value > 0.0 {
                (positive, false)
            } else if value < 0.0 {
                (negative, false)
            } else {
                (zero, false)
            }
        }
        [] => ("General", true),
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Literal(String),
    /// A digit placeholder: `0`, `#` or `?`.
    Digit(char),
    Point,
    Comma,
    Percent,
    Exponent,
    Date(String),
    Text,
    General,
}

fn tokenize(section: &str) -> Vec<Token> {
    let chars: Vec<char> = section.chars().collect();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let character = chars[at];
        at += 1;
        match character {
            '"' => {
                let mut text = String::new();
                while at < chars.len() && chars[at] != '"' {
                    text.push(chars[at]);
                    at += 1;
                }
                at += 1;
                tokens.push(Token::Literal(text));
            }
            '\\' => {
                if let Some(next) = chars.get(at) {
                    tokens.push(Token::Literal(next.to_string()));
                    at += 1;
                }
            }
            '_' => {
                at += 1;
                tokens.push(Token::Literal(" ".into()));
            }
            '*' => at += 1,
            '[' => {
                let mut inside = String::new();
                while at < chars.len() && chars[at] != ']' {
                    inside.push(chars[at]);
                    at += 1;
                }
                at += 1;
                if let Some(rest) = inside.strip_prefix('$') {
                    let symbol = rest.split('-').next().unwrap_or("");
                    tokens.push(Token::Literal(symbol.to_string()));
                } else if matches!(
                    inside.to_ascii_lowercase().as_str(),
                    "h" | "hh" | "m" | "mm" | "s" | "ss"
                ) {
                    tokens.push(Token::Date(inside.to_ascii_lowercase()));
                }
            }
            '0' | '#' | '?' => tokens.push(Token::Digit(character)),
            '.' => tokens.push(Token::Point),
            ',' => tokens.push(Token::Comma),
            '%' => tokens.push(Token::Percent),
            '@' => tokens.push(Token::Text),
            'E' | 'e' if matches!(chars.get(at), Some('+' | '-')) => {
                at += 1;
                tokens.push(Token::Exponent);
            }
            'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' => {
                let lower = character.to_ascii_lowercase();
                let mut run = String::from(lower);
                while chars
                    .get(at)
                    .is_some_and(|next| next.to_ascii_lowercase() == lower)
                {
                    run.push(lower);
                    at += 1;
                }
                tokens.push(Token::Date(run));
            }
            'A' | 'a' if starts_with_ignore_case(&chars[at - 1..], "am/pm") => {
                at += 4;
                tokens.push(Token::Date("ampm".into()));
            }
            'A' | 'a' if starts_with_ignore_case(&chars[at - 1..], "a/p") => {
                at += 2;
                tokens.push(Token::Date("ap".into()));
            }
            'G' | 'g' if starts_with_ignore_case(&chars[at - 1..], "general") => {
                at += 6;
                tokens.push(Token::General);
            }
            other => tokens.push(Token::Literal(other.to_string())),
        }
    }
    tokens
}

fn starts_with_ignore_case(chars: &[char], word: &str) -> bool {
    word.chars()
        .enumerate()
        .all(|(i, c)| chars.get(i).is_some_and(|x| x.eq_ignore_ascii_case(&c)))
}

/// A format with no digit places: literals around `General` or text.
fn plain(tokens: &[Token], value: f64) -> String {
    let mut out = String::new();
    for token in tokens {
        match token {
            Token::Literal(text) => out.push_str(text),
            Token::General | Token::Text => out.push_str(&general(value)),
            Token::Percent => out.push('%'),
            _ => {}
        }
    }
    out
}

struct Places {
    int_min: usize,
    frac_min: usize,
    frac_max: usize,
    thousands: bool,
    scale: u32,
    percent: usize,
}

fn places(tokens: &[Token]) -> Places {
    let mut found = Places {
        int_min: 0,
        frac_min: 0,
        frac_max: 0,
        thousands: false,
        scale: 0,
        percent: 0,
    };
    let mut after_point = false;
    let mut last_digit = None;
    for (at, token) in tokens.iter().enumerate() {
        match token {
            Token::Digit(character) if after_point => {
                found.frac_max += 1;
                if *character == '0' {
                    found.frac_min = found.frac_max;
                }
                last_digit = Some(at);
            }
            Token::Digit(character) => {
                if *character == '0' {
                    found.int_min += 1;
                }
                last_digit = Some(at);
            }
            Token::Point => after_point = true,
            Token::Percent => found.percent += 1,
            Token::Exponent => break,
            _ => {}
        }
    }
    // Commas between digits group thousands; commas after the last digit
    // place scale the number down by a thousand each.
    let first_digit = tokens.iter().position(|t| matches!(t, Token::Digit(_)));
    for (at, token) in tokens.iter().enumerate() {
        if *token != Token::Comma {
            continue;
        }
        match (first_digit, last_digit) {
            (Some(first), Some(last)) if at > first && at < last => found.thousands = true,
            (Some(_), Some(last)) if at > last => found.scale += 1,
            _ => {}
        }
    }
    found
}

fn number(tokens: &[Token], value: f64) -> String {
    let places = places(tokens);
    let negative = value < 0.0;
    let mut magnitude = value.abs();
    for _ in 0..places.percent {
        magnitude *= 100.0;
    }
    magnitude /= 1000f64.powi(places.scale as i32);
    let scientific_at = tokens.iter().position(|t| matches!(t, Token::Exponent));
    let digits = match scientific_at {
        Some(at) => exponent_form(tokens, at, magnitude, &places),
        None => fixed(magnitude, &places),
    };
    let zero = digits.chars().all(|c| matches!(c, '0' | '.' | ',' | '-'));
    let mut out = String::new();
    if negative && !zero {
        out.push('-');
    }
    let mut inserted = false;
    let mut seen_digit = false;
    for (at, token) in tokens.iter().enumerate() {
        match token {
            Token::Literal(text) => out.push_str(text),
            Token::Percent => out.push('%'),
            Token::Digit(_) | Token::Point | Token::Comma | Token::Exponent => {
                seen_digit = true;
                if !inserted {
                    out.push_str(&digits);
                    inserted = true;
                }
                if scientific_at.is_some_and(|e| at > e) {
                    continue;
                }
            }
            _ => {}
        }
    }
    let _ = seen_digit;
    out
}

fn fixed(magnitude: f64, places: &Places) -> String {
    let rounded = round_to(magnitude, places.frac_max);
    let text = format!("{:.*}", places.frac_max, rounded);
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let mut fraction = fraction.to_string();
    while fraction.len() > places.frac_min && fraction.ends_with('0') {
        fraction.pop();
    }
    let mut whole = whole.to_string();
    if whole == "0" && places.int_min == 0 && !fraction.is_empty() {
        whole.clear();
    }
    while whole.len() < places.int_min {
        whole.insert(0, '0');
    }
    if places.thousands {
        whole = group(&whole);
    }
    if fraction.is_empty() {
        whole
    } else {
        format!("{whole}.{fraction}")
    }
}

fn group(whole: &str) -> String {
    let mut out = String::new();
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn exponent_form(tokens: &[Token], at: usize, magnitude: f64, places: &Places) -> String {
    let width = tokens[at + 1..]
        .iter()
        .take_while(|t| matches!(t, Token::Digit(_)))
        .count()
        .max(1);
    if magnitude == 0.0 {
        return format!("0E+{:0width$}", 0);
    }
    let mut text = scientific(magnitude, places.frac_max, width);
    if places.frac_min > 0 && !text.contains('.') {
        let at = text.find('E').unwrap_or(text.len());
        text.insert_str(at, &format!(".{}", "0".repeat(places.frac_min)));
    }
    text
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
    "Saturday",
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
];

/// Year, month, day of an Excel serial; day 1 is 1900-01-01.
pub fn civil(serial: f64) -> (i64, u32, u32) {
    let days = serial.floor() as i64;
    // Excel counts a 29 February 1900 that never was.
    let unix = if days > 60 {
        days - 25_569
    } else {
        days - 25_568
    };
    let z = unix + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// The Excel serial of a calendar date, the inverse of [`civil`].
pub fn serial_of(year: i64, month: u32, day: u32) -> f64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let unix = era * 146_097 + doe - 719_468;
    let serial = unix + 25_569;
    (if serial > 60 { serial } else { serial - 1 }) as f64
}

fn date(tokens: &[Token], value: f64) -> String {
    let serial = value.max(0.0);
    let (year, month, day) = civil(serial);
    let seconds = ((serial.fract() * 86_400.0) + 0.5).floor() as i64;
    let (hour, minute, second) = (seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
    let weekday = (serial.floor() as i64).rem_euclid(7) as usize;
    let twelve = tokens
        .iter()
        .any(|t| matches!(t, Token::Date(d) if d == "ampm" || d == "ap"));
    let mut out = String::new();
    for (at, token) in tokens.iter().enumerate() {
        match token {
            Token::Literal(text) => out.push_str(text),
            Token::Comma => out.push(','),
            Token::Point => out.push('.'),
            Token::Percent => out.push('%'),
            Token::Date(run) => match run.as_str() {
                "yy" | "y" => out.push_str(&format!("{:02}", year.rem_euclid(100))),
                "yyy" | "yyyy" => out.push_str(&format!("{year:04}")),
                "d" => out.push_str(&day.to_string()),
                "dd" => out.push_str(&format!("{day:02}")),
                "ddd" => out.push_str(&DAYS[weekday][..3]),
                "dddd" => out.push_str(DAYS[weekday]),
                "h" | "hh" => {
                    let shown = if twelve { (hour + 11) % 12 + 1 } else { hour };
                    if run == "hh" {
                        out.push_str(&format!("{shown:02}"));
                    } else {
                        out.push_str(&shown.to_string());
                    }
                }
                "s" => out.push_str(&second.to_string()),
                "ss" => out.push_str(&format!("{second:02}")),
                "ampm" => out.push_str(if hour < 12 { "AM" } else { "PM" }),
                "ap" => out.push_str(if hour < 12 { "A" } else { "P" }),
                m if m.starts_with('m') => {
                    if minute_context(tokens, at) {
                        if m == "m" {
                            out.push_str(&minute.to_string());
                        } else {
                            out.push_str(&format!("{minute:02}"));
                        }
                    } else {
                        let name = MONTHS[(month as usize).clamp(1, 12) - 1];
                        match m.len() {
                            1 => out.push_str(&month.to_string()),
                            2 => out.push_str(&format!("{month:02}")),
                            3 => out.push_str(&name[..3]),
                            4 => out.push_str(name),
                            _ => out.push_str(&name[..1]),
                        }
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    out
}

/// `m` after an hour or before a second is minutes, otherwise a month.
fn minute_context(tokens: &[Token], at: usize) -> bool {
    let is =
        |token: &Token, first: char| matches!(token, Token::Date(run) if run.starts_with(first));
    let before = tokens[..at]
        .iter()
        .rev()
        .find(|t| !matches!(t, Token::Literal(_)));
    let after = tokens[at + 1..]
        .iter()
        .find(|t| !matches!(t, Token::Literal(_)));
    before.is_some_and(|t| is(t, 'h')) || after.is_some_and(|t| is(t, 's'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn general_trims_and_switches_to_exponent() {
        assert_eq!(general(0.0), "0");
        assert_eq!(general(2.5), "2.5");
        assert_eq!(general(1.0 / 3.0), "0.3333333333");
        assert_eq!(general(-12.0), "-12");
        assert_eq!(general(1.5e12), "1.5E+12");
        assert_eq!(general(0.00001), "1E-05");
    }

    #[test]
    fn plain_digits_and_groups() {
        assert_eq!(format_number("0", 2.5), "3");
        assert_eq!(format_number("0.0", 2.25), "2.3");
        assert_eq!(format_number("0.00", 1.23456), "1.23");
        assert_eq!(format_number("#,##0", 1234567.4), "1,234,567");
        assert_eq!(format_number("#,##0.00", -1234.5), "-1,234.50");
        assert_eq!(format_number("#.##", 0.5), ".5");
        assert_eq!(format_number("00", 7.0), "07");
    }

    #[test]
    fn percent_currency_and_text() {
        assert_eq!(format_number("0%", 0.256), "26%");
        assert_eq!(format_number("0.0%", 0.2564), "25.6%");
        assert_eq!(format_number("\"$\"#,##0", 1500.0), "$1,500");
        assert_eq!(format_number("$#,##0.00", 3.5), "$3.50");
        assert_eq!(format_number("[$€-407]#,##0", 12.0), "€12");
        assert_eq!(format_number("0 \"units\"", 5.0), "5 units");
        assert_eq!(format_number("General", 4.0), "4");
    }

    #[test]
    fn trailing_commas_scale_by_thousands() {
        assert_eq!(format_number("0,\"k\"", 12500.0), "13k");
        assert_eq!(format_number("#,##0.0,,\"M\"", 3_450_000.0), "3.5M");
        assert_eq!(format_number("0.0,", 2500.0), "2.5");
    }

    #[test]
    fn sections_pick_by_sign() {
        assert_eq!(format_number("0;(0)", -4.0), "(4)");
        assert_eq!(format_number("0;(0);\"zero\"", 0.0), "zero");
        assert_eq!(format_number("0.0;-0.0", 4.0), "4.0");
        assert_eq!(format_number("[Red]0;[Blue]-0", -2.0), "-2");
    }

    #[test]
    fn scientific_notation() {
        assert_eq!(format_number("0.00E+00", 12345.0), "1.23E+04");
        assert_eq!(format_number("0.0E+00", 0.00012), "1.2E-04");
    }

    #[test]
    fn dates_from_serials() {
        // 2024-03-05 is serial 45356.
        assert_eq!(format_number("yyyy-mm-dd", 45356.0), "2024-03-05");
        assert_eq!(format_number("d-mmm-yy", 45356.0), "5-Mar-24");
        assert_eq!(format_number("mmmm d, yyyy", 45356.0), "March 5, 2024");
        assert_eq!(format_number("m/d/yyyy", 45356.0), "3/5/2024");
        assert_eq!(format_number("ddd", 45356.0), "Tue");
        assert_eq!(format_number("h:mm AM/PM", 45356.75), "6:00 PM");
        assert_eq!(
            format_number("hh:mm:ss", 45356.5 + 61.0 / 86_400.0),
            "12:01:01"
        );
        assert_eq!(civil(1.0), (1900, 1, 1));
        assert_eq!(serial_of(2024, 3, 5), 45356.0);
        assert_eq!(serial_of(1900, 3, 1), 61.0);
        assert_eq!(serial_of(1900, 1, 1), 1.0);
        assert_eq!(civil(61.0), (1900, 3, 1));
    }

    #[test]
    fn nonsense_does_not_panic() {
        for code in [
            "", ";", ";;;;", "\"", "[", "\\", "0.0.0", "E+", "0E+", "_", "*", "[$",
        ] {
            let _ = format_number(code, 12.5);
            let _ = format_number(code, -0.0);
        }
        assert_eq!(format_number("0", f64::NAN), "");
    }
}
