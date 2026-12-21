//! Presentations as documents: each slide is a one page PDF made when it is
//! first asked for, which MuPDF then draws, searches and exports like any
//! other page. Decks are view only.

use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;

use mupdf::pdf::PdfDocument;
use prev_office::{Presentation, Properties, Target};

use crate::annotation::{Annotation, Field, Removed, StampContent};
use crate::engine::{
    CropBox, Document, Error, ExportOptions, Lifted, Link, LinkTarget, Metadata, OutlineItem,
    PageDisplay, RemovedPage, Result,
};
use crate::geometry::{Rect, Size};
use crate::mupdf_engine::{engine_error, page_display};
use crate::mupdf_pages;

/// Slides kept made, so a slide's display and its links cost one layout.
const KEPT_SLIDES: usize = 4;
const KEPT_LINKS: usize = 256;
const VIEW_ONLY: &str = "presentations can only be viewed";
const FALLBACK_SIZE: Size = Size {
    width: 960.0,
    height: 540.0,
};

/// What `OfficeDocument` needs of a deck, so it can be tested without one.
pub(crate) trait Deck {
    fn slide_count(&self) -> usize;
    fn size(&self) -> (f32, f32);
    fn slide_title(&self, index: usize) -> Option<String>;
    fn properties(&self) -> Properties;
    fn slide(&self, index: usize) -> prev_office::Result<MadeSlide>;
    fn pdf(&self, slides: &[usize]) -> prev_office::Result<Vec<u8>>;
}

/// A slide as a one page PDF, and its links.
pub(crate) struct MadeSlide {
    pub pdf: Vec<u8>,
    pub links: Vec<prev_office::Link>,
}

impl Deck for Presentation {
    fn slide_count(&self) -> usize {
        Presentation::slide_count(self)
    }

    fn size(&self) -> (f32, f32) {
        Presentation::size(self)
    }

    fn slide_title(&self, index: usize) -> Option<String> {
        Presentation::slide_title(self, index)
    }

    fn properties(&self) -> Properties {
        Presentation::properties(self)
    }

    fn slide(&self, index: usize) -> prev_office::Result<MadeSlide> {
        let slide = Presentation::slide(self, index)?;
        Ok(MadeSlide {
            pdf: slide.pdf,
            links: slide.links,
        })
    }

    fn pdf(&self, slides: &[usize]) -> prev_office::Result<Vec<u8>> {
        Presentation::pdf(self, slides)
    }
}

/// Opens `path` as a presentation, or returns `None` when it is not one,
/// leaving it to the PDF reader.
pub(crate) fn open_presentation(path: &Path) -> Result<Option<Box<dyn Document>>> {
    use std::io::Read;
    let open_error = |error: std::io::Error| Error::Open(error.to_string());
    let mut magic = [0_u8; 4];
    let mut file = std::fs::File::open(path).map_err(open_error)?;
    if file.read_exact(&mut magic).is_err() || &magic != b"PK\x03\x04" {
        return Ok(None);
    }
    let bytes = std::fs::read(path).map_err(open_error)?;
    if !guard(|| Presentation::recognizes(&bytes)).unwrap_or(false) {
        return Ok(None);
    }
    let opened = guard(|| Presentation::open(bytes, crate::fonts::book()))
        .ok_or_else(|| Error::Open("the presentation could not be read".into()))?;
    let deck = opened.map_err(|error| Error::Open(error.to_string()))?;
    Ok(Some(Box::new(OfficeDocument::new(deck)?)))
}

/// Runs `work`, turning a panic in it into `None`, so one bad slide cannot
/// end the document thread.
fn guard<T>(work: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(work)).ok()
}

struct Prepared {
    display: Arc<dyn PageDisplay>,
    links: Vec<Link>,
}

pub(crate) struct OfficeDocument<D: Deck> {
    deck: D,
    size: Size,
    count: usize,
    /// Least recently used first.
    kept: RefCell<Vec<(usize, Arc<Prepared>)>>,
    /// Links of slides made, which are small: thumbnails make many slides,
    /// and the one shown later still finds its links without a new layout.
    links: RefCell<HashMap<usize, Vec<Link>>>,
}

impl<D: Deck> OfficeDocument<D> {
    pub(crate) fn new(deck: D) -> Result<Self> {
        let count = guard(|| deck.slide_count()).unwrap_or(0);
        if count == 0 {
            return Err(Error::Open("the presentation has no slides".into()));
        }
        let (width, height) = guard(|| deck.size()).unwrap_or_default();
        let size = if width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0 {
            Size::new(width, height)
        } else {
            FALLBACK_SIZE
        };
        Ok(Self {
            deck,
            size,
            count,
            kept: RefCell::new(Vec::new()),
            links: RefCell::new(HashMap::new()),
        })
    }

    fn check(&self, page: usize) -> Result<()> {
        if page < self.count {
            Ok(())
        } else {
            Err(Error::PageOutOfRange(page))
        }
    }

    /// The slide, made if it is not kept. A slide that fails to make shows
    /// as a blank page of the right size, so the rest of the deck stays
    /// readable.
    fn prepared(&self, page: usize) -> Result<Arc<Prepared>> {
        self.check(page)?;
        let mut kept = self.kept.borrow_mut();
        if let Some(position) = kept.iter().position(|(index, _)| *index == page) {
            let entry = kept.remove(position);
            let prepared = Arc::clone(&entry.1);
            kept.push(entry);
            return Ok(prepared);
        }
        drop(kept);
        let prepared = Arc::new(self.make(page)?);
        {
            let mut links = self.links.borrow_mut();
            if links.len() >= KEPT_LINKS {
                links.clear();
            }
            links.insert(page, prepared.links.clone());
        }
        let mut kept = self.kept.borrow_mut();
        kept.push((page, Arc::clone(&prepared)));
        if kept.len() > KEPT_SLIDES {
            kept.remove(0);
        }
        Ok(prepared)
    }

    fn make(&self, page: usize) -> Result<Prepared> {
        let made = guard(|| self.deck.slide(page));
        if let Some(Ok(slide)) = &made
            && let Ok(document) = PdfDocument::from_bytes(&slide.pdf)
            && let Ok(display) = page_display(&document, false)
        {
            let links = self.links_of(&slide.links);
            return Ok(Prepared { display, links });
        }
        let message = match made {
            Some(Err(error)) => error.to_string(),
            Some(Ok(_)) => "the slide drew an invalid page".into(),
            None => "drawing the slide failed".into(),
        };
        eprintln!("Apochromatic: slide {}: {message}", page + 1);
        let blank = blank_pdf(self.size);
        let document = PdfDocument::from_bytes(&blank).map_err(engine_error)?;
        Ok(Prepared {
            display: page_display(&document, false)?,
            links: Vec::new(),
        })
    }

    fn links_of(&self, links: &[prev_office::Link]) -> Vec<Link> {
        links
            .iter()
            .filter_map(|link| {
                let area = link.area;
                let finite = [area.x, area.y, area.width, area.height]
                    .iter()
                    .all(|value| value.is_finite());
                if !finite {
                    return None;
                }
                let target = match &link.target {
                    Target::Slide(index) if *index < self.count => LinkTarget::Page {
                        index: *index,
                        point: None,
                    },
                    Target::Slide(_) => return None,
                    Target::Address(address) => LinkTarget::Uri(address.clone()),
                };
                Some(Link {
                    bounds: Rect::new(area.x, area.y, area.x + area.width, area.y + area.height),
                    target,
                })
            })
            .collect()
    }

    /// One PDF with these slides, in this order.
    fn pdf(&self, pages: &[usize]) -> Result<Vec<u8>> {
        if pages.is_empty() {
            return Err(Error::NoPages);
        }
        for page in pages {
            self.check(*page)?;
        }
        match guard(|| self.deck.pdf(pages)) {
            Some(Ok(bytes)) => Ok(bytes),
            Some(Err(error)) => Err(Error::Engine(error.to_string())),
            None => Err(Error::Engine("drawing the slides failed".into())),
        }
    }
}

fn view_only<T>() -> Result<T> {
    Err(Error::Engine(VIEW_ONLY.into()))
}

impl<D: Deck> Document for OfficeDocument<D> {
    fn needs_password(&self) -> bool {
        false
    }

    fn read_only(&self) -> bool {
        true
    }

    fn prefetches(&self) -> bool {
        true
    }

    fn prepare(&mut self, page: usize) {
        let _ = self.prepared(page);
    }

    fn authenticate(&mut self, _password: &str) -> bool {
        false
    }

    fn page_count(&self) -> Result<usize> {
        Ok(self.count)
    }

    fn page_size(&self, index: usize) -> Result<Size> {
        self.check(index)?;
        Ok(self.size)
    }

    fn page_sizes(&self) -> Result<Vec<Size>> {
        Ok(vec![self.size; self.count])
    }

    fn page_label(&self, _index: usize) -> Option<String> {
        None
    }

    fn title(&self) -> Option<String> {
        let title = guard(|| self.deck.properties())?.title;
        let title = title.trim();
        (!title.is_empty()).then(|| title.to_owned())
    }

    fn metadata(&self) -> Metadata {
        let properties = guard(|| self.deck.properties()).unwrap_or_default();
        Metadata {
            title: properties.title.trim().to_owned(),
            author: properties.author.trim().to_owned(),
            subject: properties.subject.trim().to_owned(),
            keywords: properties.keywords.trim().to_owned(),
            creator: properties.application.trim().to_owned(),
            producer: String::new(),
            created: pdf_date(&properties.created),
            modified: pdf_date(&properties.modified),
            format: "PowerPoint".into(),
            encryption: "None".into(),
        }
    }

    /// The titled slides; empty when none has a title.
    fn outline(&self) -> Result<Vec<OutlineItem>> {
        Ok((0..self.count)
            .filter_map(|index| {
                let title = guard(|| self.deck.slide_title(index)).flatten()?;
                let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
                (!title.is_empty()).then(|| OutlineItem {
                    title,
                    target: Some(LinkTarget::Page { index, point: None }),
                    children: Vec::new(),
                })
            })
            .collect())
    }

    fn links(&self, index: usize) -> Result<Vec<Link>> {
        self.check(index)?;
        if let Some(links) = self.links.borrow().get(&index) {
            return Ok(links.clone());
        }
        Ok(self.prepared(index)?.links.clone())
    }

    fn display(&self, index: usize) -> Result<Arc<dyn PageDisplay>> {
        Ok(Arc::clone(&self.prepared(index)?.display))
    }

    fn annotations(&self, page: usize) -> Result<Vec<Annotation>> {
        self.check(page)?;
        Ok(Vec::new())
    }

    fn add_annotation(
        &mut self,
        _page: usize,
        _annotation: &Annotation,
        _content: Option<&StampContent>,
    ) -> Result<()> {
        view_only()
    }

    fn update_annotation(
        &mut self,
        _page: usize,
        _annotation: &Annotation,
        _content: Option<&StampContent>,
    ) -> Result<()> {
        view_only()
    }

    fn remove_annotation(&mut self, _page: usize, _id: &str) -> Result<Removed> {
        view_only()
    }

    fn restore_annotation(&mut self, _page: usize, _removed: &Removed) -> Result<()> {
        view_only()
    }

    fn fields(&self, page: usize) -> Result<Vec<Field>> {
        self.check(page)?;
        Ok(Vec::new())
    }

    fn set_field(&mut self, _page: usize, _id: i32, _value: &str) -> Result<()> {
        view_only()
    }

    fn has_changes(&self) -> bool {
        false
    }

    fn save(&mut self) -> Result<Vec<u8>> {
        view_only()
    }

    fn rotate_page(&mut self, _page: usize, _quarter_turns: i32) -> Result<()> {
        view_only()
    }

    fn remove_page(&mut self, _page: usize) -> Result<RemovedPage> {
        view_only()
    }

    fn restore_page(&mut self, _at: usize, _removed: &RemovedPage) -> Result<()> {
        view_only()
    }

    fn move_page(&mut self, _from: usize, _to: usize) -> Result<()> {
        view_only()
    }

    fn insert_blank_page(&mut self, _at: usize, _size: Size) -> Result<()> {
        view_only()
    }

    fn insert_document(&mut self, _at: usize, _bytes: &[u8]) -> Result<usize> {
        view_only()
    }

    fn extract_pages(&self, pages: &[usize]) -> Result<Vec<u8>> {
        self.pdf(pages)
    }

    fn crop_page(&mut self, _page: usize, _rect: Rect) -> Result<CropBox> {
        view_only()
    }

    fn set_crop_box(&mut self, _page: usize, _crop: &CropBox) -> Result<CropBox> {
        view_only()
    }

    fn apply_redactions(&mut self) -> Result<usize> {
        view_only()
    }

    fn lift_annotation(&self, _page: usize, _id: &str) -> Result<Lifted> {
        view_only()
    }

    fn draft_annotation(
        &mut self,
        _page: usize,
        _annotation: &Annotation,
        _fresh: bool,
    ) -> Result<Arc<dyn PageDisplay>> {
        view_only()
    }

    fn annotation_layer(&self, page: usize) -> Result<Arc<dyn PageDisplay>> {
        self.check(page)?;
        view_only()
    }

    fn export(&mut self, options: &ExportOptions) -> Result<Vec<u8>> {
        let pages: Vec<usize> = match &options.pages {
            Some(pages) => pages.clone(),
            None => (0..self.count).collect(),
        };
        let bytes = self.pdf(&pages)?;
        let password = options
            .password
            .as_deref()
            .is_some_and(|password| !password.is_empty());
        // Slides have no annotations or fields, so flattening changes
        // nothing; only a password or smaller images need a rewrite.
        if !password && options.reduce.is_none() {
            return Ok(bytes);
        }
        let document = PdfDocument::from_bytes(&bytes).map_err(engine_error)?;
        let rest = ExportOptions {
            pages: None,
            ..options.clone()
        };
        mupdf_pages::export(&document, &rest)
    }
}

/// `2026-12-21T14:00:00Z` as a PDF date, `D:20261221140000Z`; empty when
/// the text is not a date.
fn pdf_date(iso: &str) -> String {
    convert_date(iso.trim()).unwrap_or_default()
}

fn convert_date(iso: &str) -> Option<String> {
    let (date, time) = iso.split_once(['T', ' ']).unwrap_or((iso, ""));
    let mut parts = date.splitn(3, '-');
    let year: u32 = parts.next()?.parse().ok().filter(|year| *year < 10_000)?;
    let month: u32 = parts
        .next()?
        .parse()
        .ok()
        .filter(|month| (1..=12).contains(month))?;
    let day: u32 = parts
        .next()?
        .parse()
        .ok()
        .filter(|day| (1..=31).contains(day))?;
    let (clock, zone) = match time.find(['Z', 'z', '+', '-']) {
        Some(at) => time.split_at(at),
        None => (time, ""),
    };
    let mut fields = clock.split(':');
    let mut next = |limit: u32| -> Option<u32> {
        match fields.next() {
            None | Some("") => Some(0),
            // Seconds may carry a fraction.
            Some(field) => field
                .split('.')
                .next()?
                .parse()
                .ok()
                .filter(|value| *value <= limit),
        }
    };
    let (hour, minute, second) = (next(23)?, next(59)?, next(60)?);
    let mut stamp = format!("D:{year:04}{month:02}{day:02}{hour:02}{minute:02}{second:02}");
    match zone.as_bytes().first() {
        Some(sign @ (b'+' | b'-')) => {
            let digits: String = zone[1..].chars().filter(char::is_ascii_digit).collect();
            let (zone_hour, zone_minute) = (digits.get(..2)?, digits.get(2..4).unwrap_or("00"));
            stamp.push(*sign as char);
            stamp.push_str(&format!("{zone_hour}'{zone_minute}'"));
        }
        _ => stamp.push('Z'),
    }
    Some(stamp)
}

/// A PDF of one empty page, for a slide that could not be drawn.
fn blank_pdf(size: Size) -> Vec<u8> {
    assemble(&[
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] >>",
            size.width, size.height
        ),
    ])
}

/// A PDF of these objects, numbered from 1, the first being the catalog.
fn assemble(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// A deck of text slides that counts how often each is laid out and
    /// fails on request.
    struct Fake {
        made: Cell<usize>,
        fail: Option<usize>,
        panic_on: Option<usize>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                made: Cell::new(0),
                fail: None,
                panic_on: None,
            }
        }
    }

    fn text_pdf(text: &str) -> Vec<u8> {
        let stream = format!("BT /F1 24 Tf 20 100 Td ({text}) Tj ET");
        assemble(&[
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>"
                .to_owned(),
            format!(
                "<< /Length {} >>\nstream\n{stream}\nendstream",
                stream.len()
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ])
    }

    impl Deck for Fake {
        fn slide_count(&self) -> usize {
            6
        }

        fn size(&self) -> (f32, f32) {
            (400.0, 300.0)
        }

        fn slide_title(&self, index: usize) -> Option<String> {
            index
                .is_multiple_of(2)
                .then(|| format!("Slide  {}", index + 1))
        }

        fn properties(&self) -> Properties {
            Properties {
                title: "Quarterly".into(),
                created: "2026-12-21T14:05:09Z".into(),
                ..Properties::default()
            }
        }

        fn slide(&self, index: usize) -> prev_office::Result<MadeSlide> {
            self.made.set(self.made.get() + 1);
            if self.panic_on == Some(index) {
                panic!("a bug in one slide");
            }
            if self.fail == Some(index) {
                return Err(prev_office::Error::Invalid("broken slide".into()));
            }
            Ok(MadeSlide {
                pdf: text_pdf(&format!("Slide {}", index + 1)),
                links: vec![
                    prev_office::Link {
                        area: prev_office::Rect {
                            x: 10.0,
                            y: 20.0,
                            width: 30.0,
                            height: 40.0,
                        },
                        target: Target::Slide(3),
                    },
                    prev_office::Link {
                        area: prev_office::Rect {
                            x: 0.0,
                            y: 0.0,
                            width: 5.0,
                            height: 5.0,
                        },
                        target: Target::Slide(99),
                    },
                ],
            })
        }

        fn pdf(&self, slides: &[usize]) -> prev_office::Result<Vec<u8>> {
            let _ = slides;
            Ok(text_pdf("extracted"))
        }
    }

    fn document(deck: Fake) -> OfficeDocument<Fake> {
        OfficeDocument::new(deck).unwrap()
    }

    #[test]
    fn sizes_are_uniform_and_do_not_lay_out_slides() {
        let document = document(Fake::new());
        assert_eq!(
            document.page_sizes().unwrap(),
            vec![Size::new(400.0, 300.0); 6]
        );
        assert_eq!(document.deck.made.get(), 0);
    }

    #[test]
    fn display_search_and_links_come_from_one_layout() {
        let document = document(Fake::new());
        let display = document.display(1).unwrap();
        assert_eq!(display.size(), Size::new(400.0, 300.0));
        assert_eq!(display.search("slide 2").unwrap().len(), 1);
        let links = document.links(1).unwrap();
        // The link to a slide that does not exist is dropped.
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].bounds, Rect::new(10.0, 20.0, 40.0, 60.0));
        assert_eq!(
            links[0].target,
            LinkTarget::Page {
                index: 3,
                point: None
            }
        );
        assert_eq!(document.deck.made.get(), 1);
    }

    #[test]
    fn keeps_only_a_few_slides() {
        let mut document = document(Fake::new());
        for page in 0..6 {
            document.prepare(page);
        }
        assert_eq!(document.deck.made.get(), 6);
        assert_eq!(
            document.links(0).unwrap().len(),
            1,
            "links outlast the slide"
        );
        assert_eq!(document.deck.made.get(), 6);
        document.display(5).unwrap();
        assert_eq!(document.deck.made.get(), 6, "the newest is kept");
        document.display(0).unwrap();
        assert_eq!(document.deck.made.get(), 7, "the oldest was let go");
    }

    #[test]
    fn a_slide_that_fails_or_panics_is_a_blank_page() {
        let mut deck = Fake::new();
        deck.fail = Some(1);
        deck.panic_on = Some(2);
        let document = document(deck);
        for page in [1, 2] {
            let display = document.display(page).unwrap();
            assert_eq!(display.size(), Size::new(400.0, 300.0));
            assert!(display.text().unwrap().lines.is_empty());
            assert!(document.links(page).unwrap().is_empty());
        }
        assert!(
            !document
                .display(0)
                .unwrap()
                .text()
                .unwrap()
                .lines
                .is_empty()
        );
        assert!(matches!(document.display(6), Err(Error::PageOutOfRange(6))));
    }

    #[test]
    fn outline_lists_titled_slides_only() {
        let document = document(Fake::new());
        let outline = document.outline().unwrap();
        let titles: Vec<&str> = outline.iter().map(|item| item.title.as_str()).collect();
        assert_eq!(titles, ["Slide 1", "Slide 3", "Slide 5"]);
        assert_eq!(
            outline[1].target,
            Some(LinkTarget::Page {
                index: 2,
                point: None
            })
        );
    }

    #[test]
    fn metadata_names_the_format_and_converts_dates() {
        let metadata = document(Fake::new()).metadata();
        assert_eq!(metadata.format, "PowerPoint");
        assert_eq!(metadata.created, "D:20261221140509Z");
        assert_eq!(metadata.modified, "");
        assert_eq!(pdf_date("2026-12-21"), "D:20261221000000Z");
        assert_eq!(
            pdf_date("2026-12-21T14:00:00.250+05:30"),
            "D:20261221140000+05'30'"
        );
        assert_eq!(pdf_date("not a date"), "");
        assert_eq!(pdf_date("2026-13-01T00:00:00Z"), "");
    }

    #[test]
    fn every_edit_is_refused_and_nothing_changes() {
        let mut document = document(Fake::new());
        assert!(document.read_only());
        assert!(document.rotate_page(0, 1).is_err());
        assert!(document.remove_page(0).is_err());
        assert!(document.insert_blank_page(0, Size::new(1.0, 1.0)).is_err());
        assert!(document.insert_document(0, b"%PDF").is_err());
        assert!(document.apply_redactions().is_err());
        assert!(document.save().is_err());
        assert!(!document.has_changes());
        assert!(document.annotations(0).unwrap().is_empty());
        assert!(document.fields(0).unwrap().is_empty());
    }

    #[test]
    fn extract_and_export_check_their_pages() {
        let mut document = document(Fake::new());
        assert_eq!(document.extract_pages(&[]), Err(Error::NoPages));
        assert_eq!(document.extract_pages(&[9]), Err(Error::PageOutOfRange(9)));
        let pages = document.extract_pages(&[0, 1]).unwrap();
        assert!(pages.starts_with(b"%PDF"));
        let options = ExportOptions {
            pages: Some(vec![2]),
            ..ExportOptions::default()
        };
        assert_eq!(document.export(&options).unwrap(), text_pdf("extracted"));
        let locked = ExportOptions {
            password: Some("secret".into()),
            ..ExportOptions::default()
        };
        let bytes = document.export(&locked).unwrap();
        let reopened = PdfDocument::from_bytes(&bytes).unwrap();
        assert!(reopened.needs_password().unwrap());
    }

    /// Opens the fake deck, whatever the path.
    struct FakeEngine;

    impl crate::engine::Engine for FakeEngine {
        fn open(&self, _: &Path) -> Result<Box<dyn Document>> {
            Ok(Box::new(document(Fake::new())))
        }
    }

    #[test]
    fn the_deck_file_is_never_written() {
        use crate::annotation::{Annotation, Kind};
        use crate::worker::{DocumentHandle, Edit, PageEdit, flatten};
        use futures::executor::block_on;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.pptx");
        std::fs::write(&path, b"the original deck").unwrap();
        let (handle, opened) = DocumentHandle::open(Arc::new(FakeEngine), path.clone());
        flatten(block_on(opened)).unwrap();

        // Everything the window could ask for that writes, with a writer
        // that would put the result where the file is.
        let writer = || -> crate::worker::Writer {
            let target = path.clone();
            Box::new(move |bytes| std::fs::write(&target, bytes).map_err(|error| error.to_string()))
        };
        let annotation = Annotation::new("note", Kind::Square, Rect::new(0.0, 0.0, 9.0, 9.0));
        assert!(flatten(block_on(handle.edit(0, Edit::Add(annotation, None)))).is_err());
        let rotate = PageEdit::Rotate {
            pages: vec![0],
            quarter_turns: 1,
        };
        assert!(flatten(block_on(handle.pages(rotate))).is_err());
        assert!(flatten(block_on(handle.pages(PageEdit::Remove(vec![1])))).is_err());
        // Nothing changed, so saving is a no-op that never calls the writer.
        flatten(block_on(handle.save(writer()))).unwrap();
        // Exporting goes to the writer given, which is a new file's.
        flatten(block_on(
            handle.export(ExportOptions::default(), Box::new(|_| Ok(()))),
        ))
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"the original deck");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn empty_decks_do_not_open() {
        struct Empty;
        impl Deck for Empty {
            fn slide_count(&self) -> usize {
                0
            }
            fn size(&self) -> (f32, f32) {
                (1.0, 1.0)
            }
            fn slide_title(&self, _: usize) -> Option<String> {
                None
            }
            fn properties(&self) -> Properties {
                Properties::default()
            }
            fn slide(&self, _: usize) -> prev_office::Result<MadeSlide> {
                Err(prev_office::Error::Encrypted)
            }
            fn pdf(&self, _: &[usize]) -> prev_office::Result<Vec<u8>> {
                Err(prev_office::Error::Encrypted)
            }
        }
        assert!(matches!(OfficeDocument::new(Empty), Err(Error::Open(_))));
    }
}
