//! Small documents made here, whole and damaged.

use std::io::{Cursor, Write};
use std::sync::Arc;

use crate::model::{CellValue, Content, Drawable, Fill, Inline, Table};
use crate::wire::Make;
use crate::{Document, Error, Package, snappy};

fn package(files: &[(&str, &[u8])]) -> Arc<Package> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in files {
        zip.start_file(*name, stored).unwrap();
        zip.write_all(bytes).unwrap();
    }
    let bytes = zip.finish().unwrap();
    Arc::new(Package::open(Box::new(bytes)).unwrap())
}

/// Opens a document and reads all of it.
fn read_all(package: &Arc<Package>) {
    match Document::open(package) {
        Ok(Document::Keynote(deck)) => {
            for index in 0..deck.count().min(50) {
                deck.title(index);
                deck.slide(index);
            }
        }
        Ok(Document::Numbers(book)) => {
            for index in 0..book.names().len().min(50) {
                book.table(index);
            }
        }
        Ok(Document::Pages(_)) | Err(_) => {}
    }
}

/// Cuts and changes `bytes` in many places. Nothing may panic or hang.
fn damage(name: &str, bytes: &[u8]) {
    for cut in (0..bytes.len()).step_by(bytes.len() / 60 + 1) {
        read_all(&package(&[(name, &bytes[..cut])]));
    }
    for at in (0..bytes.len()).step_by(bytes.len() / 400 + 1) {
        let mut broken = bytes.to_vec();
        broken[at] ^= 1 << (at % 8);
        read_all(&package(&[(name, &broken)]));
    }
}

const DECK: &str = r#"<k:presentation xmlns:k="k" xmlns:sf="sf" xmlns:a="a">
<k:size a:w="800" a:h="600"/><k:theme-list><k:theme>
<sf:stylesheet a:ID="s0"><sf:styles>
<sf:placeholder-style a:ID="p0" sf:ident="title"><sf:property-map><sf:geometry><sf:geometry>
<sf:size a:w="700" a:h="90"/><sf:position a:x="50" a:y="20"/></sf:geometry></sf:geometry></sf:property-map></sf:placeholder-style>
<sf:paragraphstyle a:ID="t0" sf:ident="headline"><sf:property-map><sf:fontSize><sf:number a:number="60"/></sf:fontSize></sf:property-map></sf:paragraphstyle>
<sf:slide-style a:ID="l0" sf:ident="slide"><sf:property-map><sf:fill><sf:color a:r="1" a:g="0" a:b="0" a:a="1"/></sf:fill></sf:property-map></sf:slide-style>
</sf:styles></sf:stylesheet>
<k:master-slide a:ID="m0"><k:page><sf:layers><sf:layer><sf:drawables>
<sf:title-placeholder-ref a:IDREF="none"/>
<sf:media sf:placeholder="true"/>
<sf:shape><sf:geometry><sf:size a:w="10" a:h="10"/></sf:geometry></sf:shape>
</sf:drawables></sf:layer></sf:layers></k:page></k:master-slide></k:theme></k:theme-list>
<k:slide-list><k:slide><k:stylesheet a:ID="s1"><sf:styles>
<sf:placeholder-style a:ID="p1" sf:ident="title" sf:parent-ident="title"><sf:property-map/></sf:placeholder-style>
<sf:slide-style a:ID="l1" sf:ident="slide" sf:parent-ident="slide"/>
</sf:styles><sf:anon-styles><sf:paragraphstyle a:ID="t1" sf:parent-ident="headline"><sf:property-map><sf:fontSize/></sf:property-map></sf:paragraphstyle></sf:anon-styles>
<sf:parent-ref a:IDREF="s0"/></k:stylesheet><k:style-ref a:IDREF="l1"/>
<k:title-placeholder a:ID="h1"><sf:geometry><sf:size a:w="100" a:h="100"/></sf:geometry><sf:style><sf:placeholder-style-ref a:IDREF="p1"/></sf:style>
<k:text><sf:text-storage><sf:stylesheet-ref a:IDREF="s1"/><sf:text-body><sf:p sf:style="t1">Hello <sf:span>there</sf:span><sf:br/></sf:p></sf:text-body></sf:text-storage></k:text></k:title-placeholder>
<k:page><sf:layers><sf:layer><sf:drawables><sf:title-placeholder-ref a:IDREF="h1"/></sf:drawables></sf:layer></sf:layers></k:page>
<k:master-ref a:IDREF="m0"/></k:slide></k:slide-list></k:presentation>"#;

fn text_of(item: &Drawable) -> Option<&crate::model::TextBox> {
    match &item.content {
        Content::Shape(shape) => shape.text.as_ref(),
        _ => None,
    }
}

#[test]
fn a_slide_takes_its_looks_from_its_master() {
    let package = package(&[("index.apxl", DECK.as_bytes())]);
    let Ok(Document::Keynote(deck)) = Document::open(&package) else {
        panic!("not a deck");
    };
    assert_eq!((deck.size(), deck.count()), ((800.0, 600.0), 1));
    assert_eq!(deck.title(0).as_deref(), Some("Hello there"));
    let slide = deck.slide(0).unwrap();
    assert!(matches!(slide.fill, Fill::Solid(color) if color.red == 1.0));
    // The master's own shape, without what slides fill in, then the title.
    assert_eq!(slide.items.len(), 2);
    let title = &slide.items[1];
    assert_eq!((title.frame.x, title.frame.width), (50.0, 700.0));
    let story = &text_of(title).unwrap().story;
    assert_eq!(story.paragraphs[0].runs[0].1.size, 60.0);
}

const BOOK: &str = r#"<ls:document xmlns:ls="ls" xmlns:sf="sf" xmlns:a="a">
<ls:workspace-array><ls:workspace ls:workspace-name="One"><ls:page-info><sf:layers><sf:layer><sf:drawables>
<sf:tabular-info><sf:tabular-model sf:name="T" sf:num-header-rows="1"><sf:grid>
<sf:columns><sf:grid-column sf:width="50"/><sf:grid-column sf:width="60"/></sf:columns>
<sf:rows><sf:grid-row sf:height="20"/><sf:grid-row sf:height="20"/><sf:grid-row sf:height="20"/></sf:rows>
<sf:datasource><sf:t sf:ct="0"><sf:ct a:s="Name"/></sf:t><sf:s/>
<sf:f sf:ct="255"><sf:fo sf:fs="=1+1"/><sf:r><sf:rn sf:v="2"><sf:cf sf:implicit-format-type="257"><sf:number-format sf:format-type="1" sf:format-decimal-places="2" sf:format-currency-code="EUR"/></sf:cf></sf:rn></sf:r></sf:f>
<sf:cb sf:ct="257" sf:v="1"/><sf:n sf:ct="9999999" sf:v="3"/></sf:datasource>
</sf:grid></sf:tabular-model></sf:tabular-info>
</sf:drawables></sf:layer></sf:layers></ls:page-info>
<ls:tabular-prototypes><sf:tabular-info><sf:tabular-model sf:name="Pattern"/></sf:tabular-info></ls:tabular-prototypes>
</ls:workspace></ls:workspace-array></ls:document>"#;

fn shown(table: &Table) -> Vec<(u32, u32, String)> {
    let cells = table.cells.iter().map(|cell| {
        let mut text = String::new();
        table.write(cell, &mut text);
        (cell.row, cell.column, text)
    });
    cells.collect()
}

#[test]
fn cells_say_how_far_they_are_from_the_last() {
    let package = package(&[("index.xml", BOOK.as_bytes())]);
    let Ok(Document::Numbers(book)) = Document::open(&package) else {
        panic!("not a spreadsheet");
    };
    assert_eq!(book.names(), [("One".to_owned(), "T".to_owned())]);
    let table = book.table(0).unwrap();
    let expected = [(0, 0, "Name"), (1, 0, "€2.00"), (2, 1, "☑")];
    assert_eq!(
        shown(&table),
        expected.map(|(r, c, t)| (r, c, t.to_owned()))
    );
    assert!(matches!(table.cells[1].value, CellValue::Number(_)));
}

const TEXT: &str = r#"<sl:document xmlns:sl="sl" xmlns:sf="sf" xmlns:a="a">
<sl:slprint-info sl:page-width="300" sl:page-height="400"><sf:page-margins sf:left="30"/></sl:slprint-info>
<sl:stylesheet a:ID="s"><sf:styles><sf:sectionstyle a:ID="c" sf:ident="sec"><sf:property-map><sf:oddPageMaster><sf:pagemaster/></sf:oddPageMaster></sf:property-map></sf:sectionstyle></sf:styles></sl:stylesheet>
<sf:headers><sf:header sf:name="SFWPDefaultOddHeaderIdentifier"><sf:text-storage><sf:text-body><sf:p>Top<sf:tab/><sf:page-number sf:format="upper-roman"/></sf:p></sf:text-body></sf:text-storage></sf:header></sf:headers>
<sf:text-storage sf:kind="body"><sf:stylesheet-ref a:IDREF="s"/>
<sf:footnotes><sf:text-storage><sf:text-body><sf:p><sf:footnote-mark sf:mark="1"/> First<sf:footnotebr/></sf:p><sf:p><sf:footnote-mark sf:mark="2"/> Second</sf:p><sf:p/></sf:text-body></sf:text-storage></sf:footnotes>
<sf:text-body><sf:section sf:style="sec"><sf:layout><sf:p>One<sf:footnote sf:autonumber="1"/><sf:br/></sf:p><sf:p>Two<sf:footnote sf:autonumber="2"/></sf:p></sf:layout></sf:section></sf:text-body></sf:text-storage></sl:document>"#;

#[test]
fn notes_and_headers_find_their_place() {
    let package = package(&[("doc/index.xml", TEXT.as_bytes())]);
    let Ok(Document::Pages(pages)) = Document::open(&package) else {
        panic!("not a text");
    };
    assert_eq!((pages.width, pages.margins[0]), (300.0, 30.0));
    let body = pages.body.unwrap();
    assert_eq!(body.footnotes.len(), 2);
    assert_eq!(body.footnotes[1].plain(), "Second");
    assert!(
        matches!(&body.paragraphs[1].inlines[0], Inline::Footnote { mark, note: 1 } if mark == "2")
    );
    assert_eq!(pages.sections[0].pages[2].header[0].plain(), "Top");
}

/// An `.iwa` file of objects: number, type and message.
fn iwa(objects: &[(u64, u64, Make)]) -> Vec<u8> {
    let mut plain = Vec::new();
    for (id, kind, message) in objects {
        let about = Make::default().int(1, *kind).int(3, message.0.len() as u64);
        let info = Make::default().int(1, *id).msg(2, about);
        let mut start = Make::default();
        start.raw(info.0.len() as u64);
        plain.extend(start.0);
        plain.extend(info.0);
        plain.extend(&message.0);
    }
    snappy::pack(&plain)
}

/// A slide that is its own child in the tree and has one title.
fn new_deck() -> Vec<u8> {
    let make = Make::default;
    let size = make().float(1, 400.0).float(2, 300.0);
    let frame = make()
        .msg(1, make().float(1, 5.0).float(2, 6.0))
        .msg(2, make().float(1, 100.0).float(2, 50.0))
        .int(3, 3);
    let shape = make().msg(1, make().msg(1, make().msg(1, frame)));
    iwa(&[
        (1, 1, make().id(2, 2)),
        (2, 2, make().msg(3, make().id(1, 3)).msg(4, size)),
        (3, 4, make().id(2, 4).id(1, 3)),
        (4, 5, make().id(5, 5).id(7, 5)),
        (5, 7, make().msg(1, shape.id(4, 6))),
        (6, 2001, make().bytes(3, "Title\nmore")),
    ])
}

#[test]
fn a_deck_of_today_is_read() {
    let package = package(&[("Index/Document.iwa", &new_deck())]);
    let Ok(Document::Keynote(deck)) = Document::open(&package) else {
        panic!("not a deck");
    };
    assert_eq!((deck.size(), deck.count()), ((400.0, 300.0), 1));
    assert_eq!(deck.title(0).as_deref(), Some("Title more"));
    let slide = deck.slide(0).unwrap();
    assert_eq!(slide.items[0].frame.width, 100.0);
}

#[test]
fn damaged_files_end_quietly() {
    damage("index.apxl", DECK.as_bytes());
    damage("index.xml", BOOK.as_bytes());
    damage("index.xml", TEXT.as_bytes());
    damage("Index/Document.iwa", &new_deck());
}

#[test]
fn locked_files_say_so() {
    let package = package(&[("Index/Document.iwa", b"x"), (".iwpv2", b"x")]);
    assert_eq!(Document::open(&package).err(), Some(Error::Encrypted));
}
