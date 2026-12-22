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
mod flow;
mod frag;
mod marks;
mod model;
mod numbering;
mod props;
mod render;
mod shared;
mod styles;
mod table;
mod text;
mod theme;
mod xml;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use prev_fonts::FontBook;

use self::flow::{Engine, Restart};
use self::shared::Shared;
use crate::image::Pictures;
use crate::package::{self, Package};
use crate::pdf::Pdf;
use crate::types::Rect;
use crate::{Error, Result};

/// More pages than this are not laid out.
const MAX_PAGES: usize = 100_000;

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
    /// Whether the page count that `NUMPAGES` fields show was settled when
    /// the page was made; if not, make the page again once it is.
    pub total_exact: bool,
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
    shows_total: OnceLock<bool>,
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
            shows_total: OnceLock::new(),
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
        let mut engine = Engine::new(&self.shared, false, self.total_hint_for(layout));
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

    fn total_hint_for(&self, layout: &Layout) -> (usize, bool) {
        let stated = self.shared.stated_pages.map_or(0, |n| n as usize);
        (layout.restarts.len().max(stated), layout.done)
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

    /// Whether a header, footer or the body shows the number of pages, so a
    /// page made before the count is settled would show a wrong number.
    fn shows_total(&self) -> bool {
        *self.shows_total.get_or_init(|| {
            let shared = &self.shared;
            shared.text.contains("NUMPAGES")
                || shared.package.names().any(|name| {
                    let lower = name.to_ascii_lowercase();
                    (lower.contains("header") || lower.contains("footer"))
                        && shared
                            .package
                            .text(name)
                            .is_some_and(|text| text.contains("NUMPAGES"))
                })
        })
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
        let mut pdf = Pdf::with_pictures(Arc::clone(&self.pictures));
        let (size, links, total_exact) = self.draw_page(index, &mut pdf)?;
        Ok(DocPage {
            pdf: pdf.finish(false),
            links,
            size,
            total_exact,
        })
    }

    /// One compressed PDF with these pages, in this order.
    pub fn pdf(&self, pages: &[usize]) -> Result<Vec<u8>> {
        let mut pdf = Pdf::with_pictures(Arc::clone(&self.pictures));
        for &index in pages {
            self.draw_page(index, &mut pdf)?;
        }
        Ok(pdf.finish(true))
    }

    fn draw_page(&self, index: usize, pdf: &mut Pdf) -> Result<((f32, f32), Vec<DocLink>, bool)> {
        if self.shows_total() {
            self.layout_all();
        }
        let (start, total, bookmarks) = {
            let mut layout = self.locked();
            while layout.restarts.len() <= index && self.advance(&mut layout) {}
            let Some(start) = layout.restarts.get(index).cloned() else {
                return Err(Error::Invalid("no such page".into()));
            };
            (
                start,
                self.total_hint_for(&layout),
                layout.bookmarks.clone(),
            )
        };
        let mut engine = Engine::new(&self.shared, true, total);
        let out = engine.run(&start);
        let (width, height) = out.size;
        let mut canvas = pdf.page(width, height);
        let found = render::draw(&self.shared, pdf, &mut canvas, &out.back, &out.items);
        let mut links = Vec::new();
        let mut web = Vec::new();
        for link in found {
            match link.target {
                model::Link::External(address) => {
                    web.push((link.area, address.clone()));
                    links.push(DocLink {
                        area: link.area,
                        target: Goto::Address(address),
                    });
                }
                model::Link::Bookmark(name) => {
                    if let Some((page, y)) = bookmarks.get(&name) {
                        links.push(DocLink {
                            area: link.area,
                            target: Goto::Page(*page, *y),
                        });
                    }
                }
            }
        }
        pdf.finish_page(canvas, &web);
        Ok(((width, height), links, total.1))
    }

    /// Headings found so far, in order.
    pub fn outline(&self) -> Vec<Heading> {
        self.locked().headings.clone()
    }

    pub fn properties(&self) -> Properties {
        let mut found = Properties::default();
        let read = |part: &str, fields: &mut dyn FnMut(&str, &str)| {
            let Some(text) = self.shared.package.text(part) else {
                return;
            };
            let mut reader = xml::Reader::new(&text);
            let mut name = String::new();
            loop {
                match reader.next() {
                    xml::Event::Start(tag) => name = tag.local().to_string(),
                    xml::Event::Text(value) => {
                        let value = xml::unescape(value);
                        let value = value.trim();
                        if !value.is_empty() {
                            fields(&name, value);
                        }
                    }
                    xml::Event::Eof => return,
                    _ => {}
                }
            }
        };
        read("docProps/core.xml", &mut |name, value| match name {
            "title" => found.title = value.to_string(),
            "creator" => found.author = value.to_string(),
            "subject" => found.subject = value.to_string(),
            "keywords" => found.keywords = value.to_string(),
            "created" => found.created = value.to_string(),
            "modified" => found.modified = value.to_string(),
            _ => {}
        });
        read("docProps/app.xml", &mut |name, value| {
            if name == "Application" {
                found.application = value.to_string();
            }
        });
        found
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
