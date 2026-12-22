//! Cells of a table that stand side by side show nothing of the page
//! between them, nor do the tiles of a pattern, at any zoom.

use std::io::Write;

use apochromatic_pdf::engine::{Bitmap, Document, Engine, ExportOptions, page_pixels};
use apochromatic_pdf::geometry::PixelRect;
use apochromatic_pdf::mupdf_engine::MupdfEngine;

const COLORS: [&str; 3] = ["151648", "6B1D2E", "1D4B2E"];
/// The most of any of them in one channel.
const BRIGHTEST: u8 = 0x6b;
const ROWS: usize = 6;
const COLUMNS: usize = 5;
const SCALES: [f32; 6] = [0.2, 0.37, 0.83, 1.1, 1.37, 2.3];

fn color(row: usize, column: usize) -> &'static str {
    match row {
        0 | 1 => COLORS[0],
        2 => COLORS[1],
        _ => COLORS[(row + column * column) % 3],
    }
}

fn open(name: &str, files: &[(&str, String)]) -> Box<dyn Document> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, text) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(name);
    std::fs::write(&path, zip.finish().unwrap().into_inner()).unwrap();
    MupdfEngine.open(&path).unwrap()
}

fn relationships(kind: &str, target: &str) -> String {
    format!(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"r1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/\
         relationships/{kind}\" Target=\"{target}\"/></Relationships>"
    )
}

fn word() -> Box<dyn Document> {
    let cell = |row, column| {
        format!(
            "<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/><w:shd w:val=\"clear\" \
             w:fill=\"{}\"/></w:tcPr><w:p/></w:tc>",
            1501 + column * 37,
            color(row, column)
        )
    };
    let row = |row| {
        let cells: String = (0..COLUMNS).map(|column| cell(row, column)).collect();
        format!("<w:tr>{cells}</w:tr>")
    };
    let rows: String = (0..ROWS).map(row).collect();
    let document = format!(
        "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
         <w:body><w:tbl><w:tblPr/>{rows}</w:tbl><w:p/></w:body></w:document>"
    );
    open(
        "table.docx",
        &[
            (
                "_rels/.rels",
                relationships("officeDocument", "word/document.xml"),
            ),
            ("word/document.xml", document),
        ],
    )
}

const SPACES: &str = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
    xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
    xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";

fn table_slide() -> Box<dyn Document> {
    let cell = |row, column| {
        format!(
            "<a:tc><a:txBody><a:bodyPr/><a:p/></a:txBody><a:tcPr><a:solidFill>\
             <a:srgbClr val=\"{}\"/></a:solidFill></a:tcPr></a:tc>",
            color(row, column)
        )
    };
    let row = |row| {
        let cells: String = (0..COLUMNS).map(|column| cell(row, column)).collect();
        format!("<a:tr h=\"600007\">{cells}</a:tr>")
    };
    let rows: String = (0..ROWS).map(row).collect();
    let columns = "<a:gridCol w=\"1200011\"/>".repeat(COLUMNS);
    slide(&format!(
        "<p:graphicFrame><p:xfrm><a:off x=\"500001\" \
         y=\"400003\"/><a:ext cx=\"6000055\" cy=\"3600042\"/></p:xfrm><a:graphic><a:graphicData \
         uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblGrid>{columns}\
         </a:tblGrid>{rows}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>"
    ))
}

/// A slide with one shape filled with a pattern, 20 points from its corner.
fn pattern_slide(pattern: &str) -> Box<dyn Document> {
    slide(&format!(
        "<p:sp><p:spPr><a:xfrm><a:off x=\"254000\" y=\"254000\"/><a:ext cx=\"5080000\" \
         cy=\"5080000\"/></a:xfrm><a:prstGeom prst=\"rect\"/><a:pattFill prst=\"{pattern}\">\
         <a:fgClr><a:srgbClr val=\"151648\"/></a:fgClr><a:bgClr><a:srgbClr val=\"FFFFFF\"/>\
         </a:bgClr></a:pattFill></p:spPr></p:sp>"
    ))
}

fn slide(shapes: &str) -> Box<dyn Document> {
    let slide = format!("<p:sld {SPACES}><p:cSld><p:spTree>{shapes}</p:spTree></p:cSld></p:sld>");
    let presentation = format!(
        "<p:presentation {SPACES}><p:sldIdLst><p:sldId id=\"256\" r:id=\"r1\"/></p:sldIdLst>\
         <p:sldSz cx=\"9144000\" cy=\"6858000\"/></p:presentation>"
    );
    open(
        "table.pptx",
        &[
            (
                "_rels/.rels",
                relationships("officeDocument", "ppt/presentation.xml"),
            ),
            ("ppt/presentation.xml", presentation),
            (
                "ppt/_rels/presentation.xml.rels",
                relationships("slide", "slides/slide1.xml"),
            ),
            ("ppt/slides/slide1.xml", slide),
        ],
    )
}

fn drawn(document: &dyn Document, scale: f32) -> Bitmap {
    let display = document.display(0).unwrap();
    let (width, height) = page_pixels(display.size(), scale);
    let area = PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    };
    display.render(scale, area).unwrap()
}

/// Finds the table by its middle row and column, and looks for the page
/// inside it.
fn check(document: &dyn Document, name: &str) {
    for scale in SCALES {
        let bitmap = drawn(document, scale);
        let wide = bitmap.width as usize;
        let brightest = |x: usize, y: usize| {
            let at = (y * wide + x) * 4;
            bitmap.pixels[at..at + 3].iter().copied().max().unwrap()
        };
        let spots = || {
            (0..bitmap.height as usize)
                .flat_map(|y| (0..wide).map(move |x| (x, y)))
                .filter(|(x, y)| brightest(*x, *y) <= BRIGHTEST)
        };
        let left = spots().map(|spot| spot.0).min().expect("a table");
        let right = spots().map(|spot| spot.0).max().unwrap();
        let top = spots().map(|spot| spot.1).min().unwrap();
        let bottom = spots().map(|spot| spot.1).max().unwrap();
        assert!(right - left > 40 && bottom - top > 8);
        // The pixels at the edges are partly page.
        let light = (top + 1..bottom)
            .flat_map(|y| (left + 1..right).map(move |x| (x, y)))
            .filter(|(x, y)| brightest(*x, *y) > BRIGHTEST + 6)
            .count();
        assert_eq!(light, 0, "{name} at {scale}");
    }
}

#[test]
fn neighbouring_cells_show_no_line_between_them() {
    for (name, mut document) in [("Word", word()), ("PowerPoint", table_slide())] {
        check(document.as_ref(), name);
        // The exported file is the same pages.
        let bytes = document.export(&ExportOptions::default()).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("copy.pdf");
        std::fs::write(&path, bytes).unwrap();
        check(MupdfEngine.open(&path).unwrap().as_ref(), name);
    }
}

#[test]
fn stripes_go_on_from_tile_to_tile() {
    for (pattern, down) in [("dkVert", true), ("dkHorz", false)] {
        let document = pattern_slide(pattern);
        for scale in SCALES {
            let bitmap = drawn(document.as_ref(), scale);
            let (from, until) = ((30.0 * scale) as usize, (400.0 * scale) as usize);
            for across in from..until {
                let along = (from..until).map(|along| {
                    let (x, y) = if down {
                        (across, along)
                    } else {
                        (along, across)
                    };
                    bitmap.pixels[(y * bitmap.width as usize + x) * 4]
                });
                let (least, most) = (along.clone().min().unwrap(), along.max().unwrap());
                assert!(most - least < 8, "{pattern} at {scale}: {least} to {most}");
            }
        }
    }
}
