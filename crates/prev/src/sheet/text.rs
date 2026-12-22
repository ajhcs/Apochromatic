//! Text the grid must reason about before it draws: how wide it is, what the
//! columns are called, what a cell's number is.
//!
//! Widths come from the advance of each character, measured once with the
//! interface's font, so a screen of cells is measured without shaping it.
//! They match shaped text to within a pixel or two, which is enough to decide
//! whether text overflows, whether a number fits and how wide to make a
//! column; drawing itself is shaped by the renderer.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

use iced::Pixels;
use iced::advanced::graphics::text::Paragraph;
use iced::advanced::text::{self, Paragraph as _};
use iced::font::Weight;
use iced::widget::text::LineHeight;
use prev_sheet::{Column, Row};

use crate::ui::font::TEXT;

/// Size the advances are measured at; large, so that rounding is small.
const PROBE: f32 = 64.0;
/// Characters beyond ASCII that are remembered; more are measured again.
const KEPT: usize = 8192;
/// Text beyond this is never shaped for one cell: the cell clips it anyway.
pub const SHOWN_CHARS: usize = 600;
/// The most a wrapped cell shows.
pub const WRAPPED_CHARS: usize = 4000;

struct Advances {
    ascii: [[f32; 128]; 2],
    other: Mutex<HashMap<(char, bool), f32>>,
}

fn advances() -> &'static Advances {
    static ADVANCES: OnceLock<Advances> = OnceLock::new();
    ADVANCES.get_or_init(|| {
        let mut ascii = [[0.0; 128]; 2];
        for (bold, row) in ascii.iter_mut().enumerate() {
            for (code, slot) in row.iter_mut().enumerate().skip(32) {
                if let Some(character) = char::from_u32(code as u32) {
                    *slot = measure(character, bold == 1);
                }
            }
            // A control character takes no room: cells show it as a space.
            row[9] = row[32];
        }
        Advances {
            ascii,
            other: Mutex::new(HashMap::new()),
        }
    })
}

fn measure(character: char, bold: bool) -> f32 {
    let mut buffer = [0u8; 4];
    let content: &str = character.encode_utf8(&mut buffer);
    let font = iced::Font {
        weight: if bold { Weight::Bold } else { Weight::Normal },
        ..TEXT
    };
    let paragraph = Paragraph::with_text(text::Text {
        content,
        bounds: iced::Size::INFINITE,
        size: Pixels(PROBE),
        line_height: LineHeight::Absolute(Pixels(PROBE * 1.4)),
        font,
        align_x: text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
    });
    let width = paragraph.min_width() / PROBE;
    if width.is_finite() { width } else { 0.5 }
}

/// The advance of `character` in ems.
fn advance(character: char, bold: bool) -> f32 {
    let table = advances();
    if (character as u32) < 128 {
        return table.ascii[usize::from(bold)][character as usize];
    }
    if character.is_control() {
        return 0.0;
    }
    if let Some(width) = table
        .other
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&(character, bold))
    {
        return *width;
    }
    let width = measure(character, bold);
    let mut other = table.other.lock().unwrap_or_else(PoisonError::into_inner);
    if other.len() >= KEPT {
        other.clear();
    }
    other.insert((character, bold), width);
    width
}

/// How wide `content` is at `size`, in logical pixels.
pub fn width(content: &str, size: f32, bold: bool) -> f32 {
    content
        .chars()
        .take(SHOWN_CHARS)
        .map(|character| advance(character, bold))
        .sum::<f32>()
        * size
}

/// What the column is called in a spreadsheet: A, B, … Z, AA, AB, …
pub fn column_name(column: Column) -> String {
    let mut name = Vec::new();
    let mut rest = u64::from(column) + 1;
    while rest > 0 {
        rest -= 1;
        name.push(b'A' + (rest % 26) as u8);
        rest /= 26;
    }
    name.reverse();
    String::from_utf8(name).unwrap_or_default()
}

/// A column from its letters, in either case.
pub fn column_index(letters: &str) -> Option<Column> {
    if letters.is_empty() || letters.len() > 7 {
        return None;
    }
    let mut value: u64 = 0;
    for byte in letters.bytes() {
        if !byte.is_ascii_alphabetic() {
            return None;
        }
        value = value * 26 + u64::from(byte.to_ascii_uppercase() - b'A') + 1;
    }
    Column::try_from(value - 1).ok()
}

/// Where "Go to" was asked to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Row(Row),
    Cell(Row, Column),
    Column(Column),
}

/// Reads "12", "B", "B12" or "b12:d20" (the start of a range) as a place.
pub fn parse_target(input: &str) -> Option<Target> {
    let input = input.trim();
    let input = input.split(':').next()?.trim().replace(['$', ',', ' '], "");
    if input.is_empty() {
        return None;
    }
    let letters_end = input
        .find(|character: char| !character.is_ascii_alphabetic())
        .unwrap_or(input.len());
    let (letters, digits) = input.split_at(letters_end);
    match (letters.is_empty(), digits.is_empty()) {
        (true, false) => {
            let row: Row = digits.parse().ok()?;
            Some(Target::Row(row.checked_sub(1)?))
        }
        (false, true) => Some(Target::Column(column_index(letters)?)),
        (false, false) => {
            let row: Row = digits.parse().ok()?;
            Some(Target::Cell(row.checked_sub(1)?, column_index(letters)?))
        }
        (true, true) => None,
    }
}

/// A cell's value as a number, from how it is shown: thousands separators,
/// a currency sign or a percent sign do not stop it. `None` for anything
/// that is not plainly one.
pub fn parse_number(shown: &str) -> Option<f64> {
    let shown = shown.trim();
    if shown.is_empty() || shown.len() > 40 {
        return None;
    }
    let (negative, body) = match shown
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
    {
        Some(inside) => (true, inside),
        None => (false, shown),
    };
    let mut digits = String::with_capacity(body.len());
    let mut percent = false;
    for character in body.chars() {
        match character {
            '0'..='9' | '.' | ',' | '-' | '+' | 'e' | 'E' => digits.push(character),
            '%' => percent = true,
            '$' | '€' | '£' | '¥' | ' ' | '\u{a0}' | '\u{202f}' => {}
            _ => return None,
        }
    }
    if !digits.bytes().any(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let decimal_comma = match (digits.rfind(','), digits.rfind('.')) {
        (Some(comma), Some(point)) => comma > point,
        // One comma that does not stand before exactly three digits.
        (Some(comma), None) => digits.matches(',').count() == 1 && digits.len() - comma - 1 != 3,
        _ => false,
    };
    let normal = if decimal_comma {
        digits.replace('.', "").replace(',', ".")
    } else {
        digits.replace(',', "")
    };
    let mut value: f64 = normal.parse().ok()?;
    if !value.is_finite() {
        return None;
    }
    if percent {
        value /= 100.0;
    }
    Some(if negative { -value } else { value })
}

/// `count` with thousands separators.
pub fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// A cell's text as one line: line breaks and tabs are spaces, and what
/// cannot be seen is cut off.
pub fn one_line(shown: &str) -> std::borrow::Cow<'_, str> {
    let clipped =
        shown.len() > SHOWN_CHARS * 4 || shown.chars().take(SHOWN_CHARS + 1).count() > SHOWN_CHARS;
    if !clipped && !shown.chars().any(char::is_control) {
        return shown.into();
    }
    shown
        .chars()
        .take(SHOWN_CHARS)
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_are_named_as_in_a_spreadsheet() {
        let names: Vec<_> = [0, 25, 26, 27, 701, 702, 16383]
            .into_iter()
            .map(column_name)
            .collect();
        assert_eq!(names, ["A", "Z", "AA", "AB", "ZZ", "AAA", "XFD"]);
        for column in [0, 1, 25, 26, 700, 16383, 100_000] {
            assert_eq!(column_index(&column_name(column)), Some(column));
        }
        assert_eq!(column_index("xfd"), Some(16383));
        assert_eq!(column_index("a1"), None);
        assert_eq!(column_index(""), None);
    }

    #[test]
    fn go_to_reads_rows_columns_and_cells() {
        assert_eq!(parse_target("12"), Some(Target::Row(11)));
        assert_eq!(parse_target(" 1,200 "), Some(Target::Row(1199)));
        assert_eq!(parse_target("c"), Some(Target::Column(2)));
        assert_eq!(parse_target("b12"), Some(Target::Cell(11, 1)));
        assert_eq!(parse_target("$AA$5:$AB$9"), Some(Target::Cell(4, 26)));
        for refused in ["", "0", "A0", "12A", "-3", "#", "A1B"] {
            assert_eq!(parse_target(refused), None, "{refused:?}");
        }
    }

    #[test]
    fn numbers_are_read_as_they_are_shown() {
        let cases = [
            ("42", 42.0),
            ("-1.5", -1.5),
            ("1,234.50", 1234.5),
            ("1.234,50", 1234.5),
            ("$1,000", 1000.0),
            ("12%", 0.12),
            ("(300)", -300.0),
            ("1e3", 1000.0),
            ("3,5", 3.5),
        ];
        for (shown, expected) in cases {
            let value = parse_number(shown).unwrap_or(f64::NAN);
            assert!((value - expected).abs() < 1e-9, "{shown}: {value}");
        }
        for not in ["", "abc", "12 apples", "-", ".", "2024-01-05", "1.2.3"] {
            assert_eq!(parse_number(not), None, "{not:?}");
        }
    }

    #[test]
    fn counts_have_separators() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(26_000_000), "26,000,000");
    }

    #[test]
    fn cells_show_one_line() {
        assert_eq!(one_line("plain"), "plain");
        assert_eq!(one_line("a\nb\tc"), "a b c");
        assert_eq!(
            one_line(&"x".repeat(SHOWN_CHARS * 3)).chars().count(),
            SHOWN_CHARS
        );
    }
}
