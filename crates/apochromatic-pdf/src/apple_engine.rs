//! Keynote and Pages documents, whose pages are made as they are looked at.

use std::fs::File;
use std::io::Cursor;
use std::iter::Peekable;
use std::path::Path;
use std::time::Duration;

use apochromatic_office::{AppleDocument, Properties};
use mupdf::pdf::PdfDocument;

use crate::engine::{Document, Error, Growth, LinkTarget, OutlineItem, Result, page_pixels};
use crate::geometry::PixelRect;
use crate::made_pages::{MadeDocument, MadePage, PageSource, guard};
use crate::mupdf_engine::page_display;
use crate::office_engine::links;

/// The longest side of a picture made of a PDF inside a document.
const MAX_SIDE: f32 = 2400.0;
/// How long pages are counted before other work gets its turn.
const SLICE: Duration = Duration::from_millis(4);

impl PageSource for AppleDocument {
    fn format(&self) -> &str {
        AppleDocument::format(self)
    }

    fn count(&self) -> usize {
        self.page_count()
    }

    fn size(&self, page: usize) -> (f32, f32) {
        self.page_size(page)
    }

    fn page(&self, page: usize) -> apochromatic_office::Result<MadePage> {
        let made = AppleDocument::page(self, page)?;
        Ok(MadePage {
            pdf: made.pdf,
            links: links(&made.links, self.page_count()),
            settled: true,
        })
    }

    fn pdf(&self, pages: &[usize]) -> apochromatic_office::Result<Vec<u8>> {
        AppleDocument::pdf(self, pages)
    }

    fn properties(&self) -> Properties {
        Properties {
            application: AppleDocument::format(self).to_owned(),
            ..Properties::default()
        }
    }

    fn outline(&self) -> Vec<OutlineItem> {
        nested(&mut AppleDocument::outline(self).into_iter().peekable(), 0)
    }

    fn label(&self, page: usize) -> Option<String> {
        AppleDocument::label(self, page)
    }

    fn grow(&mut self) -> Growth {
        if AppleDocument::grow(self, SLICE) {
            Growth::More
        } else {
            Growth::Finished
        }
    }
}

/// Headings under the ones above them, of those deeper than `above`.
fn nested(
    rest: &mut Peekable<impl Iterator<Item = (u8, String, usize)>>,
    above: u8,
) -> Vec<OutlineItem> {
    let mut items = Vec::new();
    while let Some((level, title, index)) = rest.next_if(|(level, ..)| *level > above) {
        items.push(OutlineItem {
            title,
            target: Some(LinkTarget::Page { index, point: None }),
            children: nested(rest, level),
        });
    }
    items
}

/// The first page of a PDF as a picture with a transparent background.
fn picture_of(pdf: &[u8]) -> Option<Vec<u8>> {
    let document = PdfDocument::from_bytes(pdf).ok()?;
    let display = page_display(&document, true).ok()?;
    let size = display.size();
    let longest = size.width.max(size.height);
    if !(longest.is_finite() && longest > 0.0) {
        return None;
    }
    let scale = (MAX_SIDE / longest).min(3.0);
    let (width, height) = page_pixels(size, scale);
    let area = PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    };
    let bitmap = display.render(scale, area).ok()?;
    let picture = image::RgbaImage::from_raw(bitmap.width, bitmap.height, bitmap.pixels)?;
    let mut out = Cursor::new(Vec::new());
    picture.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// Opens `path` as a document of Apple's, or returns `None` when it is not
/// one. Only the parts looked at are read from the disk.
pub(crate) fn open_apple(path: &Path, head: &[u8]) -> Result<Option<Box<dyn Document>>> {
    if !head.starts_with(b"PK\x03\x04") {
        return Ok(None);
    }
    let named = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["key", "pages", "numbers"]
                .iter()
                .any(|own| own.eq_ignore_ascii_case(extension))
        });
    // Other archives are not opened for nothing.
    let holds = |name: &[u8]| head.windows(name.len()).any(|window| window == name);
    if !named
        && ![&b".iwa"[..], b"index.apxl", b"Index.zip"]
            .iter()
            .any(|name| holds(name))
    {
        return Ok(None);
    }
    let failed = |error: &dyn std::fmt::Display| Error::Open(error.to_string());
    let file = File::open(path).map_err(|error| failed(&error))?;
    let opened = guard(|| AppleDocument::open(file, crate::fonts::book(), Some(picture_of)))
        .ok_or_else(|| Error::Open("the document could not be read".into()))?;
    Ok(match opened.map_err(|error| failed(&error))? {
        Some(document) => Some(Box::new(MadeDocument::new(document)?)),
        None => None,
    })
}
