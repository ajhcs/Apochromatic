use super::{Shown, Value, leap_seconds, open_dta, write};
use crate::testing::{agrees_with_itself, cells, sheet, survives_harm, text};
use crate::{Count, Kind};

// 40 rows with long texts, written by pandas.
const NEW: &[u8] = include_bytes!("../../testdata/stata-118.dta");
// The same four rows, put together by hand after the description, in both
// orders of bytes.
const OLD: [&[u8]; 3] = [
    include_bytes!("../../testdata/stata-105.dta"),
    include_bytes!("../../testdata/stata-110.dta"),
    include_bytes!("../../testdata/stata-113.dta"),
];

#[test]
fn a_new_file_shows_its_values() {
    let (sheet, _file) = sheet(open_dta, NEW);
    assert_eq!(sheet.shape().rows, Count::Exact(40));
    let row: Vec<_> = cells(&*sheet, 5..6, 0..12)
        .into_iter()
        .map(|cell| (cell.2, cell.3))
        .collect();
    let texts: Vec<&str> = row.iter().map(|cell| &*cell.1).collect();
    assert_eq!(texts[..6], ["5", "1500", "350000", "0.5", "3.25", "x5"]);
    assert_eq!(
        texts[6..11],
        [
            "2024-03-04",
            "2024-02-29 00:00:05.500",
            "2024 Q1",
            "5",
            "thrée"
        ]
    );
    assert_eq!(texts[11], "é".repeat(15) + "end0");
    assert_eq!((row[0].0, row[10].0), (Kind::Number, Kind::Text));
    assert_eq!(cells(&*sheet, 0..1, 9..10)[0].2, Kind::Missing);
    assert_eq!(cells(&*sheet, 0..1, 11..12)[0].2, Kind::Text);
    let field = &sheet.layout().fields[0];
    assert_eq!((&*field.name, &*field.label), ("b", "A small number"));
    assert_eq!(field.kind, "byte (%8.0g)");
}

#[test]
fn old_files_differ_only_in_labels() {
    let zero = ["0", "zero", "zero"];
    for (file, zero) in OLD.into_iter().zip(zero) {
        let (sheet, _file) = sheet(open_dta, file);
        assert_eq!(sheet.shape().rows, Count::Exact(4));
        assert_eq!(text(&*sheet, 0, 0), zero);
        let row: Vec<String> = (0..6).map(|column| text(&*sheet, 1, column)).collect();
        assert_eq!(row, ["1", "1998-05-02", "100000", "1.10", "0.125", "a"]);
        let last = cells(&*sheet, 3..4, 0..6);
        assert!(last[..5].iter().all(|cell| cell.2 == Kind::Missing));
        assert_eq!(last[5].3, "abé");
        assert_eq!(sheet.layout().fields[5].label, "café");
    }
}

#[test]
fn leap_seconds_are_taken_out() {
    // 2016-12-31 23:59:60, and the second after it.
    let new_year = 1_798_848_000;
    assert_eq!(leap_seconds(0), 0);
    assert_eq!(leap_seconds(new_year + 26), 26);
    assert_eq!(leap_seconds(new_year + 27), 27);
    let mut out = String::new();
    let millis = (new_year + 27) as f64 * 1000.0;
    write(Value::Double(millis), Shown::LeapTime, &mut out);
    assert_eq!(out, "2017-01-01 00:00:00");
}

#[test]
fn any_part_reads_the_same_alone() {
    agrees_with_itself(open_dta, NEW, &["THRÉE", "end3", "2024-03-1", "x1"]);
    agrees_with_itself(open_dta, OLD[2], &["zero", "1998"]);
}

#[test]
fn damaged_files_do_no_harm() {
    for file in [NEW, OLD[0], OLD[2]] {
        survives_harm(open_dta, file);
    }
}
