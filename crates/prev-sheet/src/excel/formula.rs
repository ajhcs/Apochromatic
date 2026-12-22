//! A cell's formula as text. Only the first cell of a filled range keeps it;
//! the others name the range, and their formula is that one with its
//! references moved.

use super::scan::{MAX_COLUMNS, MAX_ROWS};
use super::xml::{attr, parse_u32};
use crate::{Column, Row};

/// What a cell says of its formula.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct RawFormula<'a> {
    pub attrs: &'a [u8],
    /// Still escaped; empty in a cell that shares another's.
    pub text: &'a [u8],
}

impl RawFormula<'_> {
    /// The number of the shared formula this cell takes part in.
    pub(crate) fn shared(&self) -> Option<u32> {
        (attr(self.attrs, b"t")? == b"shared").then_some(())?;
        attr(self.attrs, b"si").and_then(parse_u32)
    }
}

/// `formula` with the references that are not fixed by a `$` moved. Text in
/// quotes, sheet names, table names and functions stay as they are.
pub(crate) fn moved(formula: &str, rows: i64, columns: i64) -> String {
    let mut out = String::with_capacity(formula.len() + 8);
    let mut rest = formula;
    let mut before = ' ';
    while let Some(first) = rest.chars().next() {
        let length = match first {
            // A doubled quote inside ends one piece and starts the next.
            '"' | '\'' => rest
                .get(1..)
                .and_then(|inside| inside.find(first))
                .map_or(rest.len(), |at| at + 2),
            '[' => bracketed(rest),
            _ if in_word(first) => rest.find(|c: char| !in_word(c)).unwrap_or(rest.len()),
            _ => first.len_utf8(),
        };
        let (piece, after) = rest.split_at(length.min(rest.len()));
        let next = after.chars().next().unwrap_or(' ');
        if in_word(first) && !matches!(next, '(' | '!' | '[') && before != ']' {
            match shifted(piece, before == ':' || next == ':', rows, columns) {
                Some(reference) => out.push_str(&reference),
                None => out.push_str(piece),
            }
        } else {
            out.push_str(piece);
        }
        before = piece.chars().next_back().unwrap_or(' ');
        rest = after;
    }
    out
}

fn in_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '$' | '_' | '.' | '\\' | '?')
}

/// The length of a piece in square brackets, which may hold others.
fn bracketed(text: &str) -> usize {
    let mut depth = 0u32;
    for (at, c) in text.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at + 1;
                }
            }
            _ => {}
        }
    }
    text.len()
}

/// A reference moved, or `None` for a word that is not one. Letters alone or
/// digits alone are a column or a row only in a range, such as `B:B`.
fn shifted(word: &str, in_range: bool, rows: i64, columns: i64) -> Option<String> {
    let (fixed_column, rest) = strip(word);
    let letters = rest
        .bytes()
        .take_while(|byte| byte.is_ascii_alphabetic())
        .count();
    let (name, rest) = rest.split_at(letters);
    let (fixed_row, digits) = if letters == 0 {
        (fixed_column, rest)
    } else {
        strip(rest)
    };
    if letters > 3 || !digits.bytes().all(|byte| byte.is_ascii_digit()) || digits.len() > 7 {
        return None;
    }
    if (name.is_empty() || digits.is_empty()) && !in_range || word.ends_with('$') {
        return None;
    }
    let mut out = String::new();
    if !name.is_empty() {
        let mut column: i64 = 0;
        for byte in name.bytes() {
            column = column * 26 + i64::from(byte.to_ascii_uppercase() - b'A') + 1;
        }
        if column > i64::from(MAX_COLUMNS) {
            return None;
        }
        let column = if fixed_column {
            column
        } else {
            column + columns
        };
        if !(1..=i64::from(MAX_COLUMNS)).contains(&column) {
            return Some("#REF!".to_owned());
        }
        if fixed_column {
            out.push('$');
        }
        push_letters(&mut out, column);
    }
    if !digits.is_empty() {
        let row: i64 = digits.parse().ok()?;
        if row < 1 || row > MAX_ROWS as i64 {
            return None;
        }
        let row = if fixed_row { row } else { row + rows };
        if !(1..=MAX_ROWS as i64).contains(&row) {
            return Some("#REF!".to_owned());
        }
        if fixed_row {
            out.push('$');
        }
        out.push_str(&row.to_string());
    }
    (!out.is_empty()).then_some(out)
}

fn strip(text: &str) -> (bool, &str) {
    match text.strip_prefix('$') {
        Some(rest) => (true, rest),
        None => (false, text),
    }
}

fn push_letters(out: &mut String, mut column: i64) {
    let mut letters = Vec::new();
    while column > 0 {
        column -= 1;
        letters.push(char::from(b'A' + (column % 26) as u8));
        column /= 26;
    }
    out.extend(letters.iter().rev());
}

/// Where a shared formula is written out.
#[derive(Debug, Clone)]
pub(crate) struct Master {
    pub row: Row,
    pub column: Column,
    pub text: String,
}

#[cfg(test)]
mod tests {
    use super::moved;

    #[test]
    fn references_move_and_the_rest_stays() {
        let cases = [
            ("A1+B$2*$C3+$D$4", "B3+C$2*$C5+$D$4"),
            ("SUM(A1:B2)", "SUM(B3:C4)"),
            ("LOG10(A1)&\"A1 \"\"B2\"\"\"", "LOG10(B3)&\"A1 \"\"B2\"\"\""),
            ("'A1 sheet'!A1+Q1!B2", "'A1 sheet'!B3+Q1!C4"),
            ("SUM(B:B)+SUM(3:$4)", "SUM(C:C)+SUM(5:$4)"),
            ("Table1[A1]+Rate+1E5+x_A1", "Table1[A1]+Rate+1E5+x_A1"),
            ("[1]Data!A1", "[1]Data!B3"),
            ("Größe1+TRUE", "Größe1+TRUE"),
        ];
        for (from, to) in cases {
            assert_eq!(moved(from, 2, 1), to, "{from}");
        }
        assert_eq!(moved("A1+XFD9", -1, 0), "#REF!+XFD8");
        assert_eq!(moved("XFD9", 0, 1), "#REF!");
        // Cut short anywhere, it ends and does not fail.
        let whole = "'a'!A1&\"é\"[x[y]]$";
        for (at, _) in whole.char_indices() {
            moved(&whole[..at], 1, 1);
        }
    }
}
