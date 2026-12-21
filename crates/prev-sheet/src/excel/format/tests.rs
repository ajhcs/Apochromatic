//! Known results. The ones from the ECMA-376 text (part 1, 18.8.31) and the
//! wording of Excel's own help are marked `spec`; the rest are shown by Excel
//! as far as is remembered, and `unsure` marks the ones that were reasoned
//! out and not seen.

use super::*;

fn show(code: &str, value: f64) -> String {
    let mut out = String::new();
    Format::compile(code).number(value, false, &mut out);
    out
}

fn check(cases: &[(&str, f64, &str)]) {
    let mut wrong = Vec::new();
    for (code, value, expected) in cases {
        let got = show(code, *value);
        if got != *expected {
            wrong.push(format!(
                "{code:?} of {value}: got {got:?}, want {expected:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn general_fits_eleven_characters() {
    check(&[
        ("General", 0.0, "0"),
        ("General", 1.0, "1"),
        ("General", -1234.5, "-1234.5"),
        ("General", 0.1 + 0.2, "0.3"),
        ("General", 1.0 / 3.0, "0.333333333"),
        ("General", 2.0 / 3.0, "0.666666667"),
        ("General", 123_456_789.0, "123456789"),
        ("General", 12_345_678_901.0, "12345678901"),
        ("General", 123_456_789_012.0, "1.23457E+11"),
        ("General", 100_000_000_000.0, "1E+11"),
        ("General", 1_234_567.891, "1234567.891"),
        ("General", 123_456.789_012_345, "123456.789"),
        ("General", 0.0001, "0.0001"),
        ("General", 0.000_012_345, "1.2345E-05"),
        ("General", 1e-10, "1E-10"),
        ("General", 1.5e300, "1.5E+300"),
        ("General", 1_234_567_890_123_456.0, "1.23457E+15"),
        ("General", 99_999_999_999.9, "1E+11"),
        ("General", 0.999_999_999_99, "1"),
        ("", 42.0, "42"),
    ]);
}

#[test]
fn digits_and_rounding() {
    check(&[
        ("0", 1.5, "2"),
        ("0", 2.5, "3"),
        ("0", 0.4, "0"),
        ("0", 1234.0, "1234"),
        ("0.00", 1234.5678, "1234.57"),
        ("0.00", 0.5, "0.50"),
        ("0.00", 0.0, "0.00"),
        ("0.00", 1.005, "1.01"),
        ("0.00", 0.285, "0.29"),
        ("0.00", -2.5, "-2.50"),
        ("#.##", 0.5, ".5"),
        ("#.##", 3.0, "3."),
        ("0.0#", 1.25, "1.25"),
        ("0.0#", 1.2, "1.2"),
        ("0.??", 1.5, "1.5 "),
        ("00000", 123.0, "00123"),
        ("000-00-0000", 123_456_789.0, "123-45-6789"),
        ("(###) ###-####", 5_551_234_567.0, "(555) 123-4567"),
        ("#,##0", 1_234_567.0, "1,234,567"),
        ("#,##0", 0.0, "0"),
        ("#,##0", 999.5, "1,000"),
        ("#,##0", 123.0, "123"),
        ("#,##0", -1234.0, "-1,234"),
        ("#,##0.00", 1234.5, "1,234.50"),
        ("#,###", 5.0, "5"),
        ("#,###", 0.0, ""),
        ("0,000", 5.0, "0,005"),
        ("0.0,", 1_234_567.0, "1234.6"),
        ("#,##0,", 1_234_567.0, "1,235"),
        ("0.0,,", 1_234_567.0, "1.2"),
        ("0\"°\"", 21.4, "21°"),
        ("0 \"units\"", 3.0, "3 units"),
        ("0\\x", 3.0, "3x"),
        ("$#,##0.00", 1234.5, "$1,234.50"),
        ("$#,##0.00", -1234.5, "-$1,234.50"),
        ("[$€-407] #,##0.00", 1234.5, "€ 1,234.50"),
        ("[$$-409]#,##0", 1234.0, "$1,234"),
        ("0_);(0)", 5.0, "5 "),
    ]);
}

#[test]
fn percent_and_scientific() {
    check(&[
        ("0%", 0.256, "26%"),
        ("0.00%", 0.12345, "12.35%"),
        ("0%", 1.0, "100%"),
        ("0.0%", -0.05, "-5.0%"),
        ("0.00E+00", 12345.678, "1.23E+04"),
        ("0.00E+00", 0.000_123, "1.23E-04"),
        ("0.00E+00", 0.0, "0.00E+00"),
        ("0.00E+00", 9.999, "1.00E+01"),
        ("0.0E+0", 1e100, "1.0E+100"),
        ("0.00E-00", 12345.0, "1.23E04"),
        ("##0.0E+0", 12345.678, "12.3E+3"),
        ("##0.0E+0", 0.0012, "1.2E-3"),
    ]);
}

#[test]
fn fractions() {
    check(&[
        ("# ?/?", 0.5, " 1/2"),
        ("# ?/?", 1.5, "1 1/2"),
        ("# ?/?", 3.0, "3    "),
        ("# ??/??", 3.0 + 0.141_59, "3 14/99"),
        ("# ?/?", 2.75, "2 3/4"),
        ("?/?", 1.5, "3/2"),
        ("# ?/8", 0.3, " 2/8"),
        ("# ??/??", 0.333_333_333, "  1/3 "),
    ]);
}

#[test]
fn sections_conditions_and_text() {
    check(&[
        ("#,##0;(#,##0)", -1234.0, "(1,234)"),
        ("#,##0;(#,##0)", 1234.0, "1,234"),
        ("#,##0;[Red](#,##0)", -5.0, "(5)"),
        ("0;-0;\"zero\"", 0.0, "zero"),
        ("0;-0;\"zero\"", 7.0, "7"),
        ("0;-0;\"zero\"", -7.0, "-7"),
        ("0.00;;;", -3.0, ""),
        ("0.00;;;", 3.0, "3.00"),
        ("[>100]0.0;0", 150.0, "150.0"),
        ("[>100]0.0;0", 50.0, "50"),
        ("[<=100]\"low\";\"high\"", 100.0, "low"),
        ("[<=100]\"low\";\"high\"", 101.0, "high"),
        ("[Red][<0]0.0;[Blue]0.0", -2.0, "-2.0"),
        ("[>1000]#,##0.0;[Red]0.00", -3.0, "-3.00"),
        ("0.0;\"neg\"0.0", -2.5, "neg2.5"),
        ("@", 5.0, "5"),
        ("\"x\"@", 5.0, "x5"),
        ("General\" kg\"", 2.5, "2.5 kg"),
        ("#,##0 ;(#,##0)", -1234.0, "(1,234)"),
        (
            r#"_(* #,##0_);_(* \(#,##0\);_(* "-"_);_(@_)"#,
            1234.0,
            " 1,234 ",
        ),
        (r#"_(* #,##0_);_(* \(#,##0\);_(* "-"_);_(@_)"#, 0.0, " - "),
    ]);
}

#[test]
fn text_goes_through_its_section() {
    let text = |code: &str, value: &str| {
        let mut out = String::new();
        Format::compile(code).text(value, &mut out);
        out
    };
    assert_eq!(text("0;0;0;\"text: \"@", "hi"), "text: hi");
    assert_eq!(text("@\" units\"", "5"), "5 units");
    assert_eq!(text("0.00", "hi"), "hi");
    assert!(Format::compile("0;0;0;@").has_text_section());
    assert!(!Format::compile("0.00").has_text_section());
    assert!(Format::compile("@").has_text_section());
}

#[test]
fn dates() {
    check(&[
        ("yyyy-mm-dd", 44927.0, "2023-01-01"),
        ("yyyy-mm-dd", 1.0, "1900-01-01"),
        ("yyyy-mm-dd", 59.0, "1900-02-28"),
        ("yyyy-mm-dd", 60.0, "1900-02-29"),
        ("yyyy-mm-dd", 61.0, "1900-03-01"),
        ("yyyy-mm-dd", 0.0, "1900-01-00"),
        ("yyyy-mm-dd", 2_958_465.0, "9999-12-31"),
        ("yyyy-mm-dd", 2_958_466.0, "########"),
        ("yyyy-mm-dd", -1.0, "########"),
        ("d-mmm-yy", 44927.0, "1-Jan-23"),
        ("mmmm d, yyyy", 45000.0, "March 15, 2023"),
        ("dddd", 44927.0, "Sunday"),
        ("ddd", 44928.0, "Mon"),
        ("mmmmm", 44927.0, "J"),
        ("dd/mm/yy", 44927.0, "01/01/23"),
        ("m/d/yyyy", 44927.0, "1/1/2023"),
        ("m/d/yyyy h:mm", 44927.5, "1/1/2023 12:00"),
        ("h:mm AM/PM", 0.5, "12:00 PM"),
        ("h:mm AM/PM", 0.75, "6:00 PM"),
        ("h:mm AM/PM", 0.0, "12:00 AM"),
        ("h:mm a/p", 0.75, "6:00 p"),
        ("h:mm:ss", 0.5, "12:00:00"),
        ("hh:mm", 0.999_988, "23:59"),
        ("hh:mm", 0.999_999_9, "00:00"),
        ("[h]:mm:ss", 1.5, "36:00:00"),
        ("[h]:mm", 2.0 + 1.0 / 24.0, "49:00"),
        ("[mm]:ss", 0.5, "720:00"),
        ("[ss]", 1.0, "86400"),
        ("mm:ss", 1.0 / 1440.0, "01:00"),
        ("mm:ss.0", 1.5 / 86400.0, "00:01.5"),
        ("h:mm:ss.000", 0.5 + 0.123 / 86400.0, "12:00:00.123"),
        ("yyyy-mm-dd hh:mm:ss", 45000.75, "2023-03-15 18:00:00"),
        ("[$-409]mmmm yyyy", 45000.0, "March 2023"),
        (
            "[$-F800]dddd, mmmm dd, yyyy",
            45000.0,
            "Wednesday, March 15, 2023",
        ),
        ("mmm-yy", 45000.0, "Mar-23"),
        ("yyyy\"年\"m\"月\"d\"日\"", 45000.0, "2023年3月15日"),
        ("[$-411]ggge\"年\"m\"月\"d\"日\"", 43586.0, "令和1年5月1日"),
        (
            "[$-411]ggge\"年\"m\"月\"d\"日\"",
            43585.0,
            "平成31年4月30日",
        ),
        ("[$-411]gge.m.d", 28_000.0, "昭51.8.28"),
        ("aaa", 44927.0, "日"),
        ("aaaa", 44928.0, "月曜日"),
    ]);
}

#[test]
fn the_1904_system_starts_four_years_later() {
    let mut out = String::new();
    Format::compile("yyyy-mm-dd").number(0.0, true, &mut out);
    assert_eq!(out, "1904-01-01");
    out.clear();
    Format::compile("yyyy-mm-dd").number(1462.0, true, &mut out);
    assert_eq!(out, "1908-01-02");
    out.clear();
    Format::compile("dddd").number(0.0, true, &mut out);
    assert_eq!(out, "Friday");
}

#[test]
fn built_in_ids_have_codes() {
    for id in (0..=58).chain(std::iter::once(49)) {
        if let Some(code) = builtin(id) {
            let mut out = String::new();
            Format::compile(code).number(1234.5, false, &mut out);
            assert!(!out.is_empty() || id == 49, "{id} {code}");
        }
    }
    assert_eq!(show(builtin(14).unwrap(), 44927.0), "1/1/2023");
    assert_eq!(show(builtin(22).unwrap(), 44927.75), "1/1/2023 18:00");
    assert_eq!(show(builtin(10).unwrap(), 0.5), "50.00%");
    assert_eq!(show(builtin(37).unwrap(), -5.0), "(5)");
    assert_eq!(show(builtin(40).unwrap(), -5.5), "(5.50)");
    assert_eq!(show(builtin(46).unwrap(), 1.25), "30:00:00");
    assert_eq!(show(builtin(48).unwrap(), 123_456.0), "123.5E+3");
}

#[test]
fn nonsense_does_not_panic() {
    for code in [
        ";;;;;",
        "[",
        "\"",
        "\\",
        "0.0.0",
        "[$",
        "[>",
        "E+",
        "0E+",
        "?/",
        "/",
        "h:m:s:m",
        "[Red",
        "yyyyyyyyyy",
        ".",
        ",,,",
        "0,0,0,0",
        "# ?/????????",
        "[h]",
        "General General",
        "_",
        "*",
    ] {
        for value in [
            0.0,
            -1.0,
            1e300,
            1e-300,
            0.5,
            123_456.789,
            f64::MAX,
            f64::MIN_POSITIVE,
        ] {
            let mut out = String::new();
            Format::compile(code).number(value, false, &mut out);
            Format::compile(code).text("x", &mut out);
        }
    }
}
