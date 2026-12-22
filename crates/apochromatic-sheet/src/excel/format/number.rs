//! Digits, grouping, percent, scientific and fractions.

use std::fmt::Write;

use super::general::Dec;
use super::lex::Tok;

#[derive(Debug, Clone)]
enum Op {
    Lit(Box<str>),
    /// An integer-part placeholder: `0`, `#` or `?`.
    Int(u8),
    Point,
    Frac(u8),
    Percent,
    /// The exponent, with its sign rule and least digits.
    Exp(bool, u8),
    /// Numerator and denominator placeholders of a fraction.
    Num(u8),
    Slash,
    Den(u8),
    DenFixed(u32),
}

#[derive(Debug, Clone)]
pub(super) struct Number {
    ops: Vec<Op>,
    int_places: usize,
    frac_places: usize,
    group: bool,
    /// Trailing commas: each divides by a thousand.
    scale: u32,
    percent: u32,
    sci: bool,
    fraction: bool,
    /// Largest denominator of a fraction.
    max_den: u32,
    fixed_den: Option<u32>,
    num_places: usize,
    den_places: usize,
}

fn literal_of(tok: &Tok) -> String {
    let repeat = |ch: char, n: u8| ch.to_string().repeat(usize::from(n));
    match tok {
        Tok::Year(n) => repeat('y', *n),
        Tok::Month(n) => repeat('m', *n),
        Tok::Day(n) => repeat('d', *n),
        Tok::Hour(n) => repeat('h', *n),
        Tok::Second(n) => repeat('s', *n),
        Tok::At => "@".into(),
        _ => String::new(),
    }
}

impl Number {
    pub(super) fn new(toks: &[Tok]) -> Self {
        let slash = toks.iter().position(|tok| *tok == Tok::Slash);
        let has_point = toks.contains(&Tok::Point);
        let fraction = slash.is_some_and(|at| {
            !has_point
                && matches!(toks.get(at.wrapping_sub(1)), Some(Tok::Ph(_)))
                && matches!(toks.get(at + 1), Some(Tok::Ph(_) | Tok::Lit(_)))
        });
        // The placeholders right before the slash are the numerator.
        let numerator_start = match (fraction, slash) {
            (true, Some(at)) => {
                let mut start = at;
                while start > 0 && matches!(toks[start - 1], Tok::Ph(_)) {
                    start -= 1;
                }
                start
            }
            _ => usize::MAX,
        };
        let mut number = Self {
            ops: Vec::new(),
            int_places: 0,
            frac_places: 0,
            group: false,
            scale: 0,
            percent: 0,
            sci: false,
            fraction,
            max_den: 0,
            fixed_den: None,
            num_places: 0,
            den_places: 0,
        };
        let (mut seen_point, mut seen_slash) = (false, false);
        let mut at = 0usize;
        while at < toks.len() {
            let tok = &toks[at];
            at += 1;
            match tok {
                Tok::Ph(kind) if seen_slash && fraction => {
                    number.den_places += 1;
                    number.ops.push(Op::Den(*kind));
                    number.max_den = number.max_den.saturating_mul(10).saturating_add(9);
                }
                Tok::Ph(kind) if fraction && at > numerator_start && !seen_slash => {
                    number.num_places += 1;
                    number.ops.push(Op::Num(*kind));
                }
                Tok::Ph(kind) if seen_point => {
                    number.frac_places += 1;
                    number.ops.push(Op::Frac(*kind));
                }
                Tok::Ph(kind) => {
                    number.int_places += 1;
                    number.ops.push(Op::Int(*kind));
                }
                Tok::Point => {
                    seen_point = true;
                    number.ops.push(Op::Point);
                }
                Tok::Comma => {
                    let before = at >= 2 && matches!(toks[at - 2], Tok::Ph(_) | Tok::Comma);
                    let after = matches!(toks.get(at), Some(Tok::Ph(_)));
                    if before && after {
                        number.group = true;
                    } else if before {
                        number.scale += 1;
                    } else {
                        number.ops.push(Op::Lit(",".into()));
                    }
                }
                Tok::Percent => {
                    number.percent += 1;
                    number.ops.push(Op::Percent);
                }
                Tok::Exp(plus) => {
                    let mut digits = 0u8;
                    while matches!(toks.get(at), Some(Tok::Ph(_))) {
                        digits = digits.saturating_add(1);
                        at += 1;
                    }
                    number.sci = true;
                    number.ops.push(Op::Exp(*plus, digits));
                }
                Tok::Slash if fraction && !seen_slash => {
                    seen_slash = true;
                    number.ops.push(Op::Slash);
                    // A fixed denominator is written as digits: `?/16`.
                    if let Some(Tok::Lit(text)) = toks.get(at) {
                        let digits = text.bytes().take_while(u8::is_ascii_digit).count();
                        let den = text
                            .get(..digits)
                            .filter(|_| (1..=4).contains(&digits))
                            .and_then(|d| d.parse::<u32>().ok());
                        if let Some(den) = den {
                            number.fixed_den = Some(den.max(1));
                            number.ops.push(Op::DenFixed(den.max(1)));
                            if let Some(rest) = text.get(digits..).filter(|rest| !rest.is_empty()) {
                                number.ops.push(Op::Lit(rest.into()));
                            }
                            at += 1;
                        }
                    }
                }
                Tok::Lit(text) => number.ops.push(Op::Lit(text.as_str().into())),
                Tok::Slash => number.ops.push(Op::Lit("/".into())),
                other => {
                    let text = literal_of(other);
                    if !text.is_empty() {
                        number.ops.push(Op::Lit(text.into()));
                    }
                }
            }
        }
        number
    }

    pub(super) fn write(&self, value: f64, minus: bool, out: &mut String) {
        if !value.is_finite() {
            out.push_str("#NUM!");
            return;
        }
        let mut value = value;
        if self.percent > 0 {
            value *= 100f64.powi(self.percent.min(8) as i32);
        }
        if self.scale > 0 {
            value /= 1000f64.powi(self.scale.min(8) as i32);
        }
        if minus {
            out.push('-');
        }
        if self.fraction {
            self.write_fraction(value, out);
        } else if self.sci {
            self.write_scientific(value, out);
        } else {
            let mut dec = Dec::new(value);
            dec.round_decimals(self.frac_places as u32);
            self.walk(&dec, None, None, out);
        }
    }

    fn write_scientific(&self, value: f64, out: &mut String) {
        let mut dec = Dec::new(value);
        let places = self.int_places.max(1) as i32;
        let mut exponent = if dec.is_zero() {
            0
        } else if places > 1 {
            (dec.exp - 1).div_euclid(places) * places
        } else {
            dec.exp - 1
        };
        let step = places.max(1);
        dec.exp -= exponent;
        dec.round_decimals(self.frac_places as u32);
        if dec.exp > places.max(1) {
            dec.exp -= step;
            exponent += step;
        }
        self.walk(&dec, Some(exponent), None, out);
    }

    fn write_fraction(&self, value: f64, out: &mut String) {
        let has_int = self.ops.iter().any(|op| matches!(op, Op::Int(_)));
        let whole = if has_int { value.floor() } else { 0.0 };
        let rest = value - whole;
        let (mut numerator, mut denominator) = best_fraction(rest, self.fixed_den, self.max_den);
        let mut whole = whole;
        if has_int && numerator == denominator {
            whole += 1.0;
            numerator = 0;
        }
        let dec = Dec::new(whole);
        let blank = has_int && numerator == 0;
        if blank {
            denominator = 0;
        }
        self.walk(&dec, None, Some((numerator, denominator)), out);
    }

    /// Writes the operations with the digits of `dec` in the integer and
    /// fraction places.
    fn walk(
        &self,
        dec: &Dec,
        exponent: Option<i32>,
        fraction: Option<(u64, u64)>,
        out: &mut String,
    ) {
        let int_digits = usize::try_from(dec.exp).unwrap_or(0);
        let places = self.int_places;
        let mut remaining = places;
        let mut extras = int_digits > places;
        let mut frac_at = 0i32;
        let (mut numerator_done, mut denominator_done) = (false, false);
        let last_nonzero = (0..self.frac_places as i32)
            .rev()
            .find(|&k| dec.digit(dec.exp + k) != 0)
            .unwrap_or(-1);
        let emit_extras = |out: &mut String| {
            for right in (places..int_digits).rev() {
                self.digit(dec, int_digits, right, b'0', out);
            }
        };
        for op in &self.ops {
            match op {
                Op::Lit(text) => out.push_str(text),
                Op::Int(kind) => {
                    if extras {
                        emit_extras(out);
                        extras = false;
                    }
                    remaining = remaining.saturating_sub(1);
                    self.digit(dec, int_digits, remaining, *kind, out);
                }
                Op::Point => {
                    if extras {
                        emit_extras(out);
                        extras = false;
                    }
                    out.push('.');
                }
                Op::Frac(kind) => {
                    let digit = dec.digit(dec.exp + frac_at);
                    if *kind == b'0' || frac_at <= last_nonzero {
                        out.push(char::from(b'0' + digit));
                    } else if *kind == b'?' {
                        out.push(' ');
                    }
                    frac_at += 1;
                }
                Op::Percent => out.push('%'),
                Op::Exp(plus, digits) => {
                    let exponent = exponent.unwrap_or(0);
                    let sign = if exponent < 0 {
                        "-"
                    } else if *plus {
                        "+"
                    } else {
                        ""
                    };
                    let _ = write!(
                        out,
                        "E{sign}{:0width$}",
                        exponent.unsigned_abs(),
                        width = usize::from(*digits)
                    );
                }
                Op::Num(kind) => {
                    if !numerator_done {
                        numerator_done = true;
                        match fraction {
                            Some((numerator, den)) if den > 0 => {
                                pad(numerator, *kind, self.num_places, false, out);
                            }
                            _ => out.push_str(&" ".repeat(self.num_places)),
                        }
                    }
                }
                Op::Slash => out.push(if matches!(fraction, Some((_, 0))) {
                    ' '
                } else {
                    '/'
                }),
                Op::Den(kind) => {
                    if !denominator_done {
                        denominator_done = true;
                        match fraction {
                            Some((_, den)) if den > 0 => {
                                pad(den, *kind, self.den_places, true, out)
                            }
                            _ => out.push_str(&" ".repeat(self.den_places)),
                        }
                    }
                }
                Op::DenFixed(den) => {
                    if matches!(fraction, Some((_, 0))) {
                        out.push_str(&" ".repeat(den.to_string().len()));
                    } else {
                        let _ = write!(out, "{den}");
                    }
                }
            }
        }
    }

    /// The digit `right` places from the units, with its group separator.
    fn digit(&self, dec: &Dec, int_digits: usize, right: usize, kind: u8, out: &mut String) {
        if right < int_digits {
            out.push(char::from(
                b'0' + dec.digit((int_digits - 1 - right) as i32),
            ));
        } else {
            match kind {
                b'0' => out.push('0'),
                b'?' => out.push(' '),
                _ => return,
            }
        }
        if self.group
            && right > 0
            && right.is_multiple_of(3)
            && (right < int_digits || kind == b'0')
        {
            out.push(',');
        }
    }
}

/// A whole number in `width` places: spaces for `?`, zeros for `0`, nothing
/// extra for `#`; on the left for numerators, on the right for denominators.
fn pad(number: u64, kind: u8, width: usize, right: bool, out: &mut String) {
    let text = number.to_string();
    let fill = width.saturating_sub(text.len());
    let (filler, count) = match kind {
        b'0' => ('0', fill),
        b'?' => (' ', fill),
        _ => (' ', 0),
    };
    if right {
        out.push_str(&text);
        out.extend(std::iter::repeat_n(
            ' ',
            if kind == b'0' { 0 } else { count },
        ));
    } else {
        out.extend(std::iter::repeat_n(filler, count));
        out.push_str(&text);
    }
}

/// The fraction nearest to `x` (below 1 unless there is no whole part) with a
/// denominator of at most `max`, the least one when two tie.
fn best_fraction(x: f64, fixed: Option<u32>, max: u32) -> (u64, u64) {
    if let Some(den) = fixed {
        let den = u64::from(den);
        return ((x * den as f64).round() as u64, den);
    }
    let max = if max == 0 { 9 } else { max };
    let mut best = (x.round() as u64, 1u64);
    let mut best_error = (x - x.round()).abs();
    for q in 2..=u64::from(max.min(9999)) {
        let p = (x * q as f64).round();
        let error = (x - p / q as f64).abs();
        if error + 1e-12 < best_error {
            best = (p as u64, q);
            best_error = error;
            if error < 1e-12 {
                break;
            }
        }
    }
    best
}
