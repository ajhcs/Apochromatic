//! DjVu documents. The layers of a page (a sharp two-color mask, and the
//! soft pictures behind and inside it) go into a one page PDF as they are, so
//! MuPDF draws them smoothly at any zoom, and only the part that shows.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::path::Path;

use apochromatic_office::Properties;
use djvu_rs::annotation::{AreaRect, MapArea, Shape};
use djvu_rs::djvu_document::{DjVuBookmark, DjVuDocument, DjVuPage};
use djvu_rs::text::{TextLayer, TextZone, TextZoneKind};
use djvu_rs::{Bitmap, Pixmap, Rotation};

use crate::engine::{Document, Error, Link, LinkTarget, OutlineItem, Result};
use crate::geometry::Rect;
use crate::made_pages::{MadeDocument, MadePage, PageSource, guard};
use crate::page_pdf::{PagePdf, compressed, hex_text, number};

/// Pixels of the largest page drawn: more than a meter at 400 dpi.
const MAX_PIXELS: u64 = 256 << 20;
/// Text in more colors than this is painted with a small picture of its
/// colors instead of one mask for each.
const MAX_COLOR_MASKS: usize = 8;
/// Pictures of more pixels than this are stored as JPEG.
const JPEG_FROM: u64 = 4 << 20;
const JPEG_QUALITY: u8 = 90;
/// Longer page names than this are file names, not page numbers.
const MAX_LABEL: usize = 8;

struct Scan {
    document: DjVuDocument,
    /// Page numbers by component id and title, for links.
    names: HashMap<String, usize>,
    labels: Vec<Option<String>>,
}

pub(crate) fn open(path: &Path, head: &[u8]) -> Result<Option<Box<dyn Document>>> {
    if !head.starts_with(b"AT&TFORM") {
        return Ok(None);
    }
    let bytes = std::fs::read(path).map_err(|error| Error::Open(error.to_string()))?;
    let scan = guard(|| Scan::open(&bytes))
        .ok_or_else(|| Error::Open("the document is damaged".into()))??;
    Ok(Some(Box::new(MadeDocument::new(scan)?)))
}

impl Scan {
    fn open(bytes: &[u8]) -> Result<Self> {
        let document =
            DjVuDocument::parse(bytes).map_err(|error| Error::Open(error.to_string()))?;
        let mut names = HashMap::new();
        let mut labels = Vec::new();
        let components = document.component_directory().unwrap_or_default();
        for entry in components.into_iter().filter(|entry| entry.kind == 'P') {
            let page = labels.len();
            let named = entry.title != entry.id && entry.title.chars().count() <= MAX_LABEL;
            labels.push(named.then(|| entry.title.clone()));
            names.entry(entry.title).or_insert(page);
            names.insert(entry.id, page);
        }
        Ok(Self {
            document,
            names,
            labels,
        })
    }

    /// Where a link on page `from` leads: `#name`, `#12`, `#+1` or an
    /// address.
    fn target(&self, url: &str, from: usize) -> Option<LinkTarget> {
        let Some(place) = url.strip_prefix('#') else {
            // A bare name would be another file, which is not opened.
            let address = url.contains("://") || url.starts_with("mailto:");
            return address.then(|| LinkTarget::Uri(url.to_owned()));
        };
        let index = if let Some(page) = self.names.get(place) {
            *page
        } else if let Some(step) = place.strip_prefix('+') {
            from.checked_add(step.parse().ok()?)?
        } else if let Some(step) = place.strip_prefix('-') {
            from.checked_sub(step.parse().ok()?)?
        } else {
            let page: usize = place.trim_start_matches('=').parse().ok()?;
            page.checked_sub(1)?
        };
        (index < self.document.page_count()).then_some(LinkTarget::Page { index, point: None })
    }

    fn outline_items(&self, bookmarks: &[DjVuBookmark]) -> Vec<OutlineItem> {
        bookmarks
            .iter()
            .map(|bookmark| OutlineItem {
                title: bookmark.title.trim().to_owned(),
                target: self.target(&bookmark.url, 0),
                children: self.outline_items(&bookmark.children),
            })
            .collect()
    }

    fn links(&self, page: &DjVuPage, areas: &[MapArea]) -> Vec<Link> {
        areas
            .iter()
            .filter_map(|area| {
                Some(Link {
                    bounds: displayed(page, bounds(&area.shape)?),
                    target: self.target(&area.url, page.index())?,
                })
            })
            .collect()
    }

    fn add_page(
        &self,
        pdf: &mut PagePdf,
        index: usize,
        smallest: bool,
    ) -> apochromatic_office::Result<Vec<Link>> {
        let invalid = |message: String| apochromatic_office::Error::Invalid(message);
        let page = self
            .document
            .page(index)
            .map_err(|error| invalid(error.to_string()))?;
        if u64::from(page.width()) * u64::from(page.height()) > MAX_PIXELS {
            return Err(invalid("the page is too large".into()));
        }
        let areas = page
            .annotations_shared()
            .ok()
            .flatten()
            .map(|shared| shared.1.clone())
            .unwrap_or_default();
        let mut drawing = Drawing {
            pdf,
            page,
            smallest,
            content: String::new(),
            images: Vec::new(),
        };
        // A page shows the layers that can be read.
        let mut drawn = false;
        let mut damage = None;
        for layer in [Drawing::background, Drawing::foreground] {
            match layer(&mut drawing) {
                Ok(found) => drawn |= found,
                Err(error) => damage = Some(error),
            }
        }
        if let (false, Some(error)) = (drawn, damage) {
            return Err(invalid(error));
        }
        drawing.areas(&areas);
        if let Ok(Some(text)) = page.text_layer_shared() {
            drawing.text(&text);
        }
        let (content, images) = (drawing.content, drawing.images);
        let turn = match page.rotation() {
            Rotation::None => 0,
            Rotation::Cw90 => 90,
            Rotation::Rot180 => 180,
            Rotation::Ccw90 => 270,
        };
        pdf.page(points(page), turn, &content, &images, &notes(page, &areas));
        Ok(self.links(page, &areas))
    }
}

impl PageSource for Scan {
    fn format(&self) -> &str {
        "DjVu"
    }

    fn count(&self) -> usize {
        self.document.page_count()
    }

    fn size(&self, page: usize) -> (f32, f32) {
        let Ok(page) = self.document.page(page) else {
            return (0.0, 0.0);
        };
        let (width, height) = points(page);
        match page.rotation() {
            Rotation::Cw90 | Rotation::Ccw90 => (height, width),
            Rotation::None | Rotation::Rot180 => (width, height),
        }
    }

    fn page(&self, index: usize) -> apochromatic_office::Result<MadePage> {
        let mut pdf = PagePdf::new();
        let links = self.add_page(&mut pdf, index, false)?;
        Ok(MadePage {
            pdf: pdf.finish(),
            links,
            settled: true,
        })
    }

    fn pdf(&self, pages: &[usize]) -> apochromatic_office::Result<Vec<u8>> {
        let mut pdf = PagePdf::new();
        let mut links = Vec::new();
        for page in pages {
            links.push(match guard(|| self.add_page(&mut pdf, *page, true)) {
                Some(Ok(links)) => links,
                // One damaged page does not keep the others from printing.
                _ => {
                    pdf.page(self.size(*page), 0, "", &[], &[]);
                    Vec::new()
                }
            });
        }
        pdf.link(pages, &links);
        Ok(pdf.finish())
    }

    fn properties(&self) -> Properties {
        let Ok(Some(metadata)) = self.document.metadata() else {
            return Properties::default();
        };
        let extra = |name: &str| {
            metadata
                .extra
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.clone())
                .unwrap_or_default()
        };
        Properties {
            title: metadata.title.clone().unwrap_or_default(),
            author: metadata.author.clone().unwrap_or_default(),
            subject: metadata.subject.clone().unwrap_or_default(),
            keywords: metadata.keywords.clone().unwrap_or_default(),
            application: extra("creator"),
            created: extra("creationdate"),
            modified: extra("moddate"),
        }
    }

    fn outline(&self) -> Vec<OutlineItem> {
        self.outline_items(self.document.bookmarks())
    }

    fn label(&self, page: usize) -> Option<String> {
        self.labels.get(page)?.clone()
    }
}

/// Points for each pixel of a page.
fn scale(page: &DjVuPage) -> f32 {
    match page.dpi() {
        dpi @ 25..=6000 => 72.0 / f32::from(dpi),
        _ => 72.0 / 300.0,
    }
}

/// The size of a page before it is turned.
fn points(page: &DjVuPage) -> (f32, f32) {
    let scale = scale(page);
    (
        f32::from(page.width()) * scale,
        f32::from(page.height()) * scale,
    )
}

/// Left, bottom, right and top in pixels from the bottom left.
type Area = [f32; 4];

fn sides(rect: &AreaRect) -> Area {
    let (x, y) = (rect.x as f32, rect.y as f32);
    [x, y, x + rect.width as f32, y + rect.height as f32]
}

fn bounds(shape: &Shape) -> Option<Area> {
    let around = |points: &[(i32, i32)]| {
        let xs = || points.iter().map(|point| point.0);
        let ys = || points.iter().map(|point| point.1);
        Some([xs().min()?, ys().min()?, xs().max()?, ys().max()?].map(|side| side as f32))
    };
    match shape {
        Shape::Rect(rect) | Shape::Oval(rect) | Shape::Text(rect) => Some(sides(rect)),
        Shape::Poly(points) => around(points),
        Shape::Line(x0, y0, x1, y1) => around(&[(*x0, *y0), (*x1, *y1)]),
    }
}

/// An area as it is on the page shown: turned, in points from the top left.
fn displayed(page: &DjVuPage, [x0, y0, x1, y1]: Area) -> Rect {
    let (width, height) = (f32::from(page.width()), f32::from(page.height()));
    let scale = scale(page);
    let (x0, y0, x1, y1) = match page.rotation() {
        Rotation::None => (x0, height - y1, x1, height - y0),
        Rotation::Rot180 => (width - x1, y0, width - x0, y1),
        Rotation::Cw90 => (y0, x0, y1, x1),
        Rotation::Ccw90 => (height - y1, width - x1, height - y0, width - x0),
    };
    Rect::new(x0 * scale, y0 * scale, x1 * scale, y1 * scale)
}

struct Drawing<'a> {
    pdf: &'a mut PagePdf,
    page: &'a DjVuPage,
    /// Whether to spend time on making the PDF small.
    smallest: bool,
    content: String,
    images: Vec<usize>,
}

/// Whether there is such a layer, or why it cannot be read.
type Layer = std::result::Result<bool, String>;

impl Drawing<'_> {
    /// Places image `object` on the pixels of the page `area` covers.
    fn place(&mut self, object: usize, [x0, y0, x1, y1]: Area) {
        let scale = scale(self.page);
        let _ = writeln!(
            self.content,
            "q {} 0 0 {} {} {} cm /I{object} Do Q",
            number((x1 - x0) * scale),
            number((y1 - y0) * scale),
            number(x0 * scale),
            number(y0 * scale),
        );
        self.images.push(object);
    }

    fn whole(&self) -> Area {
        let (width, height) = (self.page.width(), self.page.height());
        [0.0, 0.0, f32::from(width), f32::from(height)]
    }

    /// Where a picture with fewer pixels than the page goes. Each of its
    /// pixels stands for a whole number of the page's, so the last ones may
    /// reach past the edge.
    fn coarse(&self, width: u32, height: u32) -> Area {
        let page_width = u32::from(self.page.width());
        let page_height = u32::from(self.page.height());
        let step = (1..=12).find(|step| {
            page_width.div_ceil(*step) == width && page_height.div_ceil(*step) == height
        });
        match step {
            Some(step) => [
                0.0,
                page_height as f32 - (height * step) as f32,
                (width * step) as f32,
                page_height as f32,
            ],
            None => self.whole(),
        }
    }

    /// The picture behind the text.
    fn background(&mut self) -> Layer {
        if let Some(jpeg) = self.page.find_chunk(b"BGjp") {
            return Ok(self.jpeg(jpeg, None));
        }
        let picture = self
            .page
            .extract_background()
            .map_err(|error| error.to_string())?;
        let Some(picture) = picture else {
            return Ok(false);
        };
        let at = self.coarse(picture.width, picture.height);
        let object = self.picture(&picture, None);
        self.place(object, at);
        Ok(true)
    }

    /// The text and drawings, in their colors.
    fn foreground(&mut self) -> Layer {
        let palette = self.page.find_chunk(b"FGbz").and_then(Palette::read);
        if let Some(palette) = palette.as_ref().filter(|palette| palette.colors.len() > 1) {
            let layer = self
                .page
                .extract_mask_indexed()
                .map_err(|error| error.to_string())?;
            let Some((mask, marks)) = layer else {
                return Ok(false);
            };
            self.colored(&mask, &marks, palette);
            return Ok(true);
        }
        let mask = self
            .page
            .extract_mask()
            .map_err(|error| error.to_string())?;
        let Some(mask) = mask else {
            return Ok(false);
        };
        let stencil = self.stencil(&mask);
        if let Some(jpeg) = self.page.find_chunk(b"FGjp")
            && self.jpeg(jpeg, Some(stencil))
        {
            return Ok(true);
        }
        if let Ok(Some(colors)) = self.page.extract_foreground() {
            // The mask covers the page, so the colors must too. The part of
            // a pixel they are off by does not show.
            let object = self.picture(&colors, Some(stencil));
            self.place(object, self.whole());
            return Ok(true);
        }
        let color = palette.map_or([0; 3], |palette| palette.colors[0]);
        self.paint(stencil, color, self.whole());
        Ok(true)
    }

    fn paint(&mut self, stencil: usize, color: [u8; 3], at: Area) {
        let _ = writeln!(self.content, "{} rg", rgb(color));
        self.place(stencil, at);
    }

    /// Text in several colors: `marks` says which mark each pixel of `mask`
    /// belongs to, and the palette which color each mark has.
    fn colored(&mut self, mask: &Bitmap, marks: &[i32], palette: &Palette) {
        let color_at = |x: u32, y: u32| {
            let at = y as usize * mask.width as usize + x as usize;
            palette.color_of(marks.get(at).copied().unwrap_or(-1))
        };
        // Left, top, right and bottom of what each color covers.
        let mut used: BTreeMap<usize, [u32; 4]> = BTreeMap::new();
        for_each_pixel(mask, |x, y| {
            let area = used.entry(color_at(x, y)).or_insert([x, y, x, y]);
            *area = [
                area[0].min(x),
                area[1].min(y),
                area[2].max(x),
                area[3].max(y),
            ];
        });
        if used.len() == 1 {
            let stencil = self.stencil(mask);
            for color in used.keys() {
                self.paint(stencil, palette.colors[*color], self.whole());
            }
            return;
        }
        if used.len() > MAX_COLOR_MASKS {
            self.many_colors(mask, |x, y| palette.colors[color_at(x, y)]);
            return;
        }
        let mut parts: BTreeMap<usize, Bitmap> = used
            .iter()
            .map(|(color, [x0, y0, x1, y1])| (*color, Bitmap::new(x1 - x0 + 1, y1 - y0 + 1)))
            .collect();
        for_each_pixel(mask, |x, y| {
            let color = color_at(x, y);
            if let (Some(part), Some([x0, y0, ..])) = (parts.get_mut(&color), used.get(&color)) {
                part.set_black(x - x0, y - y0);
            }
        });
        for (color, part) in &parts {
            let [x0, y0, x1, y1] = used[color];
            let stencil = self.stencil(part);
            let height = mask.height as f32;
            let at = [
                x0 as f32,
                height - (y1 + 1) as f32,
                (x1 + 1) as f32,
                height - y0 as f32,
            ];
            self.paint(stencil, palette.colors[*color], at);
        }
    }

    /// A small picture holds the colors, and the mask cuts the text out of
    /// it.
    fn many_colors(&mut self, mask: &Bitmap, color_at: impl Fn(u32, u32) -> [u8; 3]) {
        const STEP: u32 = 4;
        let (width, height) = (mask.width.div_ceil(STEP), mask.height.div_ceil(STEP));
        let mut colors = Pixmap::white(width, height);
        for_each_pixel(mask, |x, y| {
            let at = ((y / STEP) * width + x / STEP) as usize * 4;
            if let Some(pixel) = colors.data.get_mut(at..at + 3) {
                pixel.copy_from_slice(&color_at(x, y));
            }
        });
        let stencil = self.stencil(mask);
        let object = self.picture(&colors, Some(stencil));
        self.place(object, self.whole());
    }

    /// A two-color image that paints where `mask` is set.
    fn stencil(&mut self, mask: &Bitmap) -> usize {
        let (width, height) = (mask.width, mask.height);
        let dictionary = format!(
            "/Type /XObject /Subtype /Image /ImageMask true /BitsPerComponent 1 \
             /Decode [1 0] /Width {width} /Height {height}"
        );
        // The fax code is half the size, but takes much longer both ways.
        if !self.smallest {
            let dictionary = dictionary + " /Filter /FlateDecode";
            return self.pdf.stream(&dictionary, &compressed(&mask.data, false));
        }
        let dictionary = dictionary
            + &format!(
                " /Filter /CCITTFaxDecode /DecodeParms \
                 << /K -1 /BlackIs1 true /Columns {width} /Rows {height} >>"
            );
        self.pdf
            .stream(&dictionary, &djvu_rs::smmr::encode_g4(mask))
    }

    fn picture(&mut self, picture: &Pixmap, mask: Option<usize>) -> usize {
        let pixels = || picture.data.as_chunks::<4>().0.iter();
        let gray = pixels().all(|pixel| pixel[0] == pixel[1] && pixel[1] == pixel[2]);
        let samples: Vec<u8> = if gray {
            pixels().map(|pixel| pixel[0]).collect()
        } else {
            pixels()
                .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
                .collect()
        };
        let (width, height) = (picture.width, picture.height);
        let mut dictionary = image_dictionary(width, height, gray, mask);
        let large = u64::from(width) * u64::from(height) > JPEG_FROM;
        if (self.smallest || large)
            && let Some(jpeg) = encode_jpeg(&samples, width, height, gray)
        {
            dictionary += " /Filter /DCTDecode";
            return self.pdf.stream(&dictionary, &jpeg);
        }
        dictionary += " /Filter /FlateDecode";
        self.pdf
            .stream(&dictionary, &compressed(&samples, self.smallest))
    }

    /// Places a JPEG picture as it is. Says whether it is one.
    fn jpeg(&mut self, jpeg: &[u8], mask: Option<usize>) -> bool {
        let reader = std::io::Cursor::new(jpeg);
        let Ok(decoder) = image::codecs::jpeg::JpegDecoder::new(reader) else {
            return false;
        };
        let (width, height) = image::ImageDecoder::dimensions(&decoder);
        let gray = image::ImageDecoder::color_type(&decoder).channel_count() == 1;
        let dictionary = image_dictionary(width, height, gray, mask) + " /Filter /DCTDecode";
        let object = self.pdf.stream(&dictionary, jpeg);
        let at = match mask {
            Some(_) => self.whole(),
            None => self.coarse(width, height),
        };
        self.place(object, at);
        true
    }

    /// Highlights, lines and borders drawn over the page. What shows only
    /// under the mouse is left out.
    fn areas(&mut self, areas: &[MapArea]) {
        let scale = scale(self.page);
        let point = |x: f32, y: f32| format!("{} {}", number(x * scale), number(y * scale));
        for area in areas {
            let outline = match &area.shape {
                Shape::Line(x0, y0, x1, y1) => {
                    self.line([*x0, *y0, *x1, *y1].map(|side| side as f32), area);
                    continue;
                }
                // Notes are drawn with their text.
                Shape::Text(_) => continue,
                Shape::Rect(rect) => {
                    let [x0, y0, x1, y1] = sides(rect);
                    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
                    polygon(corners.into_iter(), point)
                }
                Shape::Oval(rect) => oval(sides(rect), point),
                Shape::Poly(points) => {
                    let corners = points.iter().map(|(x, y)| (*x as f32, *y as f32));
                    polygon(corners, point)
                }
            };
            if let Some(highlight) = &area.highlight {
                let color = &highlight.color;
                let _ = writeln!(
                    self.content,
                    "q /Multiply gs {} rg {outline} f Q",
                    rgb([color.r, color.g, color.b])
                );
            }
            let style = area.border.as_ref().map_or("none", |border| &border.style);
            if style != "none" && has(area, "border_avis") {
                let color = style.strip_prefix("border ").and_then(parse_color);
                let _ = writeln!(
                    self.content,
                    "q {} RG 1 w {outline} S Q",
                    rgb(color.unwrap_or_default())
                );
            }
        }
    }

    fn line(&mut self, ends: Area, area: &MapArea) {
        let scale = scale(self.page);
        let [x0, y0, x1, y1] = ends.map(|side| side * scale);
        let width = option(area, "width")
            .and_then(|width| width.parse::<f32>().ok())
            .filter(|width| width.is_finite())
            .unwrap_or(1.0)
            .clamp(0.5, 32.0);
        let color = option(area, "lineclr").and_then(parse_color);
        let color = rgb(color.unwrap_or_default());
        // The tip of an arrow is ahead of the end of its line, or a thick
        // line would show around it.
        let length = (x1 - x0).hypot(y1 - y0);
        let arrow = has(area, "arrow") && length > 0.0;
        let size = if arrow { 4.0 + 3.0 * width } else { 0.0 };
        let (along, up) = if arrow {
            ((x1 - x0) / length, (y1 - y0) / length)
        } else {
            (0.0, 0.0)
        };
        let (base_x, base_y) = (x1 - along * size, y1 - up * size);
        let point = |x: f32, y: f32| format!("{} {}", number(x), number(y));
        let _ = write!(
            self.content,
            "q {color} RG {color} rg {width} w {} m {} l S ",
            point(x0, y0),
            point(base_x, base_y),
        );
        if arrow {
            let half = size * 0.4;
            let _ = write!(
                self.content,
                "{} m {} l {} l f ",
                point(x1, y1),
                point(base_x - up * half, base_y + along * half),
                point(base_x + up * half, base_y - along * half),
            );
        }
        self.content += "Q\n";
    }

    /// The recognized text, invisible over the picture of it.
    fn text(&mut self, text: &TextLayer) {
        let mut lines = Vec::new();
        for zone in &text.zones {
            collect_lines(zone, &mut lines);
        }
        let scale = scale(self.page);
        let height = f32::from(self.page.height());
        for line in lines {
            let words: Vec<(f32, f32, &str)> = line
                .words
                .iter()
                .map(|(left, right, word)| (left * scale, right * scale, *word))
                .collect();
            let bottom = (height - line.bottom) * scale;
            let tall = (line.bottom - line.top) * scale;
            self.pdf
                .hidden_line(&mut self.content, bottom, tall, &words);
        }
    }
}

fn image_dictionary(width: u32, height: u32, gray: bool, mask: Option<usize>) -> String {
    let space = if gray { "DeviceGray" } else { "DeviceRGB" };
    let mask = mask.map_or(String::new(), |mask| format!(" /Mask {mask} 0 R"));
    format!(
        "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
         /BitsPerComponent 8 /Interpolate true /ColorSpace /{space}{mask}"
    )
}

/// Visits every pixel `mask` has set.
fn for_each_pixel(mask: &Bitmap, mut visit: impl FnMut(u32, u32)) {
    for (y, row) in (0..mask.height).zip(mask.data.chunks_exact(mask.row_stride().max(1))) {
        for (index, byte) in row.iter().enumerate() {
            let mut left = *byte;
            while left != 0 {
                let bit = left.leading_zeros();
                left &= !(0x80 >> bit);
                let x = index as u32 * 8 + bit;
                if x < mask.width {
                    visit(x, y);
                }
            }
        }
    }
}

fn encode_jpeg(samples: &[u8], width: u32, height: u32, gray: bool) -> Option<Vec<u8>> {
    let kind = if gray {
        image::ExtendedColorType::L8
    } else {
        image::ExtendedColorType::Rgb8
    };
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY)
        .encode(samples, width, height, kind)
        .ok()?;
    Some(jpeg)
}

fn rgb(color: [u8; 3]) -> String {
    let [r, g, b] = color.map(|part| number(f32::from(part) / 255.0));
    format!("{r} {g} {b}")
}

fn polygon(
    corners: impl Iterator<Item = (f32, f32)>,
    point: impl Fn(f32, f32) -> String,
) -> String {
    let mut path = String::new();
    for (index, (x, y)) in corners.enumerate() {
        let step = if index == 0 { "m" } else { "l" };
        let _ = write!(path, "{} {step} ", point(x, y));
    }
    path + "h"
}

fn oval([x0, y0, x1, y1]: Area, point: impl Fn(f32, f32) -> String) -> String {
    /// How far the handles of a quarter circle reach, of its radius.
    const REACH: f32 = 0.552_284_8;
    let (x, y) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (dx, dy) = ((x1 - x0) / 2.0 * REACH, (y1 - y0) / 2.0 * REACH);
    let curve = |points: [(f32, f32); 3]| points.map(|(x, y)| point(x, y)).join(" ") + " c";
    [
        format!("{} m", point(x1, y)),
        curve([(x1, y + dy), (x + dx, y1), (x, y1)]),
        curve([(x - dx, y1), (x0, y + dy), (x0, y)]),
        curve([(x0, y - dy), (x - dx, y0), (x, y0)]),
        curve([(x + dx, y0), (x1, y - dy), (x1, y)]),
        "h".to_owned(),
    ]
    .join(" ")
}

/// The value of option `name` of an area, as in `(lineclr #FF0000)`.
fn option<'a>(area: &'a MapArea, name: &str) -> Option<&'a str> {
    area.extra.iter().find_map(|extra| {
        let inside = extra.trim().strip_prefix('(')?.strip_suffix(')')?;
        let rest = inside.trim().strip_prefix(name)?;
        (rest.is_empty() || rest.starts_with(' ')).then(|| rest.trim())
    })
}

fn has(area: &MapArea, name: &str) -> bool {
    option(area, name).is_some()
}

fn parse_color(text: &str) -> Option<[u8; 3]> {
    let digits = text.trim().strip_prefix('#')?;
    let value = u32::from_str_radix(digits, 16).ok()?;
    (digits.len() == 6).then_some([(value >> 16) as u8, (value >> 8) as u8, value as u8])
}

/// The written notes of a page as PDF annotations: MuPDF sets their text,
/// with the fonts of the system for any script.
fn notes(page: &DjVuPage, areas: &[MapArea]) -> Vec<String> {
    let scale = scale(page);
    areas
        .iter()
        .filter_map(|area| {
            let Shape::Text(rect) = &area.shape else {
                return None;
            };
            let place = format!(
                "/Rect [{}] /Contents {}",
                sides(rect).map(|side| number(side * scale)).join(" "),
                hex_text(&area.description)
            );
            // A note folded to a pin shows its text when it is pointed at.
            if has(area, "pushpin") {
                return Some(format!("/Subtype /Text /Name /Note {place} /C [1 0.8 0.2]"));
            }
            let color = option(area, "textclr").and_then(parse_color);
            let back = option(area, "backclr").and_then(parse_color);
            let back = back.map_or(String::new(), |color| format!(" /C [{}]", rgb(color)));
            let style = area.border.as_ref().map_or("none", |border| &border.style);
            Some(format!(
                "/Subtype /FreeText {place} /DA (/Helv 10 Tf {} rg){back} /BS << /W {} >>",
                rgb(color.unwrap_or_default()),
                u8::from(style != "none")
            ))
        })
        .collect()
}

/// The colors of the text, and which of them each mark on the page has.
struct Palette {
    /// Never empty.
    colors: Vec<[u8; 3]>,
    marks: Vec<u16>,
}

impl Palette {
    fn read(data: &[u8]) -> Option<Self> {
        let version = *data.first()?;
        let count = usize::from(u16::from_be_bytes([*data.get(1)?, *data.get(2)?]));
        let colors: Vec<[u8; 3]> = data
            .get(3..3 + count * 3)?
            .as_chunks::<3>()
            .0
            .iter()
            .map(|color| [color[2], color[1], color[0]])
            .collect();
        let mut marks = Vec::new();
        // The table is compressed, after its length in three bytes.
        if version & 0x80 != 0
            && let Some(packed) = data.get(3 + count * 3 + 3..)
            && let Ok(table) = djvu_rs::bzz::bzz_decode(packed)
        {
            marks = table
                .as_chunks::<2>()
                .0
                .iter()
                .map(|mark| u16::from_be_bytes([mark[0], mark[1]]))
                .collect();
        }
        (!colors.is_empty()).then_some(Self { colors, marks })
    }

    fn color_of(&self, mark: i32) -> usize {
        let mark = usize::try_from(mark).unwrap_or(0);
        let color = if self.marks.is_empty() {
            mark
        } else {
            self.marks.get(mark).copied().map_or(0, usize::from)
        };
        if color < self.colors.len() { color } else { 0 }
    }
}

/// A line of the text layer, in pixels from the top left.
struct Line<'a> {
    top: f32,
    bottom: f32,
    /// Left, right and text of each word.
    words: Vec<(f32, f32, &'a str)>,
}

/// Breaks a zone of the text layer into its lines. Files differ in how far
/// down they go: some stop at the page, some have every letter.
fn collect_lines<'a>(zone: &'a TextZone, lines: &mut Vec<Line<'a>>) {
    let rect = &zone.rect;
    let (left, right) = (rect.x as f32, rect.x as f32 + rect.width as f32);
    let (top, bottom) = (rect.y as f32, rect.y as f32 + rect.height as f32);
    let above_lines = !matches!(
        zone.kind,
        TextZoneKind::Line | TextZoneKind::Word | TextZoneKind::Character
    );
    if above_lines && !zone.children.is_empty() {
        for child in &zone.children {
            collect_lines(child, lines);
        }
        return;
    }
    if above_lines {
        let texts: Vec<&str> = zone
            .text
            .split(['\n', '\u{b}', '\u{1d}', '\u{1f}'])
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .collect();
        let step = (bottom - top) / texts.len().max(1) as f32;
        for (index, text) in texts.into_iter().enumerate() {
            lines.push(Line {
                top: top + step * index as f32,
                bottom: top + step * (index + 1) as f32,
                words: vec![(left, right, text)],
            });
        }
        return;
    }
    let mut words: Vec<(f32, f32, &str)> =
        if zone.kind == TextZoneKind::Line && !zone.children.is_empty() {
            let words = zone.children.iter();
            words
                .map(|word| {
                    let left = word.rect.x as f32;
                    (left, left + word.rect.width as f32, word.text.trim())
                })
                .collect()
        } else {
            vec![(left, right, zone.text.trim())]
        };
    words.retain(|(_, _, word)| !word.is_empty());
    if !words.is_empty() {
        lines.push(Line { top, bottom, words });
    }
}

#[cfg(test)]
mod tests {
    use djvu_rs::djvm;
    use djvu_rs::djvu_encode::{EncodeQuality, PageEncoder};
    use djvu_rs::djvu_mut::DjVuDocumentMut;
    use djvu_rs::text;

    use super::*;
    use crate::made_pages::PageSource;

    /// A page of 200 by 100 pixels at 144 dpi with a bar of ink, the word
    /// "Привет" on the bar, and a link to the next page.
    fn page() -> Vec<u8> {
        let mut mask = Bitmap::new(200, 100);
        for x in 20..120 {
            for y in 10..30 {
                mask.set_black(x, y);
            }
        }
        let zone = |kind, text: &str, children| TextZone {
            kind,
            rect: text::Rect {
                x: 20,
                y: 10,
                width: 100,
                height: 20,
            },
            text: text.into(),
            children,
        };
        let line = zone(
            TextZoneKind::Line,
            "Привет",
            vec![zone(TextZoneKind::Word, "Привет", Vec::new())],
        );
        let bytes = PageEncoder::from_bitmap(&mask)
            .with_dpi(144)
            .with_quality(EncodeQuality::Lossless)
            .with_text_layer(TextLayer {
                text: "Привет".into(),
                zones: vec![zone(TextZoneKind::Page, "Привет", vec![line])],
            })
            .encode()
            .unwrap();
        let mut document = DjVuDocumentMut::from_bytes(&bytes).unwrap();
        let area = AreaRect {
            x: 20,
            y: 70,
            width: 100,
            height: 20,
        };
        document.page_mut(0).unwrap().set_annotations(
            &Default::default(),
            &[MapArea::new(Shape::Rect(area)).with_url("#+1".into())],
        );
        document.into_bytes()
    }

    fn book() -> Vec<u8> {
        let page = page();
        djvm::merge(&[&page, &page]).unwrap()
    }

    fn document(bytes: &[u8]) -> MadeDocument<Scan> {
        MadeDocument::new(Scan::open(bytes).unwrap()).unwrap()
    }

    #[test]
    fn text_lies_on_its_picture_and_links_lead_on() {
        let document = document(&book());
        assert_eq!(document.page_count().unwrap(), 2);
        let display = document.display(0).unwrap();
        assert_eq!((display.size().width, display.size().height), (100.0, 50.0));

        let hits = display.search("привет").unwrap();
        assert_eq!(hits.len(), 1);
        let hit = hits[0].bounds();
        for (found, drawn) in [
            (hit.x0, 10.0),
            (hit.y0, 5.0),
            (hit.x1, 60.0),
            (hit.y1, 15.0),
        ] {
            assert!((found - drawn).abs() < 1.0, "{hit:?}");
        }
        let area = crate::geometry::PixelRect {
            x: 0,
            y: 0,
            width: 100,
            height: 50,
        };
        let drawn = display.render(1.0, area).unwrap();
        let red = |x: usize, y: usize| drawn.pixels[(y * 100 + x) * 4];
        assert_eq!((red(30, 10), red(30, 20), red(70, 10)), (0, 255, 255));

        let links = document.links(0).unwrap();
        assert_eq!(links[0].bounds, Rect::new(10.0, 5.0, 60.0, 15.0));
        let next = LinkTarget::Page {
            index: 1,
            point: None,
        };
        assert_eq!(links[0].target, next);
        assert!(document.links(1).unwrap().is_empty(), "there is no page 3");
    }

    #[test]
    fn exported_pages_keep_their_text_and_links() {
        let document = document(&book());
        let bytes = document.extract_pages(&[1, 0]).unwrap();
        let pdf = mupdf::pdf::PdfDocument::from_bytes(&bytes).unwrap();
        assert_eq!(pdf.page_count().unwrap(), 2);
        // Page 1 is now the second, and leads to what is now the first.
        let page = pdf.load_page(1).unwrap();
        assert_eq!(page.search("Привет", 4).unwrap().len(), 1);
        let link = page.links().unwrap().next().unwrap();
        assert_eq!(link.dest.unwrap().loc.page_number, 0);
    }

    #[test]
    fn links_name_pages_in_several_ways() {
        let scan = Scan::open(&book()).unwrap();
        let page = |url: &str| match scan.target(url, 0) {
            Some(LinkTarget::Page { index, .. }) => Some(index),
            _ => None,
        };
        assert_eq!(page("#2"), Some(1));
        assert_eq!(page("#+1"), Some(1));
        for nowhere in ["#0", "#3", "#-1", "#", "#nowhere", "other.djvu", ""] {
            assert_eq!(scan.target(nowhere, 0), None, "{nowhere}");
        }
        let address = "https://example.com";
        assert_eq!(
            scan.target(address, 0),
            Some(LinkTarget::Uri(address.into()))
        );
    }

    #[test]
    fn damaged_files_do_not_panic() {
        let good = book();
        let try_all = |bytes: &[u8]| {
            // A panic in the decoder is caught where the app opens files;
            // one of ours would be caught as well, so look for it here.
            if let Some(Ok(scan)) = guard(|| Scan::open(bytes)) {
                for page in 0..scan.count().min(3) {
                    let _ = scan.size(page);
                    let _ = guard(|| scan.page(page).is_ok());
                }
                let _ = (scan.outline(), scan.properties());
            }
        };
        for end in (0..good.len()).step_by(7) {
            try_all(&good[..end]);
        }
        for at in 0..good.len() {
            let mut bytes = good.clone();
            bytes[at] ^= 0x55;
            try_all(&bytes);
        }
    }
}
