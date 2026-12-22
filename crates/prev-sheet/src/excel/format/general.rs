//! A number as decimal digits, and the General format.

use std::fmt::Write;

use super::{Stack, lex::Tok};

/// Excel keeps 15 significant digits.
const SIGNIFICANT: usize = 15;

/// A non-negative number as `0.d1 d2 d3... x 10^exp`, trailing zeros removed.
#[derive(Debug, Clone, Copy)]
pub(super) struct Dec {
    digits: [u8; 20],
    len: usize,
    /// Digits before the decimal point; 0 or less for numbers below 1.
    pub exp: i32,
}

impl Dec {
    pub(super) fn new(value: f64) -> Self {
        let mut dec = Self {
            digits: [0; 20],
            len: 0,
            exp: 0,
        };
        if value.is_nan() || value <= 0.0 || !value.is_finite() {
            return dec;
        }
        if value < 9e15 && value.fract() == 0.0 {
            let mut number = value as u64;
            let mut reversed = [0u8; 20];
            let mut count = 0;
            while number > 0 {
                reversed[count] = (number % 10) as u8;
                number /= 10;
                count += 1;
            }
            for at in 0..count {
                dec.digits[at] = reversed[count - 1 - at];
            }
            dec.len = count;
            dec.exp = count as i32;
        } else {
            let mut text = Stack::<40>::new();
            if write!(text, "{value:e}").is_err() {
                return dec;
            }
            dec.read_scientific(text.as_bytes());
        }
        dec.round_significant(SIGNIFICANT);
        dec
    }

    fn read_scientific(&mut self, text: &[u8]) {
        let mut at = 0;
        while let Some(&byte) = text.get(at) {
            match byte {
                b'0'..=b'9' => {
                    if self.len < self.digits.len() {
                        self.digits[self.len] = byte - b'0';
                        self.len += 1;
                    }
                }
                b'e' => break,
                _ => {}
            }
            at += 1;
        }
        let exponent = std::str::from_utf8(text.get(at + 1..).unwrap_or_default())
            .ok()
            .and_then(|digits| digits.parse::<i32>().ok())
            .unwrap_or(0);
        self.exp = exponent + 1;
        self.trim();
    }

    fn trim(&mut self) {
        while self.len > 0 && self.digits[self.len - 1] == 0 {
            self.len -= 1;
        }
        if self.len == 0 {
            self.exp = 0;
        }
    }

    pub(super) fn is_zero(&self) -> bool {
        self.len == 0
    }

    pub(super) fn len(&self) -> usize {
        self.len
    }

    /// The digit `at` places from the first one; zero beyond the end or before
    /// the start.
    pub(super) fn digit(&self, at: i32) -> u8 {
        usize::try_from(at)
            .ok()
            .and_then(|at| self.digits.get(..self.len)?.get(at).copied())
            .unwrap_or(0)
    }

    /// Keeps `keep` digits from the first, rounding half up.
    pub(super) fn round_significant(&mut self, keep: usize) {
        if self.len <= keep {
            return;
        }
        let round_up = self.digits[keep] >= 5;
        self.len = keep;
        if round_up {
            self.increment();
        }
        self.trim();
    }

    /// Rounds half up to `decimals` places after the point.
    pub(super) fn round_decimals(&mut self, decimals: u32) {
        let keep = i64::from(self.exp) + i64::from(decimals);
        if keep < 0 {
            *self = Self {
                digits: [0; 20],
                len: 0,
                exp: 0,
            };
            return;
        }
        if keep == 0 {
            let up = self.len > 0 && self.digits[0] >= 5;
            self.len = 0;
            if up {
                self.digits[0] = 1;
                self.len = 1;
                self.exp += 1;
            }
            self.trim();
            return;
        }
        self.round_significant(keep as usize);
    }

    fn increment(&mut self) {
        let mut at = self.len;
        while at > 0 {
            at -= 1;
            if self.digits[at] < 9 {
                self.digits[at] += 1;
                return;
            }
            self.digits[at] = 0;
        }
        self.digits[0] = 1;
        self.len = 1;
        self.exp += 1;
    }
}

#[derive(Debug, Clone)]
pub(super) enum Op {
    Lit(Box<str>),
    General,
}

pub(super) fn ops(toks: &[Tok]) -> Vec<Op> {
    toks.iter()
        .filter_map(|tok| match tok {
            Tok::General => Some(Op::General),
            Tok::Lit(text) => Some(Op::Lit(text.as_str().into())),
            _ => None,
        })
        .collect()
}

pub(super) fn write_ops(ops: &[Op], value: f64, out: &mut String) {
    for op in ops {
        match op {
            Op::Lit(text) => out.push_str(text),
            Op::General => write(value, out),
        }
    }
}

/// Excel's General: as much as fits in 11 characters, in scientific form when
/// the number is too large or too small to be shown otherwise.
pub(crate) fn write(value: f64, out: &mut String) {
    if !value.is_finite() {
        out.push_str("#NUM!");
        return;
    }
    if value < 0.0 {
        out.push('-');
    }
    let dec = Dec::new(value.abs());
    if dec.is_zero() {
        out.push('0');
        return;
    }
    let sci = dec.exp - 1;
    if !(-4..11).contains(&sci) {
        scientific(dec, out);
        return;
    }
    let mut dec = dec;
    if dec.exp > 0 {
        // Eleven characters, one of them the point.
        let room = 10 - dec.exp.min(10);
        dec.round_decimals(room as u32);
        if dec.exp > 11 {
            scientific(dec, out);
            return;
        }
    } else {
        dec.round_decimals(9);
    }
    fixed(&dec, out);
}

fn scientific(mut dec: Dec, out: &mut String) {
    let mut sci = dec.exp - 1;
    let tail = if sci.abs() >= 100 { 5 } else { 4 };
    dec.round_significant(11 - 1 - tail);
    if dec.exp - 1 != sci {
        sci = dec.exp - 1;
    }
    for at in 0..dec.len().max(1) {
        out.push(char::from(b'0' + dec.digit(at as i32)));
        if at == 0 && dec.len() > 1 {
            out.push('.');
        }
    }
    let _ = write!(out, "E{}{:02}", if sci < 0 { '-' } else { '+' }, sci.abs());
}

/// Plain digits with the point where the exponent says.
fn fixed(dec: &Dec, out: &mut String) {
    if dec.exp > 0 {
        for at in 0..dec.exp {
            out.push(char::from(b'0' + dec.digit(at)));
        }
        if dec.len() as i32 > dec.exp {
            out.push('.');
            for at in dec.exp..dec.len() as i32 {
                out.push(char::from(b'0' + dec.digit(at)));
            }
        }
    } else {
        out.push_str("0.");
        for _ in 0..-dec.exp {
            out.push('0');
        }
        for at in 0..dec.len() as i32 {
            out.push(char::from(b'0' + dec.digit(at)));
        }
    }
}
