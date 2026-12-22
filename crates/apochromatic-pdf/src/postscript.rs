//! PostScript and EPS. The interpreter is stet's; it turns each page into a
//! one page PDF, which MuPDF draws.
//!
//! Pages come from running the program in order, so the first is shown as
//! soon as there is one, and the rest join while the document is open.

use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use apochromatic_office::Properties;
use mupdf::DestinationKind;
use mupdf::pdf::{
    InsertPdfOptions, LinkAction, PdfAction, PdfDestination, PdfDocument, PdfLink, PdfPage,
    PdfWriteOptions,
};

use crate::engine::{Document, Error, Growth, Link, LinkTarget, OutlineItem, Result};
use crate::made_pages::{MadeDocument, MadePage, PageSource};

mod comments;
mod fonts;
mod marks;
mod program;

use comments::Comments;
use marks::Notes;
use program::{Ending, Event, Limits, Page, Running};

/// How long one step of `grow` waits for a page.
const STEP: Duration = Duration::from_millis(10);
/// A program stuck in one operator cannot be stopped, only left behind.
const PATIENCE: Duration = Duration::from_secs(30);

pub(crate) fn open(path: &Path, head: &[u8]) -> Result<Option<Box<dyn Document>>> {
    if !is_postscript(head) {
        return Ok(None);
    }
    let bytes = std::fs::read(path).map_err(|error| Error::Open(error.to_string()))?;
    let eps = path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("eps") || extension.eq_ignore_ascii_case("epsf")
    });
    let source = PostScript::open(&bytes, eps, Limits::default())?;
    Ok(Some(Box::new(MadeDocument::new(source)?)))
}

/// The first page of an EPS file as a PDF, for a document it is part of.
pub(crate) fn picture(bytes: &[u8]) -> Option<Vec<u8>> {
    if !is_postscript(bytes) {
        return None;
    }
    let limits = Limits {
        page: Duration::from_secs(5),
        ..Limits::default()
    };
    let source = PostScript::open(bytes, true, limits).ok()?;
    source.pages.into_iter().next().map(|page| page.pdf)
}

/// The start of a program, after what print drivers put before it, or of an
/// EPS file with a picture of itself for programs that cannot run it.
fn is_postscript(head: &[u8]) -> bool {
    let head = head.strip_prefix(b"\x04").unwrap_or(head);
    head.starts_with(b"%!")
        || head.starts_with(&comments::PREVIEW)
        || (head.starts_with(b"\x1b%-12345X") && head.windows(4).any(|part| part == b"%!PS"))
}

struct PostScript {
    format: String,
    comments: Comments,
    pages: Vec<Page>,
    notes: Notes,
    events: Receiver<Event>,
    /// Until it has ended.
    running: Option<Running>,
    heard: Instant,
}

impl PostScript {
    fn open(bytes: &[u8], eps: bool, limits: Limits) -> Result<Self> {
        let program = comments::program(bytes);
        let comments = Comments::read(program, eps);
        let (sender, events) = channel();
        let running = program::start(program.to_vec(), comments.sheet, limits, sender)
            .map_err(|error| Error::Open(error.to_string()))?;
        let mut source = Self {
            format: comments.format().to_owned(),
            comments,
            pages: Vec::new(),
            notes: Notes::default(),
            events,
            running: Some(running),
            heard: Instant::now(),
        };
        while source.pages.is_empty() {
            if source.advance(PATIENCE) == Growth::Finished {
                break;
            }
        }
        if source.pages.is_empty() {
            return Err(Error::Open(format!("{} without a page", source.format)));
        }
        Ok(source)
    }

    /// Takes in what the program has made, waiting for it if there is
    /// nothing yet.
    fn advance(&mut self, wait: Duration) -> Growth {
        if self.running.is_none() {
            return Growth::Finished;
        }
        let ending = match self.events.recv_timeout(wait) {
            Ok(event) => {
                self.heard = Instant::now();
                let mut next = Some(event);
                loop {
                    match next {
                        Some(Event::Page(page)) => {
                            self.pages.push(page);
                            // The first is wanted at once.
                            if self.pages.len() == 1 {
                                return Growth::More;
                            }
                        }
                        Some(Event::Note(note)) => self.notes.add(note),
                        Some(Event::End(ending)) => break ending,
                        None => return Growth::More,
                    }
                    next = self.events.try_recv().ok();
                }
            }
            Err(RecvTimeoutError::Timeout) if self.heard.elapsed() < PATIENCE => {
                return Growth::More;
            }
            Err(_) => Ending {
                error: Some("it takes too long".into()),
                ..Ending::default()
            },
        };
        self.running = None;
        self.describe(&ending);
        Growth::Finished
    }

    /// Says in the information panel what is not as the file has it.
    fn describe(&mut self, ending: &Ending) {
        if !ending.replaced.is_empty() {
            self.format += ", replaced fonts: ";
            self.format += &ending.replaced.join(", ");
        }
        if let Some(error) = &ending.error {
            self.format += ", stopped early: ";
            self.format += error;
        }
    }
}

impl PageSource for PostScript {
    fn format(&self) -> &str {
        &self.format
    }

    fn count(&self) -> usize {
        self.pages.len()
    }

    fn size(&self, page: usize) -> (f32, f32) {
        self.pages
            .get(page)
            .map_or((0.0, 0.0), |page| (page.width, page.height))
    }

    fn page(&self, page: usize) -> apochromatic_office::Result<MadePage> {
        Ok(MadePage {
            pdf: self.pages[page].pdf.clone(),
            links: self.notes.links(page, self.pages.len()),
            settled: true,
        })
    }

    fn pdf(&self, pages: &[usize]) -> apochromatic_office::Result<Vec<u8>> {
        self.joined(pages)
            .map_err(|error| apochromatic_office::Error::Invalid(error.to_string()))
    }

    fn properties(&self) -> Properties {
        self.notes
            .properties
            .clone()
            .unwrap_or_else(|| self.comments.properties.clone())
    }

    fn outline(&self) -> Vec<OutlineItem> {
        self.notes.outline(self.pages.len())
    }

    fn label(&self, page: usize) -> Option<String> {
        self.comments.labels.get(page).cloned().flatten()
    }

    fn grow(&mut self) -> Growth {
        self.advance(STEP)
    }
}

impl PostScript {
    fn joined(&self, pages: &[usize]) -> std::result::Result<Vec<u8>, mupdf::Error> {
        let mut document = PdfDocument::new();
        for page in pages {
            let page = PdfDocument::from_bytes(&self.pages[*page].pdf)?;
            document.insert_pdf(&page, InsertPdfOptions::default())?;
        }
        let place = |page: usize| pages.iter().position(|other| *other == page);
        for (index, page) in pages.iter().enumerate() {
            let links: Vec<_> = (self.notes.links(*page, self.pages.len()).into_iter())
                .filter_map(|link| pdf_link(link, place))
                .collect();
            if !links.is_empty() {
                let mut page = PdfPage::try_from(document.load_page(index as i32)?)?;
                page.add_links(&mut document, &links)?;
            }
        }
        let mut options = PdfWriteOptions::default();
        // Every page has its own copy of its fonts.
        options.set_garbage_level(4).set_compress(true);
        let mut bytes = Vec::new();
        document.write_to_with_options(&mut bytes, options)?;
        Ok(bytes)
    }
}

/// A link for a file with only some of the pages; `place` says where a page
/// is in it.
fn pdf_link(link: Link, place: impl Fn(usize) -> Option<usize>) -> Option<PdfLink> {
    let action = match link.target {
        LinkTarget::Uri(uri) => PdfAction::Uri(uri),
        LinkTarget::Page { index, point } => PdfAction::GoTo(PdfDestination::Page {
            page: u32::try_from(place(index)?).ok()?,
            kind: DestinationKind::XYZ {
                left: point.map(|point| point.x),
                top: point.map(|point| point.y),
                zoom: None,
            },
        }),
    };
    let bounds = link.bounds;
    Some(PdfLink {
        bounds: mupdf::Rect::new(bounds.x0, bounds.y0, bounds.x1, bounds.y1),
        action: LinkAction::Action(action),
    })
}

#[cfg(test)]
mod tests;
