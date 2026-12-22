//! Working out how a file is written from its first 64 KB: the encoding, the
//! separator, whether the first row names the columns.

use super::DelimitedOptions;
use super::text::{Encoding, fold, is_number, windows_1252};

pub(super) const SAMPLE: usize = 64 << 10;

const SEPARATORS: [u8; 4] = *b",\t;|";

#[derive(Debug)]
pub(super) struct Detected {
    pub encoding: Encoding,
    /// Bytes at the start that are not data: a byte order mark, and a `sep=`
    /// line.
    pub data_start: u64,
    pub separator: u8,
    pub header: bool,
    /// The widest of the rows in the sample.
    pub columns: u32,
    /// Rows that ended in the sample and the bytes they take, to estimate with.
    pub sample_rows: u64,
    pub sample_bytes: u64,
}

pub(super) fn detect(sample: &[u8], whole: bool, options: &DelimitedOptions) -> Detected {
    let (encoding, mark) = encoding_of(sample, whole, options.encoding);
    let text = decode(&sample[mark..], encoding);
    let unit = encoding.unit() as usize;
    let mut skipped = 0;
    let mut forced = None;
    if let Some(line) = separator_line(text.as_bytes()) {
        forced = Some(text.as_bytes()[4]);
        skipped = line;
    }
    let body = &text.as_bytes()[skipped..];
    let separator = options
        .separator
        .or(forced)
        .unwrap_or_else(|| guess_separator(body, whole));
    let counts = field_counts(body, separator, 200);
    let columns = counts.fields.iter().copied().max().unwrap_or(1);
    let consumed_chars = String::from_utf8_lossy(&body[..counts.consumed])
        .chars()
        .count();
    Detected {
        encoding,
        data_start: (mark + skipped * unit) as u64,
        separator,
        header: options
            .header
            .unwrap_or_else(|| guess_header(&first_row(body, separator))),
        columns: u32::try_from(columns).unwrap_or(u32::MAX),
        sample_rows: counts.ended as u64,
        sample_bytes: if unit == 2 {
            consumed_chars * 2
        } else {
            counts.consumed
        } as u64,
    }
}

/// The encoding and the length in bytes of the mark that tells it.
fn encoding_of(sample: &[u8], whole: bool, forced: Option<Encoding>) -> (Encoding, usize) {
    let mark = |encoding| match encoding {
        Encoding::Utf8 if sample.starts_with(&[0xEF, 0xBB, 0xBF]) => 3,
        Encoding::Utf16Le if sample.starts_with(&[0xFF, 0xFE]) => 2,
        Encoding::Utf16Be if sample.starts_with(&[0xFE, 0xFF]) => 2,
        _ => 0,
    };
    let encoding = forced.unwrap_or_else(|| {
        if sample.starts_with(&[0xFF, 0xFE]) {
            Encoding::Utf16Le
        } else if sample.starts_with(&[0xFE, 0xFF]) {
            Encoding::Utf16Be
        } else {
            match std::str::from_utf8(sample) {
                Ok(_) => Encoding::Utf8,
                // A character cut by the end of the sample is not an error.
                Err(error) if error.error_len().is_none() && !whole => Encoding::Utf8,
                Err(_) => Encoding::Windows1252,
            }
        }
    });
    (encoding, mark(encoding))
}

fn decode(bytes: &[u8], encoding: Encoding) -> String {
    match encoding {
        Encoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        Encoding::Windows1252 => bytes.iter().map(|&b| windows_1252(b)).collect(),
        Encoding::Utf16Le | Encoding::Utf16Be => {
            let little = encoding == Encoding::Utf16Le;
            let units = bytes.as_chunks::<2>().0.iter().map(|pair| {
                if little {
                    u16::from_le_bytes([pair[0], pair[1]])
                } else {
                    u16::from_be_bytes([pair[0], pair[1]])
                }
            });
            char::decode_utf16(units)
                .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        }
    }
}

/// The length of a first line `sep=X`, which Excel writes to say what the
/// separator is.
fn separator_line(text: &[u8]) -> Option<usize> {
    if !text.starts_with(b"sep=") {
        return None;
    }
    let separator = *text.get(4)?;
    if !separator.is_ascii() || matches!(separator, b'"' | b'\r' | b'\n') {
        return None;
    }
    match text.get(5..7)? {
        [b'\r', b'\n'] => Some(7),
        [b'\n' | b'\r', _] => Some(6),
        _ => None,
    }
}

/// The fields of the first row, as many as are needed to judge a header by,
/// by the rules of `machine` without the limit on quotes.
fn first_row(text: &[u8], separator: u8) -> Vec<String> {
    const MOST: usize = 256;
    let mut row = Vec::new();
    let mut field = Vec::new();
    let (mut quoted, mut start_of_field) = (false, true);
    let mut i = 0;
    while i < text.len() && row.len() < MOST {
        let b = text[i];
        i += 1;
        if quoted {
            if b != b'"' {
                field.push(b);
            } else if text.get(i) == Some(&b'"') {
                field.push(b);
                i += 1;
            } else {
                quoted = false;
            }
        } else if b == b'"' && start_of_field {
            quoted = true;
            start_of_field = false;
        } else if b == separator || b == b'\n' || b == b'\r' {
            row.push(String::from_utf8_lossy(&field).into_owned());
            field.clear();
            start_of_field = true;
            if b != separator {
                return row;
            }
        } else {
            field.push(b);
            start_of_field = false;
        }
    }
    if !field.is_empty() && row.len() < MOST {
        row.push(String::from_utf8_lossy(&field).into_owned());
    }
    row
}

struct Counts {
    /// The fields in each of the first rows. The last is a row cut by the
    /// end of the text, unless the text ends with a row end.
    fields: Vec<usize>,
    /// How many of the rows ended with a row end.
    ended: usize,
    /// Where the row after those starts.
    consumed: usize,
}

/// How many fields each of the first `max` rows has, without making the text
/// of any.
fn field_counts(text: &[u8], separator: u8, max: usize) -> Counts {
    let mut counts = Vec::new();
    let mut consumed = 0;
    let (mut fields, mut quoted, mut start_of_field, mut started) = (1, false, true, false);
    let mut ended = 0;
    let mut i = 0;
    while i < text.len() && counts.len() < max {
        let b = text[i];
        i += 1;
        started = true;
        if quoted {
            if b == b'"' {
                if text.get(i) == Some(&b'"') {
                    i += 1;
                } else {
                    quoted = false;
                }
            }
        } else if b == b'"' && start_of_field {
            quoted = true;
            start_of_field = false;
        } else if b == separator {
            fields += 1;
            start_of_field = true;
        } else if b == b'\n' || b == b'\r' {
            if b == b'\r' && text.get(i) == Some(&b'\n') {
                i += 1;
            }
            counts.push(fields);
            ended += 1;
            consumed = i;
            (fields, start_of_field, started) = (1, true, false);
        } else {
            start_of_field = false;
        }
    }
    if started && counts.len() < max {
        counts.push(fields);
    }
    Counts {
        fields: counts,
        ended,
        consumed,
    }
}

/// The separator that gives the most rows with the same number of fields,
/// provided that is more than one.
fn guess_separator(text: &[u8], whole: bool) -> u8 {
    let mut best = (0, 0, b',');
    for separator in SEPARATORS {
        let Counts {
            fields: mut counts,
            ended,
            ..
        } = field_counts(text, separator, 200);
        if ended > 0 && !whole {
            counts.truncate(ended);
        }
        counts.sort_unstable();
        let (mut mode, mut support) = (0, 0);
        for run in counts.chunk_by(|a, b| a == b) {
            if run.len() > support || (run.len() == support && run[0] > mode) {
                (mode, support) = (run[0], run.len());
            }
        }
        if mode > 1 && (support, mode) > (best.0, best.1) {
            best = (support, mode, separator);
        }
    }
    best.2
}

/// The first row names the columns if it is all text, has no empty names and
/// no name twice. The first of several may be empty: programs that number the
/// rows leave the numbers without a name.
fn guess_header(first: &[String]) -> bool {
    if first.is_empty() {
        return false;
    }
    let text = |cell: &String| !cell.is_empty() && !is_number(cell.as_bytes());
    let named = match first {
        [corner, names @ ..] if corner.is_empty() && names.len() >= 2 => names,
        all => all,
    };
    if !named.iter().all(text) {
        return false;
    }
    let mut names: Vec<String> = first
        .iter()
        .map(|name| name.chars().map(fold).collect())
        .collect();
    names.sort_unstable();
    names.dedup();
    names.len() == first.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detect_text(text: &str) -> Detected {
        detect(text.as_bytes(), true, &DelimitedOptions::default())
    }

    #[test]
    fn the_separator_is_the_one_that_splits_rows_alike() {
        assert_eq!(detect_text("a;b;c\n1,5;2;3\n4;5,5;6\n").separator, b';');
        assert_eq!(detect_text("a\tb\n1\t2\n").separator, b'\t');
        assert_eq!(detect_text("x|y|z\n1|2|3\n").separator, b'|');
        assert_eq!(detect_text("a,b,c\n\"1,5;7\",2,3\n").separator, b',');
        assert_eq!(detect_text("just words\nmore words\n").separator, b',');
        assert_eq!(detect_text("").separator, b',');
    }

    #[test]
    fn a_first_line_can_say_what_the_separator_is() {
        let found = detect_text("sep=|\r\nA,B|C\r\n1|2\r\n");
        assert_eq!((found.separator, found.data_start), (b'|', 7));
        assert_eq!(found.columns, 2);
    }

    #[test]
    fn encodings_are_told_by_marks_and_content() {
        let utf8 = detect(b"\xEF\xBB\xBFa,b\n", true, &DelimitedOptions::default());
        assert_eq!((utf8.encoding, utf8.data_start), (Encoding::Utf8, 3));
        let le = detect(b"\xFF\xFEa\0,\0b\0\n\0", true, &DelimitedOptions::default());
        assert_eq!(
            (le.encoding, le.data_start, le.columns),
            (Encoding::Utf16Le, 2, 2)
        );
        let be = detect(b"\xFE\xFF\0a\0;\0b\0\n", true, &DelimitedOptions::default());
        assert_eq!((be.encoding, be.separator), (Encoding::Utf16Be, b';'));
        let ansi = detect(b"caf\xE9,pr\xEAt\n", true, &DelimitedOptions::default());
        assert_eq!(ansi.encoding, Encoding::Windows1252);
        // A character cut by the end of the sample is still UTF-8.
        let cut = detect(
            "é,é\n".as_bytes().split_last().unwrap().1,
            false,
            &DelimitedOptions::default(),
        );
        assert_eq!(cut.encoding, Encoding::Utf8);
    }

    #[test]
    fn a_header_is_a_row_of_distinct_names() {
        assert!(detect_text("id,name\n1,a\n").header);
        assert!(!detect_text("1,a\n2,b\n").header);
        assert!(!detect_text("x,x\n1,2\n").header);
        assert!(!detect_text("a,\n1,2\n").header);
        assert!(detect_text(",a,b\n0,1,2\n").header);
        assert!(!detect_text(",a\n0,1\n").header);
        let forced = DelimitedOptions {
            header: Some(true),
            ..Default::default()
        };
        assert!(detect(b"1,2\n", true, &forced).header);
    }

    #[test]
    fn quoted_line_breaks_stay_in_one_row() {
        let found = detect_text("a,b\n\"x\ny\",\"p\"\"q\"\n");
        assert_eq!((found.sample_rows, found.columns), (2, 2));
    }
}
