use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::machine::{CR, LF, QUOTE};
use super::map::Tuning;
use super::*;
use crate::Kind;

struct TempFile(PathBuf);

impl TempFile {
    fn new(bytes: &[u8]) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "apochromatic-sheet-delim-{}-{n}",
            std::process::id()
        ));
        std::fs::write(&path, bytes).unwrap();
        Self(path)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        std::fs::remove_file(&self.0).ok();
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// The rules written out byte by byte, with nothing shared with the code
/// tested: rows as lists of fields, and where each starts.
struct Plain {
    rows: Vec<Vec<String>>,
    starts: Vec<usize>,
}

fn plain(d: &[u8], sep: u8, cap: usize) -> Plain {
    #[derive(PartialEq, Clone, Copy)]
    enum S {
        Start,
        Text,
        Quoted,
    }
    let mut out = Plain {
        rows: Vec::new(),
        starts: Vec::new(),
    };
    if d.is_empty() {
        return out;
    }
    out.starts.push(0);
    let (mut st, mut open, mut i, mut prev) = (S::Start, 0, 0, LF);
    let (mut row, mut field): (Vec<String>, String) = (Vec::new(), String::new());
    let (mut mark, mut first, mut closed) = (0, true, false);
    let mut pending = false;
    while i < d.len() {
        let b = d[i];
        pending = true;
        if st == S::Quoted {
            if i - open > cap {
                field.truncate(mark);
                if first {
                    field.push('"');
                }
                st = S::Text;
                i = open + 1;
                prev = QUOTE;
                continue;
            }
            if b == QUOTE {
                st = S::Start;
                closed = true;
            } else {
                field.push(char::from(b));
            }
            prev = b;
            i += 1;
            continue;
        }
        let was_closed = std::mem::replace(&mut closed, false);
        if b == QUOTE {
            if st == S::Start {
                st = S::Quoted;
                open = i;
                first = !was_closed;
                if was_closed {
                    field.push('"');
                }
                mark = field.len();
            } else {
                field.push('"');
                st = S::Text;
            }
        } else if b == LF && prev == CR && st == S::Start {
            // The second half of CR LF.
            pending = false;
        } else if b == LF || b == CR {
            row.push(std::mem::take(&mut field));
            out.rows.push(std::mem::take(&mut row));
            let next = if b == CR && d.get(i + 1) == Some(&LF) {
                i + 2
            } else {
                i + 1
            };
            if next < d.len() {
                out.starts.push(next);
            }
            st = S::Start;
            pending = false;
        } else if b == sep {
            row.push(std::mem::take(&mut field));
            st = S::Start;
        } else {
            if was_closed {
                field.push('"');
            }
            field.push(char::from(b));
            st = S::Text;
        }
        prev = b;
        i += 1;
    }
    if pending || out.rows.len() < out.starts.len() {
        row.push(field);
        out.rows.push(row);
    }
    out
}

/// How many random inputs a test tries; `APOCHROMATIC_SHEET_ROUNDS` asks for more.
fn rounds(usual: usize) -> usize {
    std::env::var("APOCHROMATIC_SHEET_ROUNDS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(usual)
}

fn random_input(rng: &mut Rng) -> Vec<u8> {
    const ALPHABET: &[u8] = b"\"\",,\n\n\r\r\n a ab";
    let n = rng.below(220) as usize;
    (0..n)
        .map(|_| ALPHABET[rng.below(ALPHABET.len() as u64) as usize])
        .collect()
}

fn open_with(
    bytes: &[u8],
    tuning: Tuning,
    options: &DelimitedOptions,
) -> (DelimitedSheet, TempFile) {
    let file = TempFile::new(bytes);
    let sheet = DelimitedSheet::open(&file.0, options, tuning).unwrap();
    (sheet, file)
}

fn comma() -> DelimitedOptions {
    DelimitedOptions {
        separator: Some(b','),
        header: Some(false),
        ..Default::default()
    }
}

fn tuning(threads: usize, part: u64, cap: u64, every: u64) -> Tuning {
    Tuning {
        threads,
        part,
        cap,
        every,
        // Sometimes the bytes decide where marks go, not the rows.
        span: if every.is_multiple_of(2) {
            every * 5
        } else {
            1 << 20
        },
        job: 40,
    }
}

fn cells(
    sheet: &DelimitedSheet,
    rows: Range<Row>,
    columns: Range<Column>,
) -> (Range<Row>, BTreeMap<(Row, Column), String>) {
    let mut block = Block::default();
    sheet
        .read(rows, columns, &Cancel::default(), &mut block)
        .unwrap();
    let found = block
        .cells()
        .iter()
        .map(|cell| ((cell.row, cell.column), block.text(cell).to_owned()))
        .collect();
    (block.rows(), found)
}

fn expected(
    plain: &Plain,
    rows: Range<Row>,
    columns: Range<Column>,
) -> BTreeMap<(Row, Column), String> {
    let mut found = BTreeMap::new();
    for row in rows {
        let Some(fields) = plain.rows.get(row as usize) else {
            break;
        };
        for (column, text) in fields.iter().enumerate() {
            if columns.contains(&(column as Column)) && !text.is_empty() {
                found.insert((row, column as Column), text.clone());
            }
        }
    }
    found
}

fn check_one(bytes: &[u8], tuning: Tuning, rng: &mut Rng) {
    let (sheet, _file) = open_with(bytes, tuning, &comma());
    sheet.map(&Cancel::default(), &mut |_| {}).unwrap();
    let want = plain(bytes, b',', tuning.cap as usize);
    let shape = sheet.shape();
    let context = format!("{:?} {tuning:?}", String::from_utf8_lossy(bytes));
    assert_eq!(
        shape.rows,
        Count::Exact(want.rows.len() as u64),
        "{context}"
    );
    let marks = sheet.map.marks();
    for mark in marks
        .iter()
        .filter(|mark| mark.row < want.rows.len() as u64)
    {
        assert_eq!(
            want.starts.get(mark.row as usize).copied(),
            Some(mark.offset as usize),
            "{context}"
        );
    }
    assert!(
        marks
            .windows(2)
            .all(|pair| pair[1].row - pair[0].row <= 2 * tuning.every),
        "{context}"
    );
    let total = want.rows.len() as u64;
    for _ in 0..4 {
        let start = rng.below(total + 2);
        let end = start + rng.below(6);
        let first = rng.below(3) as Column;
        let columns = first..first + 1 + rng.below(4) as Column;
        let (read, got) = cells(&sheet, start..end, columns.clone());
        assert_eq!(read, start..end.min(total).max(start), "{context}");
        assert_eq!(
            got,
            expected(&want, start..end, columns.clone()),
            "{context} rows {start}..{end} {columns:?}"
        );
    }
}

#[test]
fn random_input_gives_the_same_rows_whatever_the_parts() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..rounds(800) {
        let bytes = random_input(&mut rng);
        let cap = if rng.below(3) == 0 {
            1 << 20
        } else {
            1 + rng.below(40)
        };
        let tuning = tuning(
            1 + rng.below(4) as usize,
            1 + rng.below(30),
            cap,
            1 + rng.below(4),
        );
        check_one(&bytes, tuning, &mut rng);
    }
}

#[test]
fn vector_sized_parts_preserve_marks_and_quote_recovery() {
    let mut rng = Rng(718);
    for part in [256, 257, 288, 511, 512, 513] {
        let mut data = b"a,\"one\ntwo\",\"one\"\"two\"\r\nx,\"\",123\n".repeat(100);
        data.extend_from_slice(b"a,\"unterminated\n");
        data.extend_from_slice(&b"next,row\r\n".repeat(150));
        check_one(&data, tuning(4, part, 600, 7), &mut rng);
    }
}

#[test]
fn automatic_parts_preserve_wide_rows_and_explicit_tuning() {
    // Include a non-ASCII unit whose low byte is a quote, plus an actual
    // quoted newline. The map and the cursor must agree across parts.
    let row = "漢,\"a\nb\",™\r\n";
    let text = row.repeat(105_000);
    let wide: Vec<_> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let options = DelimitedOptions {
        encoding: Some(Encoding::Utf16Le),
        ..comma()
    };
    for threads in [0, 3] {
        let settings = tuning(threads, 1 << 20, 1 << 20, 1024);
        let (sheet, _file) = open_with(&wide, settings, &options);
        if threads == 0 {
            assert_eq!(sheet.tuning.part, 256 << 10);
        } else {
            assert_eq!(sheet.tuning.part, settings.part);
            assert_eq!(sheet.tuning.threads, threads);
        }
        sheet.map(&Cancel::default(), &mut |_| {}).unwrap();
        assert_eq!(sheet.shape().rows, Count::Exact(105_000));
        let (_, got) = cells(&sheet, 104_999..105_000, 0..3);
        assert_eq!(got[&(104_999, 1)], "a\nb");
        assert_eq!(got[&(104_999, 2)], "™");
    }
}

#[test]
fn every_part_size_and_thread_count_agrees_on_one_input() {
    let mut rng = Rng(7);
    const ALPHABET: &[u8] = b"\"a,\n\r\"b ,\"\n";
    let bytes: Vec<u8> = (0..600)
        .map(|_| ALPHABET[rng.below(ALPHABET.len() as u64) as usize])
        .collect();
    for part in 1..=40 {
        for threads in [1, 2, 3, 8] {
            check_one(&bytes, tuning(threads, part, 25, 3), &mut rng);
        }
    }
}

#[test]
fn a_quote_with_no_partner_does_not_swallow_the_file() {
    let mut text = String::from("a,\"unclosed\n");
    for i in 0..200 {
        text.push_str(&format!("{i},x\n"));
    }
    for part in [7, 64, 4096] {
        let (sheet, _file) = open_with(text.as_bytes(), tuning(2, part, 50, 8), &comma());
        sheet.map(&Cancel::default(), &mut |_| {}).unwrap();
        // The quote is text, the line is its own row, and so are the rest.
        assert_eq!(sheet.shape().rows, Count::Exact(201), "part {part}");
        let (_, got) = cells(&sheet, 0..2, 0..3);
        assert_eq!(got[&(0, 1)], "\"unclosed");
        assert_eq!(got[&(1, 0)], "0");
    }
    // With room enough, the same quote does run on, as the rules say.
    let (sheet, _file) = open_with(text.as_bytes(), tuning(2, 64, 1 << 20, 8), &comma());
    sheet.map(&Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!(sheet.shape().rows, Count::Exact(1));
}

#[test]
fn utf16_gives_the_same_rows_as_utf8() {
    let mut rng = Rng(99);
    for _ in 0..rounds(300) {
        let bytes = random_input(&mut rng);
        let want = plain(&bytes, b',', 30);
        for little in [true, false] {
            let mut file = if little {
                vec![0xFF, 0xFE]
            } else {
                vec![0xFE, 0xFF]
            };
            for &b in &bytes {
                file.extend(if little { [b, 0] } else { [0, b] });
            }
            let options = DelimitedOptions {
                encoding: Some(if little {
                    Encoding::Utf16Le
                } else {
                    Encoding::Utf16Be
                }),
                ..comma()
            };
            let tuning = tuning(2, 1 + rng.below(20), 30, 2);
            let (sheet, _file) = open_with(&file, tuning, &options);
            sheet.map(&Cancel::default(), &mut |_| {}).unwrap();
            assert_eq!(
                sheet.shape().rows,
                Count::Exact(want.rows.len() as u64),
                "{bytes:?}"
            );
            let (_, got) = cells(&sheet, 0..1000, 0..10);
            assert_eq!(got, expected(&want, 0..1000, 0..10), "{bytes:?}");
        }
    }
}

#[test]
fn find_agrees_with_looking_at_every_cell() {
    let mut rng = Rng(5);
    let queries = ["a", "A", "ab", "\"", "a,b", "b a", "É"];
    for _ in 0..rounds(200) {
        let mut bytes = random_input(&mut rng);
        bytes.extend_from_slice("\nÉcole,é,x\"\"é\n".as_bytes());
        let tuning = tuning(
            1 + rng.below(3) as usize,
            1 + rng.below(40),
            1 << 20,
            1 + rng.below(3),
        );
        let (sheet, _file) = open_with(&bytes, tuning, &comma());
        if rng.below(4) != 0 {
            sheet.map(&Cancel::default(), &mut |_| {}).unwrap();
        }
        let want = plain(&bytes, b',', 1 << 20);
        for query in queries {
            for match_case in [true, false] {
                let mut hits = Vec::new();
                let query = Query {
                    text: query.to_owned(),
                    match_case,
                };
                sheet
                    .find(&query, &Cancel::default(), &mut |batch| {
                        hits.extend_from_slice(batch)
                    })
                    .unwrap();
                let fold = |text: &str| text.chars().map(text::fold).collect::<String>();
                let mut brute = Vec::new();
                for (row, fields) in want.rows.iter().enumerate() {
                    for (column, text) in fields.iter().enumerate() {
                        // The file is read as UTF-8: bytes of é arrive as chars.
                        let shown = String::from_utf8_lossy(
                            &text.chars().map(|c| c as u32 as u8).collect::<Vec<_>>(),
                        )
                        .into_owned();
                        let found = if match_case {
                            shown.contains(&query.text)
                        } else {
                            fold(&shown).contains(&fold(&query.text))
                        };
                        if found {
                            brute.push(Hit {
                                row: row as Row,
                                column: column as Column,
                            });
                        }
                    }
                }
                assert_eq!(
                    hits,
                    brute,
                    "{:?} {query:?}",
                    String::from_utf8_lossy(&bytes)
                );
            }
        }
    }
}

#[test]
fn small_files_are_exact_at_once_and_big_ones_readable_before_the_map() {
    let sheet = open_with(
        b"a,b\n1,2\n3,4",
        Tuning::standard(),
        &DelimitedOptions::default(),
    );
    assert_eq!(sheet.0.shape().rows, Count::Exact(3));
    assert_eq!(sheet.0.shape().columns, 2);
    let mut text = String::new();
    for i in 0..500 {
        text.push_str(&format!("{i},\"q\nz\"\n"));
    }
    let (sheet, _file) = open_with(text.as_bytes(), tuning(2, 64, 100, 8), &comma());
    assert!(matches!(sheet.shape().rows, Count::Estimate(_)));
    let (_, got) = cells(&sheet, 300..302, 0..2);
    assert_eq!(got[&(301, 0)], "301");
    assert_eq!(got[&(301, 1)], "q\nz");
    sheet.map(&Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!(sheet.shape().rows, Count::Exact(500));
}

#[test]
fn edge_files() {
    let rows = |bytes: &[u8]| {
        let (sheet, _file) = open_with(
            bytes,
            tuning(1, 1 << 20, 1 << 20, 1024),
            &DelimitedOptions::default(),
        );
        sheet.shape()
    };
    assert_eq!(rows(b"").rows, Count::Exact(0));
    assert_eq!(rows(b"\xEF\xBB\xBF").rows, Count::Exact(0));
    assert_eq!(rows(b"id,name\n").rows, Count::Exact(1));
    assert_eq!(rows(b"id,name\r\n1,a\r\n").rows, Count::Exact(2));
    assert_eq!(rows(b"1,a\r2,b\r3,c").rows, Count::Exact(3));
    assert_eq!(rows(b"a\n\n\nb").rows, Count::Exact(4));
    assert_eq!(rows(b"a,b\n\"x\ny\",1").rows, Count::Exact(2));
    let (sheet, _file) = open_with(b"a,b\0c\n\0,\0\n", Tuning::standard(), &comma());
    let (_, got) = cells(&sheet, 0..2, 0..2);
    assert_eq!(got[&(0, 1)], "b\0c");
    assert_eq!(got[&(1, 0)], "\0");
}

#[test]
fn long_cells_are_cut_and_numbers_are_told() {
    let text = format!(
        "{},12,007,-3.5,\"{}\"\n",
        "é".repeat(5000),
        "x".repeat(1024)
    );
    let (sheet, _file) = open_with(text.as_bytes(), Tuning::standard(), &comma());
    let mut block = Block::default();
    sheet
        .read(0..1, 0..9, &Cancel::default(), &mut block)
        .unwrap();
    let kinds: Vec<_> = block
        .cells()
        .iter()
        .map(|cell| (cell.kind, block.text(cell).chars().count()))
        .collect();
    assert_eq!(
        kinds,
        [
            (Kind::Text, 1025),
            (Kind::Number, 2),
            (Kind::Text, 3),
            (Kind::Number, 4),
            (Kind::Text, 1024)
        ]
    );
    assert!(block.text(&block.cells()[0]).ends_with('\u{2026}'));
}

#[test]
fn a_file_cut_short_while_open_is_reported() {
    let text = "a,b\n".repeat(50_000);
    let (sheet, file) = open_with(text.as_bytes(), tuning(1, 4096, 100, 8), &comma());
    std::fs::write(&file.0, &text.as_bytes()[..1000]).unwrap();
    let mut block = Block::default();
    assert!(matches!(
        sheet.read(0..5, 0..2, &Cancel::default(), &mut block),
        Err(Error::Changed)
    ));
    assert!(matches!(
        sheet.map(&Cancel::default(), &mut |_| {}),
        Err(Error::Changed)
    ));
}

#[test]
fn wide_rows_read_only_the_columns_asked_for() {
    let row: Vec<String> = (0..5000).map(|i| format!("c{i}")).collect();
    let text = format!("{}\n{}\n", row.join(","), row.join(","));
    let (sheet, _file) = open_with(text.as_bytes(), Tuning::standard(), &comma());
    assert_eq!(sheet.shape().columns, 5000);
    let (_, got) = cells(&sheet, 1..2, 4990..5001);
    assert_eq!(got.len(), 10);
    assert_eq!(got[&(1, 4999)], "c4999");
}

#[test]
fn encodings_and_the_separator_line_are_found_from_the_file() {
    let std = Tuning::standard;
    let (sheet, _file) = open_with(
        b"id;name\r\n1;caf\xE9\r\n2;\x80 5\r\n",
        std(),
        &DelimitedOptions::default(),
    );
    let (_, got) = cells(&sheet, 0..3, 0..2);
    assert_eq!(got[&(1, 1)], "café");
    assert_eq!(got[&(2, 1)], "€ 5");
    assert!(sheet.layout().header);

    let (sheet, _file) = open_with(
        "sep=|\r\nA,B|C\r\n1|é\r\n".as_bytes(),
        std(),
        &DelimitedOptions::default(),
    );
    assert_eq!(sheet.shape().rows, Count::Exact(2));
    let (_, got) = cells(&sheet, 0..2, 0..3);
    assert_eq!((got[&(0, 0)].as_str(), got[&(1, 1)].as_str()), ("A,B", "é"));

    let mut utf16 = vec![0xFF, 0xFE];
    for unit in "x\t\"日本\"\t3\r\n".encode_utf16() {
        utf16.extend(unit.to_le_bytes());
    }
    let (sheet, _file) = open_with(&utf16, std(), &DelimitedOptions::default());
    let (_, got) = cells(&sheet, 0..1, 0..3);
    assert_eq!(
        (got[&(0, 1)].as_str(), got[&(0, 2)].as_str()),
        ("日本", "3")
    );
}

#[test]
fn rows_appear_in_the_map_in_order_while_it_grows() {
    let text = "a,b,c\n".repeat(20_000);
    let (sheet, _file) = open_with(text.as_bytes(), tuning(2, 4096, 1 << 20, 64), &comma());
    let mut seen = Vec::new();
    sheet
        .map(&Cancel::default(), &mut |shape| seen.push(shape.progress))
        .unwrap();
    assert!(seen.windows(2).all(|pair| pair[0] <= pair[1]));
    assert_eq!(sheet.shape().progress, 1.0);
    assert_eq!(sheet.shape().rows, Count::Exact(20_000));
    let marks = sheet.map.marks();
    assert!(
        marks
            .windows(2)
            .all(|pair| pair[0].row < pair[1].row && pair[0].offset < pair[1].offset)
    );
}

#[test]
fn a_cancelled_map_stops_and_can_be_made_again() {
    let text = "a,b,c\n".repeat(50_000);
    let (sheet, _file) = open_with(text.as_bytes(), tuning(2, 1024, 1 << 20, 64), &comma());
    let cancel = Cancel::default();
    cancel.cancel();
    assert!(matches!(
        sheet.map(&cancel, &mut |_| {}),
        Err(Error::Cancelled)
    ));
    assert!(matches!(sheet.shape().rows, Count::Estimate(_)));
    sheet.map(&Cancel::default(), &mut |_| {}).unwrap();
    assert_eq!(sheet.shape().rows, Count::Exact(50_000));
}

#[test]
fn a_long_cell_is_cut_in_the_grid_and_whole_on_its_own() {
    let long = "word ".repeat(1000);
    let file = TempFile::new(format!("a,b\n1,\"{long}\nend\"\n").as_bytes());
    let sheet = open_delimited(&file.0, DelimitedOptions::default()).unwrap();
    let mut block = Block::default();
    sheet
        .read(1..2, 0..2, &Cancel::default(), &mut block)
        .unwrap();
    assert!(block.text(&block.row(1)[1]).ends_with(text::CUT));
    let detail = sheet.detail(1, 1, &Cancel::default()).unwrap();
    assert_eq!(detail.text, format!("{long}\nend"));
    assert_eq!(detail.kind, Kind::Text);
    // The next read of the grid cuts again.
    sheet
        .read(1..2, 0..2, &Cancel::default(), &mut block)
        .unwrap();
    assert!(block.text(&block.row(1)[1]).ends_with(text::CUT));
}

/// Wherever the reads from the file meet, a letter they cut in two is whole.
#[test]
fn letters_between_two_reads_are_whole() {
    for quote in ["", "\""] {
        for shift in 0..5 {
            let before = "x".repeat((128 << 10) - 20 + shift);
            let text = format!("{before}\n{quote}{}{quote}\n", "é日😀".repeat(20));
            let half = "x".repeat((64 << 10) - 20 + shift);
            let wide = format!("\u{FEFF}{half}\n{quote}{}{quote}\n", "é日😀".repeat(20));
            let wide: Vec<u8> = wide.encode_utf16().flat_map(u16::to_le_bytes).collect();
            for bytes in [text.into_bytes(), wide] {
                let is_wide = bytes[0] == 0xFF;
                let mut options = comma();
                if is_wide {
                    options.encoding = Some(Encoding::Utf16Le);
                }
                let (sheet, _file) = open_with(&bytes, tuning(1, 1 << 20, 1 << 20, 8), &options);
                let (_, got) = cells(&sheet, 0..2, 0..1);
                assert_eq!(got[&(1, 0)], "é日😀".repeat(20), "{shift} {is_wide}");
            }
        }
    }
}
