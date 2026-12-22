use super::*;

/// A DVI file with one unit to a point, a font named `nosuchfont`, and
/// `body` on each page.
fn file(pages: &[&[u8]]) -> Vec<u8> {
    let mut bytes = vec![247, 2];
    for number in [254_000u32, 72, 1000] {
        bytes.extend_from_slice(&number.to_be_bytes());
    }
    bytes.extend_from_slice(b"\x1B TeX output 2012.09.08:2123");
    for body in pages {
        bytes.push(139);
        bytes.extend_from_slice(&7i32.to_be_bytes());
        bytes.extend_from_slice(&[0; 40]);
        // Its number, checksum, size 10, design size 10, and name.
        bytes.extend_from_slice(&[243, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 0, 10, 0, 10]);
        bytes.extend_from_slice(b"nosuchfont");
        bytes.extend_from_slice(body);
        bytes.push(140);
    }
    bytes.push(248);
    bytes.extend_from_slice(&[0; 28]);
    bytes
}

fn special(text: &str) -> Vec<u8> {
    let mut bytes = vec![239, text.len() as u8];
    bytes.extend_from_slice(text.as_bytes());
    bytes
}

fn document(bytes: &[u8], folder: Option<&Path>) -> MadeDocument<Dvi> {
    MadeDocument::new(Dvi::open(bytes.to_vec(), folder).unwrap()).unwrap()
}

/// The color at a point of a page.
fn color(document: &MadeDocument<Dvi>, page: usize, x: i32, y: i32) -> [u8; 3] {
    let dot = crate::geometry::PixelRect {
        x,
        y,
        width: 1,
        height: 1,
    };
    let drawn = document.display(page).unwrap().render(1.0, dot).unwrap();
    drawn.pixels[..3].try_into().unwrap()
}

#[test]
fn text_rules_and_colors_last_over_pages() {
    let mut first = vec![171, b'a', b'b'];
    first.extend_from_slice(&special("color push rgb 0 0 1"));
    // Down 50, and a rule 20 high and 30 wide.
    first.extend_from_slice(&[157, 50, 137, 0, 0, 0, 20, 0, 0, 0, 30]);
    let second = [157, 50, 137, 0, 0, 0, 20, 0, 0, 0, 30];
    let document = document(&file(&[&first, &second]), None);
    assert_eq!(document.page_count().unwrap(), 2);
    let display = document.display(0).unwrap();
    assert_eq!(display.search("ab").unwrap().len(), 1);
    for page in 0..2 {
        assert_eq!(color(&document, page, 72 + 15, 72 + 40), [0, 0, 255]);
        assert_eq!(color(&document, page, 72 + 60, 72 + 40), [255; 3]);
    }
    let source = Dvi::open(file(&[&first]), None).unwrap();
    assert_eq!(source.format(), "DVI, replaced fonts: nosuchfont");
    assert_eq!(source.label(0).as_deref(), Some("7"));
    assert_eq!(source.properties().created, "2012-09-08T21:23:00Z");
}

#[test]
fn pictures_come_from_the_folder_of_the_file_only() {
    let outer = tempfile::tempdir().unwrap();
    let folder = outer.path().join("inside");
    std::fs::create_dir(&folder).unwrap();
    let eps = "%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 100 100 120 110\n\
               1 0 0 setrgbcolor 100 100 20 10 rectfill\n";
    std::fs::write(folder.join("red.eps"), eps).unwrap();
    std::fs::write(outer.path().join("red.eps"), eps).unwrap();
    let absolute = outer.path().join("red.eps").display().to_string();
    let page = |name: &str| {
        let mut body = vec![157, 50];
        // Twice its size.
        let place = format!("PSfile=\"{name}\" llx=100 lly=100 urx=120 ury=110 rwi=400");
        body.extend_from_slice(&special(&place));
        document(&file(&[&body]), Some(&folder))
    };
    let red = page("red.eps");
    for (x, y, expected) in [
        (2, 32, [255, 0, 0]),
        (37, 47, [255, 0, 0]),
        (42, 40, [255; 3]),
        (20, 27, [255; 3]),
    ] {
        assert_eq!(color(&red, 0, 72 + x, 72 + y), expected, "{x} {y}");
    }
    let export = red.extract_pages(&[0]).unwrap();
    assert!(export.windows(5).any(|part| part == b"/Form"));
    for outside in ["../red.eps", absolute.as_str(), "nothing.eps"] {
        assert_eq!(color(&page(outside), 0, 72 + 20, 72 + 40), [255; 3]);
    }
}

#[test]
fn damage_does_no_harm() {
    let mut body = vec![
        141, 171, b'a', 130, 0, 1, 0, 148, 5, 147, 163, 1, 2, 161, 142, 142,
    ];
    body.extend_from_slice(&special("color push hsb 9 9 9"));
    body.extend_from_slice(&special("PSfile=x rwi=-1"));
    body.extend_from_slice(&[255, 1, b'c', 132, 0, 0, 0, 9, 0, 0, 0, 9]);
    let good = file(&[&body]);
    let try_all = |bytes: Vec<u8>| {
        if let Ok(source) = Dvi::open(bytes, None) {
            for page in 0..source.count().min(2) {
                source.page(page).unwrap();
            }
        }
    };
    for at in 2..good.len() {
        try_all(good[..at].to_vec());
        for value in [0, 255, good[at] ^ 0x80, 138] {
            let mut bad = good.clone();
            bad[at] = value;
            try_all(bad);
        }
    }
}
