//! Documents whose pages are made as they are looked at: each is a one page
//! PDF made when it is first asked for, which MuPDF then draws, searches and
//! exports like any other page. They are view only.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use apochromatic_office::Properties;
use mupdf::pdf::PdfDocument;

use crate::annotation::{Annotation, Field, Removed, StampContent};
use crate::engine::{
    CropBox, Document, Error, ExportOptions, Form, Growth, Lifted, Link, Metadata, OutlineItem,
    PageDisplay, RemovedPage, Result,
};
use crate::geometry::{Rect, Size};
use crate::mupdf_engine::{engine_error, page_display};
use crate::mupdf_pages;

/// Pages kept made, so a page's display and its links cost one layout.
const KEPT_PAGES: usize = 4;
const KEPT_LINKS: usize = 256;
const VIEW_ONLY: &str = "this kind of document can only be viewed";
const FALLBACK_SIZE: Size = Size {
    width: 960.0,
    height: 540.0,
};

/// A page as MuPDF draws it, with its links.
pub(crate) type Shown = (Arc<dyn PageDisplay>, Vec<Link>);

/// A reader that makes pages. Its methods may be slow or panic on a damaged
/// file; `MadeDocument` keeps the pages made and turns a panic into a blank
/// page.
pub(crate) trait PageSource {
    /// What the file is, for its information panel: "PowerPoint".
    fn format(&self) -> &str;
    fn form(&self) -> Form {
        Form::Paper
    }
    /// Pages known so far. Asked for often, so it must be cheap.
    fn count(&self) -> usize;
    /// Width and height in points. It must not make the page.
    fn size(&self, page: usize) -> (f32, f32);
    fn page(&self, page: usize) -> apochromatic_office::Result<MadePage>;
    /// The page and its links from a reader that has them without a PDF.
    fn display(&self, _page: usize) -> Option<apochromatic_office::Result<Shown>> {
        None
    }
    /// One PDF with these pages, in this order, to print, export or copy.
    fn pdf(&self, pages: &[usize]) -> apochromatic_office::Result<Vec<u8>>;

    fn properties(&self) -> Properties {
        Properties::default()
    }
    fn outline(&self) -> Vec<OutlineItem> {
        Vec::new()
    }
    /// The number printed on the page, where it is not its position.
    fn label(&self, _page: usize) -> Option<String> {
        None
    }
    /// See [`Document::grow`].
    fn grow(&mut self) -> Growth {
        Growth::Finished
    }
}

/// A page as a one page PDF, and its links.
pub(crate) struct MadePage {
    pub pdf: Vec<u8>,
    pub links: Vec<Link>,
    /// `false` when it will look different once the source has grown to its
    /// end.
    pub settled: bool,
}

/// Runs `work`, turning a panic in it into `None`, so one bad page cannot
/// end the document thread.
pub(crate) fn guard<T>(work: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(work)).ok()
}

struct Prepared {
    display: Arc<dyn PageDisplay>,
    links: Vec<Link>,
}

pub(crate) struct MadeDocument<S: PageSource> {
    source: S,
    /// Least recently used first.
    kept: RefCell<Vec<(usize, Arc<Prepared>)>>,
    /// Links of pages made, which are small: thumbnails make many pages,
    /// and the one shown later still finds its links without a new layout.
    links: RefCell<HashMap<usize, Vec<Link>>>,
    /// Whether it has been laid out in more than one go.
    grew: bool,
    /// Pages made that will look different once it is finished.
    unsettled: RefCell<BTreeSet<usize>>,
}

impl<S: PageSource> MadeDocument<S> {
    pub(crate) fn new(source: S) -> Result<Self> {
        if guard(|| source.count()).unwrap_or(0) == 0 {
            return Err(Error::Open("the document has no pages".into()));
        }
        Ok(Self {
            source,
            kept: RefCell::new(Vec::new()),
            links: RefCell::new(HashMap::new()),
            grew: false,
            unsettled: RefCell::default(),
        })
    }

    fn count(&self) -> usize {
        guard(|| self.source.count()).unwrap_or(0)
    }

    fn size(&self, page: usize) -> Size {
        let (width, height) = guard(|| self.source.size(page)).unwrap_or_default();
        if width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0 {
            Size::new(width, height)
        } else {
            FALLBACK_SIZE
        }
    }

    fn check(&self, page: usize) -> Result<()> {
        if page < self.count() {
            Ok(())
        } else {
            Err(Error::PageOutOfRange(page))
        }
    }

    /// The page, made if it is not kept. A page that fails to make shows
    /// blank at the right size, so the rest of the document stays readable.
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
        if kept.len() > KEPT_PAGES {
            kept.remove(0);
        }
        Ok(prepared)
    }

    fn make(&self, index: usize) -> Result<Prepared> {
        if let Some(Some(Ok((display, links)))) = guard(|| self.source.display(index)) {
            return Ok(Prepared { display, links });
        }
        let made = guard(|| self.source.page(index));
        if let Some(Ok(page)) = &made
            && let Ok(document) = PdfDocument::from_bytes(&page.pdf)
            && let Ok(display) = page_display(&document, false)
        {
            if !page.settled {
                self.unsettled.borrow_mut().insert(index);
            }
            return Ok(Prepared {
                display,
                links: page.links.clone(),
            });
        }
        let message = match made {
            Some(Err(error)) => error.to_string(),
            Some(Ok(_)) => "the reader made an invalid page".into(),
            None => "drawing the page failed".into(),
        };
        eprintln!("Apochromatic: page {}: {message}", index + 1);
        let blank = blank_pdf(self.size(index));
        let document = PdfDocument::from_bytes(&blank).map_err(engine_error)?;
        Ok(Prepared {
            display: page_display(&document, false)?,
            links: Vec::new(),
        })
    }

    /// One PDF with these pages, in this order.
    fn pdf(&self, pages: &[usize]) -> Result<Vec<u8>> {
        if pages.is_empty() {
            return Err(Error::NoPages);
        }
        for page in pages {
            self.check(*page)?;
        }
        match guard(|| self.source.pdf(pages)) {
            Some(Ok(bytes)) => Ok(bytes),
            Some(Err(error)) => Err(Error::Engine(error.to_string())),
            None => Err(Error::Engine("drawing the pages failed".into())),
        }
    }
}

fn view_only<T>() -> Result<T> {
    Err(Error::Engine(VIEW_ONLY.into()))
}

impl<S: PageSource> Document for MadeDocument<S> {
    fn needs_password(&self) -> bool {
        false
    }

    fn read_only(&self) -> bool {
        true
    }

    fn form(&self) -> Form {
        self.source.form()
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
        Ok(self.count())
    }

    fn page_size(&self, index: usize) -> Result<Size> {
        self.check(index)?;
        Ok(self.size(index))
    }

    fn page_sizes(&self) -> Result<Vec<Size>> {
        Ok((0..self.count()).map(|page| self.size(page)).collect())
    }

    fn page_label(&self, index: usize) -> Option<String> {
        guard(|| self.source.label(index)).flatten()
    }

    fn grow(&mut self) -> Growth {
        let growth = guard(|| self.source.grow()).unwrap_or(Growth::Finished);
        match growth {
            Growth::More => self.grew = true,
            // Pages made earlier could not link to pages not yet known.
            Growth::Finished if self.grew => {
                self.links.borrow_mut().clear();
                self.kept.borrow_mut().clear();
            }
            Growth::Finished => {}
        }
        growth
    }

    fn outdated(&mut self) -> Vec<usize> {
        std::mem::take(self.unsettled.get_mut())
            .into_iter()
            .collect()
    }

    fn title(&self) -> Option<String> {
        let title = guard(|| self.source.properties())?.title;
        let title = title.trim();
        (!title.is_empty()).then(|| title.to_owned())
    }

    fn metadata(&self) -> Metadata {
        let properties = guard(|| self.source.properties()).unwrap_or_default();
        Metadata {
            title: properties.title.trim().to_owned(),
            author: properties.author.trim().to_owned(),
            subject: properties.subject.trim().to_owned(),
            keywords: properties.keywords.trim().to_owned(),
            creator: properties.application.trim().to_owned(),
            producer: String::new(),
            created: pdf_date(&properties.created),
            modified: pdf_date(&properties.modified),
            format: self.source.format().to_owned(),
            encryption: "None".into(),
        }
    }

    fn outline(&self) -> Result<Vec<OutlineItem>> {
        Ok(guard(|| self.source.outline()).unwrap_or_default())
    }

    // Decks open with thumbnails regardless of titles. Signal that an
    // outline is possible, so it is requested after the first picture.
    // Checking it here would read every slide twice before or during open.
    fn has_outline(&self) -> bool {
        guard(|| self.source.form() == Form::Slides || !self.source.outline().is_empty())
            .unwrap_or(false)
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
            None => (0..self.count()).collect(),
        };
        let bytes = self.pdf(&pages)?;
        let password = options
            .password
            .as_deref()
            .is_some_and(|password| !password.is_empty());
        // Made pages have no annotations or fields, so flattening changes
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

/// A PDF of one empty page, for a page that could not be drawn.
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
pub(crate) fn assemble(objects: &[impl AsRef<[u8]>]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(body.as_ref());
        out.extend_from_slice(b"\nendobj\n");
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
    use std::path::Path;

    use super::*;
    use crate::engine::LinkTarget;

    /// A document of text pages that counts how often each is made and
    /// fails on request.
    struct Fake {
        made: Cell<usize>,
        outlines: Cell<usize>,
        form: Form,
        fail: Option<usize>,
        panic_on: Option<usize>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                made: Cell::new(0),
                outlines: Cell::new(0),
                form: Form::Paper,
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

    impl PageSource for Fake {
        fn format(&self) -> &str {
            "Fake"
        }

        fn form(&self) -> Form {
            self.form
        }

        fn outline(&self) -> Vec<OutlineItem> {
            self.outlines.set(self.outlines.get() + 1);
            Vec::new()
        }

        fn count(&self) -> usize {
            6
        }

        fn size(&self, page: usize) -> (f32, f32) {
            if page == 5 {
                (f32::NAN, 0.0)
            } else {
                (400.0, 300.0)
            }
        }

        fn properties(&self) -> Properties {
            Properties {
                title: "Quarterly".into(),
                created: "2026-12-21T14:05:09Z".into(),
                ..Properties::default()
            }
        }

        fn page(&self, index: usize) -> apochromatic_office::Result<MadePage> {
            self.made.set(self.made.get() + 1);
            if self.panic_on == Some(index) {
                panic!("a bug in one page");
            }
            if self.fail == Some(index) {
                return Err(apochromatic_office::Error::Invalid("broken slide".into()));
            }
            Ok(MadePage {
                pdf: text_pdf(&format!("Slide {}", index + 1)),
                links: vec![Link {
                    bounds: Rect::new(10.0, 20.0, 40.0, 60.0),
                    target: LinkTarget::Page {
                        index: 3,
                        point: None,
                    },
                }],
                settled: true,
            })
        }

        fn pdf(&self, _: &[usize]) -> apochromatic_office::Result<Vec<u8>> {
            Ok(text_pdf("extracted"))
        }
    }

    fn document(source: Fake) -> MadeDocument<Fake> {
        MadeDocument::new(source).unwrap()
    }

    #[test]
    fn opening_a_deck_does_not_read_all_its_slide_titles() {
        let mut deck = Fake::new();
        deck.form = Form::Slides;
        let deck = document(deck);
        assert!(deck.has_outline());
        assert_eq!(deck.source.outlines.get(), 0);
        assert!(deck.outline().unwrap().is_empty());
        assert_eq!(deck.source.outlines.get(), 1);
        assert!(!document(Fake::new()).has_outline());
    }

    #[test]
    fn sizes_do_not_make_pages_and_are_always_usable() {
        let document = document(Fake::new());
        let mut sizes = vec![Size::new(400.0, 300.0); 5];
        sizes.push(FALLBACK_SIZE);
        assert_eq!(document.page_sizes().unwrap(), sizes);
        assert_eq!(document.source.made.get(), 0);
    }

    #[test]
    fn display_search_and_links_come_from_one_layout() {
        let document = document(Fake::new());
        let display = document.display(1).unwrap();
        assert_eq!(display.size(), Size::new(400.0, 300.0));
        assert_eq!(display.search("slide 2").unwrap().len(), 1);
        let links = document.links(1).unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].bounds, Rect::new(10.0, 20.0, 40.0, 60.0));
        assert_eq!(
            links[0].target,
            LinkTarget::Page {
                index: 3,
                point: None
            }
        );
        assert_eq!(document.source.made.get(), 1);
    }

    #[test]
    fn keeps_only_a_few_pages() {
        let mut document = document(Fake::new());
        for page in 0..6 {
            document.prepare(page);
        }
        assert_eq!(document.source.made.get(), 6);
        assert_eq!(
            document.links(0).unwrap().len(),
            1,
            "links outlast the page"
        );
        assert_eq!(document.source.made.get(), 6);
        document.display(5).unwrap();
        assert_eq!(document.source.made.get(), 6, "the newest is kept");
        document.display(0).unwrap();
        assert_eq!(document.source.made.get(), 7, "the oldest was let go");
    }

    #[test]
    fn pages_that_wait_for_the_end_are_made_again_once_it_is_known() {
        struct Growing(usize);
        impl PageSource for Growing {
            fn format(&self) -> &str {
                "Growing"
            }
            fn count(&self) -> usize {
                self.0
            }
            fn size(&self, _: usize) -> (f32, f32) {
                (400.0, 300.0)
            }
            fn page(&self, index: usize) -> apochromatic_office::Result<MadePage> {
                let total = if self.0 < 3 { "many" } else { "3" };
                Ok(MadePage {
                    pdf: text_pdf(&format!("page {index} of {total}")),
                    links: Vec::new(),
                    settled: index != 0 || self.0 == 3,
                })
            }
            fn pdf(&self, _: &[usize]) -> apochromatic_office::Result<Vec<u8>> {
                Err(apochromatic_office::Error::Encrypted)
            }
            fn grow(&mut self) -> Growth {
                self.0 += 1;
                if self.0 < 3 {
                    Growth::More
                } else {
                    Growth::Finished
                }
            }
        }
        let shown = |document: &MadeDocument<Growing>| {
            let text = document.display(0).unwrap().text().unwrap();
            format!("{:?}", text.lines).contains("3")
        };
        let mut document = MadeDocument::new(Growing(1)).unwrap();
        document.display(0).unwrap();
        assert_eq!(document.grow(), Growth::More);
        document.display(1).unwrap();
        assert_eq!(document.grow(), Growth::Finished);
        assert_eq!(document.outdated(), vec![0]);
        assert!(shown(&document));
        assert!(document.outdated().is_empty());
    }

    #[test]
    fn a_page_that_fails_or_panics_is_a_blank_page() {
        let mut source = Fake::new();
        source.fail = Some(1);
        source.panic_on = Some(2);
        let document = document(source);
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
    fn metadata_names_the_format_and_converts_dates() {
        let metadata = document(Fake::new()).metadata();
        assert_eq!(metadata.format, "Fake");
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

    /// Opens the fake document, whatever the path.
    struct FakeEngine;

    impl crate::engine::Engine for FakeEngine {
        fn open(&self, _: &Path) -> Result<Box<dyn Document>> {
            Ok(Box::new(document(Fake::new())))
        }

        fn open_bytes(&self, _: &[u8]) -> Result<Box<dyn Document>> {
            Ok(Box::new(document(Fake::new())))
        }
    }

    #[test]
    fn the_file_is_never_written() {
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
    fn empty_documents_do_not_open() {
        struct Empty;
        impl PageSource for Empty {
            fn format(&self) -> &str {
                "Empty"
            }
            fn count(&self) -> usize {
                0
            }
            fn size(&self, _: usize) -> (f32, f32) {
                (1.0, 1.0)
            }
            fn page(&self, _: usize) -> apochromatic_office::Result<MadePage> {
                Err(apochromatic_office::Error::Encrypted)
            }
            fn pdf(&self, _: &[usize]) -> apochromatic_office::Result<Vec<u8>> {
                Err(apochromatic_office::Error::Encrypted)
            }
        }
        assert!(matches!(MadeDocument::new(Empty), Err(Error::Open(_))));
    }
}
