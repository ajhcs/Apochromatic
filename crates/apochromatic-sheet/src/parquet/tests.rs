use super::open_parquet;
use crate::testing::{agrees_with_itself, cells, sheet, survives_harm, text};
use crate::{Count, Kind};

// The same 60 rows twice, written by pyarrow: with dictionaries, Snappy and
// two row groups, and with every other encoding, one codec for each column
// and a page index. Pages hold about 8 rows.
const DICTIONARY: &[u8] = include_bytes!("../../testdata/dictionary.parquet");
const DELTA: &[u8] = include_bytes!("../../testdata/delta.parquet");

#[test]
fn every_encoding_gives_the_same_cells() {
    let (one, _one) = sheet(open_parquet, DICTIONARY);
    let (other, _other) = sheet(open_parquet, DELTA);
    assert_eq!(one.shape().rows, Count::Exact(60));
    let all = cells(&*one, 0..60, 0..9);
    assert_eq!(all.len(), 60 * 9);
    assert_eq!(all, cells(&*other, 0..60, 0..9));
    let row: Vec<&str> = all[47 * 9..48 * 9].iter().map(|cell| &*cell.3).collect();
    assert_eq!(
        row,
        [
            "2204",
            "blue",
            "row/047",
            "16.39",
            "5.875",
            "2023-11-16 21:13:20.123Z",
            "false",
            r#"[{"a": 0, "b": "x\"0"}, {"a": 1, "b": null}, {"a": 2, "b": "x\"2"}]"#,
            r#"{"0": [], "1": [1]}"#,
        ]
    );
    let layout = one.layout();
    let kinds: Vec<&str> = layout.fields.iter().map(|field| &*field.kind).collect();
    assert_eq!(
        kinds[3..],
        [
            "decimal(9, 2)",
            "64-bit float",
            "timestamp, UTC",
            "true or false",
            "list of records",
            "map"
        ]
    );
}

#[test]
fn null_is_not_empty_text() {
    let (sheet, _file) = sheet(open_parquet, DICTIONARY);
    let kind = |row, column| cells(&*sheet, row..row + 1, column..column + 1)[0].2;
    assert_eq!((kind(2, 1), text(&*sheet, 2, 1)), (Kind::Text, "".into()));
    assert_eq!((kind(5, 1), kind(4, 7)), (Kind::Missing, Kind::Missing));
    assert_eq!((kind(0, 7), text(&*sheet, 0, 7)), (Kind::Text, "[]".into()));
}

#[test]
fn any_part_reads_the_same_alone() {
    let queries = ["RED", "-0.63", "x\\\"2", "true", "2023-11-15", "[1]"];
    agrees_with_itself(open_parquet, DICTIONARY, &queries);
    agrees_with_itself(open_parquet, DELTA, &queries);
}

#[test]
fn a_column_that_cannot_be_read_leaves_the_others() {
    let mut harmed = DELTA.to_vec();
    // The first page of the first column, compressed with gzip.
    harmed[30..60].fill(0xFF);
    let (sheet, _file) = sheet(open_parquet, &harmed);
    let row = cells(&*sheet, 0..1, 0..3);
    assert_eq!(row[0].2, Kind::Error);
    assert!(row[0].3.starts_with("cannot be read: "), "{row:?}");
    assert_eq!(row[2].3, "row/000");
}

#[test]
fn damaged_files_do_no_harm() {
    survives_harm(open_parquet, DICTIONARY);
    survives_harm(open_parquet, DELTA);
}
