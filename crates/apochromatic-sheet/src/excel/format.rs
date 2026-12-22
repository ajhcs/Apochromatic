//! Number formats: a code is compiled once into a list of small operations,
//! and each shown cell then writes its text straight into the block's string.
//!
//! Rounding follows Excel: a number is first cut to the 15 significant digits
//! Excel keeps, then rounded half up in decimal, so 1.005 shows as 1.01 with
//! two decimals although the double is a little below it.

use std::fmt::Write;

use crate::Rgb;

mod date;
mod general;
mod lex;
mod number;

pub(crate) use date::serial_from_civil;

use lex::{Tok, lex};

/// Largest serial Excel can show as a date: 9999-12-31.
const LAST_SERIAL: f64 = 2_958_465.0;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Compare {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Condition {
    compare: Compare,
    limit: f64,
}

impl Condition {
    fn holds(self, value: f64) -> bool {
        match self.compare {
            Compare::Lt => value < self.limit,
            Compare::Le => value <= self.limit,
            Compare::Gt => value > self.limit,
            Compare::Ge => value >= self.limit,
            Compare::Eq => value == self.limit,
            Compare::Ne => value != self.limit,
        }
    }
}

#[derive(Debug, Clone)]
enum Body {
    General(Vec<general::Op>),
    Number(number::Number),
    Date(date::Date),
    Text(Vec<TextOp>),
}

#[derive(Debug, Clone)]
pub(super) enum TextOp {
    Lit(Box<str>),
    Value,
}

#[derive(Debug, Clone)]
struct Section {
    condition: Option<Condition>,
    color: Option<Rgb>,
    body: Body,
}

/// A compiled number format.
#[derive(Debug, Clone)]
pub(crate) struct Format {
    sections: Vec<Section>,
    /// Some section names a condition, so no section is the negative one.
    conditional: bool,
    /// The code is General, or empty, or could not be understood.
    plain: bool,
}

impl Format {
    pub(crate) fn general() -> Self {
        Self {
            sections: Vec::new(),
            conditional: false,
            plain: true,
        }
    }

    /// Never fails: a code that cannot be understood shows as General.
    pub(crate) fn compile(code: &str) -> Self {
        let code = code.trim();
        if code.is_empty() || code.eq_ignore_ascii_case("general") {
            return Self::general();
        }
        let parts = lex::split_sections(code);
        if parts.len() > 4 {
            return Self::general();
        }
        let mut sections = Vec::with_capacity(parts.len());
        for part in parts {
            sections.push(compile_section(part));
        }
        let conditional = sections.iter().any(|section| section.condition.is_some());
        Self {
            sections,
            conditional,
            plain: false,
        }
    }

    pub(crate) fn is_general(&self) -> bool {
        self.plain
    }

    /// Whether the first section shows dates or times.
    pub(crate) fn is_date(&self) -> bool {
        self.sections
            .first()
            .is_some_and(|section| matches!(section.body, Body::Date(_)))
    }

    /// Whether text cells are changed by this format.
    pub(crate) fn has_text_section(&self) -> bool {
        self.text_section().is_some()
    }

    fn text_section(&self) -> Option<&Section> {
        let last = self.sections.last()?;
        let usable = self.sections.len() > 1 || matches!(last.body, Body::Text(_));
        (usable && matches!(last.body, Body::Text(_))).then_some(last)
    }

    /// Writes how `value` is shown. Returns the color the format names.
    pub(crate) fn number(&self, value: f64, date1904: bool, out: &mut String) -> Option<Rgb> {
        if self.plain || self.sections.is_empty() {
            general::write(value, out);
            return None;
        }
        let (index, section) = self.pick(value);
        let shown = value.abs();
        // The second section of a pair is the negative one and writes its own
        // sign; anywhere else the number keeps its minus.
        let minus = value < 0.0 && !(index >= 1 && !self.conditional);
        match &section.body {
            Body::General(ops) => general::write_ops(ops, if minus { -shown } else { shown }, out),
            Body::Number(number) => number.write(shown, minus, out),
            Body::Date(date) => date.write(value, date1904, out),
            Body::Text(ops) => {
                let mut text = String::new();
                general::write(value, &mut text);
                write_text(ops, &text, out);
            }
        }
        section.color
    }

    /// Writes a text value through the text section, if there is one.
    pub(crate) fn text(&self, text: &str, out: &mut String) {
        match self.text_section().map(|section| &section.body) {
            Some(Body::Text(ops)) => write_text(ops, text, out),
            _ => out.push_str(text),
        }
    }

    fn numeric_sections(&self) -> &[Section] {
        if self.sections.len() == 4 {
            &self.sections[..3]
        } else if self.sections.len() > 1 && self.text_section().is_some() {
            &self.sections[..self.sections.len() - 1]
        } else {
            &self.sections
        }
    }

    fn pick(&self, value: f64) -> (usize, &Section) {
        let sections = self.numeric_sections();
        let count = sections.len();
        for (index, section) in sections.iter().enumerate() {
            let holds = match section.condition {
                Some(condition) => condition.holds(value),
                None => match (count, index) {
                    (1, _) => true,
                    (2, 0) => value >= 0.0,
                    (2, _) => true,
                    (_, 0) => value > 0.0,
                    (_, 1) => value < 0.0,
                    _ => true,
                },
            };
            if holds {
                return (index, section);
            }
        }
        let index = count.saturating_sub(1);
        (index, &sections[index])
    }
}

fn write_text(ops: &[TextOp], text: &str, out: &mut String) {
    for op in ops {
        match op {
            TextOp::Lit(literal) => out.push_str(literal),
            TextOp::Value => out.push_str(text),
        }
    }
}

fn compile_section(part: &str) -> Section {
    let lexed = lex(part);
    let body = if lexed.has_general() {
        Body::General(general::ops(&lexed.toks))
    } else if lexed.is_date() {
        Body::Date(date::Date::new(&lexed.toks, lexed.japanese))
    } else if lexed.is_text() {
        Body::Text(
            lexed
                .toks
                .iter()
                .filter_map(|tok| match tok {
                    Tok::Lit(text) => Some(TextOp::Lit(text.as_str().into())),
                    Tok::At => Some(TextOp::Value),
                    _ => None,
                })
                .collect(),
        )
    } else {
        Body::Number(number::Number::new(&lexed.toks))
    };
    Section {
        condition: lexed.condition,
        color: lexed.color,
        body,
    }
}

/// The text of the built-in format with this id, for those Excel never
/// writes into the file.
pub(crate) fn builtin(id: u32) -> Option<&'static str> {
    Some(match id {
        0 => "General",
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        14 => "m/d/yyyy",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "m/d/yyyy h:mm",
        37 => "#,##0 ;(#,##0)",
        38 => "#,##0 ;[Red](#,##0)",
        39 => "#,##0.00;(#,##0.00)",
        40 => "#,##0.00;[Red](#,##0.00)",
        41 => r#"_(* #,##0_);_(* \(#,##0\);_(* "-"_);_(@_)"#,
        42 => r#"_("$"* #,##0_);_("$"* \(#,##0\);_("$"* "-"_);_(@_)"#,
        43 => r#"_(* #,##0.00_);_(* \(#,##0.00\);_(* "-"??_);_(@_)"#,
        44 => r#"_("$"* #,##0.00_);_("$"* \(#,##0.00\);_("$"* "-"??_);_(@_)"#,
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mmss.0",
        48 => "##0.0E+0",
        49 => "@",
        // East Asian dates and times. Excel stores no code for these and
        // shows them by the system's locale; these are the Japanese ones.
        27 | 28 | 29 | 36 | 50 | 51 | 54 | 57 | 58 => r#"[$-411]ggge"年"m"月"d"日""#,
        30 => "m/d/yy",
        31 => r#"yyyy"年"m"月"d"日""#,
        32 => r#"h"時"mm"分""#,
        33 => r#"h"時"mm"分"ss"秒""#,
        34 | 52 | 55 => r#"yyyy"年"m"月""#,
        35 | 53 | 56 => r#"m"月"d"日""#,
        _ => return None,
    })
}

/// A growable buffer on the stack for number text, so formatting a double
/// does not allocate.
pub(super) struct Stack<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Stack<N> {
    pub(super) fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }

    pub(super) fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl<const N: usize> Write for Stack<N> {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        let end = self.len + text.len();
        let target = self.bytes.get_mut(self.len..end).ok_or(std::fmt::Error)?;
        target.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
