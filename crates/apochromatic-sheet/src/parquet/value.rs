//! How stored values are written in a cell, alone or inside a list.

use std::fmt::Write;

use super::footer::{Leaf, Meaning, Physical, Unit};
use crate::Kind;
use crate::values::{DAY, write_date, write_f32, write_f64, write_time};

/// Bytes shown of a value that is not text.
const SHOWN_BYTES: usize = 32;
/// Decimals of more bytes are shown as bytes.
const MAX_DECIMAL: usize = 64;
/// Bytes of a text that are looked at: four for each character of a cell and
/// some for the mark of the cut.
const SHOWN_TEXT: usize = 4200;

/// Writes one value, given as the plain encoding has it.
pub(super) fn write(leaf: &Leaf, raw: &[u8], out: &mut String) -> Kind {
    let whole = || match raw.first_chunk::<8>() {
        Some(bytes) if leaf.width != 4 => i64::from_le_bytes(*bytes),
        _ => raw
            .first_chunk::<4>()
            .map_or(0, |bytes| i64::from(i32::from_le_bytes(*bytes))),
    };
    match leaf.meaning {
        Meaning::Text => {
            text(raw, out);
            return Kind::Text;
        }
        Meaning::Unsigned if leaf.width == 4 => {
            let _ = write!(out, "{}", whole() as u32);
        }
        Meaning::Unsigned => {
            let _ = write!(out, "{}", whole() as u64);
        }
        Meaning::Decimal { scale, .. } => {
            if matches!(leaf.physical, Physical::Int32 | Physical::Int64) {
                decimal(&whole().to_be_bytes(), scale, out);
            } else {
                decimal(raw, scale, out);
            }
        }
        Meaning::Date => write_date(whole(), out),
        Meaning::Time { unit, utc } => {
            let (seconds, nanos) = split(whole(), unit);
            // The day may end with a leap second; other times are nonsense.
            if (0..=DAY).contains(&seconds) {
                write_time(seconds, nanos, out);
                zone(utc, out);
            } else {
                let _ = write!(out, "{}", whole());
            }
        }
        Meaning::Stamp { unit, utc } => {
            let (seconds, nanos) = split(whole(), unit);
            stamp(seconds, nanos, out);
            zone(utc, out);
        }
        Meaning::Interval => interval(raw, out),
        Meaning::Uuid => {
            for (at, byte) in raw.iter().enumerate() {
                if matches!(at, 4 | 6 | 8 | 10) {
                    out.push('-');
                }
                let _ = write!(out, "{byte:02x}");
            }
            return Kind::Text;
        }
        Meaning::Half => {
            let bits = raw
                .first_chunk::<2>()
                .map_or(0, |bytes| u16::from_le_bytes(*bytes));
            write_f32(half(bits), out);
        }
        Meaning::Binary => {
            hex(raw, out);
            return Kind::Text;
        }
        Meaning::Plain => match leaf.physical {
            Physical::Bool => {
                let truth = raw.first().is_some_and(|&byte| byte != 0);
                out.push_str(if truth { "true" } else { "false" });
                return Kind::Truth;
            }
            Physical::Int32 | Physical::Int64 => {
                let _ = write!(out, "{}", whole());
            }
            Physical::Int96 => int96(raw, out),
            Physical::Float => {
                let bytes = raw.first_chunk::<4>().copied().unwrap_or_default();
                write_f32(f32::from_le_bytes(bytes), out);
            }
            Physical::Double => {
                let bytes = raw.first_chunk::<8>().copied().unwrap_or_default();
                write_f64(f64::from_le_bytes(bytes), out);
            }
            // Many programs do not say that their texts are texts.
            Physical::Bytes | Physical::Fixed => {
                if looks_like_text(raw) {
                    text(raw, out);
                } else {
                    hex(raw, out);
                }
                return Kind::Text;
            }
        },
    }
    Kind::Number
}

fn text(raw: &[u8], out: &mut String) {
    let shown = &raw[..raw.len().min(SHOWN_TEXT)];
    out.push_str(&String::from_utf8_lossy(shown));
}

fn looks_like_text(raw: &[u8]) -> bool {
    let shown = &raw[..raw.len().min(SHOWN_TEXT)];
    let good = match std::str::from_utf8(shown) {
        Ok(_) => true,
        // Cut inside a character by the limit above.
        Err(error) => error.error_len().is_none() && shown.len() < raw.len(),
    };
    good && !shown
        .iter()
        .any(|&byte| byte < 0x20 && !matches!(byte, b'\t' | b'\n' | b'\r') || byte == 0x7F)
}

fn hex(raw: &[u8], out: &mut String) {
    out.push_str("0x");
    for byte in raw.iter().take(SHOWN_BYTES) {
        let _ = write!(out, "{byte:02x}");
    }
    if raw.len() > SHOWN_BYTES {
        let _ = write!(out, "… ({} bytes)", raw.len());
    }
}

fn zone(utc: bool, out: &mut String) {
    if utc {
        out.push('Z');
    }
}

/// Whole seconds and billionths.
fn split(value: i64, unit: Unit) -> (i64, u32) {
    let (per, nanos) = match unit {
        Unit::Milli => (1000, 1_000_000),
        Unit::Micro => (1_000_000, 1000),
        Unit::Nano => (1_000_000_000, 1),
    };
    (value.div_euclid(per), value.rem_euclid(per) as u32 * nanos)
}

fn stamp(seconds: i64, nanos: u32, out: &mut String) {
    write_date(seconds.div_euclid(DAY), out);
    out.push(' ');
    write_time(seconds.rem_euclid(DAY), nanos, out);
}

/// Billionths of a second in the day, then the day by the Julian count.
fn int96(raw: &[u8], out: &mut String) {
    let Some((nanos, day)) = raw.split_first_chunk::<8>() else {
        return;
    };
    let nanos = i64::from_le_bytes(*nanos);
    let day = day.first_chunk::<4>().copied().unwrap_or_default();
    let days = i64::from(u32::from_le_bytes(day)) - 2_440_588;
    let (seconds, nanos) = split(nanos, Unit::Nano);
    stamp(days * DAY + seconds, nanos, out);
}

fn interval(raw: &[u8], out: &mut String) {
    let mut parts = raw
        .as_chunks::<4>()
        .0
        .iter()
        .map(|part| u32::from_le_bytes(*part));
    let mut next = || parts.next().unwrap_or(0);
    let (months, days, millis) = (next(), next(), next());
    let start = out.len();
    for (count, name) in [(months, "mo"), (days, "d")] {
        if count > 0 {
            let _ = write!(out, "{count} {name} ");
        }
    }
    if millis > 0 || out.len() == start {
        let _ = write!(out, "{}", f64::from(millis) / 1000.0);
        out.push_str(" s");
    } else {
        out.pop();
    }
}

fn half(bits: u16) -> f32 {
    let sign = if bits >> 15 == 1 { -1.0 } else { 1.0 };
    let fraction = f32::from(bits & 0x3FF) / 1024.0;
    sign * match bits >> 10 & 31 {
        0 => fraction * 2f32.powi(-14),
        31 if fraction == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        power => (1.0 + fraction) * 2f32.powi(i32::from(power) - 15),
    }
}

/// A whole number of any size, highest byte first, with a decimal point
/// `scale` digits from its end.
fn decimal(raw: &[u8], scale: u32, out: &mut String) {
    let (digits, minus) = if let Some(small) = small(raw) {
        (small.unsigned_abs().to_string(), small < 0)
    } else if raw.len() <= MAX_DECIMAL {
        big(raw)
    } else {
        return hex(raw, out);
    };
    if minus {
        out.push('-');
    }
    let scale = scale as usize;
    // No decimal has this many places; the text would be only zeros.
    if scale > 1000 {
        let _ = write!(out, "{digits}e-{scale}");
        return;
    }
    if scale == 0 {
        out.push_str(&digits);
        return;
    }
    let lead = digits.len().saturating_sub(scale);
    out.push_str(if lead == 0 { "0" } else { &digits[..lead] });
    out.push('.');
    for _ in digits.len()..scale {
        out.push('0');
    }
    out.push_str(&digits[lead..]);
}

fn small(raw: &[u8]) -> Option<i128> {
    if raw.len() > 16 {
        return None;
    }
    let sign = if raw.first().is_some_and(|&byte| byte >= 0x80) {
        -1
    } else {
        0
    };
    Some(
        raw.iter()
            .fold(sign, |value, &byte| value << 8 | i128::from(byte)),
    )
}

fn big(raw: &[u8]) -> (String, bool) {
    let minus = raw.first().is_some_and(|&byte| byte >= 0x80);
    let mut left = raw.to_vec();
    if minus {
        let mut carry = true;
        for byte in left.iter_mut().rev() {
            let (value, over) = (!*byte).overflowing_add(u8::from(carry));
            *byte = value;
            carry = over;
        }
    }
    // Nine digits at a time, from the last.
    let mut parts = Vec::new();
    while left.iter().any(|&byte| byte != 0) {
        let mut rest = 0u64;
        for byte in &mut left {
            rest = rest << 8 | u64::from(*byte);
            *byte = (rest / 1_000_000_000) as u8;
            rest %= 1_000_000_000;
        }
        parts.push(rest);
    }
    let mut digits = parts.pop().unwrap_or(0).to_string();
    for part in parts.iter().rev() {
        let _ = write!(digits, "{part:09}");
    }
    (digits, minus)
}

/// A text between quotes, as JSON has it.
pub(super) fn quote(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Whether a value stands between quotes in a list: all but numbers and
/// truth values.
pub(super) fn quoted(leaf: &Leaf) -> bool {
    !matches!(
        (leaf.meaning, leaf.physical),
        (
            Meaning::Plain,
            Physical::Bool | Physical::Int32 | Physical::Int64 | Physical::Float | Physical::Double
        ) | (
            Meaning::Unsigned | Meaning::Decimal { .. } | Meaning::Half,
            _
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(physical: Physical, width: usize, meaning: Meaning, raw: &[u8]) -> String {
        let leaf = Leaf {
            physical,
            width,
            meaning,
            max_def: 0,
            max_rep: 0,
        };
        let mut out = String::new();
        write(&leaf, raw, &mut out);
        out
    }

    #[test]
    fn decimals_keep_every_digit() {
        let fixed = |raw: &[u8], scale| {
            let meaning = Meaning::Decimal {
                precision: 38,
                scale,
            };
            shown(Physical::Fixed, raw.len(), meaning, raw)
        };
        assert_eq!(fixed(&[0xFF, 0xFF], 2), "-0.01");
        assert_eq!(fixed(&[0x01, 0x00], 2), "2.56");
        assert_eq!(fixed(&[0x01, 0x00], 0), "256");
        assert_eq!(fixed(&[], 1), "0.0");
        let mut wide = vec![0; 17];
        wide[0] = 0x80;
        assert_eq!(
            fixed(&wide, 3),
            "-43556142965880123323311949751266331066.368"
        );
        wide[0] = 1;
        assert_eq!(
            fixed(&wide, 0),
            (u128::MAX).to_string().replace("455", "456")
        );
    }

    #[test]
    fn times_are_written_with_the_fraction_they_have() {
        let stamp = |value: i64, unit, utc| {
            shown(
                Physical::Int64,
                8,
                Meaning::Stamp { unit, utc },
                &value.to_le_bytes(),
            )
        };
        assert_eq!(stamp(-1, Unit::Milli, true), "1969-12-31 23:59:59.999Z");
        assert_eq!(stamp(0, Unit::Nano, false), "1970-01-01 00:00:00");
        // Any number is some date, and none stops the program.
        for value in [i64::MIN, i64::MAX] {
            for unit in [Unit::Milli, Unit::Micro, Unit::Nano] {
                stamp(value, unit, false);
            }
        }
    }

    #[test]
    fn bytes_are_text_only_if_they_read_as_text() {
        let show = |raw: &[u8]| shown(Physical::Bytes, 0, Meaning::Plain, raw);
        assert_eq!(show("naïve".as_bytes()), "naïve");
        assert_eq!(show(&[0, 1, 0xFE]), "0x0001fe");
        assert!(show(&[1; 100]).ends_with("… (100 bytes)"));
    }

    #[test]
    fn halves_are_floats() {
        let show = |bits: u16| shown(Physical::Fixed, 2, Meaning::Half, &bits.to_le_bytes());
        assert_eq!(
            [0x3C00, 0xC000, 0x3555, 0x7C00].map(show),
            ["1", "-2", "0.33325195", "∞"]
        );
    }
}
