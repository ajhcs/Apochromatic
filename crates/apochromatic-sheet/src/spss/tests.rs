use super::variable::trimmed;
use super::{open_por, open_sav};
use crate::testing::{agrees_with_itself, cells, sheet, survives_harm, text};
use crate::{Count, Kind};

// The same 40 rows three times, written by R's haven.
const PLAIN: &[u8] = include_bytes!("../../testdata/plain.sav");
const BYTES: &[u8] = include_bytes!("../../testdata/bytes.sav");
const ZLIB: &[u8] = include_bytes!("../../testdata/zlib.zsav");

#[test]
fn every_packing_gives_the_same_cells() {
    let (one, _one) = sheet(open_sav, PLAIN);
    assert_eq!(one.shape().rows, Count::Exact(40));
    let all = cells(&*one, 0..40, 0..8);
    assert_eq!(all.len(), 40 * 8);
    for other in [BYTES, ZLIB] {
        let (other, _file) = sheet(open_sav, other);
        assert_eq!(other.shape().rows, Count::Estimate(40));
        assert_eq!(all, cells(&*other, 0..60, 0..8));
        other.map(&Default::default(), &mut |_| {}).unwrap();
        assert_eq!(other.shape().rows, Count::Exact(40));
    }
}

#[test]
fn labels_missing_values_and_dates() {
    let (sheet, _file) = sheet(open_sav, BYTES);
    let row = |row| {
        let cells = cells(&*sheet, row..row + 1, 0..8).into_iter();
        cells.map(|cell| (cell.2, cell.3)).collect::<Vec<_>>()
    };
    let is = |cell: &(Kind, String), kind, text: &str| {
        assert_eq!((cell.0, &*cell.1), (kind, text));
    };
    let first = row(0);
    is(&first[0], Kind::Text, "yes");
    is(&first[1], Kind::Missing, "");
    is(&first[2], Kind::Number, "20.00");
    is(&first[3], Kind::Text, "Alpha");
    is(&first[4], Kind::Text, "");
    is(&first[5], Kind::Number, "2024-02-28");
    is(&first[6], Kind::Number, "2024-02-28 23:59:58");
    is(&row(4)[0], Kind::Missing, "don't know");
    is(&row(1)[2], Kind::Missing, "refused");
    is(&row(3)[3], Kind::Missing, "Zed");
    is(&row(1)[6], Kind::Number, "2024-02-28 23:59:59.500");
    is(&row(1)[7], Kind::Number, "1,000,000");
    let fields = sheet.layout().fields.clone();
    let field = |at: usize| {
        let field: &crate::Field = &fields[at];
        (&*field.name, &*field.label, &*field.kind)
    };
    assert_eq!(field(0), ("answer", "The answer given", "number (F8.2)"));
    assert_eq!(field(3), ("code", "Kurz: äöü", "text (A2)"));
    assert_eq!(field(4), ("long_text_of_many", "", "text (A363)"));
}

#[test]
fn a_text_of_several_variables_is_one() {
    let (sheet, _file) = sheet(open_sav, BYTES);
    assert_eq!(text(&*sheet, 22, 4), "<22é>".repeat(60) + "end");
    assert_eq!(text(&*sheet, 22, 5), "2024-03-21");
}

#[test]
fn any_part_reads_the_same_alone() {
    let queries = ["DON'T", "zed", "2024-03-0", "-5.75", "é>END"];
    for file in [PLAIN, BYTES, ZLIB] {
        agrees_with_itself(open_sav, file, &queries);
    }
}

#[test]
fn damaged_files_do_no_harm() {
    for file in [PLAIN, BYTES, ZLIB] {
        survives_harm(open_sav, file);
    }
}

#[test]
fn a_file_cut_short_shows_the_rows_it_has() {
    let (sheet, _file) = sheet(open_sav, &BYTES[..BYTES.len() - 2000]);
    let said = sheet.map(&Default::default(), &mut |_| {}).unwrap_err();
    assert!(said.to_string().contains("40 rows"), "{said}");
    let all = cells(&*sheet, 0..60, 0..1);
    assert!((20..40).contains(&all.len()), "{}", all.len());
}

/// A number to the base 30.
fn base(mut value: usize) -> String {
    let mut digits = Vec::new();
    loop {
        digits.push(b"0123456789ABCDEFGHIJKLMNOPQRST"[value % 30]);
        value /= 30;
        if value == 0 {
            break;
        }
    }
    digits
        .iter()
        .rev()
        .map(|&digit| char::from(digit))
        .collect()
}

fn string(text: &str) -> String {
    format!("{}/{text}", base(text.len()))
}

/// 40 rows of a portable file, with the spaces at the ends of lines left out
/// where `short` says so.
fn portable(short: bool) -> Vec<u8> {
    let mut table = [b'0'; 256];
    table[64..64 + super::portable::CHARACTERS.len()].copy_from_slice(super::portable::CHARACTERS);
    for byte in &mut table {
        *byte = if *byte == 0 { b'0' } else { *byte };
    }
    let mut all = " ".repeat(200) + std::str::from_utf8(&table).unwrap() + "SPSSPORT";
    all += &format!("A{}{}", string("20240309"), string("120000"));
    all += "44/57/";
    let variable = |name: &str, width: usize, kind: usize| {
        let format = format!("{}/8/2/", base(kind));
        format!("7{}/{}{format}{format}", base(width), string(name))
    };
    all += &(variable("ANSWER", 0, 5) + "83/B10/20/C" + &string("The answer given"));
    all += &(variable("NAME", 20, 1) + "8" + &string("none"));
    all += &(variable("DAY", 0, 20 + 82) + &variable("SHARE", 0, 5) + "9-1/");
    all += &format!(
        "D1/{}2/1/{}3/{}",
        string("ANSWER"),
        string("yes"),
        string("unsure")
    );
    all.push('F');
    for row in 0..40 {
        all += &format!("{}/", row % 5);
        all += &string(if row % 7 == 3 { "none" } else { "a  /  b" });
        all += &format!("{}/", base(13_895_000_000 + row * 86_400));
        all += ["*.", "-2.F/", "1.F/", "F+1/", "3-1/"][row % 5];
    }
    all.push('Z');
    all += &"Z".repeat(80 - all.len() % 80);
    let mut lines = Vec::new();
    for line in all.as_bytes().chunks(80) {
        let kept = if short { trimmed(line) } else { line };
        lines.extend_from_slice(kept);
        lines.extend_from_slice(b"\r\n");
    }
    lines
}

#[test]
fn a_portable_file_shows_its_values() {
    for short in [false, true] {
        let (sheet, _file) = sheet(open_por, &portable(short));
        let all = cells(&*sheet, 0..60, 0..4);
        assert_eq!(all.len(), 40 * 4);
        let shown = |row: usize| -> Vec<(Kind, &str)> {
            let cells = all[row * 4..row * 4 + 4].iter();
            cells.map(|cell| (cell.2, &*cell.3)).collect()
        };
        let day = |text| (Kind::Number, text);
        let name = (Kind::Text, "a  /  b");
        assert_eq!(
            shown(0),
            [
                (Kind::Number, "0.00"),
                name,
                day("2023-02-05"),
                (Kind::Missing, "")
            ]
        );
        assert_eq!(shown(1)[0], (Kind::Text, "yes"));
        assert_eq!(shown(1)[3], (Kind::Missing, "-2.50"));
        assert_eq!(shown(2)[3], (Kind::Number, "1.50"));
        assert_eq!(shown(3)[0], (Kind::Missing, "unsure"));
        assert_eq!(shown(3)[1], (Kind::Missing, "none"));
        assert_eq!(shown(3)[3], (Kind::Number, "450.00"));
        assert_eq!(shown(4)[3], (Kind::Number, "0.10"));
        assert_eq!(shown(39)[2], day("2023-03-16"));
        sheet.map(&Default::default(), &mut |_| {}).unwrap();
        assert_eq!(sheet.shape().rows, Count::Exact(40));
        assert_eq!(sheet.layout().fields[0].label, "The answer given");
    }
    agrees_with_itself(open_por, &portable(false), &["YES", "b", "2023-02", "-2.5"]);
}

#[test]
fn damaged_portable_files_do_no_harm() {
    let file = portable(false);
    survives_harm(open_por, &file);
    let (sheet, _file) = sheet(open_por, &file[..file.len() - 400]);
    assert!(sheet.map(&Default::default(), &mut |_| {}).is_err());
    assert!((20..40).contains(&sheet.shape().rows.rows()));
}
