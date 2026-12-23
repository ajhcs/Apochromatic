//! Small `.xls` and `.xlsb` files made here, record by record.

use super::testing::{Part, zip};
use super::*;
use crate::testing::{Temp, agrees_with_itself, cells, survives_harm, text};
use crate::{Align, Cancel, Count, Kind, NamedSheet, VerticalAlign};

fn sheets(path: &Path) -> Result<Vec<NamedSheet>> {
    let book = open_workbook(path)?;
    let named = |(at, info): (usize, &SheetInfo)| {
        Some(NamedSheet {
            name: info.name.clone(),
            sheet: book.sheet(at).ok()?,
        })
    };
    Ok(book.sheets().iter().enumerate().filter_map(named).collect())
}

/// Bytes put together from numbers of several sizes.
fn join(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

fn words(values: &[u16]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn ints(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn put(out: &mut Vec<u8>, kind: u16, data: &[u8]) {
    out.extend(words(&[kind, data.len() as u16]));
    out.extend(data);
}

/// Text as the old and the new `.xls` have it, after a length of one byte or
/// two.
fn old_or_new(old: bool, long: bool, text: &str) -> Vec<u8> {
    let count = text.chars().count();
    let mut out = if long {
        words(&[count as u16])
    } else {
        vec![count as u8]
    };
    if old {
        // Windows-1251, for the letters used here.
        out.extend(text.chars().map(|letter| match letter {
            'А'..='я' => (letter as u32 - 'А' as u32 + 0xC0) as u8,
            _ => letter as u8,
        }));
    } else {
        out.push(1);
        out.extend(utf16(text));
    }
    out
}

fn xls_globals(old: bool, places: [u32; 2]) -> Vec<u8> {
    let mut out = Vec::new();
    let version = if old { 0x500 } else { 0x600 };
    put(&mut out, 0x809, &words(&[version, 5, 0, 1997, 0, 0, 0, 0]));
    put(&mut out, 0x42, &words(&[if old { 1251 } else { 1200 }]));
    put(
        &mut out,
        0x3D,
        &words(&[0, 0, 9000, 9000, 0x38, 0, 0, 1, 600]),
    );
    put(&mut out, 0x22, &words(&[0]));
    // Fonts 0 to 3 and then 5: there is no 4.
    for (height, color, weight) in [(200, 0x7FFF, 400); 4].into_iter().chain([(300, 10, 700)]) {
        let mut font = words(&[height, 0, color, weight, 0]);
        font.extend([0, 0, 0, 0]);
        font.extend(old_or_new(old, false, "Arial"));
        put(&mut out, 0x31, &font);
    }
    let format = old_or_new(old, !old, "0.0\" kg\"");
    put(&mut out, 0x41E, &join(&[&words(&[164]), &format]));
    for (font, format) in [(0, 0), (5, 164), (0, 14)] {
        let marked = font == 5;
        let mut style = words(&[font, format, 1]);
        if old {
            style.extend(words(&[if marked { 0x0A } else { 0x20 }]));
            let fill = if marked {
                13 | (1 << 16) | (1 << 22) | (8 << 25)
            } else {
                0
            };
            style.extend(ints(&[fill, 0]));
        } else {
            style.extend([if marked { 0x0A } else { 0x20 }, 0, 0, 0]);
            let (edge, fill) = if marked {
                (1 << 12, 8 << 7 | 1 << 26)
            } else {
                (0, 0)
            };
            style.extend(ints(&[edge, fill]));
            style.extend(words(&[if marked { 13 } else { 0 }]));
        }
        put(&mut out, 0xE0, &style);
    }
    for (place, kind, name) in [(places[0], 0, "Лист"), (places[1], 2, "Chart")] {
        let name = old_or_new(old, false, name);
        put(&mut out, 0x85, &join(&[&ints(&[place]), &[0, kind], &name]));
    }
    if !old {
        // The second text goes on in another record, there in the short form.
        let first = join(&[&ints(&[3, 3]), &words(&[4]), &[0], b"Name"]);
        let second = join(&[&words(&[8]), &[1], &utf16("Дом ")]);
        put(&mut out, 0xFC, &join(&[&first, &second]));
        let rich = join(&[&words(&[3]), &[8], &words(&[1]), b"abc", &words(&[1, 5])]);
        put(&mut out, 0x3C, &join(&[&[0], b"away", &rich]));
    }
    put(&mut out, 0x0A, &[]);
    out
}

fn xls_sheet(old: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let version = if old { 0x500 } else { 0x600 };
    put(
        &mut out,
        0x809,
        &words(&[version, 0x10, 0, 1997, 0, 0, 0, 0]),
    );
    put(&mut out, 0x55, &words(&[10]));
    put(&mut out, 0x7D, &words(&[1, 2, 20 * 256, 0, 0, 0]));
    if old {
        put(&mut out, 0x200, &words(&[0, 4, 0, 5, 0]));
    } else {
        put(
            &mut out,
            0x200,
            &join(&[&ints(&[0, 4]), &words(&[0, 5, 0])]),
        );
    }
    for (row, height, flags) in [(0, 600, 0x140), (1, 0x80FF, 0x100), (3, 255, 0x120)] {
        put(
            &mut out,
            0x208,
            &words(&[row, 0, 5, height, 0, 0, flags, 0x0F]),
        );
    }
    if !old {
        for (column, number) in [(0, 0), (1, 1), (2, 2)] {
            let place = words(&[0, column, 0]);
            put(&mut out, 0xFD, &join(&[&place, &ints(&[number])]));
        }
    }
    let label = old_or_new(old, true, "Текст");
    put(&mut out, 0x204, &join(&[&words(&[0, 3, 0]), &label]));
    let number = join(&[&words(&[1, 0, 1]), &12.25_f64.to_le_bytes()]);
    put(&mut out, 0x203, &number);
    // A date, a whole number, and 1.5, kept as 150 to be divided.
    let many = join(&[
        &words(&[1, 1, 2]),
        &ints(&[45_000 << 2 | 2]),
        &words(&[0]),
        &ints(&[150 << 2 | 3]),
        &words(&[2]),
    ]);
    put(&mut out, 0xBD, &many);
    put(&mut out, 0x205, &join(&[&words(&[1, 3, 0]), &[0x2A, 1]]));
    let formula = if old {
        b"\x17\x02ok".to_vec()
    } else {
        b"\x17\x02\x00ok".to_vec()
    };
    let result = join(&[
        &words(&[1, 4, 0]),
        &[0, 0, 0, 0, 0, 0, 0xFF, 0xFF],
        &words(&[0, 0, 0, formula.len() as u16]),
        &formula,
    ]);
    put(&mut out, 0x06, &result);
    put(&mut out, 0x207, &old_or_new(old, true, "ok"));
    let window = words(&[0x3E, 0, 0, 64, 0]);
    put(&mut out, 0x23E, &window);
    put(&mut out, 0x41, &words(&[1, 1, 1, 1, 0]));
    if !old {
        put(&mut out, 0xE5, &words(&[1, 2, 3, 0, 1]));
    }
    put(&mut out, 0x0A, &[]);
    out
}

fn xls_stream(old: bool) -> Vec<u8> {
    let sheet = xls_sheet(old);
    let first = xls_globals(old, [0, 0]).len() as u32;
    let mut out = xls_globals(old, [first, first + sheet.len() as u32]);
    out.extend(sheet);
    let version = if old { 0x500 } else { 0x600 };
    put(
        &mut out,
        0x809,
        &words(&[version, 0x20, 0, 1997, 0, 0, 0, 0]),
    );
    put(&mut out, 0x0A, &[]);
    out
}

/// A compound file with one stream, in small sectors or usual ones.
fn compound(name: &str, stream: &[u8], small: bool) -> Vec<u8> {
    let mut stream = stream.to_vec();
    let size = if small {
        stream.len()
    } else {
        stream.len().max(4096)
    };
    stream.resize(size.next_multiple_of(512), 0);
    let count = stream.len() / 512;
    let mut head = compound::SIGNATURE.to_vec();
    head.resize(24, 0);
    head.extend(words(&[0x3E, 3, 0xFFFE, 9, 6, 0, 0, 0]));
    head.extend(ints(&[0, 1, 1, 0, 4096, 2, 1, u32::MAX - 1, 0, 0]));
    head.resize(512, 0xFF);
    // Sectors: the table, the directory, the table of small ones, the data.
    let mut table = vec![0xFFFF_FFFD, u32::MAX - 1, u32::MAX - 1];
    table.extend((1..=count as u32).map(|at| {
        if at == count as u32 {
            u32::MAX - 1
        } else {
            at + 3
        }
    }));
    table.resize(128, u32::MAX);
    let smalls = size.div_ceil(64) as u32;
    let mut small_table: Vec<u32> = (1..=smalls)
        .map(|at| if at == smalls { u32::MAX - 1 } else { at })
        .collect();
    small_table.resize(128, u32::MAX);
    let entry = |name: &str, kind: u8, child: u32, start: u32, size: usize| {
        let mut out = utf16(name);
        let length = out.len() as u16 + 2;
        out.resize(64, 0);
        out.extend(words(&[length]));
        out.extend([kind, 1]);
        out.extend(ints(&[u32::MAX, u32::MAX, child]));
        out.resize(116, 0);
        out.extend(ints(&[start, size as u32, 0]));
        out
    };
    let mut out = join(&[&head, &ints(&table)]);
    if small {
        out.extend(entry("Root Entry", 5, 1, 3, stream.len()));
        out.extend(entry(name, 2, u32::MAX, 0, size));
    } else {
        out.extend(entry("Root Entry", 5, 1, u32::MAX - 1, 0));
        out.extend(entry(name, 2, u32::MAX, 3, size));
    }
    out.resize(512 * 3, 0);
    out.extend(ints(&small_table));
    out.extend(stream);
    out
}

/// A record of an `.xlsb` part.
fn add(out: &mut Vec<u8>, kind: u16, data: &[u8]) {
    if kind < 0x80 {
        out.push(kind as u8);
    } else {
        out.extend([(kind & 0x7F) as u8 | 0x80, (kind >> 7) as u8]);
    }
    let mut size = data.len();
    while size >= 0x80 {
        out.push(size as u8 | 0x80);
        size >>= 7;
    }
    out.push(size as u8);
    out.extend(data);
}

fn counted(text: &str) -> Vec<u8> {
    join(&[&ints(&[text.encode_utf16().count() as u32]), &utf16(text)])
}

fn xlsb(deflate: bool) -> Vec<u8> {
    let red = [5, 0xFF, 0, 0, 0xFF, 0, 0, 0xFF];
    let yellow = [5, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0xFF];
    let none = [0_u8; 8];

    let mut book = Vec::new();
    add(&mut book, 131, &[]);
    add(&mut book, 153, &join(&[&ints(&[0, 0]), &counted("")]));
    add(&mut book, 135, &[]);
    add(
        &mut book,
        158,
        &join(&[&ints(&[0, 0, 9000, 9000, 600, 0, 0]), &[0x78]]),
    );
    add(&mut book, 136, &[]);
    add(&mut book, 143, &[]);
    let sheet = join(&[&ints(&[0, 1]), &counted("rId1"), &counted("Лист")]);
    add(&mut book, 156, &sheet);
    add(&mut book, 144, &[]);
    add(&mut book, 132, &[]);

    let mut styles = Vec::new();
    add(&mut styles, 278, &[]);
    add(&mut styles, 615, &ints(&[1]));
    add(
        &mut styles,
        44,
        &join(&[&words(&[164]), &counted("0.0\" kg\"")]),
    );
    add(&mut styles, 616, &[]);
    add(&mut styles, 611, &ints(&[2]));
    for (height, weight, color) in [(200, 400, none), (300, 700, red)] {
        let looks = words(&[height, 0, weight, 0]);
        let name = counted("Arial");
        add(
            &mut styles,
            43,
            &join(&[&looks, &[0; 4], &color, &[0], &name]),
        );
    }
    add(&mut styles, 612, &[]);
    add(&mut styles, 603, &ints(&[3]));
    for (pattern, color) in [(0, none), (17, none), (1, yellow)] {
        add(
            &mut styles,
            45,
            &join(&[&ints(&[pattern]), &color, &none, &[0; 48]]),
        );
    }
    add(&mut styles, 604, &[]);
    add(&mut styles, 613, &ints(&[2]));
    for bottom in [0, 1] {
        let mut border = vec![0; 51];
        border[11] = bottom;
        border[13] = 1;
        add(&mut styles, 46, &border);
    }
    add(&mut styles, 614, &[]);
    add(&mut styles, 626, &ints(&[1]));
    add(&mut styles, 47, &words(&[0xFFFF, 0, 0, 0, 0, 0, 0x1010, 0]));
    add(&mut styles, 627, &[]);
    add(&mut styles, 617, &ints(&[3]));
    // In the middle, at the top and wrapped, for the second.
    for style in [
        [0, 0, 0, 0, 0x1010],
        [164, 1, 2, 1, 0x1042],
        [14, 0, 0, 0, 0x1010],
    ] {
        let [format, font, fill, border, align] = style;
        add(
            &mut styles,
            47,
            &words(&[0, format, font, fill, border, 0, align, 0x3F]),
        );
    }
    add(&mut styles, 618, &[]);
    add(&mut styles, 279, &[]);

    let mut strings = Vec::new();
    add(&mut strings, 159, &ints(&[3, 3]));
    for text in ["Name", "Дом away", "abc"] {
        add(&mut strings, 19, &join(&[&[0], &counted(text)]));
    }
    add(&mut strings, 160, &[]);

    let mut sheet = Vec::new();
    add(&mut sheet, 129, &[]);
    add(
        &mut sheet,
        147,
        &join(&[&[0, 0, 0], &red, &ints(&[u32::MAX; 2]), &counted("")]),
    );
    add(&mut sheet, 148, &ints(&[0, 3, 0, 4]));
    add(&mut sheet, 133, &[]);
    let view = join(&[
        &words(&[0x39C]),
        &ints(&[0, 0, 0]),
        &[64, 0, 0, 0],
        &words(&[100, 0, 0, 0]),
        &ints(&[0]),
    ]);
    add(&mut sheet, 137, &view);
    let one = 1_f64.to_le_bytes();
    add(
        &mut sheet,
        151,
        &join(&[&one, &one, &ints(&[1, 1, 0]), &[3]]),
    );
    add(&mut sheet, 138, &[]);
    add(&mut sheet, 134, &[]);
    add(
        &mut sheet,
        485,
        &join(&[&ints(&[u32::MAX]), &words(&[10, 255, 0, 0])]),
    );
    add(&mut sheet, 390, &[]);
    add(
        &mut sheet,
        60,
        &join(&[&ints(&[1, 2, 20 * 256, 0]), &words(&[2])]),
    );
    add(&mut sheet, 391, &[]);
    add(&mut sheet, 145, &[]);
    let row = |number: u32, height: u16, flags: u8| {
        join(&[
            &ints(&[number, 0]),
            &words(&[height]),
            &[0, flags, 0],
            &ints(&[1, 0, 4]),
        ])
    };
    add(&mut sheet, 0, &row(0, 600, 0x20));
    for column in 0..3 {
        add(&mut sheet, 7, &ints(&[column, 0, column]));
    }
    add(&mut sheet, 6, &join(&[&ints(&[3, 0]), &counted("Текст")]));
    add(&mut sheet, 0, &row(1, 255, 0));
    add(
        &mut sheet,
        5,
        &join(&[&ints(&[0, 1]), &12.25_f64.to_le_bytes()]),
    );
    add(&mut sheet, 2, &ints(&[1, 2, 45_000 << 2 | 2]));
    add(&mut sheet, 2, &ints(&[2, 0, 150 << 2 | 3]));
    add(&mut sheet, 3, &join(&[&ints(&[3, 0]), &[0x2A]]));
    let formula = join(&[&ints(&[7]), &[0x17, 2, 0], &utf16("ok"), &ints(&[0])]);
    let result = join(&[&ints(&[4, 0]), &counted("ok"), &words(&[0]), &formula]);
    add(&mut sheet, 8, &result);
    add(&mut sheet, 0, &row(3, 255, 0x10));
    add(&mut sheet, 146, &[]);
    add(&mut sheet, 177, &ints(&[1]));
    add(&mut sheet, 176, &ints(&[2, 3, 0, 1]));
    add(&mut sheet, 178, &[]);
    add(&mut sheet, 130, &[]);

    const TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/xl/workbook.bin" ContentType="application/vnd.ms-excel.sheet.binary.macroEnabled.main"/><Override PartName="/xl/worksheets/sheet1.bin" ContentType="application/vnd.ms-excel.worksheet"/><Override PartName="/xl/styles.bin" ContentType="application/vnd.ms-excel.styles"/><Override PartName="/xl/sharedStrings.bin" ContentType="application/vnd.ms-excel.sharedStrings"/></Types>"#;
    const ROOT: &str = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.bin"/></Relationships>"#;
    const LINKS: &str = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.bin"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.bin"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.bin"/></Relationships>"#;
    let part = |name, data| Part {
        name,
        data,
        deflate,
    };
    zip(
        &[
            part("[Content_Types].xml", TYPES.as_bytes()),
            part("_rels/.rels", ROOT.as_bytes()),
            part("xl/workbook.bin", &book),
            part("xl/_rels/workbook.bin.rels", LINKS.as_bytes()),
            part("xl/worksheets/sheet1.bin", &sheet),
            part("xl/styles.bin", &styles),
            part("xl/sharedStrings.bin", &strings),
        ],
        false,
    )
}

/// The same small sheet in each format, as far as each can hold it.
fn is_the_sample(bytes: &[u8], old: bool, exact: bool) {
    let file = Temp::new(bytes);
    let book = open_workbook(&file.0).unwrap();
    assert_eq!(book.sheets()[0].name, "Лист");
    let sheet = book.sheet(0).unwrap();
    let shown: Vec<_> = cells(&*sheet, 0..9, 0..9)
        .into_iter()
        .filter(|cell| cell.0 > 0 || cell.1 > 2)
        .collect();
    let expected = [
        (0, 3, Kind::Text, "Текст"),
        (1, 0, Kind::Number, "12.3 kg"),
        (1, 1, Kind::Number, "3/15/2023"),
        (1, 2, Kind::Number, "1.5"),
        (1, 3, Kind::Error, "#N/A"),
        (1, 4, Kind::Text, "ok"),
    ];
    assert_eq!(
        shown,
        expected.map(|cell| (cell.0, cell.1, cell.2, cell.3.to_owned()))
    );
    if !old {
        let shared = [0, 1, 2].map(|column| text(&*sheet, 0, column));
        assert_eq!(shared, ["Name", "Дом away", "abc"]);
    }

    let mut block = crate::Block::default();
    sheet
        .read(0..4, 0..1, &Cancel::default(), &mut block)
        .unwrap();
    assert_eq!(block.height(0), Some(40.0));
    assert_eq!((block.height(1), block.height(3)), (None, Some(0.0)));
    let marked = block.cells().iter().find(|cell| cell.row == 1).unwrap();
    let style = sheet.style(marked.style);
    assert!(style.bold && style.wrap);
    assert_eq!(style.color, Some(Rgb(255, 0, 0)));
    assert_eq!(style.fill, Some(Rgb(255, 255, 0)));
    assert_eq!(style.font.as_deref(), Some("Arial"));
    let usual = sheet.layout().text.clone().unwrap();
    assert_eq!(usual.font.as_deref(), Some("Arial"));
    assert!((usual.size - 10.0 * 96.0 / 72.0).abs() < 0.01);
    assert!((style.scale - 1.5).abs() < 0.01);
    assert_eq!(
        (style.align, style.vertical),
        (Align::Center, VerticalAlign::Top)
    );
    assert!(style.borders.bottom.is_some() && style.borders.top.is_none());

    sheet.map(&Cancel::default(), &mut |_| {}).unwrap();
    let layout = sheet.layout();
    assert_eq!(layout.widths, [(1..3, 140.0)]);
    assert_eq!(layout.column_width, Some(80.0));
    assert_eq!(layout.frozen, (1, 1));
    assert!(!layout.right_to_left && layout.grid_lines);
    assert_eq!(layout.merged.len(), usize::from(!old));
    assert_eq!(sheet.shape().columns, 5);
    if exact {
        assert_eq!(sheet.shape().rows, Count::Exact(4));
    }
}

#[test]
fn an_xls_file_is_read() {
    for old in [false, true] {
        let name = if old { "Book" } else { "Workbook" };
        for small in [false, true] {
            let bytes = compound(name, &xls_stream(old), small);
            is_the_sample(&bytes, old, true);
            agrees_with_itself(sheets, &bytes, &["ok", "kg", "текст"]);
            let file = Temp::new(&bytes);
            let book = open_workbook(&file.0).unwrap();
            assert_eq!(book.sheets()[1].kind, SheetKind::Chart);
            assert!(matches!(book.sheet(1), Err(Error::Unsupported(_))));
        }
    }
    is_the_sample(&xls_stream(true), true, true);
}

#[test]
fn an_xlsb_file_is_read() {
    let bytes = xlsb(true);
    is_the_sample(&bytes, false, true);
    agrees_with_itself(sheets, &bytes, &["ok", "kg", "away"]);
    let file = Temp::new(&bytes);
    let book = open_workbook(&file.0).unwrap();
    assert_eq!(book.sheets()[0].tab_color, Some(Rgb(255, 0, 0)));
}

/// Some programs write cells in the order they were made in.
#[test]
fn cells_out_of_order_are_sorted() {
    let mut sheet = Vec::new();
    put(
        &mut sheet,
        0x809,
        &words(&[0x600, 0x10, 0, 1997, 0, 0, 0, 0]),
    );
    for (row, column, number) in [(5, 1, 1), (2, 3, 2), (2, 0, 3), (5, 1, 4), (0, 0, 5)] {
        let cell = join(&[&words(&[row, column, 0]), &ints(&[number << 2 | 2])]);
        put(&mut sheet, 0x27E, &cell);
    }
    put(&mut sheet, 0x0A, &[]);
    let first = xls_globals(false, [0, 0]).len() as u32;
    let mut stream = xls_globals(false, [first, first]);
    stream.extend(sheet);
    let file = Temp::new(&stream);
    let sheet = open_workbook(&file.0).unwrap().sheet(0).unwrap();
    let found: Vec<_> = cells(&*sheet, 0..9, 0..9)
        .into_iter()
        .map(|cell| (cell.0, cell.1, cell.3))
        .collect();
    let expected = [(0, 0, "5"), (2, 0, "3"), (2, 3, "2"), (5, 1, "4")];
    assert_eq!(
        found,
        expected.map(|cell| (cell.0, cell.1, cell.2.to_owned()))
    );
}

#[test]
fn a_password_and_older_versions_are_named() {
    let refused = |bytes: &[u8]| match open_workbook(&Temp::new(bytes).0) {
        Err(Error::Unsupported(message)) => message,
        other => panic!("{:?}", other.map(|_| ())),
    };
    let mut locked = Vec::new();
    put(&mut locked, 0x809, &words(&[0x600, 5, 0, 1997, 0, 0, 0, 0]));
    put(&mut locked, 0x2F, &[0; 6]);
    let locked = compound("Workbook", &locked, true);
    assert!(refused(&locked).contains("password"));
    let locked = compound("EncryptedPackage", b"secret", true);
    assert!(refused(&locked).contains("password"));
    assert!(refused(&[0x09, 0x04, 6, 0, 0, 0, 0x10, 0, 0, 0]).contains("Excel 2"));
}

/// A file cut in the middle shows the rows it has and then says so.
#[test]
fn a_cut_file_shows_what_is_left() {
    let mut sheet = Vec::new();
    put(
        &mut sheet,
        0x809,
        &words(&[0x600, 0x10, 0, 1997, 0, 0, 0, 0]),
    );
    for row in 0..60_000 {
        let cell = join(&[&words(&[row, 0, 0]), &ints(&[u32::from(row) << 2 | 2])]);
        put(&mut sheet, 0x27E, &cell);
    }
    put(&mut sheet, 0x0A, &[]);
    let first = xls_globals(false, [0, 0]).len() as u32;
    let mut stream = xls_globals(false, [first, first]);
    stream.extend(sheet);
    stream.truncate(stream.len() - 100_000);
    let file = Temp::new(&stream);
    let sheet = open_workbook(&file.0).unwrap().sheet(0).unwrap();
    assert_eq!(text(&*sheet, 40_000, 0), "40000");
    let mapped = sheet.map(&Cancel::default(), &mut |_| {});
    assert!(matches!(mapped, Err(Error::Damaged(_))), "{mapped:?}");
    assert_eq!(text(&*sheet, 50_000, 0), "50000");
}

#[test]
fn damaged_files_do_no_harm() {
    survives_harm(sheets, &compound("Workbook", &xls_stream(false), true));
    survives_harm(sheets, &xls_stream(true));
    // Without compression, so that what is changed is the records.
    survives_harm(sheets, &xlsb(false));
}
