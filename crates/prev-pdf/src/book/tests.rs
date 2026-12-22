//! Tests of whole books, laid out by MuPDF.

use std::io::Write;
use std::path::Path;

use zip::write::SimpleFileOptions;

use super::*;
use crate::engine::{Document, Engine};
use crate::mupdf_engine::MupdfEngine;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\0\0\0\0\x3a\x7e\x9b\x55\
    \0\0\0\nIDATx\x9cc`\0\0\0\x02\0\x01H\xaf\xa4q\0\0\0\0IEND\xaeB`\x82";

fn paragraphs(count: usize) -> String {
    (0..count)
        .map(|n| format!("<p>Word{n} and some more of the text that fills a line or two.</p>"))
        .collect()
}

fn epub(package_extra: &str, spine: &str, files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let mut add = |name: &str, bytes: &[u8]| {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    };
    add("mimetype", b"application/epub+zip");
    add(
        "META-INF/container.xml",
        b"<container><rootfiles><rootfile full-path=\"OPS/b.opf\"/></rootfiles></container>",
    );
    let package = format!(
        "<package><metadata><title>The Lamp</title><creator>A. Keeper</creator>{package_extra}\
         </metadata><manifest><item id=\"a\" href=\"a.xhtml\"/><item id=\"b\" href=\"b.xhtml\"/>\
         <item id=\"n\" href=\"nav.xhtml\" properties=\"nav\"/>\
         <item id=\"c\" href=\"c.png\" media-type=\"image/png\" properties=\"cover-image\"/>\
         </manifest><spine {spine}><itemref idref=\"a\"/><itemref idref=\"b\"/></spine></package>"
    );
    add("OPS/b.opf", package.as_bytes());
    for (name, bytes) in files {
        add(name, bytes);
    }
    zip.finish().unwrap().into_inner()
}

fn novel() -> Vec<u8> {
    let first = format!(
        "<html><body><h1>One</h1><p>See <a href=\"b.xhtml#n1\">1</a></p>{}</body></html>",
        paragraphs(30)
    );
    epub(
        "",
        "",
        &[
            ("OPS/a.xhtml", first.as_bytes()),
            (
                "OPS/b.xhtml",
                b"<html><body><h1>Two</h1><p id=\"n1\">A note, \
                  <a href=\"https://example.com/\">out</a>.</p></body></html>",
            ),
            (
                "OPS/nav.xhtml",
                b"<html><nav><ol><li><a href=\"a.xhtml\">One</a></li>\
                  <li><a href=\"b.xhtml#n1\">Note</a></li></ol></nav></html>",
            ),
            ("OPS/c.png", PNG),
        ],
    )
}

fn fb2() -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\"?><FictionBook xmlns:l=\"x\"><description><title-info>\
         <author><first-name>Ann</first-name><last-name>Keeper</last-name></author>\
         <book-title>Lamps</book-title></title-info></description><body>\
         <section><title><p>One</p></title>{}<p><a l:href=\"#n\">1</a></p></section></body>\
         <body name=\"notes\"><section id=\"n\"><p>A note.</p></section></body></FictionBook>",
        paragraphs(3)
    )
    .into_bytes()
}

/// A MOBI book of the old kind, not packed.
fn mobi(text: &str) -> Vec<u8> {
    let mut header = vec![0; 16 + 232];
    header[1] = 1;
    header[4..8].copy_from_slice(&(text.len() as u32).to_be_bytes());
    let chunks: Vec<&[u8]> = text.as_bytes().chunks(4096).collect();
    header[8..10].copy_from_slice(&(chunks.len() as u16).to_be_bytes());
    header[10..12].copy_from_slice(&4096u16.to_be_bytes());
    header[16..20].copy_from_slice(b"MOBI");
    header[20..24].copy_from_slice(&232u32.to_be_bytes());
    header[28..32].copy_from_slice(&65001u32.to_be_bytes());
    header[36..40].copy_from_slice(&6u32.to_be_bytes());
    header[84..88].copy_from_slice(&248u32.to_be_bytes());
    header[88..92].copy_from_slice(&5u32.to_be_bytes());
    header.extend(b"Lamps");
    let records: Vec<&[u8]> = std::iter::once(&header[..]).chain(chunks).collect();

    let mut out = vec![0; 60];
    out.extend(b"BOOKMOBI\0\0\0\0\0\0\0\0");
    out.extend((records.len() as u16).to_be_bytes());
    let mut at = 78 + records.len() * 8;
    for record in &records {
        out.extend((at as u32).to_be_bytes());
        out.extend([0; 4]);
        at += record.len();
    }
    for record in records {
        out.extend(record);
    }
    out
}

fn try_open(folder: &Path, name: &str, bytes: &[u8]) -> crate::engine::Result<Box<dyn Document>> {
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    MupdfEngine.open(&path)
}

/// Opens the file and lets all its pages come in.
fn opened(name: &str, bytes: &[u8]) -> Box<dyn Document> {
    let folder = tempfile::tempdir().unwrap();
    let mut document = try_open(folder.path(), name, bytes).unwrap();
    while document.grow() == Growth::More {}
    document
}

fn words_of(document: &dyn Document, page: usize) -> String {
    let text = document.display(page).unwrap().text().unwrap();
    text.lines
        .iter()
        .flat_map(|line| line.chars.iter().map(|c| c.character).chain([' ']))
        .collect()
}

fn all_words(document: &dyn Document) -> String {
    (0..document.page_count().unwrap())
        .map(|page| words_of(document, page))
        .collect()
}

#[test]
fn an_epub_has_its_cover_contents_and_notes() {
    let mut book = opened("novel.epub", &novel());
    let about = book.metadata();
    assert_eq!(
        (about.title.as_str(), about.author.as_str()),
        ("The Lamp", "A. Keeper")
    );
    let last = book.page_count().unwrap() - 1;
    assert!(words_of(book.as_ref(), 0).trim().is_empty(), "the cover");
    assert!(words_of(book.as_ref(), 1).contains("One"));
    let outline = book.outline().unwrap();
    assert_eq!(outline.len(), 2);
    let goes_to = |target: &LinkTarget, page| matches!(target, LinkTarget::Page { index, .. } if *index == page);
    assert!(goes_to(outline[0].target.as_ref().unwrap(), 1));
    assert!(goes_to(outline[1].target.as_ref().unwrap(), last));
    assert!(goes_to(&book.links(1).unwrap()[0].target, last));
    assert_eq!(
        book.links(last).unwrap()[0].target,
        LinkTarget::Uri("https://example.com/".into())
    );
    // Its pages are not all the same page in a copy either.
    let bytes = book.export(&ExportOptions::default()).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let copy = try_open(folder.path(), "copy.pdf", &bytes).unwrap();
    assert_eq!(copy.page_count().unwrap(), last + 1);
    assert!(words_of(copy.as_ref(), 1).contains("One"));
    assert!(words_of(copy.as_ref(), last).contains("Two"));
}

#[test]
fn a_locked_epub_says_so() {
    let list = b"<e><CipherReference URI=\"OPS/a.xhtml\"/></e>";
    let bytes = epub("", "", &[("META-INF/encryption.xml", list)]);
    let folder = tempfile::tempdir().unwrap();
    let error = try_open(folder.path(), "locked.epub", &bytes)
        .err()
        .unwrap();
    assert!(error.to_string().contains("protected"), "{error}");
}

#[test]
fn fb2_and_mobi_open() {
    let book = opened("lamps.fb2", &fb2());
    assert_eq!(book.metadata().author, "Ann Keeper");
    assert_eq!(book.outline().unwrap()[0].title, "One");
    assert!(all_words(book.as_ref()).contains("A note."));

    let text = "<html><body><a filepos=0000000056>go</a><mbp:pagebreak/><p>Second page of the \
                book is here</p><p>x</p><mbp:pagebreak/><p>third</p></body></html>";
    let book = opened("lamps.mobi", &mobi(text));
    assert_eq!(book.metadata().title, "Lamps");
    assert_eq!(book.page_count().unwrap(), 3);
    assert!(
        matches!(
            &book.links(0).unwrap()[0].target,
            LinkTarget::Page { index: 1, .. }
        ),
        "links lead to bytes of the text"
    );
}

#[test]
fn nothing_is_lost_or_repeated_between_pieces() {
    let styles = "<style>p{margin:0.4em 0}p+p{text-indent:1em}div{margin:1em}</style>";
    let mut text = format!("<html><head>{styles}</head><body>");
    for part in 0..6 {
        text += &format!("<h2>Part {part}</h2><div>{}</div>", paragraphs(500));
    }
    // A list that no piece may begin in, longer than a piece.
    text += &format!("<ol>{}</ol>", "<li>item of a list</li>".repeat(6000));
    let book = opened("long.html", text.as_bytes());
    let words = all_words(book.as_ref());
    let numbers: Vec<usize> = words
        .split_whitespace()
        .filter_map(|word| word.strip_prefix("Word")?.parse().ok())
        .collect();
    let wanted: Vec<usize> = (0..6).flat_map(|_| 0..500).collect();
    assert_eq!(numbers, wanted);
    assert_eq!(words.matches("item").count(), 6000);
    assert_eq!(book.outline().unwrap().len(), 6);
}

#[test]
fn only_pictures_in_the_folder_of_a_page_are_read() {
    let folder = tempfile::tempdir().unwrap();
    let inner = folder.path().join("page");
    std::fs::create_dir(&inner).unwrap();
    std::fs::write(folder.path().join("out.png"), PNG).unwrap();
    std::fs::write(inner.join("in.png"), PNG).unwrap();
    std::fs::write(inner.join("words.txt"), "secret").unwrap();
    let (page, _) = html::take_apart(b"x", Some(inner.canonicalize().unwrap())).unwrap();
    assert!(page.resource("", "in.png").is_some());
    let outside = folder.path().join("out.png");
    for address in [
        "../out.png",
        "%2e%2e/out.png",
        "..\\out.png",
        "words.txt",
        "file:///c:/windows/win.ini",
        "https://example.com/a.png",
        "//example.com/a.png",
        outside.to_str().unwrap(),
    ] {
        assert!(page.resource("", address).is_none(), "{address}");
    }
}

#[test]
fn a_page_that_is_all_script_does_not_open() {
    let folder = tempfile::tempdir().unwrap();
    let page = b"<body><div id=root></div><script>document.write('x')</script>";
    assert!(try_open(folder.path(), "app.html", page).is_err());
    // Words a page is not read for are still there without the script.
    let page = b"<body><noscript>Please read</noscript><script>x</script>";
    assert!(try_open(folder.path(), "plain.html", page).is_ok());
}

#[test]
fn damaged_books_open_or_fail() {
    let folder = tempfile::tempdir().unwrap();
    let page = b"<html dir=rtl><style>@font-face{src:url(x)}p{margin:1e30px}</style><h1>a</h1>\
                 <h2>b</h2><table><tr><td>c<ul><li>d</table><math><mfrac><mi>e</mi><mn>2</mn>";
    let seeds = [
        ("a.epub", novel()),
        ("a.fb2", fb2()),
        (
            "a.mobi",
            mobi("<p>one</p><a filepos=3>two</a><mbp:pagebreak/>three"),
        ),
        ("a.html", page.to_vec()),
    ];
    let mut state = 11u32;
    let mut next = |below: usize| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (state >> 8) as usize % below.max(1)
    };
    for (name, seed) in seeds {
        for round in 0..60 {
            let mut bytes = seed.clone();
            if round % 3 == 0 {
                bytes.truncate(next(bytes.len()));
            } else {
                for _ in 0..1 + round % 5 {
                    let at = next(bytes.len());
                    bytes[at] = next(256) as u8;
                }
            }
            if let Ok(mut document) = try_open(folder.path(), name, &bytes) {
                for _ in 0..20 {
                    if document.grow() == Growth::Finished {
                        break;
                    }
                }
                let _ = document.outline();
                let _ = document.display(0);
            }
        }
    }
}
