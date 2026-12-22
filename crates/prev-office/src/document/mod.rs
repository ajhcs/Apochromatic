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
mod columns;
mod drawing;
mod floats;
mod flow;
mod frag;
mod marks;
mod math;
mod model;
mod numbering;
mod page;
mod props;
mod render;
mod shared;
mod styles;
mod table;
mod text;
mod vml;
pub(crate) mod xml;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use prev_fonts::FontBook;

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
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        let parts = [
            ("[Content_Types].xml", r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_string()),
            ("_rels/.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#.to_string()),
            ("word/document.xml", format!(r#"<w:document {NS}><w:body>{body}<w:sectPr><w:pgSz w:w="4000" w:h="4000"/><w:pgMar w:top="400" w:right="400" w:bottom="400" w:left="400" w:header="0" w:footer="0" w:gutter="0"/></w:sectPr></w:body></w:document>"#)),
        ];
        for (name, text) in parts {
            zip.start_file(name, options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        let bytes = zip.finish().unwrap().into_inner();
        assert!(Document::recognizes(&bytes));
        Document::open(bytes, prev_fonts::FontBook::system(None)).unwrap()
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
        assert!(Document::open(b"not a zip".to_vec(), prev_fonts::FontBook::system(None)).is_err());
    }
}
