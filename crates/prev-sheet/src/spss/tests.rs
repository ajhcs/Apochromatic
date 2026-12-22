use super::open_sav;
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
    let all = cells(&*sheet, 0..60, 0..1);
    assert!((20..40).contains(&all.len()), "{}", all.len());
}
