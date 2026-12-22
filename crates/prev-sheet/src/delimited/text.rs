//! Turning the stored bytes of a cell into the text that is shown, and
//! looking for text in it.

use memchr::memmem;

/// How the bytes of the file stand for text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// With or without a byte order mark. Bytes that are not UTF-8 show as
    /// U+FFFD.
    Utf8,
    Utf16Le,
    Utf16Be,
    Windows1252,
}

impl Encoding {
    /// Bytes in one unit of the text, which is what separators and quotes are
    /// counted in.
    pub(super) fn unit(self) -> u64 {
        match self {
            Self::Utf16Le | Self::Utf16Be => 2,
            Self::Utf8 | Self::Windows1252 => 1,
        }
    }
}

/// The longest text a cell hands to the grid, in characters. A cut is marked
/// by [`CUT`] at the end.
pub(crate) const CELL_CHARS: usize = 1024;
pub(crate) const CUT: char = '\u{2026}';

const WINDOWS_1252: [char; 32] = [
    '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}', '\u{8F}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}', '\u{178}',
];

pub(super) fn windows_1252(byte: u8) -> char {
    match byte {
        0x80..=0x9F => WINDOWS_1252[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

/// Text for one cell, collected piece by piece and kept to [`CELL_CHARS`]
/// unless a larger limit is asked for.
#[derive(Debug)]
pub(super) struct Sink {
    pub text: String,
    left: usize,
    limit: usize,
    pub cut: bool,
}

impl Sink {
    pub fn new(limit: usize) -> Self {
        Self {
            text: String::new(),
            left: limit,
            limit,
            cut: false,
        }
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    pub fn reset(&mut self) {
        self.text.clear();
        self.left = self.limit;
        self.cut = false;
    }

    /// Where to cut back to, should the field turn out not to be quoted.
    pub fn mark(&self) -> (usize, usize, bool) {
        (self.text.len(), self.left, self.cut)
    }

    pub fn truncate(&mut self, mark: (usize, usize, bool)) {
        self.text.truncate(mark.0);
        self.left = mark.1;
        self.cut = mark.2;
    }

    pub fn push_char(&mut self, c: char) {
        if self.left == 0 {
            self.cut = true;
        } else {
            self.text.push(c);
            self.left -= 1;
        }
    }

    /// Adds the stored bytes of `segment`, which holds whole characters.
    pub fn push(&mut self, encoding: Encoding, segment: &[u8]) {
        if segment.is_empty() {
            return;
        }
        if self.left == 0 {
            self.cut = true;
            return;
        }
        match encoding {
            Encoding::Utf8 => self.push_utf8(segment),
            Encoding::Windows1252 => {
                let take = segment.len().min(self.left);
                self.text
                    .extend(segment[..take].iter().map(|&b| windows_1252(b)));
                self.left -= take;
                self.cut |= take < segment.len();
            }
            Encoding::Utf16Le | Encoding::Utf16Be => {
                let little = encoding == Encoding::Utf16Le;
                let units = segment.as_chunks::<2>().0.iter().map(|pair| {
                    if little {
                        u16::from_le_bytes([pair[0], pair[1]])
                    } else {
                        u16::from_be_bytes([pair[0], pair[1]])
                    }
                });
                for c in char::decode_utf16(units) {
                    if self.left == 0 {
                        self.cut = true;
                        return;
                    }
                    self.text.push(c.unwrap_or(char::REPLACEMENT_CHARACTER));
                    self.left -= 1;
                }
            }
        }
    }

    fn push_utf8(&mut self, segment: &[u8]) {
        // No more than `left` characters can be wanted, and a character takes
        // at most four bytes.
        let take = segment.len().min(self.left.saturating_mul(4));
        let shown = String::from_utf8_lossy(&segment[..take]);
        match shown.char_indices().nth(self.left) {
            Some((at, _)) => {
                self.text.push_str(&shown[..at]);
                self.left = 0;
                self.cut = true;
            }
            None => {
                self.text.push_str(&shown);
                self.left -= shown.chars().count();
                self.cut |= take < segment.len();
            }
        }
    }

    /// The text to hand over, with the cut marked.
    pub fn finish(&mut self) -> &str {
        if self.cut {
            self.text.push(CUT);
            self.cut = false;
        }
        &self.text
    }
}

/// Whether the text is a number to be set against the end of the cell.
/// Quick and plain: a sign, digits, one decimal mark (dot or comma), an
/// exponent, a percent sign. Leading zeros (`007`) and more than 15 digits
/// are codes, not quantities, and stay text.
pub(super) fn is_number(text: &[u8]) -> bool {
    let n = text.len();
    if n == 0 || n > 40 {
        return false;
    }
    let digits = |from: usize| {
        text[from..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count()
    };
    let mut i = usize::from(matches!(text[0], b'+' | b'-'));
    let whole = digits(i);
    let first = i;
    i += whole;
    let mut fraction = 0;
    if i < n && matches!(text[i], b'.' | b',') {
        fraction = digits(i + 1);
        i += 1 + fraction;
    }
    if whole + fraction == 0 || (whole > 1 && text[first] == b'0') || (fraction == 0 && whole > 15)
    {
        return false;
    }
    if i < n && matches!(text[i], b'e' | b'E') {
        i += 1;
        i += usize::from(i < n && matches!(text[i], b'+' | b'-'));
        let exponent = digits(i);
        if exponent == 0 {
            return false;
        }
        i += exponent;
    }
    i += usize::from(i < n && text[i] == b'%');
    i == n
}

/// One character to compare with, so that `É` and `é` are the same. Letters
/// that lower-case to several characters stay as they are, and so do those
/// that would lower-case to ASCII (the Kelvin sign), so that an ASCII search
/// never needs to look at anything but ASCII.
pub(super) fn fold(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    if c == '\u{3C2}' {
        return '\u{3C3}';
    }
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(l), None) if !l.is_ascii() => l,
        _ => c,
    }
}

/// How the first filter looks at the stored bytes of a file before any cell
/// is made from them. It never turns away a match.
#[derive(Debug)]
enum Filter {
    None,
    Exact(Box<memmem::Finder<'static>>),
    /// ASCII, any case: the run, in lower case, and the byte of it that is
    /// searched for with its place in the run.
    Ascii {
        run: Vec<u8>,
        anchor: usize,
    },
}

/// A query made ready for many cells.
#[derive(Debug)]
pub(crate) struct Matcher {
    needle: String,
    finder: memmem::Finder<'static>,
    match_case: bool,
    ascii: bool,
    filter: Filter,
}

/// Bytes ranked by how seldom they occur in text; the rarest of a run is
/// the one to look for.
fn rarity(byte: u8) -> usize {
    const COMMON: &[u8] = b" etaoinsrhldcumfpgwybvkxjqz";
    COMMON
        .iter()
        .position(|&b| b == byte)
        .unwrap_or(if byte.is_ascii_digit() { 8 } else { 40 })
}

impl Matcher {
    /// `None` when there is nothing to look for. `utf8` says that the file's
    /// bytes can be searched as they are.
    pub fn new(text: &str, match_case: bool, utf8: bool) -> Option<Self> {
        if text.is_empty() {
            return None;
        }
        let needle: String = if match_case {
            text.to_owned()
        } else {
            text.chars().map(fold).collect()
        };
        let filter = if utf8 {
            filter_for(&needle, match_case)
        } else {
            Filter::None
        };
        Some(Self {
            finder: memmem::Finder::new(needle.as_bytes()).into_owned(),
            ascii: needle.is_ascii(),
            needle,
            match_case,
            filter,
        })
    }

    /// Whether the stored bytes of a stretch of rows may hold a match.
    pub fn may_match(&self, raw: &[u8]) -> bool {
        match &self.filter {
            Filter::None => true,
            Filter::Exact(finder) => finder.find(raw).is_some(),
            Filter::Ascii { run, anchor } => ascii_run_in(raw, run, *anchor),
        }
    }

    /// Whether the text shown for a cell holds the query. `scratch` is kept
    /// for the next call.
    pub fn is_match(&self, text: &str, scratch: &mut String) -> bool {
        if self.match_case {
            return self.finder.find(text.as_bytes()).is_some();
        }
        if self.ascii && text.is_ascii() {
            return ascii_run_in(
                text.as_bytes(),
                self.needle.as_bytes(),
                anchor_of(self.needle.as_bytes()),
            );
        }
        scratch.clear();
        scratch.extend(text.chars().map(fold));
        self.finder.find(scratch.as_bytes()).is_some()
    }
}

fn anchor_of(run: &[u8]) -> usize {
    run.iter()
        .enumerate()
        .max_by_key(|&(_, &b)| rarity(b))
        .map_or(0, |(at, _)| at)
}

fn filter_for(needle: &str, match_case: bool) -> Filter {
    // Quotes may be doubled in the file, so a match is found between them.
    let pieces = || needle.split('"').filter(|piece| !piece.is_empty());
    if match_case {
        return pieces()
            .max_by_key(|piece| piece.len())
            .map_or(Filter::None, |piece| {
                Filter::Exact(Box::new(memmem::Finder::new(piece.as_bytes()).into_owned()))
            });
    }
    let runs = pieces().flat_map(|piece| piece.split(|c: char| !c.is_ascii()));
    if let Some(run) = runs
        .filter(|run| !run.is_empty())
        .max_by_key(|run| run.len())
    {
        let run = run.as_bytes().to_vec();
        let anchor = anchor_of(&run);
        return Filter::Ascii { run, anchor };
    }
    // No ASCII at all: a stretch of characters without case is found as it is.
    let caseless = |c: char| fold(c) == c && c.to_uppercase().eq([c]);
    pieces()
        .flat_map(|piece| piece.split(|c: char| !caseless(c)))
        .filter(|run| !run.is_empty())
        .max_by_key(|run| run.len())
        .map_or(Filter::None, |run| {
            Filter::Exact(Box::new(memmem::Finder::new(run.as_bytes()).into_owned()))
        })
}

/// Looks for `run` (lower case) in `hay`, whatever the case of ASCII letters.
fn ascii_run_in(hay: &[u8], run: &[u8], anchor: usize) -> bool {
    let Some(&byte) = run.get(anchor) else {
        return true;
    };
    let upper = byte.to_ascii_uppercase();
    let mut from = anchor;
    while from + (run.len() - anchor) <= hay.len() {
        let found = if upper == byte {
            memchr::memchr(byte, &hay[from..])
        } else {
            memchr::memchr2(byte, upper, &hay[from..])
        };
        let Some(at) = found else {
            return false;
        };
        let start = from + at - anchor;
        if hay
            .get(start..start + run.len())
            .is_some_and(|piece| piece.eq_ignore_ascii_case(run))
        {
            return true;
        }
        from += at + 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_told_from_codes() {
        for yes in [
            "0",
            "-12",
            "+3.5",
            "1,5",
            ".5",
            "1e10",
            "2.5E-3",
            "40%",
            "123456789012345",
        ] {
            assert!(is_number(yes.as_bytes()), "{yes}");
        }
        for no in [
            "",
            "-",
            ".",
            "007",
            "1234567890123456",
            "1e",
            "12a",
            " 1",
            "1.2.3",
            "0x1F",
        ] {
            assert!(!is_number(no.as_bytes()), "{no}");
        }
    }

    #[test]
    fn a_long_cell_is_cut_on_a_character() {
        let mut sink = Sink::new(CELL_CHARS);
        let long = "é".repeat(5000);
        sink.push(Encoding::Utf8, long.as_bytes());
        sink.push(Encoding::Utf8, b"more");
        assert!(sink.cut);
        let shown = sink.finish().to_owned();
        assert_eq!(shown.chars().count(), CELL_CHARS + 1);
        assert!(shown.ends_with(CUT));
        sink.reset();
        sink.push(Encoding::Utf8, "é".repeat(CELL_CHARS).as_bytes());
        assert_eq!(sink.finish().chars().count(), CELL_CHARS);
    }

    #[test]
    fn windows_1252_and_utf16_decode() {
        let mut sink = Sink::new(10);
        sink.push(Encoding::Windows1252, &[0x80, b'a', 0xE9, 0x93]);
        assert_eq!(sink.finish(), "€aé“");
        sink.reset();
        sink.push(Encoding::Utf16Le, &[0x3D, 0xD8, 0x00, 0xDE, b'x', 0]);
        assert_eq!(sink.finish(), "\u{1F600}x");
        sink.reset();
        sink.push(Encoding::Utf16Be, &[0, b'h', 0xD8]);
        assert_eq!(sink.finish(), "h");
    }

    fn found(query: &str, match_case: bool, text: &str) -> bool {
        let matcher = Matcher::new(query, match_case, true).unwrap();
        let mut scratch = String::new();
        let shown = matcher.is_match(text, &mut scratch);
        // The cheap look at the bytes must never turn away a real match.
        assert!(
            !shown || matcher.may_match(text.as_bytes()),
            "{query} in {text}"
        );
        shown
    }

    #[test]
    fn case_is_right_beyond_ascii() {
        assert!(found("straße", false, "Eine STRAẞE"));
        assert!(found("ÉCOLE", false, "une école"));
        assert!(found("σας", false, "ΣΑΣ ΕΥΧΑΡΙΣΤΩ ΣΑς"));
        assert!(found("Привет", false, "привет мир"));
        assert!(!found("É", true, "é"));
        assert!(found("é", true, "café"));
        assert!(found("日本", false, "これは日本語"));
        assert!(!found("k", false, "\u{212A}"));
    }

    #[test]
    fn ascii_search_ignores_case_and_finds_inside() {
        assert!(found("needle", false, "hay NeEdLe hay"));
        assert!(!found("needle", false, "hay needl"));
        assert!(!found("Needle", true, "needle"));
        assert!(found("a b", false, "xxxA Bxxx"));
        assert!(found("say \"hi\" now", false, "SAY \"HI\" NOW"));
    }
}
