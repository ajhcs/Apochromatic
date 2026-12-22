//! A page that holds only the cover: its picture as large as the page.
//!
//! What a cover leaves free of the page has the color of the picture's edge
//! beside it, so that a cover of another shape still fills the page. An edge
//! of many colors leaves the page white.
//!
//! MuPDF decodes and scales a picture slowly unless it is shown at half its
//! size or less. Larger than that the picture is drawn here, so that a
//! cover comes no later than it did inside the margins.

use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use mupdf::text_page::TextBlockType;
use mupdf::{Image, TextPageFlags};

use super::pack::{Pack, picture_kind};
use super::{PAGE, Result, engine, invalid};
use crate::engine::{Bitmap, PageDisplay, page_pixels};
use crate::geometry::{PixelRect, Quad, Rect, Size};
use crate::mupdf_engine::document_page_display;
use crate::text::TextLayout;

/// The cover is on the first page, or after one with nothing on it.
const LOOKED_THROUGH: usize = 3;
/// Larger pictures are not kept decoded.
const MOST_PIXELS: u32 = 8 << 20;
/// How far apart the colors of an edge may be to count as one.
const ONE_COLOR: u8 = 40;
/// The least scale of a drawing whose edges are looked at: any smaller, and
/// a frame just inside the edge would mix with it.
const GLANCE: f32 = 0.7;
const WHITE: [u8; 3] = [255; 3];

pub(super) struct Cover {
    pub page: usize,
    /// Where on the page the picture is.
    pub area: Rect,
    picture: Arc<[u8]>,
}

impl Cover {
    /// Looks for the page of `document` that has `picture` and nothing else.
    pub(super) fn find(
        document: &mupdf::Document,
        pages: usize,
        picture: Rc<[u8]>,
    ) -> Option<Self> {
        for page in 0..pages.min(LOOKED_THROUGH) {
            let text = document
                .load_page(page as i32)
                .and_then(|page| page.to_text_page(TextPageFlags::PRESERVE_IMAGES))
                .ok()?;
            let mut shown = None;
            for block in text.blocks() {
                if block.r#type() == TextBlockType::Image {
                    if shown.is_some() {
                        return None;
                    }
                    shown = Some(block);
                } else if block
                    .lines()
                    .flat_map(|line| line.chars().filter_map(|c| c.char()).collect::<Vec<_>>())
                    .any(|c| !c.is_whitespace())
                {
                    return None;
                }
            }
            let Some(shown) = shown else {
                continue;
            };
            let size = match Image::from_bytes(&picture) {
                Ok(image) => {
                    // Another picture may come first in the text and not be
                    // shown.
                    let size = (image.width(), image.height());
                    if shown.image().map(|other| (other.width(), other.height())) != Some(size) {
                        return None;
                    }
                    (size.0 as f32, size.1 as f32)
                }
                // A drawing has only the size it is shown at.
                Err(_) => {
                    let bounds = shown.bounds();
                    (bounds.x1 - bounds.x0, bounds.y1 - bounds.y0)
                }
            };
            return Some(Self {
                page,
                area: fitted(size)?,
                picture: Arc::from(&*picture),
            });
        }
        None
    }

    /// The page as MuPDF draws it, with `free` as the colors beside the
    /// picture: left or above, and right or below.
    fn document(&self, free: [[u8; 3]; 2]) -> Result<mupdf::Document> {
        let name = format!("p.{}", picture_kind(&self.picture).unwrap_or("jpg"));
        let [first, last] = free.map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"));
        let Rect { x0, y0, .. } = self.area;
        let (width, height) = (self.area.width(), self.area.height());
        // The first color is all over the page, and the last reaches from
        // the start of the picture to the end of the page.
        let html = format!(
            "<html><head><style>@page{{margin:0}}html{{background-color:{first}}}\
             body{{margin:0}}div{{margin:0;padding:{y0}pt 0 0 0}}\
             p{{margin:0 0 0 {x0}pt;padding:0 0 {y0}pt 0;background-color:{last}}}\
             img{{display:block;margin:0;width:{width}pt;height:{height}pt}}\
             </style></head><body><div><p><img src=\"{name}\"/></p></div></body></html>"
        );
        let mut pack = Pack::new(&html);
        pack.add(&name, &self.picture);
        let mut document =
            mupdf::Document::from_bytes(&pack.finish(), "application/epub+zip").map_err(engine)?;
        document
            .layout(PAGE.0, PAGE.1, super::TEXT_SIZE)
            .map_err(engine)?;
        Ok(document)
    }

    pub(super) fn display(&self) -> Result<Arc<dyn PageDisplay>> {
        let page = document_page_display(&self.document([WHITE; 2])?, 0)
            .map_err(|error| invalid(error.to_string()))?;
        Ok(Arc::new(CoverDisplay {
            page,
            area: self.area,
            picture: Arc::clone(&self.picture),
            decoded: OnceLock::new(),
            seen: OnceLock::new(),
            exact: OnceLock::new(),
        }))
    }

    /// The page as a PDF, with the picture as the file has it.
    pub(super) fn pdf(&self) -> Result<mupdf::pdf::PdfDocument> {
        let page = document_page_display(&self.document([WHITE; 2])?, 0)
            .map_err(|error| invalid(error.to_string()))?;
        let free = match Pixels::read(&self.picture) {
            Some(pixels) => pixels.edges(self.area),
            None => glance(page.as_ref(), self.area),
        };
        self.document(free)?.convert_to_pdf(0, 0, 0).map_err(engine)
    }
}

/// Where a picture of this size is on the page: all of it, in the middle.
fn fitted((width, height): (f32, f32)) -> Option<Rect> {
    let scale = (PAGE.0 / width).min(PAGE.1 / height);
    let (width, height) = (width * scale, height * scale);
    if !(width >= 1.0 && height >= 1.0) {
        return None;
    }
    let middle = |room: f32| (room / 2.0).max(0.0);
    let (x, y) = (middle(PAGE.0 - width), middle(PAGE.1 - height));
    Some(Rect::new(x, y, x + width, y + height))
}

/// A decoded picture, three bytes to a pixel.
struct Pixels {
    width: usize,
    height: usize,
    bytes: Vec<u8>,
}

impl Pixels {
    /// Reads a picture whose colors need nothing done to them.
    fn read(bytes: &[u8]) -> Option<Self> {
        use image::{ColorType, ImageDecoder, ImageFormat};
        let kind = match picture_kind(bytes)? {
            "jpg" => ImageFormat::Jpeg,
            "png" => ImageFormat::Png,
            _ => return None,
        };
        let reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), kind);
        let mut decoder = reader.into_decoder().ok()?;
        let (width, height) = decoder.dimensions();
        if width.checked_mul(height)? > MOST_PIXELS
            || !matches!(decoder.color_type(), ColorType::Rgb8 | ColorType::L8)
            || decoder.original_color_type() == image::ExtendedColorType::Cmyk8
        {
            return None;
        }
        // MuPDF knows about colors that are not those of the screen.
        let profile = decoder.icc_profile().ok()?;
        if profile.is_some_and(|profile| !is_srgb(&profile)) {
            return None;
        }
        let picture = image::DynamicImage::from_decoder(decoder).ok()?;
        Some(Self {
            width: width as usize,
            height: height as usize,
            bytes: picture.into_rgb8().into_raw(),
        })
    }

    /// The colors beside the picture when it is at `area` of the page.
    fn edges(&self, area: Rect) -> [[u8; 3]; 2] {
        edges(&self.bytes, 3, (self.width, self.height), beside(area))
    }
}

/// Whether a color profile says it is sRGB, in one byte a letter or two.
fn is_srgb(profile: &[u8]) -> bool {
    let has = |name: &[u8]| profile.windows(name.len()).any(|part| part == name);
    has(b"sRGB") || has(b"s\0R\0G\0B")
}

struct CoverDisplay {
    /// The page with nothing beside the picture.
    page: Arc<dyn PageDisplay>,
    area: Rect,
    picture: Arc<[u8]>,
    decoded: OnceLock<Option<Pixels>>,
    /// The colors beside the picture, as far as a small drawing tells, and
    /// from the decoded picture. A small drawing does not wait for those.
    seen: OnceLock<[[u8; 3]; 2]>,
    exact: OnceLock<[[u8; 3]; 2]>,
}

impl CoverDisplay {
    /// The decoded picture, when it is to be `width` pixels wide and so is
    /// quicker to draw here.
    fn decoded(&self, width: usize) -> Option<&Pixels> {
        if self.decoded.get().is_none() {
            let native = image::ImageReader::new(std::io::Cursor::new(&*self.picture))
                .with_guessed_format()
                .ok()?
                .into_dimensions()
                .ok()?;
            if native.0 as usize >= width * 2 {
                return None;
            }
        }
        self.decoded
            .get_or_init(|| Pixels::read(&self.picture))
            .as_ref()
    }
}

impl PageDisplay for CoverDisplay {
    fn size(&self) -> Size {
        self.page.size()
    }

    fn render(&self, scale: f32, area: PixelRect) -> crate::engine::Result<Bitmap> {
        let inner = Inner::new(self.area, scale);
        let mut bitmap = match self.decoded(inner.width()) {
            Some(pixels) => inner.draw(pixels, area),
            None => self.page.render(scale, area)?,
        };
        if inner.free(self.size(), scale) {
            let free = match self.decoded.get() {
                Some(Some(pixels)) => self.exact.get_or_init(|| pixels.edges(self.area)),
                _ => self.seen.get_or_init(|| {
                    if scale >= GLANCE && area == whole(self.size(), scale) {
                        seen(&bitmap, scale, self.area)
                    } else {
                        glance(self.page.as_ref(), self.area)
                    }
                }),
            };
            inner.paint_free(*free, area, &mut bitmap);
        }
        Ok(bitmap)
    }

    fn text(&self) -> crate::engine::Result<TextLayout> {
        Ok(TextLayout::default())
    }

    fn search(&self, _needle: &str) -> crate::engine::Result<Vec<Quad>> {
        Ok(Vec::new())
    }
}

/// Whether what is free is left and right of the picture, not above and below.
fn beside(area: Rect) -> bool {
    area.y0 <= area.x0
}

fn whole(page: Size, scale: f32) -> PixelRect {
    let (width, height) = page_pixels(page, scale);
    PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    }
}

/// The colors beside the picture, from a small drawing of the page, which
/// takes a fraction of the time of a sharp one.
fn glance(page: &dyn PageDisplay, area: Rect) -> [[u8; 3]; 2] {
    match page.render(GLANCE, whole(page.size(), GLANCE)) {
        Ok(bitmap) => seen(&bitmap, GLANCE, area),
        Err(_) => [WHITE; 2],
    }
}

/// The colors beside the picture, from a drawing of the whole page.
fn seen(bitmap: &Bitmap, scale: f32, area: Rect) -> [[u8; 3]; 2] {
    // Only what is all picture.
    let (left, top) = ((area.x0 * scale).ceil(), (area.y0 * scale).ceil());
    let (right, bottom) = ((area.x1 * scale).floor(), (area.y1 * scale).floor());
    let (left, top) = (left as usize, top as usize);
    let (right, bottom) = (right as usize, bottom as usize);
    if right <= left || bottom <= top {
        return [WHITE; 2];
    }
    let rows = bitmap
        .pixels
        .chunks_exact(bitmap.width as usize * 4)
        .take(bottom)
        .skip(top);
    let inside: Vec<u8> = rows
        .flat_map(|row| &row[left * 4..right * 4])
        .copied()
        .collect();
    edges(&inside, 4, (right - left, bottom - top), beside(area))
}

/// The colors of the first and last column of a picture, or row when not
/// `across`: white unless each is of about one color.
fn edges(
    bytes: &[u8],
    channels: usize,
    (width, height): (usize, usize),
    across: bool,
) -> [[u8; 3]; 2] {
    let color = |last: bool| {
        let (count, step, start) = if across {
            (height, width, if last { width - 1 } else { 0 })
        } else {
            (width, 1, if last { width * (height - 1) } else { 0 })
        };
        let mut color = [0; 3];
        for (channel, value) in color.iter_mut().enumerate() {
            let mut line: Vec<u8> = (0..count)
                .filter_map(|at| bytes.get((start + at * step) * channels + channel).copied())
                .collect();
            line.sort_unstable();
            let part = |tenths: usize| line.get(line.len() * tenths / 10).copied();
            if part(9)? - part(1)? > ONE_COLOR {
                return None;
            }
            *value = part(5)?;
        }
        Some(color)
    };
    match (color(false), color(true)) {
        (Some(first), Some(last)) => [first, last],
        _ => [WHITE; 2],
    }
}

/// The picture on the page in device pixels.
struct Inner {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Inner {
    /// The pixels the picture touches, but not by float error.
    fn new(area: Rect, scale: f32) -> Self {
        let low = |at: f32| (at * scale + 0.01).floor() as i32;
        let high = |at: f32| (at * scale - 0.01).ceil() as i32;
        let (left, top) = (low(area.x0), low(area.y0));
        Self {
            left,
            top,
            right: high(area.x1).max(left + 1),
            bottom: high(area.y1).max(top + 1),
        }
    }

    fn width(&self) -> usize {
        (self.right - self.left) as usize
    }

    /// Whether anything of the page is free.
    fn free(&self, page: Size, scale: f32) -> bool {
        let (width, height) = page_pixels(page, scale);
        self.left > 0 || self.top > 0 || self.right < width as i32 || self.bottom < height as i32
    }

    /// Draws the part of the picture in `area`, on white.
    fn draw(&self, picture: &Pixels, area: PixelRect) -> Bitmap {
        let (wide, high) = (area.width as usize, area.height as usize);
        let mut pixels = vec![255; wide * high * 4];
        let columns = Taps::new(
            (self.left, self.right),
            (area.x, area.x + area.width as i32),
            picture.width,
        );
        let rows = Taps::new(
            (self.top, self.bottom),
            (area.y, area.y + area.height as i32),
            picture.height,
        );
        // The columns of the picture that are needed.
        let first = columns.list.first().map_or(0, |taps| taps.from);
        let last = columns
            .list
            .last()
            .map_or(0, |taps| taps.from + taps.weights.len());
        let draw = |rows: &[Tap], lines: &mut [u8]| {
            let mut mixed = vec![0u16; (last - first) * 3];
            for (row, line) in rows.iter().zip(lines.chunks_exact_mut(wide * 4)) {
                // Rows are mixed before columns, many pixels at a time.
                mixed.fill(0);
                for (at, weight) in row.weights.iter().enumerate() {
                    let start = (row.from + at) * picture.width;
                    let line = &picture.bytes[(start + first) * 3..(start + last) * 3];
                    for (sum, value) in mixed.iter_mut().zip(line) {
                        *sum += u16::from(*value) * weight;
                    }
                }
                let out = line[columns.start * 4..].as_chunks_mut::<4>().0;
                for (pixel, column) in out.iter_mut().zip(&columns.list) {
                    // Halves are rounded up.
                    let mut sums = [1u32 << 15; 3];
                    let from = (column.from - first) * 3;
                    let part = &mixed[from..from + column.weights.len() * 3];
                    for (value, weight) in part.as_chunks::<3>().0.iter().zip(&column.weights) {
                        let weight = u32::from(*weight);
                        sums[0] += u32::from(value[0]) * weight;
                        sums[1] += u32::from(value[1]) * weight;
                        sums[2] += u32::from(value[2]) * weight;
                    }
                    pixel[..3].copy_from_slice(&sums.map(|sum| (sum >> 16) as u8));
                }
            }
        };
        // A large part goes to a few threads, as the reader waits for it.
        let share = rows
            .list
            .len()
            .div_ceil(if wide * high > 1 << 18 { 4 } else { 1 });
        let lines = pixels.get_mut(rows.start * wide * 4..).unwrap_or(&mut []);
        std::thread::scope(|scope| {
            let mut parts = rows
                .list
                .chunks(share.max(1))
                .zip(lines.chunks_mut(share.max(1) * wide * 4));
            let own = parts.next();
            for (rows, lines) in parts {
                scope.spawn(move || draw(rows, lines));
            }
            if let Some((rows, lines)) = own {
                draw(rows, lines);
            }
        });
        Bitmap {
            width: area.width,
            height: area.height,
            pixels,
        }
    }

    /// Paints what is beside the picture in `area`.
    fn paint_free(&self, [first, last]: [[u8; 3]; 2], area: PixelRect, bitmap: &mut Bitmap) {
        let rows = bitmap.pixels.chunks_exact_mut(area.width as usize * 4);
        for (y, row) in (area.y..).zip(rows) {
            for (x, pixel) in (area.x..).zip(row.as_chunks_mut::<4>().0) {
                let color = if x < self.left || y < self.top {
                    first
                } else if x >= self.right || y >= self.bottom {
                    last
                } else {
                    continue;
                };
                pixel[..3].copy_from_slice(&color);
            }
        }
    }
}

/// The pixels of a picture that make each pixel shown, along one side.
struct Taps {
    /// How far into the area the picture starts.
    start: usize,
    list: Vec<Tap>,
}

struct Tap {
    from: usize,
    /// In parts of 256, which they make together.
    weights: Vec<u16>,
}

impl Taps {
    /// For the pixels of `area` in `shown`, which `count` pixels fill.
    fn new(shown: (i32, i32), area: (i32, i32), count: usize) -> Self {
        let ratio = count as f32 / (shown.1 - shown.0) as f32;
        // Smaller than it is, each pixel is a mean of all it stands for.
        let reach = ratio.max(1.0);
        let from = shown.0.max(area.0);
        let until = shown.1.min(area.1).max(from);
        let tap = |at: i32| {
            let middle = ((at - shown.0) as f32 + 0.5) * ratio - 0.5;
            let low = (middle - reach).ceil().max(0.0) as usize;
            let low = low.min(count - 1);
            let high = ((middle + reach).floor().max(0.0) as usize).clamp(low, count - 1);
            let weight = |at: usize| (1.0 - (at as f32 - middle).abs() / reach).max(0.0);
            let all: f32 = (low..=high).map(weight).sum();
            // Rounded so that the whole stays whole.
            let (mut sum, mut given) = (0.0, 0);
            let weights = (low..=high)
                .map(|at| {
                    sum += weight(at);
                    let until = if at == high || all <= 0.0 {
                        256
                    } else {
                        (sum / all * 256.0).round() as u16
                    };
                    let own = until - given;
                    given = until;
                    own
                })
                .collect();
            Tap { from: low, weights }
        };
        Self {
            start: (from - area.0).max(0) as usize,
            list: (from..until).map(tap).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_of(width: u32, height: u32) -> PixelRect {
        PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    #[test]
    fn a_picture_is_drawn_the_same_whole_and_in_parts() {
        let (width, height) = (37, 53);
        let bytes = (0..width * height * 3).map(|at| (at * 7 % 251) as u8);
        let picture = Pixels {
            width,
            height,
            bytes: bytes.collect(),
        };
        for scale in [0.05, 0.31, 1.0] {
            let inner = Inner::new(Rect::new(20.0, 0.0, 412.0, 648.0), scale);
            let (wide, high) = page_pixels(Size::new(PAGE.0, PAGE.1), scale);
            let all = inner.draw(&picture, all_of(wide, high));
            let area = PixelRect {
                x: wide as i32 / 3,
                y: high as i32 / 3,
                width: wide / 2,
                height: high / 2,
            };
            let part = inner.draw(&picture, area);
            for y in 0..area.height {
                let from = |x: u32, y: u32, wide: u32| ((y * wide + x) * 4) as usize;
                let start = from(area.x as u32, area.y as u32 + y, wide);
                let length = area.width as usize * 4;
                assert_eq!(
                    all.pixels[start..start + length],
                    part.pixels[from(0, y, area.width)..][..length]
                );
            }
        }
    }

    #[test]
    fn one_color_stays_that_color_and_is_the_color_of_its_edges() {
        let picture = Pixels {
            width: 90,
            height: 40,
            bytes: [12, 200, 99].repeat(90 * 40),
        };
        let inner = Inner::new(Rect::new(0.0, 200.0, 432.0, 392.0), 0.5);
        let mut made = inner.draw(&picture, all_of(216, 324));
        let free = edges(&picture.bytes, 3, (90, 40), false);
        assert_eq!(free, [[12, 200, 99]; 2]);
        assert_eq!(made.pixels[..3], WHITE);
        inner.paint_free(free, all_of(216, 324), &mut made);
        assert!(
            made.pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [12, 200, 99, 255])
        );
        // An edge of many colors has none.
        let mut bytes = picture.bytes.clone();
        bytes[..90 * 3 / 2].fill(0);
        assert_eq!(edges(&bytes, 3, (90, 40), false), [WHITE; 2]);
    }
}
