//! Word documents as PDF pages, laid out as Word does and made one at a time.
//!
//! Opening a file reads its parts; the pages come from a layout pass that
//! goes forward from the start and keeps a small restart note for each page
//! (where in the text it begins and the counters that carry on). The first
//! page is therefore ready without reading the rest, any page can be made
//! again from its note without keeping it, and a background step
//! ([`Document::layout_step`]) fills in the notes ahead of the reader so the
//! page count settles. Rules and sources: see flow.rs.

mod body;
mod chain;
mod columns;
mod drawing;
mod floats;
mod flow;
mod frag;
pub(crate) mod marks;
pub(crate) mod math;
mod model;
mod numbering;
mod page;
mod props;
pub(crate) mod render;
mod shared;
mod styles;
mod table;
mod text;
mod vml;
mod vml_path;
pub(crate) mod word_art;
pub(crate) mod xml;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use apochromatic_fonts::FontBook;

use self::flow::{Engine, PageOut, Restart, Total};
use self::shared::Shared;
use crate::image::Pictures;
use crate::package::{self, Package};
use crate::pdf::Pdf;
use crate::types::Rect;
use crate::{Error, Result};

/// More pages than this are not laid out.
const MAX_PAGES: usize = 100_000;
/// How long a page that shows the number of pages waits for the layout to be
/// complete.
const COMPLETE_WITHIN: Duration = Duration::from_millis(8);

/// Where a link on a page goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Goto {
    Address(String),
    /// A page, counting from 0, and how far down it (points).
    Page(usize, f32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct DocLink {
    pub area: Rect,
    pub target: Goto,
}

/// One page as a PDF page and its links.
pub struct DocPage {
    pub pdf: Vec<u8>,
    pub links: Vec<DocLink>,
    pub size: (f32, f32),
    /// Whether the page will always look like this. One that shows how many
    /// pages there are has to be made again once the layout is complete.
    pub settled: bool,
}

/// An entry of the outline built from headings.
#[derive(Debug, Clone, PartialEq)]
pub struct Heading {
    /// From 0.
    pub level: u8,
    pub title: String,
    pub page: usize,
}

/// How many pages there are, and whether that is settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Count {
    pub pages: usize,
    pub exact: bool,
}

#[derive(Default)]
struct Layout {
    restarts: Vec<Restart>,
    done: bool,
    headings: Vec<Heading>,
    bookmarks: HashMap<String, (usize, f32)>,
}

/// An open document.
pub struct Document {
    shared: Arc<Shared>,
    pictures: Arc<Pictures>,
    layout: Mutex<Layout>,
}

pub use crate::slide::Properties;

impl Document {
    /// Whether these bytes are a Word document rather than another Office
    /// file or any ZIP.
    pub fn recognizes(bytes: &[u8]) -> bool {
        package::is_document(bytes)
    }

    pub fn open(bytes: Vec<u8>, fonts: Arc<FontBook>) -> Result<Self> {
        let package = Arc::new(Package::open(bytes)?);
        let shared = Arc::new(Shared::open(package, fonts)?);
        let layout = Layout {
            restarts: vec![Restart::first()],
            ..Layout::default()
        };
        Ok(Self {
            shared,
            pictures: Arc::default(),
            layout: Mutex::new(layout),
        })
    }

    fn locked(&self) -> std::sync::MutexGuard<'_, Layout> {
        self.layout.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The pages known so far; exact once the layout reaches the end. Until
    /// then the count the file states, or the pages found.
    pub fn page_count(&self) -> Count {
        let layout = self.locked();
        let found = layout.restarts.len();
        if layout.done {
            return Count {
                pages: found,
                exact: true,
            };
        }
        let stated = self.shared.stated_pages.map_or(0, |n| n as usize);
        Count {
            pages: found.max(stated).min(MAX_PAGES),
            exact: false,
        }
    }

    /// The pages whose layout has been found, from 0.
    pub fn pages_found(&self) -> usize {
        self.locked().restarts.len()
    }

    pub fn is_complete(&self) -> bool {
        self.locked().done
    }

    /// Lays out one more page of the frontier. `false` when there is no more.
    fn advance(&self, layout: &mut Layout) -> bool {
        if layout.done {
            return false;
        }
        let Some(start) = layout.restarts.last().cloned() else {
            layout.done = true;
            return false;
        };
        let page = layout.restarts.len() - 1;
        let mut engine = Engine::new(&self.shared, false, None);
        let out = engine.run(&start);
        for (level, title) in out.headings {
            if layout.headings.len() < MAX_PAGES * 10 {
                layout.headings.push(Heading { level, title, page });
            }
        }
        for (name, y) in out.bookmarks {
            layout.bookmarks.entry(name).or_insert((page, y));
        }
        match out.next {
            Some(next) if next != start && layout.restarts.len() < MAX_PAGES => {
                layout.restarts.push(next);
                true
            }
            _ => {
                layout.done = true;
                false
            }
        }
    }

    /// Lays out pages ahead for up to `budget`, stopping early when `cancel`
    /// is set. Says how far it got.
    pub fn layout_step(&self, cancel: &AtomicBool, budget: Duration) -> Count {
        let started = Instant::now();
        loop {
            {
                let mut layout = self.locked();
                if !self.advance(&mut layout) {
                    break;
                }
            }
            if cancel.load(Ordering::Relaxed) || started.elapsed() >= budget {
                break;
            }
        }
        self.page_count()
    }

    /// Lays out through the end. For tests and tools.
    pub fn layout_all(&self) -> Count {
        let cancel = AtomicBool::new(false);
        while !self.is_complete() {
            self.layout_step(&cancel, Duration::from_secs(3600));
        }
        self.page_count()
    }

    /// Width and height of page `index` in points, from where it starts and
    /// without making it. `None` past the pages found so far.
    pub fn page_size(&self, index: usize) -> Option<(f32, f32)> {
        let section = self.locked().restarts.get(index)?.section as usize;
        let sect = self.shared.section(section);
        Some((sect.width, sect.height))
    }

    /// Page `index` (from 0), or an error past the end.
    pub fn page(&self, index: usize) -> Result<DocPage> {
        let mut pdf = self.new_pdf();
        let mut out = self.lay_out(index)?;
        if !out.1 {
            // The rest of a short document takes less time than showing the
            // page twice would.
            self.layout_step(&AtomicBool::new(false), COMPLETE_WITHIN);
            if self.is_complete() {
                out = self.lay_out(index)?;
            }
        }
        let (out, settled) = out;
        Ok(DocPage {
            size: out.size,
            links: self.draw(&out, &mut pdf),
            pdf: pdf.finish(false),
            settled,
        })
    }

    /// One compressed PDF with these pages, in this order.
    pub fn pdf(&self, pages: &[usize]) -> Result<Vec<u8>> {
        let mut pdf = self.new_pdf();
        for &index in pages {
            let mut out = self.lay_out(index)?;
            if !out.1 {
                self.layout_all();
                out = self.lay_out(index)?;
            }
            self.draw(&out.0, &mut pdf);
        }
        Ok(pdf.finish(true))
    }

    fn new_pdf(&self) -> Pdf {
        Pdf::with_pictures(Arc::clone(&self.pictures)).with_fonts(self.shared.fonts.book())
    }

    /// A page's marks, and whether they will stay as they are.
    fn lay_out(&self, index: usize) -> Result<(PageOut, bool)> {
        let (start, total) = {
            let mut layout = self.locked();
            while layout.restarts.len() <= index && self.advance(&mut layout) {}
            let Some(start) = layout.restarts.get(index).cloned() else {
                return Err(Error::Invalid("no such page".into()));
            };
            let in_section = |other: &&Restart| other.section == start.section;
            let total = layout.done.then(|| Total {
                pages: layout.restarts.len(),
                section: layout.restarts.iter().filter(in_section).count(),
            });
            (start, total)
        };
        let out = Engine::new(&self.shared, true, total).run(&start);
        let settled = total.is_some() || !out.asks_total;
        Ok((out, settled))
    }

    fn draw(&self, page: &PageOut, pdf: &mut Pdf) -> Vec<DocLink> {
        let mut canvas = pdf.page(page.size.0, page.size.1);
        let found = render::draw(&self.shared, pdf, &mut canvas, &page.back, &page.items);
        let mut links = Vec::new();
        let mut web = Vec::new();
        let layout = self.locked();
        for link in found {
            let target = match link.target {
                model::Link::External(address) => {
                    web.push((link.area, address.clone()));
                    Goto::Address(address)
                }
                model::Link::Bookmark(name) => match layout.bookmarks.get(&name) {
                    Some((page, y)) => Goto::Page(*page, *y),
                    None => continue,
                },
            };
            links.push(DocLink {
                area: link.area,
                target,
            });
        }
        drop(layout);
        pdf.finish_page(canvas, &web);
        links
    }

    /// Headings found so far, in order.
    pub fn outline(&self) -> Vec<Heading> {
        self.locked().headings.clone()
    }

    pub fn properties(&self) -> Properties {
        crate::slide::properties(&self.shared.package)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

    /// A document of one section, 200 by 200 points with 20 point margins,
    /// whose body is `body`.
    fn open(body: &str) -> Document {
        open_with(body, &[])
    }

    /// The same with more `parts` beside the body: the kind of its relation,
    /// which is its id too, its file name in `word/`, and its text.
    fn open_with(body: &str, parts: &[(&str, &str, &str)]) -> Document {
        let bytes = packed(body, parts);
        assert!(Document::recognizes(&bytes));
        Document::open(bytes, apochromatic_fonts::FontBook::system(None)).unwrap()
    }

    fn packed(body: &str, more: &[(&str, &str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        let parts = [
            ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_string()),
            ("_rels/.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.to_string()),
            ("word/document.xml", format!(r#"<w:document {NS}><w:body>{body}<w:sectPr><w:pgSz w:w="4000" w:h="4000"/><w:pgMar w:top="400" w:right="400" w:bottom="400" w:left="400" w:header="0" w:footer="0" w:gutter="0"/></w:sectPr></w:body></w:document>"#)),
        ];
        let mut relations = String::new();
        for (kind, name, text) in more {
            relations += &format!(
                r#"<Relationship Id="{kind}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{name}"/>"#
            );
            zip.start_file(format!("word/{name}"), options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        let relations = format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{relations}</Relationships>"#
        );
        let relations = ("word/_rels/document.xml.rels", relations);
        for (name, text) in parts.into_iter().chain([relations]) {
            zip.start_file(name, options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn lines(count: usize) -> String {
        "<w:p><w:r><w:t>Line</w:t></w:r></w:p>".repeat(count)
    }

    /// The end of a section of the test page in `columns` columns.
    fn section(kind: &str, columns: usize) -> String {
        format!(
            r#"<w:p><w:pPr><w:sectPr><w:type w:val="{kind}"/><w:pgSz w:w="4000" w:h="4000"/><w:pgMar w:top="400" w:right="400" w:bottom="400" w:left="400" w:header="0" w:footer="0" w:gutter="0"/><w:cols w:num="{columns}" w:space="200"/></w:sectPr></w:pPr></w:p>"#
        )
    }

    fn paragraphs(count: usize) -> String {
        (0..count)
            .map(|n| {
                format!("<w:p><w:r><w:t>Paragraph {n} with a few words in it.</w:t></w:r></w:p>")
            })
            .collect()
    }

    #[test]
    fn a_short_document_is_one_page_and_a_page_break_makes_two() {
        let one = open(&paragraphs(2));
        assert_eq!(
            one.layout_all(),
            Count {
                pages: 1,
                exact: true
            }
        );
        let two = open(
            r#"<w:p><w:r><w:t>one</w:t></w:r><w:r><w:br w:type="page"/></w:r></w:p><w:p><w:r><w:t>two</w:t></w:r></w:p>"#,
        );
        assert_eq!(two.layout_all().pages, 2);
        let page = two.page(1).unwrap();
        assert!(page.pdf.starts_with(b"%PDF"));
        assert_eq!(page.size, (200.0, 200.0));
    }

    #[test]
    fn text_runs_onto_more_pages_and_any_page_can_be_made_again() {
        let document = open(&paragraphs(60));
        let before = document.page(2).unwrap().pdf;
        let count = document.layout_all();
        assert!(count.exact && count.pages > 3, "{count:?}");
        assert_eq!(document.page(2).unwrap().pdf, before);
        assert!(document.page(count.pages).is_err());
    }

    #[test]
    fn the_layout_step_stops_when_cancelled() {
        let document = open(&paragraphs(200));
        let cancel = AtomicBool::new(true);
        let count = document.layout_step(&cancel, Duration::from_secs(60));
        assert!(!count.exact);
        assert!(document.pages_found() <= 2);
    }

    #[test]
    fn a_page_that_shows_the_page_count_never_shows_a_wrong_one() {
        let count =
            r#"<w:p><w:fldSimple w:instr="NUMPAGES"><w:r><w:t>2</w:t></w:r></w:fldSimple></w:p>"#;
        let long = open(&format!("{count}{}", paragraphs(20_000)));
        assert!(!long.page(0).unwrap().settled);
        long.layout_all();
        assert!(long.page(0).unwrap().settled);
        assert!(long.page(1).unwrap().settled);
        let short = open(count);
        assert!(short.page(0).unwrap().settled);
    }

    #[test]
    fn endnotes_follow_the_text_and_run_onto_more_pages() {
        let note = format!(r#"<w:endnote w:id="1">{}</w:endnote>"#, lines(30));
        let notes = format!("<w:endnotes {NS}>{note}</w:endnotes>");
        let body =
            r#"<w:p><w:r><w:t>Text</w:t></w:r><w:r><w:endnoteReference w:id="1"/></w:r></w:p>"#;
        let document = open_with(body, &[("endnotes", "endnotes.xml", &notes)]);
        let last = document.layout_all().pages - 1;
        assert!(last >= 2, "{last}");
        let alone = document.page(last).unwrap().pdf;
        assert_eq!(document.page(last).unwrap().pdf, alone);
        assert_eq!(open(body).layout_all().pages, 1);
    }

    #[test]
    fn columns_before_a_continuous_break_come_out_even() {
        // Eleven lines and the mark of the section fill one column; what
        // follows only fits on the page where two columns share them.
        let shared = format!("{}{}", lines(11), section("continuous", 2));
        let after = format!("{}{}", lines(4), section("continuous", 1));
        let last = format!("{}{}", lines(4), section("nextPage", 1));
        let follows = open(&format!("{shared}{after}")).layout_all().pages;
        let on_its_own = open(&format!("{shared}{last}")).layout_all().pages;
        assert_eq!((follows, on_its_own), (1, 2));
    }

    /// The items on a page, and how many of them are rules across it.
    fn rules(document: &Document) -> usize {
        let page = document.lay_out(0).unwrap().0;
        let across = page.items.iter().filter(|item| match &item.mark {
            marks::Mark::Rect { rect, .. } => rect.width > 100.0 && rect.height < 2.0,
            marks::Mark::Line { from, to, .. } => to.0 - from.0 > 100.0,
            _ => false,
        });
        across.count()
    }

    #[test]
    fn paragraphs_with_the_same_borders_stand_in_one_box() {
        let boxed = |ind: u32| {
            format!(
                r#"<w:p><w:pPr><w:pBdr><w:top w:val="single" w:sz="8" w:space="1"/><w:bottom w:val="single" w:sz="8" w:space="1"/></w:pBdr><w:ind w:left="{ind}"/></w:pPr><w:r><w:t>a</w:t></w:r></w:p>"#
            )
        };
        assert_eq!(rules(&open(&boxed(0).repeat(3))), 2);
        assert_eq!(rules(&open(&(boxed(0) + &boxed(100)))), 4);
        let cell = format!(
            "<w:tbl><w:tblPr><w:tblLayout w:type=\"fixed\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid><w:tr><w:tc>{}</w:tc></w:tr></w:tbl><w:p/>",
            boxed(0).repeat(3)
        );
        assert_eq!(rules(&open(&cell)), 2);
        // The end of the page closes a box too.
        assert_eq!(rules(&open(&boxed(0).repeat(40))), 2);
    }

    #[test]
    fn a_row_that_is_only_too_high_moves_on_whole() {
        let row = |height: i64, header: &str| {
            format!(
                r#"<w:tr><w:trPr>{header}<w:trHeight w:val="{height}"/></w:trPr><w:tc><w:p><w:r><w:t>row</w:t></w:r></w:p></w:tc></w:tr>"#
            )
        };
        let pages = |rows: String| open(&format!("<w:tbl>{rows}</w:tbl>")).layout_all().pages;
        // Split rows would need one page less.
        assert_eq!(pages(row(1800, "").repeat(3)), 3);
        // Cells merged down join rows, which part where no page holds them.
        let merged = |at: usize| {
            let kind = ["", r#" w:val="restart""#][usize::from(at == 0)];
            format!(
                r#"<w:tr><w:trPr><w:trHeight w:val="1200"/></w:trPr><w:tc><w:tcPr><w:vMerge{kind}/></w:tcPr><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr>"#
            )
        };
        assert_eq!(pages((0..5).map(merged).collect()), 3);
        // One that no page has room for does not leave the header row alone.
        let header = row(300, "<w:tblHeader/>");
        assert_eq!(pages(header + &row(3200, "")), 1);
        // Headers that fill a page are shown once, and so are only headers.
        let tall = row(1500, "<w:tblHeader/>").repeat(3);
        assert_eq!(pages(tall.clone() + &row(300, "").repeat(4)), 2);
        assert_eq!(pages(tall), 2);
    }

    /// The end of a section in a paragraph of its own.
    const SECTION_END: &str = r#"<w:p><w:pPr><w:sectPr><w:pgSz w:w="4000" w:h="4000"/><w:pgMar w:top="1000" w:bottom="1000"/></w:sectPr></w:pPr></w:p>"#;

    #[test]
    fn the_end_of_a_section_makes_no_page_of_its_own() {
        let broken = r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#;
        let document = open(&format!("{broken}{SECTION_END}{}", paragraphs(1)));
        assert_eq!(document.layout_all().pages, 2);
        let full = r#"<w:tbl><w:tr><w:trPr><w:trHeight w:val="1980"/></w:trPr><w:tc><w:p/></w:tc></w:tr></w:tbl>"#;
        let document = open(&format!("{full}{SECTION_END}{}", paragraphs(1)));
        assert_eq!(document.layout_all().pages, 2);
    }

    #[test]
    fn text_above_the_anchor_goes_around_a_drawing_at_a_fixed_place() {
        let drawing = r#"<w:p><w:r><w:drawing><wp:anchor xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" behindDoc="0"><wp:positionH relativeFrom="page"><wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx="2000000" cy="1900000"/><wp:wrapTopAndBottom/><wp:docPr id="1"/></wp:anchor></w:drawing></w:r></w:p>"#;
        let text = paragraphs(4);
        assert_eq!(open(&text).layout_all().pages, 1);
        // The text and the drawing do not fit one page together.
        assert_eq!(open(&format!("{text}{drawing}")).layout_all().pages, 2);
    }

    #[test]
    fn a_section_reads_on_after_columns_written_out() {
        let first = r#"<w:p><w:pPr><w:sectPr><w:pgSz w:w="4000" w:h="4000"/><w:cols w:num="1"><w:col w:w="100"/></w:cols><w:titlePg></w:titlePg></w:sectPr></w:pPr></w:p>"#;
        let document = open(&(first.to_string() + &paragraphs(1)));
        assert_eq!(document.layout_all().pages, 2);
    }

    #[test]
    fn a_section_on_an_odd_page_leaves_an_empty_page_before_it() {
        let first = section("nextPage", 1);
        let odd = section("oddPage", 1);
        let document = open(&format!("{}{first}{}{odd}", lines(1), lines(1)));
        // One, an empty one, and three. The section after it has no text.
        assert_eq!(document.layout_all().pages, 3);
    }

    #[test]
    fn hostile_bodies_end_with_pages_or_an_error() {
        let cell = |inner: &str| format!("<w:tbl><w:tr><w:tc>{inner}<w:p/></w:tc></w:tr></w:tbl>");
        let nested = (0..300).fold(String::new(), |inner, _| cell(&inner));
        let spans = r#"<w:tbl><w:tr><w:tc><w:tcPr><w:gridSpan w:val="2000000000"/></w:tcPr><w:p/></w:tc><w:tc><w:tcPr><w:gridSpan w:val="-5"/><w:tcW w:w="99999999999" w:type="dxa"/></w:tcPr><w:p/></w:tc></w:tr></w:tbl>"#;
        let huge = r#"<w:p><w:pPr><w:ind w:left="99999999" w:right="-99999999"/><w:spacing w:before="99999999" w:line="1" w:lineRule="exact"/></w:pPr><w:r><w:rPr><w:sz w:val="99999999"/></w:rPr><w:t>Big</w:t></w:r></w:p>"#;
        let row = r#"<w:tbl><w:tr><w:trPr><w:trHeight w:val="99999999" w:hRule="exact"/><w:cantSplit/></w:trPr><w:tc><w:p/></w:tc></w:tr></w:tbl>"#;
        let page = r#"<w:p><w:pPr><w:sectPr><w:pgSz w:w="1" w:h="0"/><w:pgMar w:top="999999" w:left="NaN" w:right="999999"/><w:cols w:num="1000000"/></w:sectPr></w:pPr><w:r><w:t>No room at all</w:t></w:r></w:p>"#;
        // Text far taller than the columns that are to come out even.
        let tall = format!(
            r#"<w:p><w:r><w:rPr><w:sz w:val="900"/></w:rPr><w:t>I</w:t></w:r></w:p>{}{}"#,
            section("continuous", 3),
            section("continuous", 1)
        );
        for body in [nested.as_str(), spans, huge, row, page, tall.as_str()] {
            let document = open(&format!("{body}{}", lines(3)));
            let count = document.layout_all();
            assert!(count.pages > 0 && count.pages < 5000, "{count:?}");
            let _ = document.page(0);
        }
    }

    #[test]
    fn a_file_cut_short_or_without_its_parts_gives_an_error_or_what_is_there() {
        let missing = r#"<w:p><w:r><w:footnoteReference w:id="9"/><w:endnoteReference w:id="9"/><w:drawing><a:blip xmlns:a="a" r:embed="nothing"/></w:drawing></w:r></w:p>"#;
        let bytes = packed(&format!("{missing}{}", paragraphs(20)), &[]);
        for end in (0..bytes.len()).step_by(bytes.len() / 40 + 1) {
            let cut = bytes[..end].to_vec();
            if let Ok(document) = Document::open(cut, apochromatic_fonts::FontBook::system(None)) {
                document.layout_all();
            }
        }
        let whole = Document::open(bytes, apochromatic_fonts::FontBook::system(None)).unwrap();
        assert!(whole.layout_all().pages > 1);
    }

    #[test]
    fn headings_make_an_outline_with_their_pages() {
        let heading =
            r#"<w:p><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:r><w:t>Chapter</w:t></w:r></w:p>"#;
        let document = open(&format!("{heading}{}{heading}", paragraphs(40)));
        document.layout_all();
        let outline = document.outline();
        assert_eq!(outline.len(), 2);
        assert_eq!(outline[0].page, 0);
        assert!(outline[1].page > 0);
    }

    #[test]
    fn a_file_that_is_not_a_document_is_refused() {
        assert!(!Document::recognizes(b"PK nothing"));
        assert!(
            Document::open(
                b"not a zip".to_vec(),
                apochromatic_fonts::FontBook::system(None)
            )
            .is_err()
        );
    }
}
