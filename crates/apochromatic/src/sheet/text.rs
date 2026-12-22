//! Text the grid must reason about before it draws: how wide it is, what the
//! columns are called, what a cell's number is.
//!
//! Widths come from the advance of each character, read from the face or, for
//! the interface's font, measured once, so a screen of cells is measured
//! without shaping it.
//! They match shaped text to within a pixel or two, which is enough to decide
//! whether text overflows, whether a number fits and how wide to make a
//! column; drawing itself is shaped by the renderer.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use apochromatic_fonts::Face;
use apochromatic_sheet::{Column, Row};
use iced::Pixels;
use iced::advanced::graphics::text::Paragraph;
use iced::advanced::text::{self, Paragraph as _};
use iced::font::Weight;
use iced::widget::text::LineHeight;

use crate::ui::font::TEXT;

/// Size the advances are measured at; large, so that rounding is small.
const PROBE: f32 = 64.0;
/// Characters beyond ASCII that are remembered of each face; more are measured
/// again.
const KEPT: usize = 4096;
/// Text beyond this is never shaped for one cell: the cell clips it anyway.
pub const SHOWN_CHARS: usize = 600;
/// The most a wrapped cell shows.
pub const WRAPPED_CHARS: usize = 4000;

/// How wide the characters of a face are, in ems.
pub struct Advances {
    ascii: [f32; 128],
    other: Mutex<HashMap<char, f32>>,
    /// An installed face; the interface's own font without.
    face: Option<Arc<Face>>,
    /// What is drawn, where that is another face than `face` and has to be
    /// measured by shaping.
    drawn: Option<iced::Font>,
    /// Whether the face has every character of ASCII.
    whole: bool,
    bold: bool,
}

/// Those of the interface's font.
pub fn interface(bold: bool) -> &'static Advances {
    static ADVANCES: [OnceLock<Advances>; 2] = [const { OnceLock::new() }; 2];
    ADVANCES[usize::from(bold)].get_or_init(|| Advances::new(None, Some(own_font(bold)), bold))
}

fn own_font(bold: bool) -> iced::Font {
    iced::Font {
        weight: if bold { Weight::Bold } else { Weight::Normal },
        ..TEXT
    }
}

impl Advances {
    fn new(face: Option<Arc<Face>>, drawn: Option<iced::Font>, bold: bool) -> Self {
        let mut advances = Self {
            ascii: [0.0; 128],
            other: Mutex::default(),
            whole: face
                .as_ref()
                .is_none_or(|face| ('!'..='~').all(|character| face.has(character))),
            face,
            drawn,
            bold,
        };
        for character in ' '..='\x7e' {
            advances.ascii[character as usize] = advances.find(character);
        }
        // A control character takes no room: cells show it as a space.
        advances.ascii[9] = advances.ascii[32];
        advances
    }

    /// Those of an installed face, and the interface's for what it lacks.
    /// `drawn` is the font to measure where the face itself is not drawn.
    pub fn of(face: Arc<Face>, drawn: Option<iced::Font>, bold: bool) -> Self {
        Self::new(Some(face), drawn, bold)
    }

    fn find(&self, character: char) -> f32 {
        match (&self.drawn, &self.face) {
            (Some(font), _) => Some(measure(character, *font)),
            (None, Some(face)) => own(face, character),
            (None, None) => None,
        }
        .unwrap_or_else(|| interface(self.bold).advance(character))
    }

    fn advance(&self, character: char) -> f32 {
        if let Some(width) = self.ascii.get(character as usize) {
            return *width;
        }
        if character.is_control() {
            return 0.0;
        }
        let other = || self.other.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(width) = other().get(&character) {
            return *width;
        }
        let width = self.find(character);
        let mut other = other();
        if other.len() >= KEPT {
            other.clear();
        }
        other.insert(character, width);
        width
    }

    /// How wide `content` is at `size`, in logical pixels.
    pub fn width(&self, content: &str, size: f32) -> f32 {
        content
            .chars()
            .take(SHOWN_CHARS)
            .map(|character| self.advance(character))
            .sum::<f32>()
            * size
    }

    /// The widest digit, in which workbooks count the width of columns.
    pub fn digit(&self) -> f32 {
        self.ascii[usize::from(b'0')..=usize::from(b'9')]
            .iter()
            .copied()
            .fold(0.0, f32::max)
    }

    /// Whether the face has every character of `content`.
    pub fn cover(&self, content: &str) -> bool {
        let Some(face) = &self.face else {
            return true;
        };
        self.whole && content.is_ascii()
            || content.chars().all(|character| {
                character.is_whitespace() || character.is_control() || face.has(character)
            })
    }
}

fn own(face: &Face, character: char) -> Option<f32> {
    face.advance(face.glyph(character)?)
}

/// The advance of `character` as the renderer shapes it, in ems.
pub fn measure(character: char, font: iced::Font) -> f32 {
    let mut buffer = [0u8; 4];
    let content: &str = character.encode_utf8(&mut buffer);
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
    let input = input.split(':').next()?.trim().replace(
        ['$', ',', '.', ' ', '\'', '\u{2019}', '\u{a0}', '\u{202f}'],
        "",
    );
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

/// How the interface language writes a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Separators {
    pub group: &'static str,
    pub decimal: char,
    /// The fewest digits that are grouped: Spanish writes 1000 but 10.000.
    least: usize,
    /// After the last three digits, groups of two: 12,34,567.
    lakh: bool,
}

impl Separators {
    pub const ENGLISH: Self = Self {
        group: ",",
        decimal: '.',
        least: 4,
        lakh: false,
    };

    /// By CLDR, for the languages of the interface; digits are the Western
    /// ones everywhere, as in the rest of the interface.
    pub fn of(language: &str, region: &str) -> Self {
        let with = |group, decimal| Self {
            group,
            decimal,
            ..Self::ENGLISH
        };
        match (language, region) {
            ("pt", "PT") => Self {
                least: 5,
                ..with("\u{a0}", ',')
            },
            ("es", "MX" | "US") => Self::ENGLISH,
            ("de", "CH" | "LI") => with("\u{2019}", '.'),
            ("de" | "da" | "el" | "id" | "nl" | "ro" | "tr" | "vi" | "ca" | "pt", _) => {
                with(".", ',')
            }
            ("es" | "it", _) => Self {
                least: 5,
                ..with(".", ',')
            },
            ("fr", _) => with("\u{202f}", ','),
            ("pl", _) => Self {
                least: 5,
                ..with("\u{a0}", ',')
            },
            ("cs" | "fi" | "nb" | "no" | "ru" | "sv" | "uk", _) => with("\u{a0}", ','),
            ("hi" | "bn", _) | ("en", "IN") => Self {
                lakh: true,
                ..Self::ENGLISH
            },
            ("hu", _) => Self {
                least: 5,
                ..with("\u{a0}", ',')
            },
            _ => Self::ENGLISH,
        }
    }

    pub fn current() -> Self {
        let language = crate::i18n::language();
        Self::of(
            language.language.as_str(),
            language
                .region
                .as_ref()
                .map_or("", |region| region.as_str()),
        )
    }

    pub fn grouped(self, count: u64) -> String {
        let digits = count.to_string();
        if digits.len() < self.least {
            return digits;
        }
        let mut out = String::with_capacity(digits.len() * 2);
        for (index, digit) in digits.chars().enumerate() {
            let left = digits.len() - index;
            let boundary = if self.lakh && left > 3 {
                (left - 3).is_multiple_of(2)
            } else {
                left.is_multiple_of(3)
            };
            if index > 0 && boundary {
                out.push_str(self.group);
            }
            out.push(digit);
        }
        out
    }

    /// A sum or average, to four places at most.
    pub fn number(self, value: f64) -> String {
        if !value.is_finite() {
            return String::new();
        }
        let rounded = (value.abs() * 10_000.0).round() / 10_000.0;
        let whole = self.grouped(rounded.trunc() as u64);
        let fraction = format!("{:.4}", rounded.fract());
        let fraction = fraction
            .split_once('.')
            .map_or("", |(_, places)| places)
            .trim_end_matches('0');
        let sign = if value < 0.0 && rounded > 0.0 {
            "-"
        } else {
            ""
        };
        if fraction.is_empty() {
            format!("{sign}{whole}")
        } else {
            format!("{sign}{whole}{}{fraction}", self.decimal)
        }
    }
}

/// `count` with the separators of the interface language.
pub fn grouped(count: u64) -> String {
    Separators::current().grouped(count)
}

/// `shown` cut to `room` with an ellipsis, or `None` when all of it fits.
/// Numbers lose their end too: what is left with the mark cannot be taken
/// for the value.
pub fn fit(shown: &str, room: f32, size: f32, face: &Advances) -> Option<String> {
    let dots = face.advance('\u{2026}') * size;
    let mut used = 0.0;
    // Where to cut if the rest turns out not to fit.
    let mut cut = 0;
    for (count, (at, character)) in shown.char_indices().enumerate() {
        used += face.advance(character) * size;
        // Measuring is off by up to a pixel or so from what is shaped.
        if used > room + 1.0 || count >= SHOWN_CHARS {
            let mut text = shown.get(..cut).unwrap_or_default().trim_end().to_owned();
            text.push('\u{2026}');
            return Some(text);
        }
        if used + dots <= room {
            cut = at + character.len_utf8();
        }
    }
    None
}

/// Whether a line may break beside this character with no space there.
fn breaks_anywhere(character: char) -> bool {
    matches!(character as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFF60 | 0x20000..=0x3FFFF)
}

/// Breaks `shown` into lines no wider than `room`, at most `most` of them.
/// The last one ends with an ellipsis if there was more.
pub fn lines(shown: &str, room: f32, size: f32, face: &Advances, most: usize) -> Vec<String> {
    let most = most.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut rest = shown.trim_end_matches(['\n', '\r']);
    loop {
        if lines.len() + 1 == most {
            let (line, more) = match rest.find(['\n', '\r']) {
                Some(at) => (rest.get(..at).unwrap_or_default(), true),
                None => (rest, false),
            };
            let line = one_line(line);
            lines.push(match fit(&line, room, size, face) {
                Some(cut) => cut,
                None if more => fit(&format!("{line}\u{2026}"), room, size, face)
                    .unwrap_or_else(|| format!("{line}\u{2026}")),
                None => line.into_owned(),
            });
            return lines;
        }
        let (end, next) = line_end(rest, room, size, face);
        lines.push(one_line(rest.get(..end).unwrap_or_default().trim_end()).into_owned());
        rest = match rest.get(next..) {
            Some(rest) if next > 0 && !rest.is_empty() => rest,
            _ => return lines,
        };
    }
}

/// Where the first line of `text` ends and the next begins.
fn line_end(text: &str, room: f32, size: f32, face: &Advances) -> (usize, usize) {
    let mut used = 0.0;
    // The last place a break is allowed: end of line, start of the next.
    let mut allowed: Option<(usize, usize)> = None;
    let mut previous: Option<char> = None;
    for (at, character) in text.char_indices() {
        if character == '\n' || character == '\r' {
            let after = text.get(at..).unwrap_or_default();
            let length = if after.starts_with("\r\n") { 2 } else { 1 };
            return (at, at + length);
        }
        let after = at + character.len_utf8();
        if at > 0
            && (breaks_anywhere(character) || previous.is_some_and(breaks_anywhere))
            && !matches!(
                character,
                '\u{3001}' | '\u{3002}' | '\u{ff0c}' | '\u{ff01}' | '\u{ff1f}'
            )
        {
            allowed = Some((at, at));
        }
        used += face.advance(character) * size;
        if character == ' ' || character == '\t' {
            allowed = Some((at, after));
        } else if used > room + 1.0 {
            // At least one character on every line, or it would never end.
            return allowed.filter(|(_, next)| *next > 0).unwrap_or(if at == 0 {
                (after, after)
            } else {
                (at, at)
            });
        } else if matches!(character, '-' | '/') {
            allowed = Some((after, after));
        }
        previous = Some(character);
    }
    (text.len(), text.len())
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
    fn numbers_follow_the_language() {
        let shown = |language, region| Separators::of(language, region).number(-1_234_567.25);
        assert_eq!(shown("en", ""), "-1,234,567.25");
        assert_eq!(shown("de", ""), "-1.234.567,25");
        assert_eq!(shown("fr", ""), "-1\u{202f}234\u{202f}567,25");
        assert_eq!(shown("hi", ""), "-12,34,567.25");
        assert_eq!(Separators::of("es", "").grouped(1234), "1234");
        assert_eq!(Separators::of("es", "").grouped(12345), "12.345");
        // What is written that way can be typed into the position box.
        assert_eq!(parse_target("1.234"), Some(Target::Row(1233)));
        assert_eq!(parse_target("1\u{202f}234"), Some(Target::Row(1233)));
    }

    #[test]
    fn sums_are_shown_to_four_places_at_most() {
        let number = |value| Separators::ENGLISH.number(value);
        assert_eq!(number(0.0), "0");
        assert_eq!(number(1234.5), "1,234.5");
        assert_eq!(number(-3.0), "-3");
        assert_eq!(number(1.0 / 3.0), "0.3333");
        assert_eq!(number(2.00001), "2");
        assert_eq!(number(f64::NAN), "");
    }

    #[test]
    fn what_does_not_fit_ends_with_a_mark() {
        let all = interface(false).width("12/1/2010 8:26", 14.0);
        assert_eq!(fit("12/1/2010 8:26", all, 14.0, interface(false)), None);
        let cut = fit("12/1/2010 8:26", all * 0.7, 14.0, interface(false)).unwrap();
        assert!(
            cut.ends_with('\u{2026}') && cut.starts_with("12/1"),
            "{cut}"
        );
        assert!(interface(false).width(&cut, 14.0) <= all * 0.7 + 1.0);
        assert_eq!(fit("123", 1.0, 14.0, interface(false)).unwrap(), "\u{2026}");
    }

    #[test]
    fn wrapped_text_is_broken_into_whole_lines() {
        let room = interface(false).width("one two ", 14.0);
        assert_eq!(
            lines("one two three\nfour", room, 14.0, interface(false), 9),
            ["one two", "three", "four"]
        );
        let two = lines("one two three\nfour", room, 14.0, interface(false), 2);
        assert_eq!(two.len(), 2);
        assert_eq!(two[0], "one two");
        assert!(two[1].ends_with('\u{2026}'), "{two:?}");
        // A break alone hides more too, and nothing loops on a sliver.
        assert_eq!(
            lines("a\r\nb", 200.0, 14.0, interface(false), 1),
            ["a\u{2026}"]
        );
        assert_eq!(
            lines("abc", 0.0, 14.0, interface(false), 9),
            ["a", "b", "c"]
        );
        assert_eq!(
            lines("a\n\nb", 200.0, 14.0, interface(false), 9),
            ["a", "", "b"]
        );
        assert_eq!(lines("", 10.0, 14.0, interface(false), 3), [""]);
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
