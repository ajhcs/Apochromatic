use std::io::Write;
use std::path::PathBuf;

use super::testing::{Bytes, Part, sample_parts, sample_workbook, zip};
use super::*;
use crate::{Block, Cancel, Count, Hit, Kind, Query};

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str, bytes: &[u8]) -> Self {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let id = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "apochromatic-sheet-{}-{id}-{name}",
            std::process::id()
        ));
        std::fs::File::create(&path)
            .and_then(|mut file| file.write_all(bytes))
            .unwrap();
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn try_read_all(sheet: &dyn Sheet, rows: u64) -> crate::Result<Vec<(u64, u32, Kind, String)>> {
    let mut block = Block::default();
    sheet.read(0..rows, 0..100, &Cancel::default(), &mut block)?;
    Ok(block
        .cells()
        .iter()
        .map(|cell| {
            (
                cell.row,
                cell.column,
                cell.kind,
                block.text(cell).to_owned(),
            )
        })
        .collect())
}

fn read_all(sheet: &dyn Sheet, rows: u64) -> Vec<(u64, u32, Kind, String)> {
    try_read_all(sheet, rows).unwrap()
}

#[test]
fn a_workbook_is_read_cell_by_cell() {
    for zip64 in [false, true] {
        let file = Temp::new("a.xlsx", &sample_workbook(zip64));
        let book = open_workbook(&file.0).unwrap();
        assert_eq!(book.sheets().len(), 2);
        assert_eq!(book.sheets()[0].name, "Data & more");
        assert_eq!(book.sheets()[0].tab_color, Some(Rgb(0, 0xB0, 0x50)));
        assert_eq!(book.sheets()[1].visibility, Visibility::Hidden);
        assert_eq!(book.active(), 1);
        assert_eq!(book.first_visible(), Some(0));

        let sheet = book.sheet(0).unwrap();
        let cells = read_all(sheet.as_ref(), 10);
        let text = |row, column| {
            cells
                .iter()
                .find(|cell| cell.0 == row && cell.1 == column)
                .map(|cell| (cell.2, cell.3.as_str()))
        };
        assert_eq!(text(0, 0), Some((Kind::Text, "Name")));
        assert_eq!(text(0, 1), Some((Kind::Text, "Rich text & more")));
        assert_eq!(text(0, 2), Some((Kind::Text, "  padded  ")));
        assert_eq!(text(0, 3), Some((Kind::Text, "")));
        assert_eq!(text(1, 0), Some((Kind::Number, "1234.5")));
        assert_eq!(text(1, 1), Some((Kind::Number, "1,234.50")));
        assert_eq!(text(1, 2), Some((Kind::Number, "3/15/2023")));
        assert_eq!(text(1, 3), Some((Kind::Truth, "TRUE")));
        assert_eq!(text(1, 4), Some((Kind::Error, "#N/A")));
        // Cells and rows without references follow the one before.
        assert_eq!(text(2, 0), Some((Kind::Number, "2.3 kg")));
        assert_eq!(text(2, 1), Some((Kind::Text, "in&line")));
        assert_eq!(text(2, 2), Some((Kind::Text, "Name")));
        // A row that comes after a later one is dropped, never out of order.
        assert_eq!(text(3, 1), None);
        assert!(text(4, 0).is_some());
        assert!(
            cells
                .windows(2)
                .all(|pair| (pair[0].0, pair[0].1) < (pair[1].0, pair[1].1))
        );

        let mut block = Block::default();
        sheet
            .read(0..5, 0..100, &Cancel::default(), &mut block)
            .unwrap();
        assert_eq!(block.height(0), Some(40.0));
        assert_eq!(block.height(4), Some(0.0));
        assert_eq!(block.height(1), None);

        let layout = sheet.layout();
        assert_eq!(layout.widths, vec![(0..2, 70.0), (3..4, 0.0)]);
        assert_eq!(layout.frozen, (2, 1));
        assert!(layout.right_to_left && !layout.grid_lines);

        assert!(matches!(sheet.shape().rows, Count::Estimate(_)));
        sheet.map(&Cancel::default(), &mut |_| {}).unwrap();
        let shape = sheet.shape();
        assert_eq!((shape.rows, shape.columns), (Count::Exact(5), 5));
        let merged = &sheet.layout().merged;
        assert_eq!(merged.len(), 1);
        assert_eq!((merged[0].rows, merged[0].columns), (2, 2));
        let unshown = book.unshown(0).unwrap();
        assert!(unshown.conditional_formats && unshown.complete && !unshown.data_validations);

        let second = book.sheet(1).unwrap();
        let cells = read_all(second.as_ref(), 10);
        let shown: Vec<_> = cells
            .iter()
            .map(|cell| (cell.0, cell.1, cell.3.as_str()))
            .collect();
        assert_eq!(shown, [(0, 0, "prefixed"), (0, 2, "3"), (2, 1, "0.5")]);
        assert!(Arc::ptr_eq(
            &book.open_sheet(0).unwrap(),
            &book.open_sheet(0).unwrap()
        ));
    }
}

#[test]
fn find_searches_what_is_shown() {
    let file = Temp::new("f.xlsx", &sample_workbook(false));
    let book = open_workbook(&file.0).unwrap();
    let sheet = book.sheet(0).unwrap();
    let find = |text: &str, match_case: bool| {
        let mut hits: Vec<Hit> = Vec::new();
        sheet
            .find(
                &Query {
                    text: text.into(),
                    match_case,
                },
                &Cancel::default(),
                &mut |batch| hits.extend_from_slice(batch),
            )
            .unwrap();
        hits.iter()
            .map(|hit| (hit.row, hit.column))
            .collect::<Vec<_>>()
    };
    assert_eq!(find("rich", false), [(0, 1)]);
    assert!(find("rich", true).is_empty());
    assert_eq!(find("Rich", true), [(0, 1)]);
    // Numbers are found as they are shown, not as they are stored.
    assert_eq!(find("1,234.50", false), [(1, 1)]);
    assert_eq!(find("3/15/2023", false), [(1, 2)]);
    assert_eq!(find("2.3 kg", false), [(2, 0)]);
    assert_eq!(find("true", false), [(1, 3)]);
    assert_eq!(find("name", false), [(0, 0), (2, 2)]);
    assert!(find("", false).is_empty());
    assert!(find("2.25", false).is_empty());
}

#[test]
fn files_that_are_not_read_say_so() {
    let ole = Temp::new(
        "cut.xls",
        &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0, 0, 0],
    );
    assert!(matches!(open_workbook(&ole.0), Err(Error::Damaged(_))));
    let xls = Temp::new("old.xls", b"anything");
    assert!(matches!(open_workbook(&xls.0), Err(Error::Damaged(_))));
    let binary = zip(
        &[Part {
            name: "xl/workbook.bin",
            data: b"x",
            deflate: false,
        }],
        false,
    );
    let file = Temp::new("b.xlsx", &binary);
    assert!(matches!(open_workbook(&file.0), Err(Error::Damaged(_))));
    let ods = zip(
        &[
            Part {
                name: "mimetype",
                data: b"application/vnd.oasis.opendocument.spreadsheet",
                deflate: false,
            },
            Part {
                name: "content.xml",
                data: b"<x/>",
                deflate: true,
            },
        ],
        false,
    );
    let file = Temp::new("c.xlsx", &ods);
    assert!(matches!(open_workbook(&file.0), Err(Error::Unsupported(_))));
    let junk = Temp::new("junk.xlsx", b"this is not a zip archive at all, only text");
    assert!(matches!(open_workbook(&junk.0), Err(Error::Damaged(_))));
    let empty = Temp::new("empty.xlsx", b"");
    assert!(open_workbook(&empty.0).is_err());
}

#[test]
fn a_part_claiming_a_huge_size_is_refused() {
    let mut parts = sample_parts();
    parts.push(("xl/worksheets/sheet3.xml".into(), vec![b'a'; 100]));
    let list: Vec<Part<'_>> = parts
        .iter()
        .map(|(name, data)| Part {
            name,
            data,
            deflate: true,
        })
        .collect();
    let mut bytes = zip(&list, false);
    // Raise the uncompressed size of the last part in the directory far past
    // what deflate could give.
    let at = bytes.len() - 22 - (46 + 24) + 24;
    bytes[at..at + 4].copy_from_slice(&0x7FFF_FFFFu32.to_le_bytes());
    let archive = Archive::open(Arc::new(Bytes(bytes))).unwrap();
    let index = archive.find("xl/worksheets/sheet3.xml").unwrap();
    assert!(matches!(archive.span(index), Err(Error::Damaged(_))));
}

/// Every cut and every flipped byte of a small workbook must end in an error or
/// in some text, and in time: no panic, no hang.
#[test]
fn damaged_workbooks_never_panic() {
    let original = sample_workbook(false);
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let started = std::time::Instant::now();
    let mut opened = 0usize;
    for round in 0..4000 {
        let mut bytes = original.clone();
        match round % 4 {
            0 => bytes.truncate((next() as usize) % bytes.len()),
            1 => {
                for _ in 0..1 + next() % 4 {
                    let at = (next() as usize) % bytes.len();
                    bytes[at] ^= 1 << (next() % 8);
                }
            }
            2 => {
                for _ in 0..1 + next() % 8 {
                    let at = (next() as usize) % bytes.len();
                    bytes[at] = next() as u8;
                }
            }
            _ => {
                let at = (next() as usize) % bytes.len();
                let len = (next() as usize) % 64;
                let end = (at + len).min(bytes.len());
                bytes.drain(at..end);
            }
        }
        if let Ok(book) = open_source(Arc::new(Bytes(bytes))) {
            opened += 1;
            for index in 0..book.sheets().len() {
                let Ok(sheet) = book.sheet(index) else {
                    continue;
                };
                let _ = try_read_all(sheet.as_ref(), 20);
                let _ = sheet.map(&Cancel::default(), &mut |_| {});
                let _ = sheet.find(
                    &Query {
                        text: "a".into(),
                        match_case: false,
                    },
                    &Cancel::default(),
                    &mut |_| {},
                );
                let _ = book.unshown(index);
                let _ = sheet.layout();
            }
        }
    }
    assert!(opened > 100, "{opened} opened");
    assert!(started.elapsed().as_secs() < 120);
}

/// Damaged XML inside a part that deflates fine: the parts are altered before
/// they are packed, so the archive itself is sound.
#[test]
fn damaged_xml_never_panics() {
    let parts = sample_parts();
    let mut seed = 0x1234_5678_9ABC_DEF1u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for round in 0..3000 {
        let mut changed = parts.clone();
        let which = 2 + (next() as usize) % (changed.len() - 2);
        let data = &mut changed[which].1;
        match round % 3 {
            0 => data.truncate((next() as usize) % data.len()),
            1 => {
                let at = (next() as usize) % data.len();
                data[at] = b"<>&\"'/= \0xs"[(next() as usize) % 11];
            }
            _ => {
                let at = (next() as usize) % data.len();
                let junk: Vec<u8> = (0..(next() % 20)).map(|_| next() as u8).collect();
                data.splice(at..at, junk);
            }
        }
        let list: Vec<Part<'_>> = changed
            .iter()
            .map(|(name, data)| Part {
                name,
                data,
                deflate: true,
            })
            .collect();
        if let Ok(book) = open_source(Arc::new(Bytes(zip(&list, false)))) {
            for index in 0..book.sheets().len() {
                let Ok(sheet) = book.sheet(index) else {
                    continue;
                };
                let _ = try_read_all(sheet.as_ref(), 20);
                let _ = sheet.map(&Cancel::default(), &mut |_| {});
                let _ = sheet.find(
                    &Query {
                        text: "p".into(),
                        match_case: false,
                    },
                    &Cancel::default(),
                    &mut |_| {},
                );
            }
        }
    }
}

#[test]
fn long_shared_strings_are_cut() {
    let long = "x".repeat(40_000);
    let mut parts = sample_parts();
    parts[5].1 = format!(
        r#"<sst {}><si><t>{long}</t></si><si><t>short</t></si></sst>"#,
        testing::MAIN
    )
    .into_bytes();
    parts[6].1 = format!(
        r#"<worksheet {}><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" t="s"><v>9</v></c></row></sheetData></worksheet>"#,
        testing::MAIN
    )
    .into_bytes();
    let list: Vec<Part<'_>> = parts
        .iter()
        .map(|(name, data)| Part {
            name,
            data,
            deflate: true,
        })
        .collect();
    let file = Temp::new("long.xlsx", &zip(&list, false));
    let book = open_workbook(&file.0).unwrap();
    let cells = read_all(book.sheet(0).unwrap().as_ref(), 2);
    assert_eq!(cells[0].3.len(), 32_767);
    assert_eq!(cells[1].3, "short");
    // An id past the end shows nothing.
    assert_eq!(cells[2].3, "");
}

fn tall_workbook(rows: u64) -> Vec<u8> {
    let mut parts = sample_parts();
    let mut sheet = format!(r#"<worksheet {}><sheetData>"#, testing::MAIN);
    for row in 1..=rows {
        // Some rows leave out their number, and some are left out.
        if row % 11 == 0 {
            continue;
        }
        let number = if row % 5 == 0 {
            String::new()
        } else {
            format!(r#" r="{row}""#)
        };
        if row % 5 == 0 && row % 11 == 0 {
            continue;
        }
        sheet.push_str(&format!(
            r#"<row{number}><c r="A{row}"><v>{row}</v></c><c r="B{row}" t="inlineStr"><is><t>needle {}</t></is></c><c r="C{row}" t="s"><v>{}</v></c></row>"#,
            row % 977,
            row % 2
        ));
    }
    sheet.push_str("</sheetData></worksheet>");
    parts[6].1 = sheet.into_bytes();
    let list: Vec<Part<'_>> = parts
        .iter()
        .map(|(name, data)| Part {
            name,
            data,
            deflate: true,
        })
        .collect();
    zip(&list, false)
}

#[test]
fn saved_states_do_not_change_what_is_read() {
    // Rows number 5 and 10 are written without their number. A row that is
    // missing from the file counts as a gap, so the checks use what the plain
    // read of the whole sheet gives.
    let bytes = tall_workbook(32_000);
    let book = open_source(Arc::new(Bytes(bytes.clone()))).unwrap();
    let plain = open_source(Arc::new(Bytes(bytes))).unwrap();
    let sheet = book.sheet(0).unwrap();
    let reference = plain.sheet(0).unwrap();
    sheet.map(&Cancel::default(), &mut |_| {}).unwrap();
    let marks = book.open_sheet(0).unwrap().saved_states();
    assert!(marks >= 2, "{marks} saved states");
    assert!(matches!(sheet.shape().rows, Count::Exact(rows) if rows >= 31_990));
    let mut seed = 99u64;
    for _ in 0..25 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let start = (seed >> 33) % 32_000;
        let (mut a, mut b) = (Block::default(), Block::default());
        sheet
            .read(start..start + 40, 0..3, &Cancel::default(), &mut a)
            .unwrap();
        reference
            .read(start..start + 40, 0..3, &Cancel::default(), &mut b)
            .unwrap();
        let key = |block: &Block| {
            block
                .cells()
                .iter()
                .map(|cell| (cell.row, cell.column, block.text(cell).to_owned()))
                .collect::<Vec<_>>()
        };
        assert_eq!(key(&a), key(&b), "rows from {start}");
        assert_eq!(a.rows(), b.rows());
    }
    // Rows past the end are left out.
    let mut block = Block::default();
    sheet
        .read(31_990..40_000, 0..3, &Cancel::default(), &mut block)
        .unwrap();
    assert!(block.rows().end <= 32_000 && block.rows().end > 31_990);

    // Searching in parts gives what searching from the start gives.
    let collect = |sheet: &dyn Sheet| {
        let mut hits = Vec::new();
        sheet
            .find(
                &Query {
                    text: "NEEDLE 97".into(),
                    match_case: false,
                },
                &Cancel::default(),
                &mut |batch| hits.extend_from_slice(batch),
            )
            .unwrap();
        hits
    };
    let parallel = collect(sheet.as_ref());
    let serial = collect(reference.as_ref());
    assert!(parallel.len() > 50);
    assert_eq!(parallel, serial);
    assert!(parallel.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn cancelling_stops_reading() {
    let bytes = tall_workbook(30_000);
    let book = open_source(Arc::new(Bytes(bytes))).unwrap();
    let sheet = book.sheet(0).unwrap();
    let cancel = Cancel::default();
    cancel.cancel();
    assert!(matches!(
        sheet.map(&cancel, &mut |_| {}),
        Err(Error::Cancelled)
    ));
    let mut block = Block::default();
    assert!(matches!(
        sheet.read(0..10, 0..3, &cancel, &mut block),
        Err(Error::Cancelled)
    ));
    assert!(matches!(
        sheet.find(
            &Query {
                text: "a".into(),
                match_case: false
            },
            &cancel,
            &mut |_| {}
        ),
        Err(Error::Cancelled)
    ));
}

#[test]
fn a_cell_tells_its_stored_value_and_its_formula() {
    let mut parts = sample_parts();
    let sheet = parts
        .iter_mut()
        .find(|(name, _)| name.ends_with("sheet1.xml"))
        .unwrap();
    sheet.1 = br#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cols><col min="3" max="3" hidden="1"/></cols><sheetData>
<row r="1"><c r="A1" s="1"><v>45000.25</v></c><c r="B1"><f>SUM(A1,&quot;1&quot;)</f><v>7</v></c></row>
<row r="2"><c r="B2"><f t="shared" ref="B2:C4" si="0">A2*B$1</f><v>1</v></c></row>
<row r="4"><c r="B4"><f t="shared" si="0"/><v>2</v></c><c r="C4"><f si="0" t="shared"/><v>3</v></c><c r="D4"><f t="shared" si="9"/><v>3</v></c></row>
</sheetData></worksheet>"#
        .to_vec();
    let list: Vec<Part<'_>> = parts
        .iter()
        .map(|(name, data)| Part {
            name,
            data,
            deflate: true,
        })
        .collect();
    let file = Temp::new("formulas.xlsx", &zip(&list, false));
    let sheet = open_workbook(&file.0).unwrap().sheet(0).unwrap();
    let detail = |row, column| sheet.detail(row, column, &Cancel::default()).unwrap();
    assert_eq!(detail(0, 0).text, "3/15/2023");
    assert_eq!(detail(0, 0).raw.as_deref(), Some("45000.25"));
    assert_eq!(detail(0, 1).formula.as_deref(), Some("=SUM(A1,\"1\")"));
    assert_eq!(detail(0, 1).raw, None);
    assert_eq!(detail(3, 2).formula.as_deref(), Some("=B4*C$1"));
    assert_eq!(detail(3, 1).formula.as_deref(), Some("=A4*B$1"));
    assert_eq!(detail(3, 3).formula, None);
    assert_eq!(detail(9, 9), crate::Detail::default());
    // Hidden, though the file gives it no width.
    assert_eq!(sheet.layout().widths, [(2..3, 0.0)]);
}

#[test]
fn a_sheet_that_breaks_off_keeps_its_rows() {
    let rows = r#"<row r="1"><c r="A1"><v>1</v></c></row><row r="2"><c r="A2"><v>2</v></c></row>"#;
    for rest in ["", "<row r=\"3\"><c r=\"A3\"><v>3", "<row r=\"3"] {
        let mut parts = sample_parts();
        let sheet = parts
            .iter_mut()
            .find(|(name, _)| name.ends_with("sheet1.xml"))
            .unwrap();
        sheet.1 = format!("<worksheet><sheetData>{rows}{rest}").into_bytes();
        let list: Vec<Part<'_>> = parts
            .iter()
            .map(|(name, data)| Part {
                name,
                data,
                deflate: true,
            })
            .collect();
        let file = Temp::new("cut.xlsx", &zip(&list, false));
        let sheet = open_workbook(&file.0).unwrap().sheet(0).unwrap();
        let mapped = sheet.map(&Cancel::default(), &mut |_| {});
        assert!(matches!(mapped, Err(Error::Damaged(_))), "{rest}");
        assert_eq!(sheet.shape().rows, Count::Exact(2), "{rest}");
        assert_eq!(read_all(&*sheet, 9).len(), 2, "{rest}");
    }
}
