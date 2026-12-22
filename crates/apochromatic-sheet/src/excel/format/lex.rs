//! Cuts a format section into tokens. Brackets are handled here: colors,
//! conditions, elapsed time, and the currency and language tags.

use super::{Compare, Condition};
use crate::Rgb;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Tok {
    Lit(String),
    /// `0`, `#` or `?`.
    Ph(u8),
    Comma,
    Point,
    Percent,
    /// `E+` or `E-`; true for the plus.
    Exp(bool),
    Slash,
    At,
    General,
    Year(u8),
    /// `m`: a month, unless it sits next to hours or seconds.
    Month(u8),
    Day(u8),
    Hour(u8),
    Second(u8),
    /// Fractional seconds, with this many digits.
    Sub(u8),
    /// 0 `AM/PM`, 1 `am/pm`, 2 `A/P`, 3 `a/p`.
    AmPm(u8),
    /// `[h]`, `[m]` or `[s]` with the number of letters.
    Elapsed(u8, u8),
    EraName(u8),
    EraYear,
    JaWeekday(u8),
}

pub(super) struct Lexed {
    pub toks: Vec<Tok>,
    pub condition: Option<Condition>,
    pub color: Option<Rgb>,
    pub japanese: bool,
}

impl Lexed {
    pub(super) fn has_general(&self) -> bool {
        self.toks.contains(&Tok::General)
    }

    pub(super) fn is_date(&self) -> bool {
        let date = self.toks.iter().any(|tok| {
            matches!(
                tok,
                Tok::Year(_)
                    | Tok::Month(_)
                    | Tok::Day(_)
                    | Tok::Hour(_)
                    | Tok::Second(_)
                    | Tok::AmPm(_)
                    | Tok::Elapsed(..)
                    | Tok::EraName(_)
                    | Tok::EraYear
                    | Tok::JaWeekday(_)
            )
        });
        date && !self.toks.iter().any(|tok| matches!(tok, Tok::Ph(_)))
    }

    pub(super) fn is_text(&self) -> bool {
        self.toks.contains(&Tok::At)
            && !self
                .toks
                .iter()
                .any(|tok| matches!(tok, Tok::Ph(_) | Tok::Exp(_) | Tok::Percent | Tok::Slash))
    }
}

/// Splits at the `;` that are not quoted, escaped or in brackets.
pub(super) fn split_sections(code: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut quoted, mut bracket, mut escaped) = (false, false, false);
    let mut start = 0usize;
    for (at, ch) in code.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' | '_' | '*' if !quoted => escaped = true,
            '"' if !bracket => quoted = !quoted,
            '[' if !quoted => bracket = true,
            ']' if !quoted => bracket = false,
            ';' if !quoted && !bracket => {
                parts.push(&code[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&code[start..]);
    parts
}

fn push_lit(toks: &mut Vec<Tok>, text: &str) {
    if let Some(Tok::Lit(last)) = toks.last_mut() {
        last.push_str(text);
    } else {
        toks.push(Tok::Lit(text.to_owned()));
    }
}

fn named_color(name: &str) -> Option<Rgb> {
    Some(match name {
        "black" => Rgb(0, 0, 0),
        "blue" => Rgb(0, 0, 255),
        "cyan" => Rgb(0, 255, 255),
        "green" => Rgb(0, 255, 0),
        "magenta" => Rgb(255, 0, 255),
        "red" => Rgb(255, 0, 0),
        "white" => Rgb(255, 255, 255),
        "yellow" => Rgb(255, 255, 0),
        _ => return None,
    })
}

fn condition(text: &str) -> Option<Condition> {
    let (compare, rest) = if let Some(rest) = text.strip_prefix("<=") {
        (Compare::Le, rest)
    } else if let Some(rest) = text.strip_prefix(">=") {
        (Compare::Ge, rest)
    } else if let Some(rest) = text.strip_prefix("<>") {
        (Compare::Ne, rest)
    } else if let Some(rest) = text.strip_prefix('<') {
        (Compare::Lt, rest)
    } else if let Some(rest) = text.strip_prefix('>') {
        (Compare::Gt, rest)
    } else {
        (Compare::Eq, text.strip_prefix('=')?)
    };
    let limit: f64 = rest.trim().parse().ok()?;
    limit.is_finite().then_some(Condition { compare, limit })
}

pub(super) fn lex(part: &str) -> Lexed {
    let chars: Vec<char> = part.chars().collect();
    let mut out = Lexed {
        toks: Vec::new(),
        condition: None,
        color: None,
        japanese: false,
    };
    let at = |i: usize| chars.get(i).copied();
    let run = |i: usize, ch: char| {
        chars.get(i..).map_or(0, |rest| {
            rest.iter()
                .take_while(|c| c.eq_ignore_ascii_case(&ch))
                .count()
        })
    };
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        match ch {
            '"' => {
                let end = chars[i + 1..]
                    .iter()
                    .position(|c| *c == '"')
                    .map_or(chars.len(), |p| i + 1 + p);
                let text: String = chars[(i + 1).min(end)..end].iter().collect();
                push_lit(&mut out.toks, &text);
                i = end + 1;
            }
            '\\' => {
                if let Some(next) = at(i + 1) {
                    push_lit(&mut out.toks, next.encode_utf8(&mut [0; 4]));
                }
                i += 2;
            }
            '_' => {
                push_lit(&mut out.toks, " ");
                i += 2;
            }
            '*' => i += 2,
            '[' => {
                let end = chars[i + 1..]
                    .iter()
                    .position(|c| *c == ']')
                    .map_or(chars.len(), |p| i + 1 + p);
                let content: String = chars[(i + 1).min(end)..end].iter().collect();
                bracket(&content, &mut out);
                i = end + 1;
            }
            '0' | '#' | '?' => {
                out.toks.push(Tok::Ph(ch as u8));
                i += 1;
            }
            ',' => {
                out.toks.push(Tok::Comma);
                i += 1;
            }
            '.' => {
                out.toks.push(Tok::Point);
                i += 1;
            }
            '%' => {
                out.toks.push(Tok::Percent);
                i += 1;
            }
            '/' => {
                out.toks.push(Tok::Slash);
                i += 1;
            }
            '@' => {
                out.toks.push(Tok::At);
                i += 1;
            }
            'E' | 'e' if matches!(at(i + 1), Some('+' | '-')) => {
                out.toks.push(Tok::Exp(at(i + 1) == Some('+')));
                i += 2;
            }
            _ if part_starts(&chars, i, "general") => {
                out.toks.push(Tok::General);
                i += 7;
            }
            _ if part_starts(&chars, i, "am/pm") => {
                out.toks.push(Tok::AmPm(if ch == 'A' { 0 } else { 1 }));
                i += 5;
            }
            _ if part_starts(&chars, i, "a/p") => {
                out.toks.push(Tok::AmPm(if ch == 'A' { 2 } else { 3 }));
                i += 3;
            }
            'y' | 'Y' => {
                let n = run(i, 'y');
                out.toks.push(Tok::Year(n.min(4) as u8));
                i += n;
            }
            'm' | 'M' => {
                let n = run(i, 'm');
                out.toks.push(Tok::Month(n.min(5) as u8));
                i += n;
            }
            'd' | 'D' => {
                let n = run(i, 'd');
                out.toks.push(Tok::Day(n.min(4) as u8));
                i += n;
            }
            'h' | 'H' => {
                let n = run(i, 'h');
                out.toks.push(Tok::Hour(n.min(2) as u8));
                i += n;
            }
            's' | 'S' => {
                let n = run(i, 's');
                out.toks.push(Tok::Second(n.min(2) as u8));
                i += n;
                if at(i) == Some('.') {
                    let zeros = chars[i + 1..].iter().take_while(|c| **c == '0').count();
                    if zeros > 0 {
                        out.toks.push(Tok::Sub(zeros.min(3) as u8));
                        i += 1 + zeros;
                    }
                }
            }
            'g' | 'G' => {
                let n = run(i, 'g');
                out.toks.push(Tok::EraName(n.min(3) as u8));
                i += n;
            }
            'e' | 'E' => {
                out.toks.push(Tok::EraYear);
                i += run(i, 'e');
            }
            'a' | 'A' if run(i, 'a') >= 3 => {
                let n = run(i, 'a');
                out.toks.push(Tok::JaWeekday(n.min(4) as u8));
                i += n;
            }
            _ => {
                push_lit(&mut out.toks, ch.encode_utf8(&mut [0; 4]));
                i += 1;
            }
        }
    }
    out
}

fn part_starts(chars: &[char], at: usize, word: &str) -> bool {
    let mut position = at;
    for expected in word.chars() {
        match chars.get(position) {
            Some(ch) if ch.eq_ignore_ascii_case(&expected) => position += 1,
            _ => return false,
        }
    }
    true
}

fn bracket(content: &str, out: &mut Lexed) {
    let lower = content.trim().to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix('$') {
        let (text, locale) = match rest.find('-') {
            Some(dash) => (&content.trim()[1..1 + dash], &rest[dash + 1..]),
            None => (&content.trim()[1..], ""),
        };
        if !text.is_empty() {
            push_lit(&mut out.toks, text);
        }
        if let Ok(code) = u32::from_str_radix(locale.trim_start_matches('0'), 16) {
            out.japanese |= code & 0xFFFF == 0x411;
        }
        return;
    }
    match lower.as_str() {
        "h" | "hh" => out.toks.push(Tok::Elapsed(b'h', lower.len() as u8)),
        "m" | "mm" => out.toks.push(Tok::Elapsed(b'm', lower.len() as u8)),
        "s" | "ss" => out.toks.push(Tok::Elapsed(b's', lower.len() as u8)),
        name => {
            if let Some(color) = named_color(name) {
                out.color = Some(color);
            } else if out.condition.is_none() {
                out.condition = condition(name);
            }
        }
    }
}
