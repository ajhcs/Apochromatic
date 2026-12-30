//! The MuPDF engine through the engine-neutral interface.

mod common;

use std::path::PathBuf;

use apochromatic_pdf::engine::{Document, Engine, Error, LinkTarget};
use apochromatic_pdf::geometry::{PixelRect, Point, Size};
use apochromatic_pdf::mupdf_engine::MupdfEngine;
use apochromatic_pdf::reading::{PageText, Selection};

fn write_fixture(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn open_navigation() -> (tempfile::TempDir, Box<dyn Document>) {
    let dir = tempfile::tempdir().unwrap();
    let path = write_fixture(&dir, "navigation.pdf", &common::navigation_fixture());
    let document = MupdfEngine.open(&path).unwrap();
    (dir, document)
}

fn close(actual: f32, expected: f32) -> bool {
    (actual - expected).abs() < 0.5
}

#[test]
fn page_geometry_labels_and_title() {
    let (_dir, document) = open_navigation();
    assert!(!document.needs_password());
    assert_eq!(document.page_count().unwrap(), 3);
    assert_eq!(document.page_size(0).unwrap(), Size::new(612.0, 792.0));
    assert_eq!(document.page_size(1).unwrap(), Size::new(842.0, 595.0));
    assert_eq!(
        document.page_size(2).unwrap(),
        Size::new(792.0, 612.0),
        "rotation applied"
    );
    let labels: Vec<_> = (0..3).map(|index| document.page_label(index)).collect();
    assert_eq!(
        labels,
        [Some("i".into()), Some("ii".into()), Some("1".into())]
    );
    assert_eq!(document.title().as_deref(), Some("Engine Fixture"));
    assert_eq!(document.page_size(3), Err(Error::PageOutOfRange(3)));
    let metadata = document.metadata();
    assert_eq!(metadata.title, "Engine Fixture");
    assert!(metadata.format.starts_with("PDF"), "{metadata:?}");
    assert!(metadata.author.is_empty());
}

#[test]
fn outline_with_targets() {
    let (_dir, document) = open_navigation();
    assert!(document.has_outline());
    let outline = document.outline().unwrap();
    let titles: Vec<_> = outline.iter().map(|item| item.title.as_str()).collect();
    assert_eq!(titles, ["Chapter One", "Chapter Two"]);
    assert_eq!(outline[0].children[0].title, "Section 1.1");
    match &outline[0].target {
        Some(LinkTarget::Page {
            index: 0,
            point: Some(point),
        }) => assert!(close(point.y, 0.0), "{point:?}"),
        other => panic!("unexpected target {other:?}"),
    }
    assert!(matches!(
        outline[1].target,
        Some(LinkTarget::Page {
            index: 1,
            point: None
        })
    ));
    assert!(matches!(
        outline[0].children[0].target,
        Some(LinkTarget::Page { index: 2, .. })
    ));
}

#[test]
fn links_in_top_left_page_space() {
    let (_dir, document) = open_navigation();
    let links = document.links(0).unwrap();
    assert_eq!(links.len(), 2);
    let internal = links
        .iter()
        .find(|link| matches!(link.target, LinkTarget::Page { .. }))
        .unwrap();
    assert!(
        close(internal.bounds.y0, 72.0) && close(internal.bounds.y1, 102.0),
        "{:?}",
        internal.bounds
    );
    match internal.target {
        // XYZ top 400 on a 595 point tall page is 195 points from its top.
        LinkTarget::Page {
            index: 1,
            point: Some(Point { y, .. }),
        } => assert!(close(y, 195.0), "y = {y}"),
        ref other => panic!("unexpected target {other:?}"),
    }
    assert!(
        links
            .iter()
            .any(|link| link.target == LinkTarget::Uri("https://example.org/".into()))
    );
    assert!(document.links(1).unwrap().is_empty());
}

#[test]
fn tiles_match_the_full_page_render() {
    let (_dir, document) = open_navigation();
    let page = document.display(0).unwrap();
    let scale = 2.0;
    let full = page
        .render(
            scale,
            PixelRect {
                x: 0,
                y: 0,
                width: 1224,
                height: 1584,
            },
        )
        .unwrap();
    assert_eq!((full.width, full.height), (1224, 1584));
    assert_eq!(&full.pixels[..4], &[255, 255, 255, 255], "white background");
    let dark = full
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[0] < 100)
        .count();
    assert!(dark > 1000, "text is drawn ({dark} dark pixels)");

    let tile_area = PixelRect {
        x: 128,
        y: 160,
        width: 256,
        height: 128,
    };
    let tile = page.render(scale, tile_area).unwrap();
    for row in 0..tile.height as usize {
        let tile_row = &tile.pixels[row * 256 * 4..(row + 1) * 256 * 4];
        let full_start = ((tile_area.y as usize + row) * 1224 + tile_area.x as usize) * 4;
        assert_eq!(
            tile_row,
            &full.pixels[full_start..full_start + 256 * 4],
            "row {row}"
        );
    }
}

#[test]
fn text_layout_selection_and_search() {
    let (_dir, document) = open_navigation();
    let page = document.display(0).unwrap();
    let text = page.text().unwrap();
    assert_eq!(text.lines.len(), 2);

    let first_line = text.lines[0].bounds;
    let second_line = text.lines[1].bounds;
    let text = PageText::new(&text, page.size());
    assert_eq!(
        text.text(text.all().unwrap()),
        "Hello world Second line here"
    );
    let caret = |x: f32, y: f32| text.caret_at(Point::new(x, y)).unwrap();
    let selection = Selection::new(
        caret(first_line.x1 - 10.0, first_line.center().y),
        caret(second_line.x0 + 20.0, second_line.center().y),
    );
    assert_eq!(text.text(selection), "d S");
    assert_eq!(text.rects(selection).len(), 2);

    let hits = page.search("WORLD").unwrap();
    assert_eq!(hits.len(), 1);
    let hit = hits[0].bounds();
    assert!(
        first_line.contains(hit.center()),
        "hit {hit:?} inside {first_line:?}"
    );
    assert!(page.search("missing").unwrap().is_empty());
    assert!(page.search("  ").unwrap().is_empty());
}

/// Map ~ to U+2010 and ^ to a soft hyphen independently of installed fonts.
fn open_search_text(source: &[u8]) -> (tempfile::TempDir, Box<dyn Document>) {
    let cmap = b"begincmap
        1 begincodespacerange <00> <ff> endcodespacerange
        2 beginbfchar <7e> <2010> <5e> <00ad> endbfchar
        endcmap";
    let bytes = common::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
        /Resources << /Font << /F 5 0 R >> >> >>"
            .to_vec(),
        common::stream_object("", source),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica \
        /Encoding /WinAnsiEncoding /ToUnicode 6 0 R >>"
            .to_vec(),
        common::stream_object("", cmap),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let path = write_fixture(&dir, "wrapped.pdf", &bytes);
    let document = MupdfEngine.open(&path).unwrap();
    (dir, document)
}

#[test]
fn search_finds_words_split_on_different_hyphens_without_changing_literal_queries() {
    let (_dir, document) = open_search_text(
        br"BT /F 18 Tf 72 700 Td 24 TL
        (Cuneiform) Tj T*
        (cunei-) Tj T* (form) Tj T*
        (CUNEI~) Tj T* (FORM) Tj T*
        (Cunei^) Tj T* (form) Tj T*
        (cunei-form) Tj T*
        (caf\351) Tj T* (12-) Tj T* (34) Tj T*
        (na^) Tj T* (\357ve) Tj T* (co^operate) Tj ET",
    );
    let page = document.display(0).unwrap();
    let lines = page.text().unwrap().lines;
    assert_eq!(lines[3].chars.last().unwrap().character, '\u{2010}');
    assert_eq!(lines[5].chars.last().unwrap().character, '\u{ad}');
    let hits = page.search("cuneiform").unwrap();
    assert_eq!(hits.len(), 7, "one whole word and three pairs of halves");
    for (quad, line) in hits.iter().zip(&lines) {
        assert!(line.bounds.contains(quad.bounds().center()));
    }
    let matches = page.search_hits("CUNEIFORM").unwrap();
    assert_eq!(matches.len(), 4);
    assert_eq!(matches[0].rest.len(), 0);
    for hit in &matches[1..] {
        assert_eq!(hit.rest.len(), 1);
        assert!(hit.first.center().y < hit.rest[0].center().y);
    }
    assert!(
        matches
            .iter()
            .flat_map(|hit| hit.rectangles())
            .eq(hits.iter().map(|q| q.bounds()))
    );
    assert_eq!(page.search_hits("cunei-form").unwrap().len(), 2);
    assert_eq!(page.search_hits("cunei\u{2010}form").unwrap().len(), 1);
    assert_eq!(page.search("cunei-form").unwrap().len(), 3);
    assert_eq!(page.search("cunei\u{2010}form").unwrap().len(), 2);
    assert_eq!(page.search("-").unwrap().len(), 3);
    assert_eq!(page.search("\u{2010}").unwrap().len(), 1);
    assert_eq!(page.search_hits("12-34").unwrap().len(), 1);
    assert_eq!(page.search("CAFÉ").unwrap().len(), 1);
    assert_eq!(page.search("NAÏVE").unwrap().len(), 2);
    assert_eq!(page.search_hits("cooperate").unwrap().len(), 1);
    assert!(page.search("1234").unwrap().is_empty());
}

#[test]
fn search_limits_dense_pages_without_returning_half_a_wrapped_hit() {
    let line = format!("({}) Tj T* ", "ab".repeat(100));
    let source = format!(
        "BT /F 3 Tf 30 740 Td 4 TL {}({}a-) Tj T* (b ab) Tj ET",
        line.repeat(99),
        "ab".repeat(99)
    );
    let (_dir, document) = open_search_text(source.as_bytes());
    let page = document.display(0).unwrap();
    assert_eq!(page.search("a").unwrap().len(), 10_000);
    // Only one rectangle fits after the first 9,999 complete occurrences.
    assert_eq!(page.search_hits("ab").unwrap().len(), 9_999);
}

#[test]
fn rotated_page_text_is_in_rotated_space() {
    let (_dir, document) = open_navigation();
    let page = document.display(2).unwrap();
    assert_eq!(page.size(), Size::new(792.0, 612.0));
    let text = page.text().unwrap();
    let bounds = text.lines[0].bounds;
    assert!(
        bounds.x0 >= 0.0 && bounds.x1 <= 792.0 && bounds.y0 >= 0.0 && bounds.y1 <= 612.0,
        "{bounds:?}"
    );
}

#[test]
fn encrypted_documents_need_a_password() {
    use mupdf::pdf::{PdfDocument, PdfWriteOptions, document::Encryption};
    let source = PdfDocument::from_bytes(&common::navigation_fixture()).unwrap();
    let mut options = PdfWriteOptions::default();
    options
        .set_encryption(Encryption::Aes256)
        .set_user_password("secret")
        .set_owner_password("owner");
    let mut bytes = Vec::new();
    source.write_to_with_options(&mut bytes, options).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let path = write_fixture(&dir, "locked.pdf", &bytes);
    let mut document = MupdfEngine.open(&path).unwrap();
    assert!(document.needs_password());
    assert!(!document.authenticate("wrong"));
    assert!(document.authenticate("secret"));
    assert_eq!(document.page_count().unwrap(), 3);
}

#[test]
fn unreadable_files_fail_to_open() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        MupdfEngine.open(&dir.path().join("missing.pdf")),
        Err(Error::Open(_))
    ));
    let garbage = write_fixture(&dir, "garbage.pdf", b"this is not a pdf");
    assert!(MupdfEngine.open(&garbage).is_err());
}

#[test]
fn fast_page_sizes_match_loaded_pages() {
    let (_dir, document) = open_navigation();
    let slow: Vec<Size> = (0..3)
        .map(|index| document.page_size(index).unwrap())
        .collect();
    assert_eq!(document.page_sizes().unwrap(), slow);

    // With the render corpus present, check every page of every file too.
    let Some(corpus) = std::env::var_os("APOCHROMATIC_CORPUS").map(PathBuf::from) else {
        return;
    };
    for entry in std::fs::read_dir(corpus).unwrap() {
        let path = entry.unwrap().path();
        let document = MupdfEngine.open(&path).unwrap();
        let fast = document.page_sizes().unwrap();
        for (index, size) in fast.iter().enumerate() {
            let loaded = document.page_size(index).unwrap();
            assert!(
                (size.width - loaded.width).abs() < 0.5
                    && (size.height - loaded.height).abs() < 0.5,
                "{} page {index}: {size:?} vs {loaded:?}",
                path.display()
            );
        }
    }
}
