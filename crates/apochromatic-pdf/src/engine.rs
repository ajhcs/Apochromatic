//! The engine-neutral PDF interface. The UI only talks to these traits, so a
//! second engine can be added without touching it.

use std::path::Path;
use std::sync::Arc;

use crate::annotation::{Annotation, Field, Removed, StampContent};
use crate::geometry::{PixelRect, Point, Quad, Rect, Size};
use crate::text::TextLayout;

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// The file could not be read or parsed.
    Open(String),
    /// A page or operation failed.
    Engine(String),
    PageOutOfRange(usize),
    /// Pages cannot be inserted from a password protected document.
    PasswordProtected,
    /// Extracting was asked for no pages.
    NoPages,
    /// The crop area misses the page.
    CropOutsidePage,
    /// The document was closed while a request waited.
    Closed,
    /// The document was saved, but the saved file does not open.
    SavedUnreadable,
    /// Another program changed the file before anything was edited, so the
    /// version on screen is not to be had any more.
    Overwritten,
    /// There is no room for the private copy that edits are based on.
    Unprotected(String),
    /// Writing the file failed.
    Write(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Open(message) => write!(formatter, "cannot open document: {message}"),
            Self::Engine(message) => formatter.write_str(message),
            Self::PageOutOfRange(index) => write!(formatter, "page {} does not exist", index + 1),
            Self::PasswordProtected => formatter.write_str(
                "the document is password protected; open it and copy its pages instead",
            ),
            Self::NoPages => formatter.write_str("no pages to extract"),
            Self::CropOutsidePage => formatter.write_str("the crop area is outside the page"),
            Self::Closed => formatter.write_str("document closed"),
            Self::SavedUnreadable => formatter.write_str("the saved document no longer opens"),
            Self::Overwritten => formatter.write_str("another program changed the document"),
            Self::Unprotected(detail) => {
                write!(formatter, "cannot make a private copy to edit: {detail}")
            }
            Self::Write(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Creates documents. Shared between threads.
pub trait Engine: Send + Sync + 'static {
    fn open(&self, path: &Path) -> Result<Box<dyn Document>>;
    /// Opens a private copy of a PDF, whatever its name.
    fn open_copy(&self, path: &Path) -> Result<Box<dyn Document>> {
        self.open(path)
    }
    /// Opens what [`Document::save`] returned.
    fn open_bytes(&self, bytes: &[u8]) -> Result<Box<dyn Document>>;
}

/// What is left to do after [`Document::grow`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Growth {
    /// There may be more pages than before, and more to come.
    More,
    Finished,
}

/// How a document is meant to be looked at, for the window's first view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Form {
    /// Pages of paper, one below the other.
    #[default]
    Paper,
    /// One slide at a time.
    Slides,
    /// Small pages of text, a whole one in view.
    Book,
}

/// An open document. Not `Send`: it lives on its document thread.
pub trait Document {
    fn needs_password(&self) -> bool;
    /// Whether the document can only be looked at: every edit fails and
    /// nothing is ever written back to its file.
    fn read_only(&self) -> bool {
        false
    }
    fn form(&self) -> Form {
        Form::Paper
    }
    /// Whether `prepare` saves the reader time, because a page costs
    /// noticeable work to make the first time it is shown.
    fn prefetches(&self) -> bool {
        false
    }
    /// Gets a page ready to be shown, so asking for it later is quick.
    /// Called only when nothing else waits; it must take about as long as
    /// making one page.
    fn prepare(&mut self, _page: usize) {}
    /// Returns whether the password was accepted.
    fn authenticate(&mut self, password: &str) -> bool;
    fn page_count(&self) -> Result<usize>;
    /// Lays out a little more of a document whose pages are not all known
    /// when it opens, for a few milliseconds at most. Called again and again
    /// while nothing else waits, until it is finished. Pages only ever join
    /// at the end, and those already counted keep their sizes. Links and
    /// the outline are asked for again once it is finished, as they may
    /// lead to pages not known before. Only read only documents grow.
    fn grow(&mut self) -> Growth {
        Growth::Finished
    }
    /// Pages shown while the document grew that look different now it is
    /// finished: "page 1 of 7" cannot be shown before the seventh is there.
    /// Each is told once.
    fn outdated(&mut self) -> Vec<usize> {
        Vec::new()
    }
    /// Page size in points after the page's own rotation.
    fn page_size(&self, index: usize) -> Result<Size>;
    /// Every page's size; engines can do this faster than page by page.
    fn page_sizes(&self) -> Result<Vec<Size>> {
        (0..self.page_count()?)
            .map(|index| self.page_size(index))
            .collect()
    }
    fn page_label(&self, index: usize) -> Option<String>;
    fn title(&self) -> Option<String>;
    /// The document information, as MuPDF reads it: title, author and so
    /// on, with dates as the PDF stores them (`D:YYYYMMDDHHmmSS…`).
    fn metadata(&self) -> Metadata;
    fn outline(&self) -> Result<Vec<OutlineItem>>;
    /// Whether the document seems to have an outline, told without reading
    /// all of it. A reader makes room for it before the first page shows.
    fn has_outline(&self) -> bool {
        false
    }
    fn links(&self, index: usize) -> Result<Vec<Link>>;
    /// A parsed page that can be rendered on any thread, any number of times.
    fn display(&self, index: usize) -> Result<Arc<dyn PageDisplay>>;

    /// Annotations on a page, without links, popups and form widgets.
    fn annotations(&self, page: usize) -> Result<Vec<Annotation>>;
    /// Adds `annotation` with its id; stamps take their appearance from
    /// `content`.
    fn add_annotation(
        &mut self,
        page: usize,
        annotation: &Annotation,
        content: Option<&StampContent>,
    ) -> Result<()>;
    /// Changes the annotation with `annotation.id` to match it. A stamp's
    /// appearance is replaced only when `content` is given.
    fn update_annotation(
        &mut self,
        page: usize,
        annotation: &Annotation,
        content: Option<&StampContent>,
    ) -> Result<()>;
    fn remove_annotation(&mut self, page: usize, id: &str) -> Result<Removed>;
    /// Puts a removed annotation back, exactly as it was.
    fn restore_annotation(&mut self, page: usize, removed: &Removed) -> Result<()>;
    fn fields(&self, page: usize) -> Result<Vec<Field>>;
    fn set_field(&mut self, page: usize, id: i32, value: &str) -> Result<()>;
    fn has_changes(&self) -> bool;
    /// The document with its changes, appended to the original file when
    /// possible so earlier signatures and revisions stay intact. After
    /// redaction it is always rewritten whole, so nothing removed survives
    /// in an earlier revision.
    fn save(&mut self) -> Result<Vec<u8>>;
    /// Whether the next save adds to the file as it is. Not if the file had
    /// to be repaired, for one.
    fn is_sound(&self) -> bool {
        true
    }
    /// Whether it goes on reading from the file it was opened from, so a
    /// change of that file would show in the document.
    fn reads_file(&self) -> bool {
        false
    }
    /// The file's contents, once, if opening it read all of them.
    fn take_source(&mut self) -> Option<Vec<u8>> {
        None
    }

    /// Turns a page clockwise by `quarter_turns` quarter turns.
    fn rotate_page(&mut self, page: usize, quarter_turns: i32) -> Result<()>;
    /// Takes a page out of the document, keeping it to put back.
    fn remove_page(&mut self, page: usize) -> Result<RemovedPage>;
    /// Puts a removed page back at index `at`.
    fn restore_page(&mut self, at: usize, removed: &RemovedPage) -> Result<()>;
    /// Moves the page at `from` so it ends up at index `to`.
    fn move_page(&mut self, from: usize, to: usize) -> Result<()>;
    /// Inserts an empty page of `size` points at index `at`.
    fn insert_blank_page(&mut self, at: usize, size: Size) -> Result<()>;
    /// Inserts every page of the PDF in `bytes` at index `at`, with its
    /// annotations and form fields. Returns how many pages were inserted.
    fn insert_document(&mut self, at: usize, bytes: &[u8]) -> Result<usize>;
    /// A new, unencrypted PDF with copies of `pages`, in that order.
    fn extract_pages(&self, pages: &[usize]) -> Result<Vec<u8>>;
    /// Crops a page to `rect`, in page space. Returns the crop it had.
    fn crop_page(&mut self, page: usize, rect: Rect) -> Result<CropBox>;
    /// Gives a page a crop box it had before. Returns the one it replaces.
    fn set_crop_box(&mut self, page: usize, crop: &CropBox) -> Result<CropBox>;
    /// Applies every redaction mark on every page: text, images and
    /// drawings under them are removed and the areas filled black. Returns
    /// how many marks were applied. Cannot be undone.
    fn apply_redactions(&mut self) -> Result<usize>;
    /// Displays for moving an annotation on screen: the page without it,
    /// and the annotation alone on a transparent page.
    fn lift_annotation(&self, page: usize, id: &str) -> Result<Lifted>;
    /// The annotation with `annotation.id`, as `annotation` has it, alone
    /// on a transparent page: how it looks while its handles are dragged.
    /// The document is not changed. `fresh` starts again from the
    /// annotation as the document has it, as each drag must.
    fn draft_annotation(
        &mut self,
        page: usize,
        annotation: &Annotation,
        fresh: bool,
    ) -> Result<Arc<dyn PageDisplay>>;
    /// A page's annotations alone on a transparent page.
    fn annotation_layer(&self, page: usize) -> Result<Arc<dyn PageDisplay>>;
    /// The whole document written anew for another file: unused objects
    /// dropped, streams compressed, optionally encrypted and with images
    /// made smaller.
    fn export(&mut self, options: &ExportOptions) -> Result<Vec<u8>>;
}

/// A document's information entries, empty when absent.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metadata {
    pub title: String,
    pub author: String,
    pub subject: String,
    pub keywords: String,
    /// The app that made the original document.
    pub creator: String,
    /// The app that wrote the PDF.
    pub producer: String,
    pub created: String,
    pub modified: String,
    /// Such as "PDF 1.7".
    pub format: String,
    /// Such as "Standard V5 R6 256-bit AES", or "None".
    pub encryption: String,
}

/// A page split for moving one of its annotations: `without` shows the
/// page as if the annotation were gone, `alone` only the annotation, on a
/// transparent background.
#[derive(Clone)]
pub struct Lifted {
    pub without: Arc<dyn PageDisplay>,
    pub alone: Arc<dyn PageDisplay>,
}

impl std::fmt::Debug for Lifted {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Lifted")
    }
}

/// A page taken out of the document, kept so the removal can be undone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedPage {
    pub(crate) object: i32,
}

/// A page's crop box in PDF user space, or none, in which case the media
/// box shows.
#[derive(Debug, Clone, PartialEq)]
pub struct CropBox(pub(crate) Option<[f32; 4]>);

/// How a document is written for export.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExportOptions {
    /// Encrypts with AES-256; the password is needed to open the file.
    pub password: Option<String>,
    pub reduce: Option<Reduce>,
    /// Only these pages, in this order; all when `None`.
    pub pages: Option<Vec<usize>>,
    /// Draws annotations and form fields into the page content, so they
    /// can no longer be edited. Redaction marks not yet applied are left
    /// out: flattening them would cover content without removing it.
    pub flatten: bool,
}

/// Image downsampling and recompression, for a smaller file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reduce {
    /// Images are scaled down to at most this many pixels per inch of the
    /// page they are on.
    pub dpi: f32,
    /// JPEG quality, 1 to 100.
    pub quality: u8,
}

impl Reduce {
    pub const DEFAULT: Reduce = Reduce {
        dpi: 150.0,
        quality: 75,
    };
}

/// One stop in Find. Keep a single highlight inline, with extra rectangles
/// only for matches that span lines or text runs.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub first: Rect,
    pub rest: Box<[Rect]>,
}

impl SearchHit {
    pub fn rectangles(&self) -> impl Iterator<Item = Rect> + '_ {
        std::iter::once(self.first).chain(self.rest.iter().copied())
    }
}

/// A parsed page, safe to share with render threads.
pub trait PageDisplay: Send + Sync {
    /// Page bounds in points; the origin is the page's top-left.
    fn size(&self) -> Size;
    /// Renders `area` of the page at `scale` device pixels per point.
    fn render(&self, scale: f32, area: PixelRect) -> Result<Bitmap>;
    fn text(&self) -> Result<TextLayout>;
    /// All highlighted quads in reading order, ignoring case.
    fn search(&self, needle: &str) -> Result<Vec<Quad>>;
    /// Group the highlights of each occurrence for navigation.
    fn search_hits(&self, needle: &str) -> Result<Vec<SearchHit>> {
        Ok(self
            .search(needle)?
            .into_iter()
            .map(|quad| SearchHit {
                first: quad.bounds(),
                rest: Box::default(),
            })
            .collect())
    }
}

/// An RGBA image, 8 bits per channel, not premultiplied.
#[derive(Clone, PartialEq, Eq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl std::fmt::Debug for Bitmap {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Bitmap({}x{})", self.width, self.height)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutlineItem {
    pub title: String,
    pub target: Option<LinkTarget>,
    pub children: Vec<OutlineItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub bounds: Rect,
    pub target: LinkTarget,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LinkTarget {
    /// A place in this document; `point` is the top-left to show, if given.
    Page {
        index: usize,
        point: Option<Point>,
    },
    Uri(String),
}

/// Scales pages to device pixels per point for a zoom level, where 1.0 is
/// "actual size" at 96 dpi.
pub fn zoom_to_scale(zoom: f32) -> f32 {
    zoom * 96.0 / 72.0
}

/// The page area in device pixels at `scale`. Rounds up, but not for
/// float error: a page 320.0001 pixels wide is 320 pixels, not 321 with a
/// blank last column.
pub fn page_pixels(size: Size, scale: f32) -> (u32, u32) {
    let pixels = |length: f32| (length * scale - 0.01).ceil().max(1.0) as u32;
    (pixels(size.width), pixels(size.height))
}
