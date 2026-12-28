//! `Engine` implementation backed by MuPDF.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use mupdf::pdf::{PdfDocument, PdfObject};
use mupdf::text_page::{SearchHitResponse, TextBlockType, TextCharFlags, TextPageFlags};
use mupdf::{
    Colorspace, DestinationKind, Device, DisplayList, IRect, Matrix, MetadataName, Pixmap,
};

use crate::annotation::{Annotation, Field, Removed, StampContent};
use crate::engine::{
    Base, Bitmap, CropBox, Document, Engine, Error, ExportOptions, Lifted, Link, LinkTarget,
    Metadata, OutlineItem, PageDisplay, RemovedPage, Result, SearchHit,
};
use crate::geometry::{PixelRect, Point, Quad, Rect, Size};
use crate::text::{TextChar, TextLayout, TextLine};
use crate::{mupdf_annotations, mupdf_pages, tex_fonts};

const MAX_SEARCH_QUADS: usize = 10_000;

pub(crate) fn engine_error(error: mupdf::Error) -> Error {
    Error::Engine(error.to_string())
}

pub struct MupdfEngine;

impl Engine for MupdfEngine {
    fn open(&self, path: &Path) -> Result<Box<dyn Document>> {
        crate::fonts::install();
        if let Some(document) = crate::readers::open(path)? {
            return Ok(document);
        }
        // Saving replaces the file, which Windows refuses while it is open,
        // so there MuPDF gets the file's contents rather than the file.
        #[cfg(windows)]
        let document = {
            let bytes = std::fs::read(path).map_err(|error| Error::Open(error.to_string()))?;
            PdfDocument::from_bytes(&bytes)
        };
        #[cfg(not(windows))]
        let (opened, document) = (Opened::new(path), PdfDocument::open(path.as_os_str()));
        let document = document.map_err(|error| Error::Open(error.to_string()))?;
        #[cfg_attr(windows, allow(unused_mut))]
        let mut document = MupdfDocument::new(document);
        #[cfg(not(windows))]
        {
            document.opened = opened;
        }
        Ok(Box::new(document))
    }

    fn open_bytes(&self, bytes: &[u8]) -> Result<Box<dyn Document>> {
        let document = PdfDocument::from_bytes(bytes);
        let document = document.map_err(|error| Error::Open(error.to_string()))?;
        Ok(Box::new(MupdfDocument::new(document)))
    }
}

/// The file MuPDF reads from as it goes, and how it looked at first. The
/// status time says nothing here: a rename or new permissions change it too.
#[cfg(not(windows))]
struct Opened {
    file: std::fs::File,
    look: (u64, Option<std::time::SystemTime>),
    /// The end of the file, no further back than its last table of objects.
    /// It says where the rest is, so it only stays if the rest does.
    tail: Vec<u8>,
}

#[cfg(not(windows))]
impl Opened {
    const TAIL: u64 = 4096;

    fn new(path: &Path) -> Option<Self> {
        let file = std::fs::File::open(path).ok()?;
        let look = Self::look(&file)?;
        let mut tail = Self::end(&file, look.0, Self::TAIL)?;
        if let Some(table) = Self::table(&tail)
            && let Some(length) = look.0.checked_sub(table)
        {
            let extra = tail.len().saturating_sub(usize::try_from(length).ok()?);
            tail.drain(..extra);
        }
        Some(Self { file, look, tail })
    }

    fn look(file: &std::fs::File) -> Option<(u64, Option<std::time::SystemTime>)> {
        let metadata = file.metadata().ok()?;
        Some((metadata.len(), metadata.modified().ok()))
    }

    /// Where the last table of objects starts.
    fn table(tail: &[u8]) -> Option<u64> {
        const KEY: &[u8] = b"startxref";
        let at = tail.windows(KEY.len()).rposition(|part| part == KEY)?;
        let digits = tail[at + KEY.len()..].trim_ascii_start();
        let length = digits.iter().take_while(|byte| byte.is_ascii_digit());
        std::str::from_utf8(&digits[..length.count()])
            .ok()?
            .parse()
            .ok()
    }

    /// The last bytes before `end`, up to `length` of them.
    fn end(file: &std::fs::File, end: u64, length: u64) -> Option<Vec<u8>> {
        use std::os::unix::fs::FileExt;
        let start = end.saturating_sub(length);
        let mut tail = vec![0; usize::try_from(end - start).ok()?];
        file.read_exact_at(&mut tail, start).ok()?;
        Some(tail)
    }

    fn base(&self) -> Base {
        if Self::look(&self.file) == Some(self.look) {
            Base::Untouched
        } else if Self::end(&self.file, self.look.0, self.tail.len() as u64).as_ref()
            == Some(&self.tail)
        {
            Base::Continued
        } else {
            Base::Lost
        }
    }
}

struct MupdfDocument {
    document: PdfDocument,
    /// Set by redaction: the next save must rewrite the whole file, so the
    /// removed content does not survive in an earlier revision.
    rewrite: bool,
    #[cfg(not(windows))]
    opened: Option<Opened>,
    /// The page and id of the annotation being dragged, and a copy of the
    /// page with it alone, which each step of the drag changes.
    draft: Option<(usize, String, PdfDocument)>,
}

impl MupdfDocument {
    fn new(document: PdfDocument) -> Self {
        Self {
            document,
            rewrite: false,
            #[cfg(not(windows))]
            opened: None,
            draft: None,
        }
    }

    fn load_pdf_page(&self, index: usize) -> Result<mupdf::pdf::PdfPage> {
        if index >= self.page_count()? {
            return Err(Error::PageOutOfRange(index));
        }
        self.document
            .load_pdf_page(index as i32)
            .map_err(engine_error)
    }

    fn load_page(&self, index: usize) -> Result<mupdf::Page> {
        if index >= self.page_count()? {
            return Err(Error::PageOutOfRange(index));
        }
        self.document.load_page(index as i32).map_err(engine_error)
    }

    /// Converts a destination to a target in top-left page space. MuPDF
    /// already moves each page's crop box origin to (0, 0), so destination
    /// coordinates need no per-page offset.
    fn target(&self, dest: Option<mupdf::link::LinkDestination>, uri: &str) -> Option<LinkTarget> {
        match dest {
            Some(dest) => {
                let index = dest.loc.page_number as usize;
                let point = match dest.kind {
                    DestinationKind::XYZ { left, top, .. } => {
                        Some(Point::new(left.unwrap_or(0.0), top.unwrap_or(0.0)))
                    }
                    DestinationKind::FitH { top: Some(top) }
                    | DestinationKind::FitBH { top: Some(top) } => Some(Point::new(0.0, top)),
                    _ => None,
                };
                Some(LinkTarget::Page { index, point })
            }
            None if !uri.is_empty() => Some(LinkTarget::Uri(uri.to_owned())),
            None => None,
        }
    }

    fn outline_items(&self, items: Vec<mupdf::Outline>) -> Vec<OutlineItem> {
        items
            .into_iter()
            .map(|item| OutlineItem {
                target: self.target(item.dest, item.uri.as_deref().unwrap_or_default()),
                title: item.title,
                children: self.outline_items(item.down),
            })
            .collect()
    }
}

impl Document for MupdfDocument {
    fn needs_password(&self) -> bool {
        self.document.needs_password().unwrap_or(false)
    }

    fn authenticate(&mut self, password: &str) -> bool {
        self.document.authenticate(password).unwrap_or(false)
    }

    fn page_count(&self) -> Result<usize> {
        self.document
            .page_count()
            .map(|count| count.max(0) as usize)
            .map_err(engine_error)
    }

    fn page_size(&self, index: usize) -> Result<Size> {
        let bounds = self.load_page(index)?.bounds().map_err(engine_error)?;
        Ok(Size::new(bounds.width(), bounds.height()))
    }

    /// Reads sizes from the page dictionaries instead of loading each page,
    /// which matters for documents with thousands of pages.
    fn page_sizes(&self) -> Result<Vec<Size>> {
        (0..self.page_count()?)
            .map(|index| {
                let fast = self
                    .document
                    .find_page(index as i32)
                    .ok()
                    .and_then(|page| page_dictionary_size(&page));
                match fast {
                    Some(size) => Ok(size),
                    None => self.page_size(index),
                }
            })
            .collect()
    }

    fn page_label(&self, index: usize) -> Option<String> {
        self.document
            .page_label(index)
            .ok()
            .filter(|label| !label.is_empty())
    }

    fn title(&self) -> Option<String> {
        self.document
            .metadata(MetadataName::Title)
            .ok()
            .map(|title| title.trim().to_owned())
            .filter(|title| !title.is_empty())
    }

    fn metadata(&self) -> Metadata {
        let read = |name: MetadataName| {
            self.document
                .metadata(name)
                .map(|value| value.trim().to_owned())
                .unwrap_or_default()
        };
        Metadata {
            title: read(MetadataName::Title),
            author: read(MetadataName::Author),
            subject: read(MetadataName::Subject),
            keywords: read(MetadataName::Keywords),
            creator: read(MetadataName::Creator),
            producer: read(MetadataName::Producer),
            created: read(MetadataName::CreationDate),
            modified: read(MetadataName::ModDate),
            format: read(MetadataName::Format),
            encryption: read(MetadataName::Encryption),
        }
    }

    fn outline(&self) -> Result<Vec<OutlineItem>> {
        let outlines = self.document.outlines().map_err(engine_error)?;
        Ok(self.outline_items(outlines))
    }

    fn has_outline(&self) -> bool {
        let first = || {
            self.document
                .catalog()
                .ok()?
                .get_dict("Outlines")
                .ok()??
                .get_dict("First")
                .ok()?
        };
        first().is_some_and(|item| item.is_dict().unwrap_or(false))
    }

    fn links(&self, index: usize) -> Result<Vec<Link>> {
        let page = self.load_page(index)?;
        let origin = page.bounds().map_err(engine_error)?;
        let links = page.links().map_err(engine_error)?;
        Ok(links
            .filter_map(|link| {
                let target = self.target(link.dest, &link.uri)?;
                let bounds = offset_rect(link.bounds, origin);
                Some(Link { bounds, target })
            })
            .collect())
    }

    fn display(&self, index: usize) -> Result<Arc<dyn PageDisplay>> {
        let page = self.load_page(index)?;
        let bounds = page.bounds().map_err(engine_error)?;
        let list = page.to_display_list(true).map_err(engine_error)?;
        Ok(Arc::new(MupdfPage {
            list,
            bounds,
            transparent: false,
        }))
    }

    fn annotations(&self, page: usize) -> Result<Vec<Annotation>> {
        mupdf_annotations::read_annotations(&self.load_pdf_page(page)?)
    }

    fn add_annotation(
        &mut self,
        page: usize,
        annotation: &Annotation,
        content: Option<&StampContent>,
    ) -> Result<()> {
        let mut pdf_page = self.load_pdf_page(page)?;
        mupdf_annotations::add_annotation(&mut self.document, &mut pdf_page, annotation, content)?;
        pdf_page.update().map_err(engine_error)?;
        Ok(())
    }

    fn update_annotation(
        &mut self,
        page: usize,
        annotation: &Annotation,
        content: Option<&StampContent>,
    ) -> Result<()> {
        let mut pdf_page = self.load_pdf_page(page)?;
        mupdf_annotations::update_annotation(
            &mut self.document,
            &mut pdf_page,
            annotation,
            content,
        )?;
        pdf_page.update().map_err(engine_error)?;
        Ok(())
    }

    fn remove_annotation(&mut self, page: usize, id: &str) -> Result<Removed> {
        let mut pdf_page = self.load_pdf_page(page)?;
        let removed = mupdf_annotations::remove_annotation(&mut pdf_page, id)?;
        pdf_page.update().map_err(engine_error)?;
        Ok(removed)
    }

    fn restore_annotation(&mut self, page: usize, removed: &Removed) -> Result<()> {
        {
            let mut pdf_page = self.load_pdf_page(page)?;
            mupdf_annotations::restore_annotation(&self.document, &mut pdf_page, removed)?;
        }
        // Loading the page again picks up the restored entry.
        self.load_pdf_page(page)?.update().map_err(engine_error)?;
        Ok(())
    }

    fn fields(&self, page: usize) -> Result<Vec<Field>> {
        mupdf_annotations::read_fields(&self.load_pdf_page(page)?)
    }

    fn set_field(&mut self, page: usize, id: i32, value: &str) -> Result<()> {
        let pdf_page = self.load_pdf_page(page)?;
        mupdf_annotations::set_field(&mut self.document, &pdf_page, id, value)
    }

    fn has_changes(&self) -> bool {
        self.document.has_unsaved_changes()
    }

    fn is_sound(&self) -> bool {
        !self.rewrite && self.document.can_be_saved_incrementally()
    }

    #[cfg(not(windows))]
    fn base(&self) -> Base {
        self.opened.as_ref().map_or(Base::Untouched, Opened::base)
    }

    fn save(&mut self) -> Result<Vec<u8>> {
        let mut options = mupdf::pdf::PdfWriteOptions::default();
        if self.rewrite {
            options
                .set_garbage_level(3)
                .set_compress(true)
                .set_encryption(mupdf::pdf::Encryption::Keep);
        } else if self.document.can_be_saved_incrementally() {
            options.set_incremental(true);
        } else {
            options.set_garbage_level(1);
        }
        let mut bytes = Vec::new();
        self.document
            .write_to_with_options(&mut bytes, options)
            .map_err(engine_error)?;
        Ok(bytes)
    }

    fn rotate_page(&mut self, page: usize, quarter_turns: i32) -> Result<()> {
        mupdf_pages::rotate_page(&self.document, page, quarter_turns)
    }

    fn remove_page(&mut self, page: usize) -> Result<RemovedPage> {
        mupdf_pages::remove_page(&mut self.document, page)
    }

    fn restore_page(&mut self, at: usize, removed: &RemovedPage) -> Result<()> {
        mupdf_pages::restore_page(&mut self.document, at, removed)
    }

    fn move_page(&mut self, from: usize, to: usize) -> Result<()> {
        mupdf_pages::move_page(&mut self.document, from, to)
    }

    fn insert_blank_page(&mut self, at: usize, size: Size) -> Result<()> {
        mupdf_pages::insert_blank_page(&mut self.document, at, size)
    }

    fn insert_document(&mut self, at: usize, bytes: &[u8]) -> Result<usize> {
        mupdf_pages::insert_document(&mut self.document, at, bytes)
    }

    fn extract_pages(&self, pages: &[usize]) -> Result<Vec<u8>> {
        mupdf_pages::extract_pages(&self.document, pages)
    }

    fn crop_page(&mut self, page: usize, rect: Rect) -> Result<CropBox> {
        mupdf_pages::crop_page(&self.document, page, rect)
    }

    fn set_crop_box(&mut self, page: usize, crop: &CropBox) -> Result<CropBox> {
        mupdf_pages::set_crop_box(&self.document, page, crop)
    }

    fn apply_redactions(&mut self) -> Result<usize> {
        let applied = mupdf_pages::apply_redactions(&self.document)?;
        if applied > 0 {
            self.rewrite = true;
        }
        Ok(applied)
    }

    fn export(&mut self, options: &ExportOptions) -> Result<Vec<u8>> {
        mupdf_pages::export(&self.document, options)
    }

    fn lift_annotation(&self, page: usize, id: &str) -> Result<Lifted> {
        let (without, alone) = mupdf_pages::lift(&self.document, page, id)?;
        Ok(Lifted {
            without: first_page_display(without, false)?,
            alone: first_page_display(alone, true)?,
        })
    }

    fn draft_annotation(
        &mut self,
        page: usize,
        annotation: &Annotation,
        fresh: bool,
    ) -> Result<Arc<dyn PageDisplay>> {
        let kept = matches!(&self.draft, Some((on, id, _)) if *on == page && *id == annotation.id);
        if fresh || !kept {
            let copy = mupdf_pages::alone(&self.document, page, &annotation.id)?;
            self.draft = Some((page, annotation.id.clone(), copy));
        }
        let Some((_, _, copy)) = self.draft.as_mut() else {
            return Err(Error::Engine("no draft".into()));
        };
        let mut pdf_page = copy.load_pdf_page(0).map_err(engine_error)?;
        mupdf_annotations::update_annotation(copy, &mut pdf_page, annotation, None)?;
        pdf_page.update().map_err(engine_error)?;
        page_display(copy, true)
    }

    fn annotation_layer(&self, page: usize) -> Result<Arc<dyn PageDisplay>> {
        first_page_display(mupdf_pages::annotations_alone(&self.document, page)?, true)
    }
}

fn first_page_display(document: PdfDocument, transparent: bool) -> Result<Arc<dyn PageDisplay>> {
    page_display(&document, transparent)
}

/// The first page of `document`, to render.
pub(crate) fn page_display(
    document: &PdfDocument,
    transparent: bool,
) -> Result<Arc<dyn PageDisplay>> {
    let page = document.load_page(0).map_err(engine_error)?;
    let bounds = page.bounds().map_err(engine_error)?;
    let list = page.to_display_list(true).map_err(engine_error)?;
    Ok(Arc::new(MupdfPage {
        list,
        bounds,
        transparent,
    }))
}

/// A page of any document MuPDF reads.
pub(crate) fn document_page_display(
    document: &mupdf::Document,
    page: usize,
) -> Result<Arc<dyn PageDisplay>> {
    let page = document.load_page(page as i32).map_err(engine_error)?;
    let bounds = page.bounds().map_err(engine_error)?;
    let list = page.to_display_list(true).map_err(engine_error)?;
    Ok(Arc::new(MupdfPage {
        list,
        bounds,
        transparent: false,
    }))
}

struct MupdfPage {
    list: DisplayList,
    bounds: mupdf::Rect,
    /// Renders on a transparent background instead of white paper.
    transparent: bool,
}

fn offset_rect(rect: mupdf::Rect, origin: mupdf::Rect) -> Rect {
    Rect::new(
        rect.x0 - origin.x0,
        rect.y0 - origin.y0,
        rect.x1 - origin.x0,
        rect.y1 - origin.y0,
    )
}

fn offset_quad(quad: mupdf::Quad, origin: &mupdf::Rect) -> Quad {
    let point = |point: mupdf::Point| Point::new(point.x - origin.x0, point.y - origin.y0);
    Quad {
        ul: point(quad.ul),
        ur: point(quad.ur),
        ll: point(quad.ll),
        lr: point(quad.lr),
    }
}

/// Marks that fonts draw in sizes of their own, up to many times the
/// height of a line.
const STRETCHED: &str = "∑∏∐∫∬∭∮⋂⋃⋀⋁⨄⨆⨀⨁⨂√⎛⎜⎝⎞⎟⎠⎡⎢⎣⎤⎥⎦⎧⎨⎩⎫⎬⎭⎪⎮";

const BRACKETS: &str = "()[]{}⟨⟩|‖∥";

/// How far a character's box reaches above and below its baseline.
fn reach(char: &TextChar) -> (f32, f32) {
    let quad = &char.quad;
    let (x, y) = (quad.ul.x - quad.ll.x, quad.ul.y - quad.ll.y);
    let height = x.hypot(y);
    if height <= 0.0 {
        return (0.0, 0.0);
    }
    let up =
        |point: Point| ((point.x - char.origin.x) * x + (point.y - char.origin.y) * y) / height;
    (up(quad.ul), -up(quad.ll))
}

/// A letter of a font made of parts for equations, such as TeX's cmex10,
/// which hang from the baseline and often go by the names of letters.
fn hangs(char: &TextChar) -> bool {
    let (above, below) = reach(char);
    above < char.size * 0.3 && below > char.size * 0.45
}

fn may_be_tall(char: &TextChar) -> bool {
    let (above, below) = reach(char);
    hangs(char)
        || STRETCHED.contains(char.character)
        || above + below > char.size * 1.6
            && !char.character.is_alphanumeric()
            && !char.character.is_whitespace()
}

/// Whether a page has brackets in several shapes, as fonts for mathematics
/// have them: the box such a font states is the same for the tall ones, but
/// they are wider.
fn grows_brackets(text: &TextLayout) -> bool {
    let (mut least, mut most) = (f32::MAX, 0.0f32);
    for char in text.lines.iter().flat_map(|line| &line.chars) {
        if matches!(char.character, '(' | '{' | '[') && char.size > 0.0 {
            let quad = &char.quad;
            let width = (quad.ur.x - quad.ul.x).hypot(quad.ur.y - quad.ul.y) / char.size;
            (least, most) = (least.min(width), most.max(width));
        }
    }
    most > least * 1.12
}

/// Gives the letters taller than a line the boxes of their ink, which are
/// in `ink`, and those without a name the one found there: the same
/// letters, though perhaps on other lines.
fn mark_tall(text: &mut TextLayout, ink: &TextLayout) {
    let place = |char: &TextChar| (char.origin.x.to_bits(), char.origin.y.to_bits());
    let all = || ink.lines.iter().flat_map(|line| &line.chars);
    let inked: HashMap<(u32, u32), &TextChar> = (all().filter(|char| char.character != ' '))
        .map(|char| (place(char), char))
        .collect();
    let nameless = (text.lines.iter_mut().flat_map(|line| &mut line.chars))
        .filter(|char| char.character == char::REPLACEMENT_CHARACTER);
    for char in nameless {
        if let Some(ink) = inked.get(&place(char)) {
            char.character = ink.character;
        }
    }
    let mut tall = Vec::new();
    for (at, line) in text.lines.iter().enumerate() {
        for (index, char) in line.chars.iter().enumerate() {
            if (may_be_tall(char) || BRACKETS.contains(char.character))
                && let Some(ink) = inked.get(&place(char))
            {
                let (above, below) = reach(ink);
                let part = matches!(char.character, '⎛'..='⎮');
                if part || above + below > char.size * 1.2 || below > char.size * 0.45 {
                    tall.push((at, index, ink.quad));
                }
            }
        }
    }
    // When most letters are, it is the font that states its size wrongly.
    let count = all().count();
    if tall.len() * 2 >= count && count >= 8 {
        return;
    }
    for (at, index, quad) in tall {
        let char = &mut text.lines[at].chars[index];
        if hangs(char)
            && let Some(sign) = tex_fonts::hanging(char.character)
        {
            char.character = sign;
        }
        (char.quad, char.tall) = (quad, true);
    }
}

/// The character a font names, or the one a math font of TeX is known to
/// have in that place.
fn character(char: &mupdf::text_page::TextChar) -> Option<char> {
    let flags = char.flags();
    // A space that MuPDF adds takes the flags of the letter after it.
    let plain = char.char()?;
    if let Some(sign) = tex_fonts::private(plain) {
        return Some(sign);
    }
    if !flags.contains(TextCharFlags::UNICODE_IS_CID) || flags.contains(TextCharFlags::SYNTHETIC) {
        return Some(plain);
    }
    let known = (char.font()).and_then(|font| tex_fonts::character(font.name(), plain.into()));
    Some(known.unwrap_or(char::REPLACEMENT_CHARACTER))
}

/// The sign of a root that KaTeX draws on a web page as a picture, with a
/// line far longer than the page that is cut off where the root ends.
fn root_sign(bar: &Rect, lines: &[TextLine]) -> Option<TextLine> {
    let letters = lines.iter().flat_map(|line| &line.chars);
    let covered = letters
        .filter(|char| {
            let rect = char.quad.bounds();
            let (right, down) = (rect.x0 - bar.x0, char.origin.y - bar.y1);
            right.abs() < char.size * 0.5 && down > 0.0 && down < char.size * 1.6
        })
        .min_by(|a, b| a.origin.y.total_cmp(&b.origin.y))?;
    let (size, origin) = (covered.size, covered.origin);
    let bounds = Rect::new(bar.x0 - size * 0.8, bar.y0, bar.x0, origin.y + size * 0.2);
    let point = Point::new;
    Some(TextLine {
        bounds,
        chars: vec![TextChar {
            character: '√',
            quad: Quad {
                ul: point(bounds.x0, bounds.y0),
                ur: point(bounds.x1, bounds.y0),
                ll: point(bounds.x0, bounds.y1),
                lr: point(bounds.x1, bounds.y1),
            },
            origin: point(bounds.x0, origin.y),
            size,
            tall: false,
        }],
    })
}

/// What sets letters on the page apart from hidden ones.
const DRAWN: TextCharFlags = TextCharFlags::FILLED
    .union(TextCharFlags::STROKED)
    .union(TextCharFlags::CLIPPED);

/// The thickest line that may be the bar of a fraction, and the shortest.
const RULE: (f32, f32) = (2.5, 2.0);

impl MupdfPage {
    fn visit_matches(&self, needle: &str, visit: impl FnMut(&[mupdf::Quad])) -> Result<()> {
        if needle.trim().is_empty() {
            return Ok(());
        }
        // MuPDF marks line-end hyphens during text extraction. Keep them
        // searchable when explicitly typed, and don't splice numeric ranges.
        let flags = if needle.chars().any(char::is_alphabetic)
            && !needle.contains(['-', '\u{ad}', '\u{2010}', '\u{2011}'])
        {
            TextPageFlags::DEHYPHENATE
        } else {
            TextPageFlags::empty()
        };
        let page = self.list.to_text_page(flags).map_err(engine_error)?;
        // Keep the original per-page limit, without returning half a word.
        let mut state = (MAX_SEARCH_QUADS, visit);
        page.search_cb(needle, &mut state, |(left, visit), quads| {
            if quads.len() > *left {
                *left = 0;
                return SearchHitResponse::AbortSearch;
            }
            *left -= quads.len();
            visit(quads);
            SearchHitResponse::ContinueSearch
        })
        .map_err(engine_error)?;
        Ok(())
    }

    fn text_layout(&self, flags: TextPageFlags) -> Result<TextLayout> {
        let page = self.list.to_text_page(flags).map_err(engine_error)?;
        let mut lines = Vec::new();
        let mut rules = Vec::new();
        let mut endless = Vec::new();
        let (mut drawn, mut hidden) = (0, 0);
        for block in page.blocks() {
            if block.r#type() == TextBlockType::Vector {
                let rect = offset_rect(block.bounds(), self.bounds);
                let (width, height) = (rect.width(), rect.height());
                if width > self.bounds.width() * 2.0 && height <= RULE.0 {
                    endless.push(rect);
                } else if width.min(height) <= RULE.0 && width.max(height) >= RULE.1 {
                    rules.push(rect);
                }
            }
            for line in block.lines() {
                let chars: Vec<TextChar> = line
                    .chars()
                    .filter_map(|char| {
                        let origin = char.origin();
                        if char.flags().intersects(DRAWN) {
                            drawn += 1;
                        } else {
                            hidden += 1;
                        }
                        Some(TextChar {
                            character: character(&char)?,
                            quad: offset_quad(char.quad(), &self.bounds),
                            origin: Point::new(
                                origin.x - self.bounds.x0,
                                origin.y - self.bounds.y0,
                            ),
                            size: char.size(),
                            tall: false,
                        })
                    })
                    .collect();
                if !chars.is_empty() {
                    lines.push(TextLine {
                        bounds: offset_rect(line.bounds(), self.bounds),
                        chars,
                    });
                }
            }
        }
        for bar in endless {
            lines.extend(root_sign(&bar, &lines));
        }
        Ok(TextLayout {
            lines,
            rules,
            scanned: hidden > drawn,
        })
    }
}

impl PageDisplay for MupdfPage {
    fn size(&self) -> Size {
        Size::new(self.bounds.width(), self.bounds.height())
    }

    fn render(&self, scale: f32, area: PixelRect) -> Result<Bitmap> {
        let mut ctm = Matrix::new_translate(-self.bounds.x0, -self.bounds.y0);
        ctm.concat(Matrix::new_scale(scale, scale));
        let rect = IRect {
            x0: area.x,
            y0: area.y,
            x1: area.x + area.width as i32,
            y1: area.y + area.height as i32,
        };
        let mut pixmap = Pixmap::new_with_rect(&Colorspace::device_rgb(), rect, self.transparent)
            .map_err(engine_error)?;
        if self.transparent {
            pixmap.clear().map_err(engine_error)?;
        } else {
            pixmap.clear_with(0xff).map_err(engine_error)?;
        }
        {
            let device = Device::from_pixmap(&pixmap).map_err(engine_error)?;
            let clip = mupdf::Rect::new(
                rect.x0 as f32,
                rect.y0 as f32,
                rect.x1 as f32,
                rect.y1 as f32,
            );
            self.list.run(&device, &ctm, clip).map_err(engine_error)?;
        }
        if self.transparent {
            return Ok(premultiplied_to_rgba(&pixmap, area.width, area.height));
        }
        Ok(rgb_to_rgba(&pixmap, area.width, area.height))
    }

    fn text(&self) -> Result<TextLayout> {
        let mut text = self.text_layout(TextPageFlags::COLLECT_VECTORS)?;
        let mut chars = text.lines.iter().flat_map(|line| &line.chars);
        let unnamed = |char: &TextChar| char.character == char::REPLACEMENT_CHARACTER;
        if chars.any(|char| unnamed(char) || may_be_tall(char)) || grows_brackets(&text) {
            let flags = TextPageFlags::ACCURATE_BBOXES | TextPageFlags::USE_CID_FOR_UNKNOWN_UNICODE;
            let ink = self.text_layout(flags)?;
            mark_tall(&mut text, &ink);
        }
        Ok(text)
    }

    fn search(&self, needle: &str) -> Result<Vec<Quad>> {
        let mut hits = Vec::new();
        self.visit_matches(needle, |quads| {
            hits.extend(quads.iter().map(|q| offset_quad(q.clone(), &self.bounds)));
        })?;
        Ok(hits)
    }

    fn search_hits(&self, needle: &str) -> Result<Vec<SearchHit>> {
        let mut hits = Vec::new();
        let rect = |q: &mupdf::Quad| offset_quad(q.clone(), &self.bounds).bounds();
        self.visit_matches(needle, |quads| {
            if let Some((first, rest)) = quads.split_first() {
                hits.push(SearchHit {
                    first: rect(first),
                    rest: rest.iter().map(rect).collect(),
                });
            }
        })?;
        Ok(hits)
    }
}

fn dictionary_rect(page: &PdfObject, key: &str) -> Option<Rect> {
    let array = page.get_dict_inheritable(key).ok()??;
    if !array.is_array().ok()? || array.len().ok()? != 4 {
        return None;
    }
    let value = |index: i32| {
        array
            .get_array(index)
            .ok()?
            .and_then(|number| number.as_float().ok())
    };
    let (a, b, c, d) = (value(0)?, value(1)?, value(2)?, value(3)?);
    let rect = Rect::new(a.min(c), b.min(d), a.max(c), b.max(d));
    (rect.width() > 0.0 && rect.height() > 0.0).then_some(rect)
}

/// The size MuPDF would report for a page: the crop box within the media
/// box, scaled by UserUnit and rotated.
fn page_dictionary_size(page: &PdfObject) -> Option<Size> {
    let media = dictionary_rect(page, "MediaBox")?;
    let visible = match dictionary_rect(page, "CropBox") {
        Some(crop) => Rect::new(
            media.x0.max(crop.x0),
            media.y0.max(crop.y0),
            media.x1.min(crop.x1),
            media.y1.min(crop.y1),
        ),
        None => media,
    };
    if visible.width() <= 0.0 || visible.height() <= 0.0 {
        return None;
    }
    let user_unit = page
        .get_dict("UserUnit")
        .ok()
        .flatten()
        .and_then(|unit| unit.as_float().ok())
        .filter(|unit| *unit > 0.0)
        .unwrap_or(1.0);
    let rotate = page
        .get_dict_inheritable("Rotate")
        .ok()
        .flatten()
        .and_then(|rotate| rotate.as_int().ok())
        .unwrap_or(0);
    let (width, height) = (visible.width() * user_unit, visible.height() * user_unit);
    // Snap to a quarter turn, as MuPDF does.
    let quarter_turns = (rotate.rem_euclid(360) + 45) / 90;
    Some(if quarter_turns % 2 == 1 {
        Size::new(height, width)
    } else {
        Size::new(width, height)
    })
}

/// A pixmap with premultiplied alpha, as MuPDF draws them, to straight
/// RGBA.
fn premultiplied_to_rgba(pixmap: &Pixmap, width: u32, height: u32) -> Bitmap {
    let stride = pixmap.stride() as usize;
    let samples = pixmap.samples();
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for row in 0..height as usize {
        let start = row * stride;
        let (row_pixels, _) = samples[start..start + width as usize * 4].as_chunks::<4>();
        for [red, green, blue, alpha] in row_pixels {
            let straight = |channel: u8| {
                if *alpha == 0 {
                    0
                } else {
                    ((u32::from(channel) * 255 + u32::from(*alpha) / 2) / u32::from(*alpha))
                        .min(255) as u8
                }
            };
            pixels.extend_from_slice(&[straight(*red), straight(*green), straight(*blue), *alpha]);
        }
    }
    Bitmap {
        width,
        height,
        pixels,
    }
}

fn rgb_to_rgba(pixmap: &Pixmap, width: u32, height: u32) -> Bitmap {
    let (from, to) = (width as usize * 3, width as usize * 4);
    let mut pixels = vec![0xff; to * height as usize];
    let rows = pixmap.samples().chunks(pixmap.stride().max(1) as usize);
    for (row, out) in rows.zip(pixels.chunks_exact_mut(to.max(1))) {
        opaque(&row[..from], out);
    }
    Bitmap {
        width,
        height,
        pixels,
    }
}

/// Copies a row of RGB pixels to one of RGBA pixels, four at a time, which
/// takes a fraction of the time that one by one does.
fn opaque(row: &[u8], out: &mut [u8]) {
    const OPAQUE: u32 = 0xff00_0000;
    let (fours, rest) = row.as_chunks::<12>();
    let (out, last) = out.split_at_mut(fours.len() * 16);
    for (four, out) in fours.iter().zip(out.as_chunks_mut::<16>().0) {
        let [a, b, c] = [0, 4, 8]
            .map(|at| u32::from_le_bytes([four[at], four[at + 1], four[at + 2], four[at + 3]]));
        let pixels = [a, a >> 24 | b << 8, b >> 16 | c << 16, c >> 8];
        for (pixel, out) in pixels.iter().zip(out.as_chunks_mut::<4>().0) {
            *out = (pixel | OPAQUE).to_le_bytes();
        }
    }
    let rest = rest.as_chunks::<3>().0.iter();
    for (pixel, out) in rest.zip(last.as_chunks_mut::<4>().0) {
        out[..3].copy_from_slice(pixel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_of_any_width_turn_opaque() {
        for width in 0..14u8 {
            let row: Vec<u8> = (0..width * 3).map(|value| value * 6).collect();
            let mut out = vec![0xff; usize::from(width) * 4];
            opaque(&row, &mut out);
            let (pixels, _) = row.as_chunks::<3>();
            let expected: Vec<u8> = (pixels.iter())
                .flat_map(|[red, green, blue]| [*red, *green, *blue, 0xff])
                .collect();
            assert_eq!(out, expected);
        }
    }
}
