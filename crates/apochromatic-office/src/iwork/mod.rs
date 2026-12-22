//! Draws Keynote and Pages documents, with the same text layout, shapes,
//! charts and pages as presentations. `apochromatic-iwork` reads the files.

mod chart;
mod draw;
mod pages;
mod table;
mod text;

use std::collections::HashMap;
use std::fs::File;
use std::sync::Arc;
use std::time::{Duration, Instant};

use apochromatic_fonts::FontBook;
use apochromatic_iwork::lists::Numbering;
use apochromatic_iwork::{Deck, Document, model};

pub use draw::Convert;

use crate::color::Palette;
use crate::image::Pictures;
use crate::package::Relations;
use crate::pdf::{Canvas, Pdf};
use crate::slide::{Fonts, Link, Render, Slide, Target};
use crate::types::{Affine, Rect};
use crate::{Error, Result};

/// An open document. Its pages are drawn when asked for.
pub struct AppleDocument {
    package: Arc<apochromatic_iwork::Package>,
    /// Drawing takes a presentation's package; this one has nothing in it.
    empty: Arc<crate::package::Package>,
    fonts: Fonts,
    pictures: Arc<Pictures>,
    convert: Option<Convert>,
    content: Content,
}

enum Content {
    Text(Box<pages::Flow>),
    Deck(Box<Deck>),
    /// The picture of the first page that is kept with every document, for
    /// one that cannot be read, and its size.
    Preview(&'static str, f32, f32),
}

/// Room at the top of a page that is only a preview, for saying so.
const NOTICE: f32 = 26.0;
const NOTICE_TEXT: &str =
    "Only the preview picture saved in this document can be shown, not its content.";

/// An archive with nothing in it.
const EMPTY_ZIP: [u8; 22] = [
    b'P', b'K', 5, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

impl AppleDocument {
    /// Opens a file, or returns `None` when it is not one of these.
    /// `convert` turns a PDF inside it into a picture.
    pub fn open(
        file: File,
        fonts: Arc<FontBook>,
        convert: Option<Convert>,
    ) -> Result<Option<Self>> {
        let Ok(package) = apochromatic_iwork::Package::open(Box::new(file)) else {
            return Ok(None);
        };
        if !package.is_document() {
            return Ok(None);
        }
        let package = Arc::new(package);
        let content = match Document::open(&package) {
            Ok(Document::Keynote(deck)) => Content::Deck(Box::new(deck)),
            Ok(Document::Pages(pages)) => Content::Text(Box::new(pages::Flow::new(*pages))),
            Err(apochromatic_iwork::Error::Encrypted) => return Err(Error::Encrypted),
            other => {
                let why = match other {
                    Err(error) => error.to_string(),
                    _ => "the document has no pages".into(),
                };
                let (name, width, height) =
                    preview(&package, convert).ok_or(Error::Invalid(why))?;
                Content::Preview(name, width, height)
            }
        };
        let empty = Arc::new(crate::package::Package::open(EMPTY_ZIP.to_vec())?);
        Ok(Some(Self {
            fonts: Fonts::new(fonts, Arc::clone(&empty), HashMap::new()),
            empty,
            package,
            pictures: Arc::default(),
            convert,
            content,
        }))
    }

    pub fn format(&self) -> &'static str {
        match &self.content {
            Content::Deck(_) => "Keynote",
            Content::Text(_) => "Pages",
            Content::Preview(..) => "iWork, preview only",
        }
    }

    pub fn page_count(&self) -> usize {
        match &self.content {
            Content::Deck(deck) => deck.count(),
            Content::Text(flow) => flow.count(),
            Content::Preview(..) => 1,
        }
    }

    pub fn page_size(&self, _page: usize) -> (f32, f32) {
        match &self.content {
            Content::Deck(deck) => deck.size(),
            Content::Text(flow) => flow.size(),
            Content::Preview(_, width, height) => (*width, height + NOTICE),
        }
    }

    /// The number printed on a page, where it is not its position.
    pub fn label(&self, page: usize) -> Option<String> {
        match &self.content {
            Content::Text(flow) => flow.label(page),
            _ => None,
        }
    }

    /// The titles of slides or the headings of a text: how deep each is,
    /// its words and its page.
    pub fn outline(&self) -> Vec<(u8, String, usize)> {
        match &self.content {
            Content::Deck(deck) => (0..deck.count())
                .filter_map(|slide| Some((1, deck.title(slide)?, slide)))
                .collect(),
            Content::Text(flow) => flow
                .outline
                .iter()
                .map(|heading| (heading.level, heading.text.clone(), heading.page))
                .collect(),
            Content::Preview(..) => Vec::new(),
        }
    }

    /// Finds more pages of a text for about this long, and at least one. Returns whether there
    /// may be more still.
    pub fn grow(&mut self, budget: Duration) -> bool {
        let start = Instant::now();
        if !matches!(self.content, Content::Text(_)) {
            return false;
        }
        // Set aside meanwhile, as drawing borrows the rest.
        let aside = Content::Preview("", 0.0, 0.0);
        let Content::Text(mut flow) = std::mem::replace(&mut self.content, aside) else {
            return false;
        };
        while !flow.done {
            // Nothing drawn here is kept.
            let mut pdf = self.sheet();
            let mut links = Vec::new();
            let (width, height) = flow.size();
            let mut canvas = pdf.page(width, height);
            let none = HashMap::new();
            let mut painter = self.painter((&mut pdf, &mut canvas, &mut links), &none, 0);
            flow.grow(&mut painter);
            if start.elapsed() >= budget {
                break;
            }
        }
        let more = !flow.done;
        self.content = Content::Text(flow);
        more
    }

    fn sheet(&self) -> Pdf {
        Pdf::with_pictures(Arc::clone(&self.pictures)).with_fonts(self.fonts.book())
    }

    pub fn page(&self, page: usize) -> Result<Slide> {
        let mut pdf = self.sheet();
        let links = self.draw(page, &mut pdf)?;
        Ok(Slide {
            pdf: pdf.finish(false),
            links,
        })
    }

    /// One compressed PDF with these pages, in this order.
    pub fn pdf(&self, pages: &[usize]) -> Result<Vec<u8>> {
        let mut pdf = self.sheet();
        for &page in pages {
            self.draw(page, &mut pdf)?;
        }
        Ok(pdf.finish(true))
    }

    fn painter<'a>(
        &'a self,
        (pdf, canvas, links): (&'a mut Pdf, &'a mut Canvas, &'a mut Vec<Link>),
        slides: &'a HashMap<String, usize>,
        page: usize,
    ) -> draw::Painter<'a, 'a> {
        draw::Painter {
            render: Render {
                package: &self.empty,
                fonts: &self.fonts,
                palette: Arc::new(Palette::default()),
                pdf,
                canvas,
                relations: Arc::new(Relations::default()),
                number: page + 1,
                links,
                slides,
                inherited: Vec::new(),
            },
            package: &self.package,
            names: text::Names::default(),
            shadows: HashMap::new(),
            convert: self.convert,
            alpha: 1.0,
            matrix: Affine::IDENTITY,
            number: u32::try_from(page).unwrap_or(0).saturating_add(1),
            numbering: Numbering::Decimal,
            count: self.page_count(),
        }
    }

    fn draw(&self, page: usize, pdf: &mut Pdf) -> Result<Vec<Link>> {
        let (width, height) = self.page_size(page);
        let mut canvas = pdf.page(width, height);
        let mut links = Vec::new();
        let none = HashMap::new();
        let mut painter = self.painter((pdf, &mut canvas, &mut links), &none, page);
        match &self.content {
            Content::Deck(deck) => {
                let slide: model::Slide = deck
                    .slide(page)
                    .ok_or_else(|| Error::Invalid(format!("slide {} is damaged", page + 1)))?;
                draw::slide(&mut painter, &slide, (width, height));
            }
            Content::Preview(name, width, height) => {
                let grey = pages::QUIET;
                let size = (width / 50.0).clamp(5.0, 11.0);
                let (x, y) = (width / 2.0, NOTICE * 0.65);
                crate::text::label(
                    &mut painter.render,
                    NOTICE_TEXT,
                    "Arial",
                    size,
                    false,
                    grey,
                    x,
                    y,
                    0.5,
                );
                let area = Rect {
                    x: 0.0,
                    y: NOTICE,
                    width: *width,
                    height: *height,
                };
                painter.picture_within(name, area);
            }
            Content::Text(flow) => flow.draw(&mut painter, page),
        }
        drop(painter);
        let web: Vec<(Rect, String)> = links
            .iter()
            .filter_map(|link| match &link.target {
                Target::Address(address) => Some((link.area, address.clone())),
                Target::Slide(_) => None,
            })
            .collect();
        pdf.finish_page(canvas, &web);
        Ok(links)
    }
}

/// The preview's name and the size to show it at.
fn preview(
    package: &apochromatic_iwork::Package,
    convert: Option<Convert>,
) -> Option<(&'static str, f32, f32)> {
    let name = package.preview()?;
    let mut bytes = package.bytes(name)?;
    if bytes.starts_with(b"%PDF") {
        bytes = convert?(&bytes)?;
    }
    let picture = Pdf::new().picture(name, &bytes)?;
    if picture.width == 0 || picture.height == 0 {
        return None;
    }
    // About as large as a page, however few pixels it has.
    let scale = 612.0 / picture.width as f32;
    Some((name, 612.0, picture.height as f32 * scale))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A text of 60 lines with a footnote in the last, on small pages.
    fn long_text(encrypted: bool) -> File {
        let mut body = String::new();
        for line in 1..60 {
            body.push_str(&format!("<p>Line {line}<br/></p>"));
        }
        let xml = format!(
            "<document><slprint-info page-width='300' page-height='300'/>\
             <text-storage kind='body'><footnotes><text-storage><text-body>\
             <p><footnote-mark mark='1'/> A note</p></text-body></text-storage></footnotes>\
             <text-body><section><layout>{body}<p>Last<footnote autonumber='1'/></p>\
             </layout></section></text-body></text-storage></document>"
        );
        let path = std::env::temp_dir().join(format!(
            "apochromatic-iwork-{}-{encrypted}.pages",
            std::process::id()
        ));
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("index.xml", options).unwrap();
        zip.write_all(xml.as_bytes()).unwrap();
        if encrypted {
            zip.start_file(".iwpv2", options).unwrap();
        }
        zip.finish().unwrap();
        let file = File::open(&path).unwrap();
        // It may still be read; where that keeps it, the system tidies up.
        let _ = std::fs::remove_file(&path);
        file
    }

    #[test]
    fn a_long_text_grows_page_by_page() {
        let fonts = FontBook::system(None);
        let mut document = AppleDocument::open(long_text(false), fonts, None)
            .unwrap()
            .unwrap();
        let mut steps = 0;
        while document.grow(Duration::ZERO) {
            steps += 1;
            assert!(steps < 1000);
        }
        let pages = document.page_count();
        assert!((3..20).contains(&pages), "{pages}");
        for page in 0..pages {
            document.page(page).unwrap();
        }
    }

    #[test]
    fn a_locked_text_says_so() {
        let fonts = FontBook::system(None);
        let opened = AppleDocument::open(long_text(true), fonts, None);
        assert!(matches!(opened, Err(Error::Encrypted)));
    }
}
