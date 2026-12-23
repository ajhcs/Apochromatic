//! Writes the PDF a slide becomes. Fonts and pictures used on several pages
//! are written once.

use std::collections::{BTreeMap, HashMap};
use std::io::Write as _;
use std::sync::Arc;

use apochromatic_fonts::{Face, FontBook, Glyph, Subset};
use flate2::Compression;
use flate2::write::ZlibEncoder;

use crate::effects::Effects;
use crate::image::{self, Picked, Pictures, Source, push_int};
use crate::types::{
    Affine, Cap, Color, Gradient, GradientKind, Hatch, Join, Paint, Path, Point, Rect, Segment,
    Stroke,
};

/// Page sizes the format allows.
const MAX_PAGE: f32 = 14400.0;
/// Offsets closer than this in a gradient are pulled apart: stitching
/// functions need them to rise.
const STOP_GAP: f32 = 1.0e-4;
const MAX_STOPS: usize = 256;
/// Hard stops need a pen at the same place; below this a TJ gap is noise.
const TJ_NOISE: f32 = 0.02;
const ITALIC_SLANT: f32 = 0.212_556_56; // tan(12 degrees)

/// A PDF being made.
#[derive(Default)]
pub struct Pdf {
    /// The next object number; 1 and 2 are the catalog and the page tree.
    next: u32,
    pictures: HashMap<String, Option<Picture>>,
    images: Vec<StoredImage>,
    /// The largest size, in points, each picture is drawn at.
    usage: HashMap<u32, [f32; 2]>,
    store: Arc<Pictures>,
    /// Where text inside a picture finds its fonts.
    book: Option<Arc<FontBook>>,
    pages: Vec<PageData>,
    forms: Vec<FormData>,
    fonts: BTreeMap<u64, FontEntry>,
    coded: Vec<(Arc<CodedFont>, u32)>,
}

/// A Type 1 font drawn by its own character codes, as TeX does.
pub struct CodedFont {
    /// The parts of the program: plain text, encrypted, and the zeros.
    pub program: [Vec<u8>; 3],
    /// As shares of the font size.
    pub widths: Vec<f32>,
    /// What each code stands for; empty when nothing does.
    pub text: Vec<String>,
    /// The glyph each code draws, where it is not the program's own choice.
    pub glyphs: Option<Vec<String>>,
}

/// A picture in the PDF, `width` by `height` pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    #[allow(dead_code)]
    pub(crate) object: u32,
}

impl Picture {
    /// What a page calls it among its pictures.
    pub fn name(&self) -> String {
        format!("Im{}", self.object)
    }
}

struct StoredImage {
    object: u32,
    key: String,
    width: u32,
    height: u32,
    source: Source,
}

/// Letters placed on a line: the first at `x`, `y` on the baseline.
pub(crate) struct GlyphRun<'a> {
    pub face: &'a Arc<Face>,
    pub size: f32,
    pub x: f32,
    pub y: f32,
    pub glyphs: &'a [Glyph],
    pub text: &'a str,
}

/// A page being drawn. Coordinates are points from its top left.
pub struct Canvas {
    width: f32,
    height: f32,
    ops: Vec<u8>,
    ctm: Affine,
    /// Where user space sits in the space patterns are placed in: the page
    /// flip for a page, nothing for a picture drawn as a form.
    base: Affine,
    drawn: bool,
    saved: Vec<Affine>,
    gstates: Vec<GState>,
    alphas: HashMap<(u16, u16), usize>,
    shadings: Vec<Vec<u8>>,
    patterns: Vec<Vec<u8>>,
    masks: Vec<Mask>,
    hatches: Vec<Hatch>,
    images: Vec<u32>,
    /// The largest size in points each picture was placed at.
    uses: HashMap<u32, [f32; 2]>,
    fonts: BTreeMap<u64, FontUse>,
    coded: Vec<Arc<CodedFont>>,
}

enum GState {
    Alpha { fill: f32, stroke: f32 },
    Mask(usize),
}

/// A luminosity mask: where it is light, what is drawn shows.
struct Mask {
    bbox: [f32; 4],
    content: MaskContent,
}

enum MaskContent {
    /// The opacity of a gradient.
    Shading(Vec<u8>),
    /// A picture stretched over the box: white, in its own opacity.
    Picture(u32),
}

struct PageData {
    object: u32,
    contents: u32,
    width: f32,
    height: f32,
    content: Vec<u8>,
    resources: Vec<u8>,
    annotations: Vec<u8>,
    extras: Vec<Extra>,
}

/// A drawn picture, kept as a form so it is written once and drawn like any
/// other picture.
struct FormData {
    object: u32,
    width: f32,
    height: f32,
    content: Vec<u8>,
    resources: Vec<u8>,
    extras: Vec<Extra>,
}

/// An object only one page uses, such as a mask.
struct Extra {
    object: u32,
    dictionary: Vec<u8>,
    data: Vec<u8>,
}

/// What the pages drew with one face.
struct FontUse {
    face: Arc<Face>,
    glyphs: BTreeMap<u16, GlyphInfo>,
}

struct GlyphInfo {
    /// Width in thousandths of the font size.
    width: u32,
    text: String,
}

struct FontEntry {
    used: FontUse,
    /// Five objects from here: Type0, CID font, descriptor, file, ToUnicode.
    object: u32,
}

impl Pdf {
    pub fn new() -> Self {
        Self {
            next: 3,
            ..Self::default()
        }
    }

    /// A PDF that keeps its decoded pictures in `store`, which lives as long
    /// as the deck, so a picture on every slide is decoded once.
    pub(crate) fn with_pictures(store: Arc<Pictures>) -> Self {
        Self {
            store,
            ..Self::new()
        }
    }

    /// Lets text in metafiles be drawn with fonts from `book`.
    pub(crate) fn with_fonts(mut self, book: Arc<FontBook>) -> Self {
        self.book = Some(book);
        self
    }

    pub(crate) fn fonts(&self) -> Option<&Arc<FontBook>> {
        self.book.as_ref()
    }

    fn allocate(&mut self, count: u32) -> u32 {
        let first = self.next.max(3);
        self.next = first + count;
        first
    }

    /// Adds the fonts a drawing uses to the document, and says which objects
    /// they are.
    fn register_fonts(&mut self, canvas: &mut Canvas) -> Vec<(u64, u32)> {
        let mut font_objects = Vec::new();
        for (id, used) in std::mem::take(&mut canvas.fonts) {
            let entry = match self.fonts.get_mut(&id) {
                Some(entry) => {
                    merge_glyphs(&mut entry.used, used);
                    entry
                }
                None => {
                    let object = self.allocate(5);
                    self.fonts.entry(id).or_insert(FontEntry { used, object })
                }
            };
            font_objects.push((id, entry.object));
        }
        font_objects
    }

    /// What [`Pdf::picture`] gave for `key` before, if it was asked.
    pub(crate) fn known_picture(&self, key: &str) -> Option<Option<Picture>> {
        self.pictures.get(key).copied()
    }

    /// Adds a picture file, or finds the one added before under `key` (its
    /// part name). `None` when it cannot be decoded. JPEG and plain PNG data
    /// go in as they are, undecoded.
    pub fn picture(&mut self, key: &str, bytes: &[u8]) -> Option<Picture> {
        if let Some(known) = self.pictures.get(key) {
            return *known;
        }
        let made = match image::open(bytes) {
            Some(opened) => Some(self.add_image(key, opened)),
            None => self.vector(key, bytes, &Effects::default()),
        };
        self.pictures.insert(key.to_owned(), made);
        made
    }

    /// Like [`Pdf::picture`], with the colors of the picture changed by
    /// `effects`. A picture that is not made of pixels, or that has no
    /// effects, comes out as it is.
    pub(crate) fn picture_with(
        &mut self,
        key: &str,
        bytes: &[u8],
        effects: &Effects,
    ) -> Option<Picture> {
        if effects.is_plain() {
            return self.picture(key, bytes);
        }
        let changed = format!("{key}~{}", effects.tag());
        if let Some(known) = self.pictures.get(&changed) {
            return *known;
        }
        let made = match image::pixels(bytes) {
            Some(mut pixels) => {
                effects.apply(&mut pixels);
                let opened = image::Opened {
                    width: pixels.width,
                    height: pixels.height,
                    source: Source::Decoded(pixels),
                };
                Some(self.add_image(&changed, opened))
            }
            None => self.vector(&changed, bytes, effects),
        };
        self.pictures.insert(changed, made);
        made
    }

    /// SVG and drawn metafiles, as forms.
    fn vector(&mut self, key: &str, bytes: &[u8], effects: &Effects) -> Option<Picture> {
        let unpacked = image::gunzip_if_packed(bytes)?;
        let data = unpacked.as_deref().unwrap_or(bytes);
        let canvas = if crate::emf::is_emf(data) {
            crate::emf::draw(self, key, data, effects)?
        } else if crate::wmf::is_wmf(data) {
            let converted = crate::wmf::to_emf(data)?;
            crate::emf::draw(self, key, &converted, effects)?
        } else if crate::svg::looks_like_svg(data) {
            crate::svg::draw(self, key, data)?
        } else {
            return None;
        };
        Some(self.add_form(canvas))
    }

    /// Keeps a finished drawing as a picture.
    pub(crate) fn add_form(&mut self, mut canvas: Canvas) -> Picture {
        let font_objects = self.register_fonts(&mut canvas);
        while canvas.saved.pop().is_some() {
            canvas.ops.extend_from_slice(b"Q\n");
        }
        // A form can be placed at any size, so what it holds is not reduced.
        self.merge_usage(&canvas.uses, f32::INFINITY);
        let object = self.allocate(1);
        let mut extras = Vec::new();
        for mask in &canvas.masks {
            extras.push(mask_form(self.allocate(1), mask));
        }
        for hatch in &canvas.hatches {
            extras.push(hatch_tile(self.allocate(1), hatch, canvas.base));
        }
        let resources = canvas.resources(&extras, &font_objects, &[]);
        let pixels = |points: f32| (points / 0.75).round().clamp(1.0, 1.0e6) as u32;
        let picture = Picture {
            width: pixels(canvas.width),
            height: pixels(canvas.height),
            object,
        };
        self.forms.push(FormData {
            object,
            width: canvas.width,
            height: canvas.height,
            content: canvas.ops,
            resources,
            extras,
        });
        picture
    }

    fn merge_usage(&mut self, uses: &HashMap<u32, [f32; 2]>, factor: f32) {
        for (object, size) in uses {
            let size = [size[0] * factor, size[1] * factor];
            let known = self.usage.entry(*object).or_insert([0.0; 2]);
            known[0] = known[0].max(size[0]);
            known[1] = known[1].max(size[1]);
        }
    }

    pub(crate) fn add_image(&mut self, key: &str, opened: image::Opened) -> Picture {
        let object = self.allocate(1);
        self.images.push(StoredImage {
            object,
            key: key.to_owned(),
            width: opened.width,
            height: opened.height,
            source: opened.source,
        });
        Picture {
            width: opened.width,
            height: opened.height,
            object,
        }
    }

    pub fn page(&mut self, width: f32, height: f32) -> Canvas {
        let clean = |size: f32| {
            if size.is_finite() {
                size.clamp(1.0, MAX_PAGE)
            } else {
                1.0
            }
        };
        Canvas::new(clean(width), clean(height))
    }

    fn register_coded(&mut self, canvas: &Canvas) -> Vec<u32> {
        let mut objects = Vec::new();
        for font in &canvas.coded {
            let known = self
                .coded
                .iter()
                .find(|(known, _)| Arc::ptr_eq(known, font));
            let object = match known {
                Some((_, object)) => *object,
                None => {
                    // The font, its descriptor, its file and what it says.
                    let object = self.allocate(4);
                    self.coded.push((Arc::clone(font), object));
                    object
                }
            };
            objects.push(object);
        }
        objects
    }

    /// Puts a drawn page at the end, with links to web addresses.
    pub fn finish_page(&mut self, mut canvas: Canvas, links: &[(Rect, String)]) {
        while canvas.saved.pop().is_some() {
            canvas.ops.extend_from_slice(b"Q\n");
        }
        self.merge_usage(&canvas.uses, 1.0);
        let object = self.allocate(2);
        let mut extras = Vec::new();
        for mask in &canvas.masks {
            extras.push(mask_form(self.allocate(1), mask));
        }
        for hatch in &canvas.hatches {
            extras.push(hatch_tile(self.allocate(1), hatch, canvas.base));
        }
        let font_objects = self.register_fonts(&mut canvas);
        let coded = self.register_coded(&canvas);
        let resources = canvas.resources(&extras, &font_objects, &coded);
        let annotations = annotations(links, canvas.height);
        self.pages.push(PageData {
            object,
            contents: object + 1,
            width: canvas.width,
            height: canvas.height,
            content: canvas.ops,
            resources,
            annotations,
            extras,
        });
    }

    /// Writes the pictures that were drawn, each at the size it needs.
    fn write_images(&mut self, out: &mut Out, compress: bool) {
        let mut next = self.next.max(3);
        for stored in std::mem::take(&mut self.images) {
            let Some(&[across, down]) = self.usage.get(&stored.object) else {
                continue;
            };
            let native = (stored.width, stored.height);
            let picked = match stored.source {
                Source::Ready(picture) => Picked::Packed(Arc::new(image::Prepared {
                    color: picture,
                    mask: None,
                })),
                source => {
                    let Some(picked) =
                        self.picked(&stored.key, source, native, (across, down), compress)
                    else {
                        continue;
                    };
                    picked
                }
            };
            match picked {
                Picked::Packed(picture) => {
                    let mask = picture.mask.is_some().then(|| take(&mut next));
                    let dictionary = picture.color.dictionary(mask);
                    out.raw_stream(stored.object, &dictionary, b"", picture.color.payload());
                    if let (Some(object), Some(alpha)) = (mask, &picture.mask) {
                        let dictionary = alpha.dictionary(None);
                        out.raw_stream(object, &dictionary, b"", alpha.payload());
                    }
                }
                Picked::Decoded(picture) => {
                    let mask = picture.alpha.is_some().then(|| take(&mut next));
                    let dictionary = picture.dictionary(mask);
                    out.raw_stream(stored.object, &dictionary, b"", picture.payload());
                    if let (Some(object), Some(alpha)) = (mask, &picture.alpha) {
                        let dictionary = image::mask(picture.width, picture.height);
                        out.raw_stream(object, &dictionary, b"", alpha);
                    }
                }
            }
        }
    }

    /// The picture as it is to be written. A file that is kept is packed whole;
    /// a slide is cut to what a screen can show, from the store when it is
    /// there, and otherwise from the decoded samples.
    fn picked(
        &self,
        key: &str,
        source: Source,
        native: (u32, u32),
        drawn: (f32, f32),
        compress: bool,
    ) -> Option<Picked> {
        if compress {
            let samples = self.store.decoded(key, source)?;
            return Some(Picked::Packed(Arc::new(image::pack_shared(
                samples, native,
            )?)));
        }
        let target = (reduced(native.0, drawn.0), reduced(native.1, drawn.1));
        self.store.view(key, target, source)
    }

    /// The file. `compress` deflates it, for one that is kept.
    pub fn finish(mut self, compress: bool) -> Vec<u8> {
        let mut out = Out::new(self.next.max(3));
        out.buffer
            .extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");
        for (id, entry) in &self.fonts {
            write_font(&mut out, *id, entry, compress);
        }
        for (font, object) in &self.coded {
            write_coded(&mut out, font, *object, compress);
        }
        self.write_images(&mut out, compress);
        for form in &self.forms {
            write_form(&mut out, form, compress);
        }
        let mut kids = Vec::new();
        for page in &self.pages {
            write_page(&mut out, page, compress);
            kids.extend_from_slice(b" ");
            push_int(&mut kids, u64::from(page.object));
            kids.extend_from_slice(b" 0 R");
        }
        out.begin(2);
        out.buffer.extend_from_slice(b"<< /Type /Pages /Kids [");
        out.buffer.extend_from_slice(&kids);
        out.buffer.extend_from_slice(b" ] /Count ");
        push_int(&mut out.buffer, self.pages.len() as u64);
        out.buffer.extend_from_slice(b" >>\nendobj\n");
        out.begin(1);
        out.buffer
            .extend_from_slice(b"<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.finish()
    }
}

fn merge_glyphs(into: &mut FontUse, from: FontUse) {
    for (id, info) in from.glyphs {
        let known = into.glyphs.entry(id).or_insert(GlyphInfo {
            width: info.width,
            text: String::new(),
        });
        if known.text.is_empty() {
            known.text = info.text;
        }
    }
}

/// The bytes of the file being written, and where each object starts.
struct Out {
    buffer: Vec<u8>,
    offsets: Vec<usize>,
}

impl Out {
    fn new(count: u32) -> Self {
        Self {
            buffer: Vec::with_capacity(16 * 1024),
            offsets: vec![0; count as usize],
        }
    }

    fn begin(&mut self, object: u32) {
        let at = object as usize;
        if at >= self.offsets.len() {
            self.offsets.resize(at + 1, 0);
        }
        self.offsets[at] = self.buffer.len();
        push_int(&mut self.buffer, u64::from(object));
        self.buffer.extend_from_slice(b" 0 obj\n");
    }

    /// A stream object. `dictionary` holds the entries other than the length
    /// and the filter, which is added when deflating helps.
    fn stream(&mut self, object: u32, dictionary: &[u8], data: &[u8], compress: bool) {
        let packed = if compress && data.len() > 48 {
            deflate(data).filter(|packed| packed.len() < data.len())
        } else {
            None
        };
        let (data, filter) = match &packed {
            Some(packed) => (packed.as_slice(), &b" /Filter /FlateDecode"[..]),
            None => (data, &b""[..]),
        };
        self.raw_stream(object, dictionary, filter, data);
    }

    fn raw_stream(&mut self, object: u32, dictionary: &[u8], filter: &[u8], data: &[u8]) {
        self.begin(object);
        self.buffer.extend_from_slice(b"<< ");
        self.buffer.extend_from_slice(dictionary);
        self.buffer.extend_from_slice(filter);
        self.buffer.extend_from_slice(b" /Length ");
        push_int(&mut self.buffer, data.len() as u64);
        self.buffer.extend_from_slice(b" >>\nstream\n");
        self.buffer.extend_from_slice(data);
        self.buffer.extend_from_slice(b"\nendstream\nendobj\n");
    }

    fn finish(mut self) -> Vec<u8> {
        let start = self.buffer.len();
        self.buffer.extend_from_slice(b"xref\n0 ");
        push_int(&mut self.buffer, self.offsets.len() as u64);
        self.buffer.extend_from_slice(b"\n0000000000 65535 f \n");
        for &offset in self.offsets.iter().skip(1) {
            if offset == 0 {
                self.buffer.extend_from_slice(b"0000000000 65535 f \n");
            } else {
                let _ = writeln!(self.buffer, "{offset:010} 00000 n ");
            }
        }
        self.buffer.extend_from_slice(b"trailer\n<< /Size ");
        push_int(&mut self.buffer, self.offsets.len() as u64);
        self.buffer
            .extend_from_slice(b" /Root 1 0 R >>\nstartxref\n");
        push_int(&mut self.buffer, start as u64);
        self.buffer.extend_from_slice(b"\n%%EOF\n");
        self.buffer
    }
}

fn deflate(data: &[u8]) -> Option<Vec<u8>> {
    let mut encoder =
        ZlibEncoder::new(Vec::with_capacity(data.len() / 2 + 16), Compression::new(6));
    encoder.write_all(data).ok()?;
    encoder.finish().ok()
}

fn write_page(out: &mut Out, page: &PageData, compress: bool) {
    for extra in &page.extras {
        out.stream(extra.object, &extra.dictionary, &extra.data, compress);
    }
    let mut header = Vec::with_capacity(32);
    header.extend_from_slice(b"1 0 0 -1 0 ");
    num(&mut header, page.height);
    header.extend_from_slice(b" cm\n");
    header.extend_from_slice(&page.content);
    out.stream(page.contents, b"", &header, compress);
    out.begin(page.object);
    let buffer = &mut out.buffer;
    buffer.extend_from_slice(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ");
    num(buffer, page.width);
    buffer.push(b' ');
    num(buffer, page.height);
    buffer.extend_from_slice(b"] /Contents ");
    push_int(buffer, u64::from(page.contents));
    buffer.extend_from_slice(b" 0 R /Resources ");
    buffer.extend_from_slice(&page.resources);
    if !page.annotations.is_empty() {
        buffer.extend_from_slice(b" /Annots [");
        buffer.extend_from_slice(&page.annotations);
        buffer.extend_from_slice(b" ]");
    }
    buffer.extend_from_slice(b" >>\nendobj\n");
}

/// A picture's drawing is in points from its top left; the matrix takes that
/// to the unit square that pictures are placed by.
fn write_form(out: &mut Out, form: &FormData, compress: bool) {
    for extra in &form.extras {
        out.stream(extra.object, &extra.dictionary, &extra.data, compress);
    }
    let (width, height) = (f64::from(form.width), f64::from(form.height));
    let mut dictionary = Vec::with_capacity(200 + form.resources.len());
    let _ = write!(
        dictionary,
        "/Type /XObject /Subtype /Form /BBox [0 0 {width} {height}] /Matrix [{} 0 0 {} 0 1] /Resources ",
        1.0 / width,
        -1.0 / height
    );
    dictionary.extend_from_slice(&form.resources);
    out.stream(form.object, &dictionary, &form.content, compress);
}

/// Pixels a picture needs along one side when it is drawn `points` long:
/// about 330 to the inch, and left alone unless that would save a fifth.
fn reduced(native: u32, points: f32) -> u32 {
    if !points.is_finite() || points <= 0.0 {
        return native;
    }
    let wanted = (points * 330.0 / 72.0).ceil();
    if native as f32 > wanted * 1.25 {
        wanted.max(1.0) as u32
    } else {
        native
    }
}

/// How many pixels of a pattern one tile goes on for.
const HATCH_STEP: u32 = 32;
/// How many more it has, under or over the tiles after it.
const HATCH_LAP: u32 = 8;

/// The tile of a pattern: its pixels, eight to a side repeated a few times,
/// and 96 to the inch as Office shows them.
///
/// Tiles seldom start on a screen pixel, so between two that only touch the
/// page would show. A tile with both colors of the pattern reaches over the
/// next ones, which look the same there.
fn hatch_tile(object: u32, hatch: &Hatch, base: Affine) -> Extra {
    let covers = unit(hatch.front.alpha) >= 0.999 && unit(hatch.back.alpha) >= 0.999;
    let side = HATCH_STEP + if covers { HATCH_LAP } else { 0 };
    let mut dictionary = Vec::with_capacity(160);
    let _ = write!(
        dictionary,
        "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 2 /BBox [0 0 {side} {side}] \
         /XStep {HATCH_STEP} /YStep {HATCH_STEP} /Resources << >> /Matrix [",
    );
    for value in Affine::scale(0.75, 0.75).then(base).0 {
        num(&mut dictionary, value);
        dictionary.push(b' ');
    }
    dictionary.push(b']');
    let mut data = Vec::new();
    if covers {
        color_operator(&mut data, hatch.back, "rg");
        let _ = writeln!(data, "0 0 {side} {side} re f");
    }
    color_operator(&mut data, hatch.front, "rg");
    for (y, row) in (0..side).zip(hatch.rows.iter().cycle()) {
        let row = u64::from_be_bytes([*row; 8]);
        let mut x = 0;
        while x < side {
            let length = (row << x).leading_ones().min(side - x);
            if length > 0 {
                let _ = writeln!(data, "{x} {y} {length} 1 re");
            }
            x += length.max(1);
        }
    }
    data.extend_from_slice(b"f\n");
    Extra {
        object,
        dictionary,
        data,
    }
}

fn mask_form(object: u32, mask: &Mask) -> Extra {
    let mut dictionary = Vec::with_capacity(512);
    dictionary.extend_from_slice(b"/Type /XObject /Subtype /Form /BBox [");
    for (at, value) in mask.bbox.iter().enumerate() {
        if at > 0 {
            dictionary.push(b' ');
        }
        num(&mut dictionary, *value);
    }
    dictionary.extend_from_slice(b"] /Group << /S /Transparency /CS /DeviceGray >> /Resources << ");
    let mut data = Vec::new();
    match &mask.content {
        MaskContent::Shading(shading) => {
            dictionary.extend_from_slice(b"/Shading << /S ");
            dictionary.extend_from_slice(shading);
            data.extend_from_slice(b"/S sh\n");
        }
        MaskContent::Picture(picture) => {
            let _ = write!(dictionary, "/XObject << /M {picture} 0 R");
            let [left, top, right, bottom] = mask.bbox;
            let place = Affine([right - left, 0.0, 0.0, top - bottom, left, bottom]);
            matrix(&mut data, place, "cm");
            data.extend_from_slice(b"/M Do\n");
        }
    }
    dictionary.extend_from_slice(b" >> >>");
    Extra {
        object,
        dictionary,
        data,
    }
}

fn annotations(links: &[(Rect, String)], page_height: f32) -> Vec<u8> {
    let mut out = Vec::new();
    for (rect, url) in links {
        let finite = [rect.x, rect.y, rect.width, rect.height]
            .iter()
            .all(|value| value.is_finite());
        if !finite {
            continue;
        }
        out.extend_from_slice(b" << /Type /Annot /Subtype /Link /Border [0 0 0] /Rect [");
        num(&mut out, rect.x);
        out.push(b' ');
        num(&mut out, page_height - rect.y - rect.height);
        out.push(b' ');
        num(&mut out, rect.x + rect.width);
        out.push(b' ');
        num(&mut out, page_height - rect.y);
        out.extend_from_slice(b"] /A << /S /URI /URI (");
        escape_uri(&mut out, url);
        out.extend_from_slice(b") >> >>");
    }
    out
}

/// A literal string holding an address: bytes that are not plain ASCII are
/// percent encoded, as addresses are.
fn escape_uri(out: &mut Vec<u8>, url: &str) {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    for &byte in url.as_bytes() {
        match byte {
            b'(' | b')' => {
                out.push(b'\\');
                out.push(byte);
            }
            b'\\' | 0..=0x20 | 0x7F.. => {
                out.push(b'%');
                out.push(DIGITS[usize::from(byte >> 4)]);
                out.push(DIGITS[usize::from(byte & 15)]);
            }
            _ => out.push(byte),
        }
    }
}

/// Appends `value` with up to `decimals` digits, no trailing zeros. Values
/// that are not finite are written as 0 so they cannot reach the file.
fn fixed(out: &mut Vec<u8>, value: f32, decimals: u32) {
    let value = if value.is_finite() {
        f64::from(value).clamp(-1.0e7, 1.0e7)
    } else {
        0.0
    };
    let scale = 10i64.pow(decimals);
    let scaled = (value * scale as f64).round() as i64;
    if scaled == 0 {
        out.push(b'0');
        return;
    }
    if scaled < 0 {
        out.push(b'-');
    }
    let magnitude = scaled.unsigned_abs();
    push_int(out, magnitude / scale as u64);
    let mut fraction = magnitude % scale as u64;
    if fraction == 0 {
        return;
    }
    let mut digits = decimals;
    while fraction.is_multiple_of(10) {
        fraction /= 10;
        digits -= 1;
    }
    out.push(b'.');
    let mut text = [b'0'; 8];
    for slot in text[..digits as usize].iter_mut().rev() {
        *slot = b'0' + (fraction % 10) as u8;
        fraction /= 10;
    }
    out.extend_from_slice(&text[..digits as usize]);
}

fn num(out: &mut Vec<u8>, value: f32) {
    fixed(out, value, 3);
}

/// For matrix entries, where a small scale must not round away.
fn num_precise(out: &mut Vec<u8>, value: f32) {
    fixed(out, value, 6);
}

fn operator(out: &mut Vec<u8>, values: &[f32], op: &str) {
    for value in values {
        num(out, *value);
        out.push(b' ');
    }
    out.extend_from_slice(op.as_bytes());
    out.push(b'\n');
}

fn matrix(out: &mut Vec<u8>, transform: Affine, op: &str) {
    for value in transform.0 {
        num_precise(out, value);
        out.push(b' ');
    }
    out.extend_from_slice(op.as_bytes());
    out.push(b'\n');
}

fn unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn color_operator(out: &mut Vec<u8>, color: Color, op: &str) {
    operator(
        out,
        &[unit(color.red), unit(color.green), unit(color.blue)],
        op,
    );
}

fn put_path(out: &mut Vec<u8>, path: &Path) {
    for segment in &path.0 {
        match *segment {
            Segment::Move(p) => operator(out, &[p.x, p.y], "m"),
            Segment::Line(p) => operator(out, &[p.x, p.y], "l"),
            Segment::Curve(a, b, c) => operator(out, &[a.x, a.y, b.x, b.y, c.x, c.y], "c"),
            Segment::Close => out.extend_from_slice(b"h\n"),
        }
    }
}

/// The box around all points of `path`, controls included.
fn bounds(path: &Path) -> Option<[f32; 4]> {
    let mut found: Option<[f32; 4]> = None;
    let mut add = |p: Point| {
        if !p.x.is_finite() || !p.y.is_finite() {
            return;
        }
        let b = found.get_or_insert([p.x, p.y, p.x, p.y]);
        b[0] = b[0].min(p.x);
        b[1] = b[1].min(p.y);
        b[2] = b[2].max(p.x);
        b[3] = b[3].max(p.y);
    };
    for segment in &path.0 {
        match *segment {
            Segment::Move(p) | Segment::Line(p) => add(p),
            Segment::Curve(a, b, c) => {
                add(a);
                add(b);
                add(c);
            }
            Segment::Close => {}
        }
    }
    found
}

/// Stops sorted into a rising sequence from 0 to 1, with colors as RGBA.
fn prepare_stops(gradient: &Gradient) -> Vec<(f32, [f32; 4])> {
    let mut stops: Vec<(f32, [f32; 4])> = gradient
        .stops
        .iter()
        .take(MAX_STOPS)
        .map(|(offset, color)| {
            let offset = if offset.is_finite() {
                offset.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let rgba = [color.red, color.green, color.blue, color.alpha].map(unit);
            (offset, rgba)
        })
        .collect();
    if let Some(&(_, first)) = stops.first()
        && stops[0].0 > 0.0
    {
        stops.insert(0, (0.0, first));
    }
    if let Some(&(offset, last)) = stops.last()
        && offset < 1.0
    {
        stops.push((1.0, last));
    }
    if stops.len() == 1 {
        let only = stops[0];
        stops.push((1.0, only.1));
    }
    let count = stops.len();
    for at in 1..count.saturating_sub(1) {
        let floor = stops[at - 1].0 + STOP_GAP;
        let ceiling = 1.0 - STOP_GAP * (count - 1 - at) as f32;
        stops[at].0 = stops[at].0.max(floor).min(ceiling.max(floor));
    }
    stops
}

#[derive(Clone, Copy, PartialEq)]
enum Channels {
    Color,
    Alpha,
}

fn put_components(out: &mut Vec<u8>, rgba: &[f32; 4], channels: Channels) {
    out.push(b'[');
    match channels {
        Channels::Color => {
            for (at, value) in rgba[..3].iter().enumerate() {
                if at > 0 {
                    out.push(b' ');
                }
                num(out, *value);
            }
        }
        Channels::Alpha => num(out, rgba[3]),
    }
    out.push(b']');
}

/// Colors between stops as a stitched function of exponential pieces.
fn put_function(out: &mut Vec<u8>, stops: &[(f32, [f32; 4])], channels: Channels) {
    let piece = |out: &mut Vec<u8>, from: &[f32; 4], to: &[f32; 4]| {
        out.extend_from_slice(b"<< /FunctionType 2 /Domain [0 1] /N 1 /C0 ");
        put_components(out, from, channels);
        out.extend_from_slice(b" /C1 ");
        put_components(out, to, channels);
        out.extend_from_slice(b" >>");
    };
    if stops.len() == 2 {
        piece(out, &stops[0].1, &stops[1].1);
        return;
    }
    out.extend_from_slice(b"<< /FunctionType 3 /Domain [0 1] /Functions [");
    for pair in stops.windows(2) {
        out.push(b' ');
        piece(out, &pair[0].1, &pair[1].1);
    }
    out.extend_from_slice(b" ] /Bounds [");
    for (at, stop) in stops[1..stops.len() - 1].iter().enumerate() {
        if at > 0 {
            out.push(b' ');
        }
        fixed(out, stop.0, 5);
    }
    out.extend_from_slice(b"] /Encode [");
    for at in 0..stops.len() - 1 {
        if at > 0 {
            out.push(b' ');
        }
        out.extend_from_slice(b"0 1");
    }
    out.extend_from_slice(b"] >>");
}

fn put_shading(
    out: &mut Vec<u8>,
    kind: GradientKind,
    stops: &[(f32, [f32; 4])],
    channels: Channels,
) {
    match kind {
        GradientKind::Linear { from, to } => {
            out.extend_from_slice(b"<< /ShadingType 2 /Coords [");
            for (at, value) in [from.x, from.y, to.x, to.y].iter().enumerate() {
                if at > 0 {
                    out.push(b' ');
                }
                num(out, *value);
            }
        }
        GradientKind::Radial { center, radius } => {
            out.extend_from_slice(b"<< /ShadingType 3 /Coords [");
            for (at, value) in [center.x, center.y, 0.0, center.x, center.y, radius]
                .iter()
                .enumerate()
            {
                if at > 0 {
                    out.push(b' ');
                }
                num(out, *value);
            }
        }
    }
    out.extend_from_slice(match channels {
        Channels::Color => b"] /ColorSpace /DeviceRGB /Extend [true true] /Function ",
        Channels::Alpha => b"] /ColorSpace /DeviceGray /Extend [true true] /Function ",
    });
    put_function(out, stops, channels);
    out.extend_from_slice(b" >>");
}

/// A gradient that cannot make a shading is painted as its last color.
fn degenerate(kind: GradientKind) -> bool {
    match kind {
        GradientKind::Linear { from, to } => {
            let finite = [from.x, from.y, to.x, to.y].iter().all(|v| v.is_finite());
            !finite || (from.x - to.x).abs() + (from.y - to.y).abs() < 1.0e-4
        }
        GradientKind::Radial { center, radius } => {
            !(center.x.is_finite() && center.y.is_finite() && radius.is_finite()) || radius < 1.0e-4
        }
    }
}

impl Canvas {
    fn new(width: f32, height: f32) -> Self {
        let mut canvas = Self::form(width, height);
        canvas.base = Affine([1.0, 0.0, 0.0, -1.0, 0.0, height]);
        canvas
    }

    /// A drawing that becomes a picture: `width` by `height` points, from its
    /// top left, with no page around it.
    pub(crate) fn form(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            ops: Vec::with_capacity(4096),
            ctm: Affine::IDENTITY,
            base: Affine::IDENTITY,
            drawn: false,
            saved: Vec::new(),
            gstates: Vec::new(),
            alphas: HashMap::new(),
            shadings: Vec::new(),
            patterns: Vec::new(),
            masks: Vec::new(),
            hatches: Vec::new(),
            images: Vec::new(),
            uses: HashMap::new(),
            coded: Vec::new(),
            fonts: BTreeMap::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn content(&self) -> &[u8] {
        &self.ops
    }

    /// Whether anything was drawn.
    pub(crate) fn painted(&self) -> bool {
        self.drawn
    }

    pub fn save(&mut self) {
        self.saved.push(self.ctm);
        self.ops.extend_from_slice(b"q\n");
    }

    pub fn restore(&mut self) {
        if let Some(ctm) = self.saved.pop() {
            self.ctm = ctm;
            self.ops.extend_from_slice(b"Q\n");
        }
    }

    /// Everything drawn until `restore` goes through `transform` first.
    pub fn transform(&mut self, transform: Affine) {
        if transform.0.iter().any(|v| !v.is_finite()) {
            return;
        }
        self.ctm = transform.then(self.ctm);
        matrix(&mut self.ops, transform, "cm");
    }

    /// Limits drawing until `restore` to the inside of `path`.
    pub fn clip(&mut self, path: &Path) {
        self.clip_rule(path, false);
    }

    pub(crate) fn clip_rule(&mut self, path: &Path, even_odd: bool) {
        if path.0.is_empty() {
            self.ops.extend_from_slice(b"0 0 0 0 re W n\n");
            return;
        }
        put_path(&mut self.ops, path);
        self.ops
            .extend_from_slice(if even_odd { b"W* n\n" } else { b"W n\n" });
    }

    pub fn fill(&mut self, path: &Path, paint: &Paint, even_odd: bool) {
        if path.0.is_empty() {
            return;
        }
        match paint {
            Paint::Solid(color) => self.fill_solid(path, *color, even_odd),
            Paint::Gradient(gradient) => self.fill_gradient(path, gradient, even_odd, None),
            Paint::Pattern(hatch) => self.fill_hatch(path, hatch, even_odd),
        }
    }

    fn fill_hatch(&mut self, path: &Path, hatch: &Hatch, even_odd: bool) {
        self.fill_solid(path, hatch.back, even_odd);
        let alpha = unit(hatch.front.alpha);
        if alpha <= 0.0 {
            return;
        }
        let known = self.hatches.iter().position(|other| other == hatch);
        let at = known.unwrap_or_else(|| {
            self.hatches.push(*hatch);
            self.hatches.len() - 1
        });
        self.ops.extend_from_slice(b"q\n");
        if alpha < 0.999 {
            let state = self.alpha_state(alpha, alpha);
            let _ = writeln!(self.ops, "/G{state} gs");
        }
        let _ = writeln!(self.ops, "/Pattern cs /T{at} scn");
        put_path(&mut self.ops, path);
        self.ops
            .extend_from_slice(if even_odd { b"f*\nQ\n" } else { b"f\nQ\n" });
    }

    /// Until `restore`, limits drawing to the inside of these letters, which
    /// can still be found and copied. `line` is drawn around them first, and
    /// what is then painted covers its inner half.
    pub(crate) fn clip_glyphs(&mut self, runs: &[GlyphRun<'_>], line: Option<(Color, f32)>) {
        for run in runs {
            self.record_glyphs(run.face, run.glyphs, run.text);
        }
        let line = line
            .filter(|(color, width)| unit(color.alpha) > 0.0 && width.is_finite() && *width > 0.0);
        let mode = if let Some((color, width)) = line {
            let state = self.alpha_state(1.0, unit(color.alpha));
            let _ = writeln!(self.ops, "/G{state} gs");
            color_operator(&mut self.ops, color, "RG");
            operator(&mut self.ops, &[width], "w");
            5
        } else {
            7
        };
        // One text object: each one that ends narrows the clip further.
        let _ = writeln!(self.ops, "{mode} Tr\nBT");
        for run in runs {
            let finite = run.size.is_finite() && run.x.is_finite() && run.y.is_finite();
            if run.glyphs.is_empty() || !finite || run.size <= 0.0 {
                continue;
            }
            let _ = write!(self.ops, "/F{} ", run.face.id);
            num(&mut self.ops, run.size);
            self.ops.extend_from_slice(b" Tf\n");
            let slant = if run.face.fake_italic {
                ITALIC_SLANT
            } else {
                0.0
            };
            let used = &self.fonts[&run.face.id];
            put_text(
                &mut self.ops,
                run.glyphs,
                run.size,
                run.x,
                run.y,
                slant,
                used,
            );
        }
        self.ops.extend_from_slice(b"ET\n0 Tr\n");
    }

    /// Until `restore`, shows what is drawn only as far as `picture`, a white
    /// one laid over `area`, is opaque, and nothing outside of it.
    pub(crate) fn mask(&mut self, picture: Picture, area: Rect) {
        let [a, b, c, d, ..] = self.ctm.0;
        let size = [area.width * a.hypot(b), area.height * c.hypot(d)];
        let used = self.uses.entry(picture.object).or_insert([0.0; 2]);
        used[0] = used[0].max(size[0]);
        used[1] = used[1].max(size[1]);
        self.gstates.push(GState::Mask(self.masks.len()));
        self.masks.push(Mask {
            bbox: [area.x, area.y, area.x + area.width, area.y + area.height],
            content: MaskContent::Picture(picture.object),
        });
        let _ = writeln!(self.ops, "/G{} gs", self.gstates.len() - 1);
    }

    /// Fills with a gradient laid out in a space of its own: `shade` takes
    /// the gradient's coordinates to the drawing's.
    pub(crate) fn fill_shaded(
        &mut self,
        path: &Path,
        gradient: &Gradient,
        even_odd: bool,
        shade: Affine,
    ) {
        if !path.0.is_empty() {
            self.fill_gradient(path, gradient, even_odd, Some(shade));
        }
    }

    fn fill_solid(&mut self, path: &Path, color: Color, even_odd: bool) {
        self.drawn = true;
        let alpha = unit(color.alpha);
        if alpha <= 0.0 {
            return;
        }
        let translucent = alpha < 0.999;
        if translucent {
            let state = self.alpha_state(alpha, alpha);
            let _ = writeln!(self.ops, "q /G{state} gs");
        }
        color_operator(&mut self.ops, color, "rg");
        put_path(&mut self.ops, path);
        self.ops
            .extend_from_slice(if even_odd { b"f*\n" } else { b"f\n" });
        if translucent {
            self.ops.extend_from_slice(b"Q\n");
        }
    }

    fn fill_gradient(
        &mut self,
        path: &Path,
        gradient: &Gradient,
        even_odd: bool,
        shade: Option<Affine>,
    ) {
        if gradient.stops.is_empty() {
            return;
        }
        self.drawn = true;
        let stops = prepare_stops(gradient);
        if degenerate(gradient.kind) {
            let [red, green, blue, alpha] = stops.last().map_or([0.0; 4], |stop| stop.1);
            let color = Color {
                red,
                green,
                blue,
                alpha,
            };
            return self.fill_solid(path, color, even_odd);
        }
        let (low, high) = alpha_range(&stops);
        if high <= 0.0 {
            return;
        }
        self.ops.extend_from_slice(b"q\n");
        put_path(&mut self.ops, path);
        self.ops
            .extend_from_slice(if even_odd { b"W* n\n" } else { b"W n\n" });
        if let Some(shade) = shade {
            matrix(&mut self.ops, shade, "cm");
        }
        if high - low > 0.002 {
            let mask = self.masks.len();
            let mut shading = Vec::new();
            put_shading(&mut shading, gradient.kind, &stops, Channels::Alpha);
            let area = bounds(path).unwrap_or([0.0; 4]);
            let area = shade.map_or(area, |shade| unmapped_bounds(area, shade));
            self.masks.push(Mask {
                bbox: [area[0] - 1.0, area[1] - 1.0, area[2] + 1.0, area[3] + 1.0],
                content: MaskContent::Shading(shading),
            });
            self.gstates.push(GState::Mask(mask));
            let _ = writeln!(self.ops, "/G{} gs", self.gstates.len() - 1);
        } else if high < 0.999 {
            let state = self.alpha_state(high, high);
            let _ = writeln!(self.ops, "/G{state} gs");
        }
        let mut shading = Vec::new();
        put_shading(&mut shading, gradient.kind, &stops, Channels::Color);
        let _ = writeln!(self.ops, "/S{} sh\nQ", self.shadings.len());
        self.shadings.push(shading);
    }

    pub fn stroke(&mut self, path: &Path, stroke: &Stroke) {
        self.stroke_shaded(path, stroke, None);
    }

    /// Like `stroke`; a gradient is in the space `shade` leads from.
    pub(crate) fn stroke_shaded(&mut self, path: &Path, stroke: &Stroke, shade: Option<Affine>) {
        if path.0.is_empty() {
            return;
        }
        self.drawn = true;
        let width = if stroke.width.is_finite() {
            stroke.width.max(0.0)
        } else {
            0.0
        };
        self.ops.extend_from_slice(b"q\n");
        operator(&mut self.ops, &[width], "w");
        let cap = match stroke.cap {
            Cap::Butt => 0,
            Cap::Round => 1,
            Cap::Square => 2,
        };
        let join = match stroke.join {
            Join::Miter => 0,
            Join::Round => 1,
            Join::Bevel => 2,
        };
        let _ = writeln!(self.ops, "{cap} J {join} j 8 M");
        self.put_dash(&stroke.dash);
        if !self.stroke_paint(&stroke.paint, shade) {
            self.ops.extend_from_slice(b"Q\n");
            return;
        }
        put_path(&mut self.ops, path);
        self.ops.extend_from_slice(b"S\nQ\n");
    }

    fn put_dash(&mut self, dash: &[f32]) {
        let usable = !dash.is_empty()
            && dash.len() <= 32
            && dash.iter().all(|v| v.is_finite() && *v >= 0.0)
            && dash.iter().any(|v| *v > 0.0);
        if !usable {
            return;
        }
        self.ops.push(b'[');
        for (at, value) in dash.iter().enumerate() {
            if at > 0 {
                self.ops.push(b' ');
            }
            num(&mut self.ops, *value);
        }
        self.ops.extend_from_slice(b"] 0 d\n");
    }

    /// Sets the stroke color. `false` when there is nothing to draw.
    fn stroke_paint(&mut self, paint: &Paint, shade: Option<Affine>) -> bool {
        match paint {
            Paint::Solid(color) => {
                let alpha = unit(color.alpha);
                if alpha <= 0.0 {
                    return false;
                }
                if alpha < 0.999 {
                    let state = self.alpha_state(alpha, alpha);
                    let _ = writeln!(self.ops, "/G{state} gs");
                }
                color_operator(&mut self.ops, *color, "RG");
                true
            }
            Paint::Gradient(gradient) => self.stroke_gradient(gradient, shade),
            Paint::Pattern(hatch) => self.stroke_paint(&Paint::Solid(hatch.mean()), None),
        }
    }

    fn stroke_gradient(&mut self, gradient: &Gradient, shade: Option<Affine>) -> bool {
        if gradient.stops.is_empty() {
            return false;
        }
        let stops = prepare_stops(gradient);
        if degenerate(gradient.kind) {
            let [red, green, blue, alpha] = stops.last().map_or([0.0; 4], |stop| stop.1);
            if alpha <= 0.0 {
                return false;
            }
            if alpha < 0.999 {
                let state = self.alpha_state(alpha, alpha);
                let _ = writeln!(self.ops, "/G{state} gs");
            }
            color_operator(
                &mut self.ops,
                Color {
                    red,
                    green,
                    blue,
                    alpha,
                },
                "RG",
            );
            return true;
        }
        // One opacity for the whole line; a soft mask cannot follow a stroke.
        let mean = stops.iter().map(|stop| stop.1[3]).sum::<f32>() / stops.len() as f32;
        if mean <= 0.0 {
            return false;
        }
        if mean < 0.999 {
            let state = self.alpha_state(mean, mean);
            let _ = writeln!(self.ops, "/G{state} gs");
        }
        let mut pattern = Vec::new();
        pattern.extend_from_slice(b"<< /Type /Pattern /PatternType 2 /Matrix ");
        let page = shade
            .unwrap_or(Affine::IDENTITY)
            .then(self.ctm)
            .then(self.base);
        pattern.push(b'[');
        for (at, value) in page.0.iter().enumerate() {
            if at > 0 {
                pattern.push(b' ');
            }
            num_precise(&mut pattern, *value);
        }
        pattern.extend_from_slice(b"] /Shading ");
        put_shading(&mut pattern, gradient.kind, &stops, Channels::Color);
        pattern.extend_from_slice(b" >>");
        let _ = writeln!(self.ops, "/Pattern CS /P{} SCN", self.patterns.len());
        self.patterns.push(pattern);
        true
    }

    pub fn picture(&mut self, picture: Picture, into: Rect, alpha: f32) {
        let finite = [into.x, into.y, into.width, into.height]
            .iter()
            .all(|v| v.is_finite());
        let alpha = unit(alpha);
        if !finite || into.width <= 0.0 || into.height <= 0.0 || alpha <= 0.0 {
            return;
        }
        self.drawn = true;
        let [a, b, c, d, ..] = self.ctm.0;
        let size = [into.width * a.hypot(b), into.height * c.hypot(d)];
        let used = self.uses.entry(picture.object).or_insert([0.0; 2]);
        used[0] = used[0].max(size[0]);
        used[1] = used[1].max(size[1]);
        if !self.images.contains(&picture.object) {
            self.images.push(picture.object);
        }
        self.ops.extend_from_slice(b"q\n");
        if alpha < 0.999 {
            let state = self.alpha_state(alpha, alpha);
            let _ = writeln!(self.ops, "/G{state} gs");
        }
        // The unit square, upright on a page that grows downward.
        let place = Affine([
            into.width,
            0.0,
            0.0,
            -into.height,
            into.x,
            into.y + into.height,
        ]);
        matrix(&mut self.ops, place, "cm");
        let _ = writeln!(self.ops, "/Im{} Do\nQ", picture.object);
    }

    /// Draws glyphs `size` points tall, the first with its origin at `x`,
    /// `y` on the baseline. `text` is what was shaped, so it can be found and
    /// copied.
    #[allow(clippy::too_many_arguments)]
    pub fn glyphs(
        &mut self,
        face: &Arc<Face>,
        size: f32,
        x: f32,
        y: f32,
        glyphs: &[Glyph],
        text: &str,
        color: Color,
    ) {
        let bold = face.fake_bold.then_some((color, size / 35.0));
        self.show(face, size, (x, y), glyphs, text, Some(color), bold);
    }

    /// Draws characters of a Type 1 font by their codes, each at its own
    /// place along the line at `y`.
    pub fn codes(
        &mut self,
        font: &Arc<CodedFont>,
        size: f32,
        y: f32,
        codes: &[(f32, u8)],
        color: Color,
    ) {
        let finite = size.is_finite() && y.is_finite() && codes.iter().all(|(x, _)| x.is_finite());
        if codes.is_empty() || !finite || size <= 0.0 {
            return;
        }
        self.drawn = true;
        let known = self.coded.iter().position(|known| Arc::ptr_eq(known, font));
        let at = known.unwrap_or_else(|| {
            self.coded.push(Arc::clone(font));
            self.coded.len() - 1
        });
        self.ops.extend_from_slice(b"q\n");
        color_operator(&mut self.ops, color, "rg");
        let _ = write!(self.ops, "BT\n/T{at} ");
        num(&mut self.ops, size);
        self.ops.extend_from_slice(b" Tf\n1 0 0 -1 ");
        num(&mut self.ops, codes[0].0);
        self.ops.push(b' ');
        num(&mut self.ops, y);
        self.ops.extend_from_slice(b" Tm\n[<");
        let mut pen = codes[0].0;
        for (x, code) in codes {
            let gap = (pen - x) / size * 1000.0;
            // Less than a pixel at any zoom.
            if gap.abs() > 1.0 {
                self.ops.push(b'>');
                fixed(&mut self.ops, gap, 1);
                self.ops.push(b'<');
                pen = *x;
            }
            let _ = write!(self.ops, "{code:02X}");
            pen += font.widths.get(usize::from(*code)).copied().unwrap_or(0.0) * size;
        }
        self.ops.extend_from_slice(b">] TJ\nET\nQ\n");
    }

    /// Like [`Canvas::glyphs`], but with an outline `width` points wide in
    /// `line`. `fill` is `None` for a transparent inside; the text can still
    /// be found and copied.
    #[allow(clippy::too_many_arguments)]
    pub fn outlined_glyphs(
        &mut self,
        face: &Arc<Face>,
        size: f32,
        x: f32,
        y: f32,
        glyphs: &[Glyph],
        text: &str,
        fill: Option<Color>,
        line: Color,
        width: f32,
    ) {
        if !(width.is_finite() && width > 0.0) {
            return;
        }
        self.show(face, size, (x, y), glyphs, text, fill, Some((line, width)));
    }

    /// Text that is not seen but can be found and copied, for letters drawn
    /// as shapes. Text rendering mode 3.
    pub(crate) fn hidden_glyphs(
        &mut self,
        face: &Arc<Face>,
        size: f32,
        (x, y): (f32, f32),
        glyphs: &[Glyph],
        text: &str,
    ) {
        if glyphs.is_empty() || !size.is_finite() || size <= 0.0 {
            return;
        }
        self.record_glyphs(face, glyphs, text);
        let _ = write!(self.ops, "q\nBT\n3 Tr\n/F{} ", face.id);
        num(&mut self.ops, size);
        self.ops.extend_from_slice(b" Tf\n");
        let used = &self.fonts[&face.id];
        put_text(&mut self.ops, glyphs, size, x, y, 0.0, used);
        self.ops.extend_from_slice(b"ET\nQ\n");
    }

    /// Shows glyphs filled, outlined, both, or (when neither is given) not at
    /// all. PDF text rendering mode 0 fills, 1 outlines and 2 does both.
    #[allow(clippy::too_many_arguments)]
    fn show(
        &mut self,
        face: &Arc<Face>,
        size: f32,
        (x, y): (f32, f32),
        glyphs: &[Glyph],
        text: &str,
        fill: Option<Color>,
        outline: Option<(Color, f32)>,
    ) {
        let finite = size.is_finite() && x.is_finite() && y.is_finite();
        let seen = |color: &Color| unit(color.alpha) > 0.0;
        let fill = fill.filter(seen);
        let outline = outline.filter(|(color, width)| seen(color) && width.is_finite());
        if glyphs.is_empty() || !finite || size <= 0.0 || (fill.is_none() && outline.is_none()) {
            return;
        }
        self.drawn = true;
        self.record_glyphs(face, glyphs, text);
        self.ops.extend_from_slice(b"q\n");
        let alpha = |color: &Option<Color>| color.as_ref().map_or(1.0, |c| unit(c.alpha));
        let (fill_alpha, line_alpha) = (
            alpha(&fill),
            outline.as_ref().map_or(1.0, |(c, _)| unit(c.alpha)),
        );
        if fill_alpha < 0.999 || line_alpha < 0.999 {
            let state = self.alpha_state(fill_alpha, line_alpha);
            let _ = writeln!(self.ops, "/G{state} gs");
        }
        if let Some(color) = fill {
            color_operator(&mut self.ops, color, "rg");
        }
        if let Some((color, width)) = outline {
            color_operator(&mut self.ops, color, "RG");
            operator(&mut self.ops, &[width], "w");
        }
        let mode = match (fill.is_some(), outline.is_some()) {
            (true, true) => "2 Tr\n",
            (false, true) => "1 Tr\n",
            _ => "",
        };
        self.ops.extend_from_slice(mode.as_bytes());
        let _ = write!(self.ops, "BT\n/F{} ", face.id);
        num(&mut self.ops, size);
        self.ops.extend_from_slice(b" Tf\n");
        let slant = if face.fake_italic { ITALIC_SLANT } else { 0.0 };
        put_text(
            &mut self.ops,
            glyphs,
            size,
            x,
            y,
            slant,
            &self.fonts[&face.id],
        );
        self.ops.extend_from_slice(b"ET\nQ\n");
    }

    /// Remembers which glyphs the document uses, and what they stand for.
    fn record_glyphs(&mut self, face: &Arc<Face>, glyphs: &[Glyph], text: &str) {
        let used = self.fonts.entry(face.id).or_insert_with(|| FontUse {
            face: Arc::clone(face),
            glyphs: BTreeMap::new(),
        });
        let mut clusters: Option<Vec<u32>> = None;
        let mut given: Vec<u32> = Vec::new();
        for glyph in glyphs {
            let info = used.glyphs.entry(glyph.id).or_insert_with(|| {
                // The font's own width, not that of the glyph here, which
                // may be spaced out: other pages share the list of widths.
                let width = face.advance(glyph.id).unwrap_or(glyph.advance);
                GlyphInfo {
                    width: (finite_or_zero(width) * 1000.0).round().clamp(0.0, 65535.0) as u32,
                    text: String::new(),
                }
            });
            if !info.text.is_empty() || given.contains(&glyph.cluster) {
                continue;
            }
            given.push(glyph.cluster);
            let list = clusters.get_or_insert_with(|| {
                let mut all: Vec<u32> = glyphs.iter().map(|g| g.cluster).collect();
                all.sort_unstable();
                all.dedup();
                all
            });
            let end = list
                .iter()
                .copied()
                .find(|cluster| *cluster > glyph.cluster)
                .map_or(text.len(), |cluster| cluster as usize);
            if let Some(piece) = text.get(glyph.cluster as usize..end) {
                info.text.push_str(piece);
            }
        }
    }

    fn alpha_state(&mut self, fill: f32, stroke: f32) -> usize {
        let key = ((unit(fill) * 1000.0) as u16, (unit(stroke) * 1000.0) as u16);
        if let Some(&known) = self.alphas.get(&key) {
            return known;
        }
        self.gstates.push(GState::Alpha {
            fill: f32::from(key.0) / 1000.0,
            stroke: f32::from(key.1) / 1000.0,
        });
        let at = self.gstates.len() - 1;
        self.alphas.insert(key, at);
        at
    }

    fn resources(&self, extras: &[Extra], fonts: &[(u64, u32)], coded: &[u32]) -> Vec<u8> {
        let mut out = Vec::with_capacity(256);
        out.extend_from_slice(b"<<");
        if !self.gstates.is_empty() {
            out.extend_from_slice(b" /ExtGState <<");
            for (at, state) in self.gstates.iter().enumerate() {
                let _ = write!(out, " /G{at} << ");
                match state {
                    GState::Alpha { fill, stroke } => {
                        out.extend_from_slice(b"/ca ");
                        num(&mut out, *fill);
                        out.extend_from_slice(b" /CA ");
                        num(&mut out, *stroke);
                    }
                    GState::Mask(index) => {
                        let object = extras.get(*index).map_or(0, |extra| extra.object);
                        let _ = write!(
                            out,
                            "/SMask << /Type /Mask /S /Luminosity /G {object} 0 R >>"
                        );
                    }
                }
                out.extend_from_slice(b" >>");
            }
            out.extend_from_slice(b" >>");
        }
        if !self.images.is_empty() {
            out.extend_from_slice(b" /XObject <<");
            for object in &self.images {
                let _ = write!(out, " /Im{object} {object} 0 R");
            }
            out.extend_from_slice(b" >>");
        }
        put_named(&mut out, b"Shading", b"S", &self.shadings);
        if !(self.patterns.is_empty() && self.hatches.is_empty()) {
            out.extend_from_slice(b" /Pattern <<");
            for (at, pattern) in self.patterns.iter().enumerate() {
                let _ = write!(out, " /P{at} ");
                out.extend_from_slice(pattern);
            }
            // Their tiles come after the masks.
            for (at, tile) in extras.iter().skip(self.masks.len()).enumerate() {
                let _ = write!(out, " /T{at} {} 0 R", tile.object);
            }
            out.extend_from_slice(b" >>");
        }
        if !fonts.is_empty() || !coded.is_empty() {
            out.extend_from_slice(b" /Font <<");
            for (at, object) in coded.iter().enumerate() {
                let _ = write!(out, " /T{at} {object} 0 R");
            }
            for (id, object) in fonts {
                let _ = write!(out, " /F{id} {object} 0 R");
            }
            out.extend_from_slice(b" >>");
        }
        out.extend_from_slice(b" >>");
        out
    }
}

fn put_named(out: &mut Vec<u8>, category: &[u8], prefix: &[u8], items: &[Vec<u8>]) {
    if items.is_empty() {
        return;
    }
    out.extend_from_slice(b" /");
    out.extend_from_slice(category);
    out.extend_from_slice(b" <<");
    for (at, item) in items.iter().enumerate() {
        out.extend_from_slice(b" /");
        out.extend_from_slice(prefix);
        push_int(out, at as u64);
        out.push(b' ');
        out.extend_from_slice(item);
    }
    out.extend_from_slice(b" >>");
}

/// The box that `shade` carries onto `area`, so a mask drawn through it
/// covers what is painted.
fn unmapped_bounds(area: [f32; 4], shade: Affine) -> [f32; 4] {
    let [a, b, c, d, e, f] = shade.0;
    let det = a * d - b * c;
    if !det.is_finite() || det.abs() < 1.0e-12 {
        return [-MAX_PAGE, -MAX_PAGE, MAX_PAGE, MAX_PAGE];
    }
    let inverse = Affine([d / det, -b / det, -c / det, a / det, 0.0, 0.0]);
    let (e2, f2) = (
        -(e * inverse.0[0] + f * inverse.0[2]),
        -(e * inverse.0[1] + f * inverse.0[3]),
    );
    let inverse = Affine([
        inverse.0[0],
        inverse.0[1],
        inverse.0[2],
        inverse.0[3],
        e2,
        f2,
    ]);
    let corners = [
        (area[0], area[1]),
        (area[2], area[1]),
        (area[0], area[3]),
        (area[2], area[3]),
    ];
    let mut out = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for (x, y) in corners {
        let p = inverse.apply(Point { x, y });
        out = [
            out[0].min(p.x),
            out[1].min(p.y),
            out[2].max(p.x),
            out[3].max(p.y),
        ];
    }
    out.map(|v| v.clamp(-1.0e7, 1.0e7))
}

fn alpha_range(stops: &[(f32, [f32; 4])]) -> (f32, f32) {
    stops.iter().fold((1.0f32, 0.0f32), |(low, high), stop| {
        (low.min(stop.1[3]), high.max(stop.1[3]))
    })
}

/// The text object's contents: runs of glyphs placed with TJ, and a new
/// matrix wherever a glyph sits at another height.
fn put_text(
    out: &mut Vec<u8>,
    glyphs: &[Glyph],
    size: f32,
    x: f32,
    y: f32,
    slant: f32,
    used: &FontUse,
) {
    let mut pen = x;
    let mut open = false;
    let mut level = 0.0f32;
    // Where the text position is after the last glyph shown.
    let mut position = 0.0f32;
    for glyph in glyphs {
        let lift = finite_or_zero(glyph.y) * size;
        let at = pen + finite_or_zero(glyph.x) * size;
        pen += finite_or_zero(glyph.advance) * size;
        let width = used.glyphs.get(&glyph.id).map_or(0, |info| info.width);
        if !open || (lift - level).abs() > 0.001 {
            if open {
                out.extend_from_slice(b">] TJ\n");
            }
            out.extend_from_slice(b"1 0 ");
            num_precise(out, slant);
            out.extend_from_slice(b" -1 ");
            num(out, at);
            out.push(b' ');
            num(out, y - lift);
            out.extend_from_slice(b" Tm\n[<");
            open = true;
            level = lift;
        } else {
            let gap = (position - at) / size * 1000.0;
            if gap.abs() > TJ_NOISE {
                out.extend_from_slice(b">");
                fixed(out, gap, 2);
                out.extend_from_slice(b"<");
            }
        }
        position = at + width as f32 * size / 1000.0;
        let id = glyph.id.to_be_bytes();
        for byte in id {
            out.push(b"0123456789ABCDEF"[usize::from(byte >> 4)]);
            out.push(b"0123456789ABCDEF"[usize::from(byte & 15)]);
        }
    }
    if open {
        out.extend_from_slice(b">] TJ\n");
    }
}

fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

/// The object number to use next.
fn take(next: &mut u32) -> u32 {
    *next += 1;
    *next - 1
}

fn write_coded(out: &mut Out, font: &CodedFont, base: u32, compress: bool) {
    out.begin(base);
    let _ = write!(
        out.buffer,
        "<< /Type /Font /Subtype /Type1 /BaseFont /TeX{base} /FirstChar 0 /LastChar 255 \
         /FontDescriptor {} 0 R /ToUnicode {} 0 R /Widths [",
        base + 1,
        base + 3
    );
    for code in 0..256 {
        let width = font.widths.get(code).copied().unwrap_or(0.0);
        num(&mut out.buffer, width * 1000.0);
        out.buffer.push(b' ');
    }
    out.buffer.extend_from_slice(b"]");
    if let Some(glyphs) = &font.glyphs {
        out.buffer
            .extend_from_slice(b" /Encoding << /Type /Encoding /Differences [0");
        for glyph in glyphs.iter().take(256) {
            let plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_');
            let glyph = if glyph.bytes().all(plain) {
                glyph
            } else {
                ".notdef"
            };
            let _ = write!(out.buffer, " /{glyph}");
        }
        out.buffer.extend_from_slice(b"] >>");
    }
    out.buffer.extend_from_slice(b" >>\nendobj\n");
    out.begin(base + 1);
    let _ = write!(
        out.buffer,
        "<< /Type /FontDescriptor /FontName /TeX{base} /Flags 4 /FontBBox [-300 -1000 1500 1000] \
         /ItalicAngle 0 /Ascent 750 /Descent -250 /CapHeight 700 /StemV 80 /FontFile {} 0 R >>\nendobj\n",
        base + 2
    );
    let [plain, hidden, zeros] = &font.program;
    let lengths = format!(
        "/Length1 {} /Length2 {} /Length3 {}",
        plain.len(),
        hidden.len(),
        zeros.len()
    );
    out.stream(
        base + 2,
        lengths.as_bytes(),
        &font.program.concat(),
        compress,
    );
    let mut cmap = b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
        /CMapName /TeX def /CMapType 2 def\n\
        1 begincodespacerange <00> <FF> endcodespacerange\n"
        .to_vec();
    for (code, text) in font.text.iter().enumerate().take(256) {
        if !text.is_empty() {
            let _ = write!(cmap, "1 beginbfchar <{code:02X}> <");
            for unit in text.encode_utf16() {
                let _ = write!(cmap, "{unit:04X}");
            }
            cmap.extend_from_slice(b"> endbfchar\n");
        }
    }
    cmap.extend_from_slice(b"endcmap end end\n");
    out.stream(base + 3, b"", &cmap, compress);
}

fn write_font(out: &mut Out, id: u64, entry: &FontEntry, compress: bool) {
    let glyphs: Vec<u16> = entry.used.glyphs.keys().copied().collect();
    let face = &entry.used.face;
    let subset = face.subset(&glyphs);
    let tag: String = (0..6)
        .map(|at| char::from(b'A' + ((id >> (at * 5)) % 26) as u8))
        .collect();
    let family: String = face
        .family
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(40)
        .collect();
    let name = format!("{tag}+{}", if family.is_empty() { "Font" } else { &family });
    let base = entry.object;
    let (cid_kind, file_key, file_dictionary, file) = match subset {
        Subset::TrueType(bytes) => {
            let mut dictionary = b"/Length1 ".to_vec();
            push_int(&mut dictionary, bytes.len() as u64);
            ("CIDFontType2", "FontFile2", dictionary, bytes)
        }
        Subset::Cff(bytes) => (
            "CIDFontType0",
            "FontFile3",
            b"/Subtype /CIDFontType0C".to_vec(),
            bytes,
        ),
    };

    out.begin(base);
    let _ = write!(
        out.buffer,
        "<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H /DescendantFonts [{} 0 R] /ToUnicode {} 0 R >>\nendobj\n",
        base + 1,
        base + 4
    );

    out.begin(base + 1);
    let _ = write!(
        out.buffer,
        "<< /Type /Font /Subtype /{cid_kind} /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {} 0 R /DW 1000 /W [",
        base + 2
    );
    put_widths(&mut out.buffer, &entry.used.glyphs);
    out.buffer.extend_from_slice(b"]");
    if cid_kind == "CIDFontType2" {
        out.buffer.extend_from_slice(b" /CIDToGIDMap /Identity");
    }
    out.buffer.extend_from_slice(b" >>\nendobj\n");

    let flags = if face.symbol { 4 } else { 32 };
    let (ascent, descent) = (face.ascent * 1000.0, face.descent * 1000.0);
    out.begin(base + 2);
    let _ = write!(
        out.buffer,
        "<< /Type /FontDescriptor /FontName /{name} /Flags {flags} /FontBBox [0 -{} 1000 {}] /ItalicAngle 0 /Ascent {} /Descent -{} /CapHeight {} /StemV 80 /{file_key} {} 0 R >>\nendobj\n",
        descent.round() as i32,
        ascent.round() as i32,
        ascent.round() as i32,
        descent.round() as i32,
        (ascent * 0.7).round() as i32,
        base + 3
    );

    out.stream(base + 3, &file_dictionary, &file, compress);

    let cmap = to_unicode(&entry.used.glyphs);
    out.stream(base + 4, b"", &cmap, compress);
}

/// Widths as runs of consecutive glyph numbers.
fn put_widths(out: &mut Vec<u8>, glyphs: &BTreeMap<u16, GlyphInfo>) {
    let mut run_end: Option<u16> = None;
    for (&id, info) in glyphs {
        if run_end.is_some_and(|end| end.checked_add(1) == Some(id)) {
            out.push(b' ');
        } else {
            if run_end.is_some() {
                out.extend_from_slice(b"] ");
            }
            push_int(out, u64::from(id));
            out.extend_from_slice(b" [");
        }
        push_int(out, u64::from(info.width));
        run_end = Some(id);
    }
    if run_end.is_some() {
        out.push(b']');
    }
}

/// Maps glyph numbers to the characters they were shaped from, so text can be
/// searched and copied.
fn to_unicode(glyphs: &BTreeMap<u16, GlyphInfo>) -> Vec<u8> {
    let mut out = Vec::with_capacity(256 + glyphs.len() * 20);
    out.extend_from_slice(
        b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    let mapped: Vec<(&u16, &GlyphInfo)> = glyphs
        .iter()
        .filter(|(_, info)| !info.text.is_empty())
        .collect();
    for block in mapped.chunks(100) {
        let _ = writeln!(out, "{} beginbfchar", block.len());
        for (id, info) in block {
            let _ = write!(out, "<{id:04X}> <");
            for unit in info.text.encode_utf16() {
                let _ = write!(out, "{unit:04X}");
            }
            out.extend_from_slice(b">\n");
        }
        out.extend_from_slice(b"endbfchar\n");
    }
    out.extend_from_slice(b"endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Segment;

    fn text(bytes: &[u8]) -> String {
        bytes.iter().map(|&byte| char::from(byte)).collect()
    }

    fn square() -> Path {
        Path::rect(Rect {
            x: 10.0,
            y: 10.0,
            width: 50.0,
            height: 40.0,
        })
    }

    fn gradient(alpha_end: f32) -> Gradient {
        Gradient {
            stops: vec![
                (0.0, Color::rgb(1.0, 0.0, 0.0)),
                (
                    1.0,
                    Color {
                        alpha: alpha_end,
                        ..Color::rgb(0.0, 0.0, 1.0)
                    },
                ),
            ],
            kind: GradientKind::Linear {
                from: Point { x: 0.0, y: 0.0 },
                to: Point { x: 100.0, y: 0.0 },
            },
        }
    }

    fn one_page(draw: impl FnOnce(&mut Canvas)) -> (Vec<u8>, String) {
        let mut pdf = Pdf::new();
        let mut canvas = pdf.page(200.0, 100.0);
        draw(&mut canvas);
        let content = text(&canvas.ops);
        pdf.finish_page(canvas, &[]);
        (pdf.finish(false), content)
    }

    #[test]
    fn numbers_are_short_and_always_finite() {
        let write = |value: f32| {
            let mut out = Vec::new();
            num(&mut out, value);
            text(&out)
        };
        assert_eq!(write(12.0), "12");
        assert_eq!(write(-0.5), "-0.5");
        assert_eq!(write(1.23456), "1.235");
        assert_eq!(write(0.0004), "0");
        assert_eq!(write(f32::NAN), "0");
        assert_eq!(write(f32::INFINITY), "0");
        let mut out = Vec::new();
        num_precise(&mut out, 0.000_078_7);
        assert_eq!(text(&out), "0.000079");
    }

    #[test]
    fn xref_offsets_point_at_their_objects() {
        let (bytes, _) = one_page(|canvas| {
            canvas.fill(&square(), &Paint::Solid(Color::rgb(1.0, 0.0, 0.0)), false);
        });
        let file = text(&bytes);
        let start: usize = file
            .rsplit("startxref\n")
            .next()
            .and_then(|tail| tail.lines().next())
            .and_then(|line| line.parse().ok())
            .expect("startxref");
        let tail = text(&bytes[start..]);
        assert!(tail.starts_with("xref\n0 "));
        let table: Vec<&str> = tail
            .lines()
            .skip(2)
            .take_while(|l| !l.starts_with("trailer"))
            .collect();
        for (number, entry) in table.iter().enumerate().skip(1) {
            assert_eq!(entry.len(), 19, "entries are 20 bytes with the newline");
            let offset: usize = entry[..10].parse().unwrap();
            assert!(entry.ends_with(" n "), "object {number} is in use");
            assert!(
                bytes[offset..].starts_with(format!("{number} 0 obj").as_bytes()),
                "object {number}"
            );
        }
        assert!(file.contains("/Type /Catalog"));
        assert!(file.contains("/MediaBox [0 0 200 100]"));
    }

    #[test]
    fn page_is_flipped_once_and_unbalanced_saves_are_closed() {
        let (bytes, content) = one_page(|canvas| {
            canvas.restore();
            canvas.save();
            canvas.save();
            canvas.transform(Affine::translate(5.0, 5.0));
            canvas.restore();
            canvas.save();
        });
        assert_eq!(content.matches("q\n").count(), 3);
        let file = text(&bytes);
        assert!(file.contains("1 0 0 -1 0 100 cm\nq\n"));
        let stream = file.split("stream\n").nth(1).expect("content stream");
        let body = stream.split("\nendstream").next().unwrap();
        assert_eq!(body.matches("q\n").count(), body.matches("Q\n").count());
    }

    #[test]
    fn gradient_with_alpha_uses_a_luminosity_mask_and_without_does_not() {
        let (opaque, _) = one_page(|c| c.fill(&square(), &Paint::Gradient(gradient(1.0)), false));
        assert!(!text(&opaque).contains("/Luminosity"));
        assert!(text(&opaque).contains("/ShadingType 2"));
        assert!(text(&opaque).contains("/Extend [true true]"));
        let (faded, content) =
            one_page(|c| c.fill(&square(), &Paint::Gradient(gradient(0.2)), false));
        let file = text(&faded);
        assert!(file.contains("/S /Luminosity"));
        assert!(file.contains("/Group << /S /Transparency /CS /DeviceGray >>"));
        assert!(content.contains("W n\n/G0 gs\n/S0 sh\nQ\n"));
    }

    #[test]
    fn gradient_stroke_uses_a_pattern_with_the_page_matrix() {
        let stroke = Stroke {
            width: 3.0,
            paint: Paint::Gradient(gradient(1.0)),
            cap: Cap::Round,
            join: Join::Bevel,
            dash: vec![4.0, 2.0],
        };
        let (bytes, content) = one_page(|c| {
            c.transform(Affine::translate(7.0, 0.0));
            c.stroke(&square(), &stroke);
        });
        assert!(content.contains("3 w\n1 J 2 j 8 M\n[4 2] 0 d\n/Pattern CS /P0 SCN\n"));
        assert!(text(&bytes).contains("/PatternType 2 /Matrix [1 0 0 -1 7 100]"));
    }

    #[test]
    fn bad_values_never_reach_the_file() {
        let nan = f32::NAN;
        let path = Path(vec![
            Segment::Move(Point { x: nan, y: 1.0 }),
            Segment::Line(Point {
                x: f32::INFINITY,
                y: 2.0,
            }),
        ]);
        let stroke = Stroke {
            width: nan,
            paint: Paint::Solid(Color::rgb(nan, 2.0, -1.0)),
            cap: Cap::Butt,
            join: Join::Miter,
            dash: vec![nan, 1.0],
        };
        let (bytes, content) = one_page(|c| {
            c.fill(&path, &Paint::Solid(Color::rgb(nan, 0.0, 0.0)), false);
            c.stroke(&path, &stroke);
            c.transform(Affine([nan; 6]));
            c.picture(
                Picture {
                    width: 1,
                    height: 1,
                    object: 3,
                },
                Rect {
                    x: nan,
                    y: 0.0,
                    width: 1.0,
                    height: 1.0,
                },
                1.0,
            );
        });
        assert!(!content.contains("NaN") && !content.contains("inf"));
        assert!(!text(&bytes).contains("NaN"));
        assert!(!content.contains("[nan"));
    }

    #[test]
    fn jpeg_bytes_are_written_untouched_once_per_key() {
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, 0, 4, 0, 6, 1, 1, 0x11, 0];
        jpeg.extend_from_slice(&[0xFF, 0xDA, 0, 2, 0xAB, 0xCD, 0xFF, 0xD9]);
        let mut pdf = Pdf::new();
        let first = pdf.picture("/ppt/media/a.jpeg", &jpeg).expect("jpeg");
        let again = pdf
            .picture("/ppt/media/a.jpeg", b"not even a picture")
            .expect("cached");
        assert_eq!(first, again);
        assert_eq!((first.width, first.height), (6, 4));
        assert!(pdf.picture("/ppt/media/b.wdp", b"II\xBC\x01").is_none());
        let mut canvas = pdf.page(100.0, 100.0);
        canvas.picture(
            first,
            Rect {
                x: 10.0,
                y: 20.0,
                width: 30.0,
                height: 40.0,
            },
            0.5,
        );
        let content = text(&canvas.ops);
        pdf.finish_page(canvas, &[]);
        assert!(content.contains("30 0 0 -40 10 60 cm"));
        let bytes = pdf.finish(true);
        assert!(
            bytes
                .windows(jpeg.len())
                .any(|window| window == jpeg.as_slice())
        );
        assert!(text(&bytes).contains("/Filter /DCTDecode"));
    }

    #[test]
    fn links_become_borderless_annotations_with_escaped_addresses() {
        let mut pdf = Pdf::new();
        let canvas = pdf.page(100.0, 100.0);
        let link = (
            Rect {
                x: 10.0,
                y: 10.0,
                width: 20.0,
                height: 5.0,
            },
            "http://a.b/c d(e)é".to_owned(),
        );
        pdf.finish_page(canvas, &[link]);
        let file = text(&pdf.finish(false));
        assert!(file.contains("/Border [0 0 0] /Rect [10 85 30 90]"));
        assert!(file.contains("(http://a.b/c%20d\\(e\\)%C3%A9)"));
    }

    #[test]
    fn glyphs_use_tj_for_kerning_and_tm_for_raised_glyphs() {
        let bytes = include_bytes!("../../../vendor/scramble-ui/assets/fonts/RobotoFlex.ttf");
        let style = apochromatic_fonts::Style {
            bold: true,
            italic: true,
        };
        let face = Face::from_bytes("Test", bytes.to_vec(), style).expect("a font");
        let glyph = |id, cluster, advance, y| Glyph {
            id,
            cluster,
            advance,
            x: 0.0,
            y,
        };
        // As the list of widths has them, in whole thousandths.
        let own = |id| (face.advance(id).expect("a width") * 1000.0).round() / 1000.0;
        // "fi" as one ligature glyph, then a pair, then a raised glyph after
        // one that is spaced out.
        let glyphs = [
            glyph(5, 0, own(5), 0.0),
            glyph(6, 2, own(6), 0.0),
            glyph(7, 3, 1.5 - own(5) - own(6), 0.0),
            glyph(8, 4, 0.5, 0.25),
        ];
        let mut canvas = Pdf::new().page(100.0, 100.0);
        canvas.glyphs(&face, 10.0, 5.0, 50.0, &glyphs, "fi a b", Color::BLACK);
        let content = text(&canvas.ops);
        assert!(content.contains("2 Tr"));
        assert!(content.contains(&format!("/F{} 10 Tf", face.id)));
        assert!(content.contains("1 0 0.212557 -1 5 50 Tm\n[<000500060007>] TJ"));
        assert!(content.contains("1 0 0.212557 -1 20 47.5 Tm\n[<0008>] TJ"));
        let used = &canvas.fonts[&face.id];
        assert_eq!(used.glyphs[&5].text, "fi");
        let widths = [5, 7].map(|id| used.glyphs[&id].width);
        assert_eq!(widths, [5, 7].map(|id| (own(id) * 1000.0).round() as u32));
    }

    #[test]
    fn outlined_glyphs_stroke_with_a_transparent_inside_and_stay_searchable() {
        let bytes = include_bytes!("../../../vendor/scramble-ui/assets/fonts/RobotoFlex.ttf");
        let face = Face::from_bytes("Test", bytes.to_vec(), apochromatic_fonts::Style::default())
            .expect("a font");
        let glyph = Glyph {
            id: 5,
            cluster: 0,
            advance: 0.5,
            x: 0.0,
            y: 0.0,
        };
        let mut canvas = Pdf::new().page(100.0, 100.0);
        canvas.outlined_glyphs(
            &face,
            10.0,
            5.0,
            50.0,
            &[glyph],
            "a",
            None,
            Color::BLACK,
            0.5,
        );
        let content = text(&canvas.ops);
        assert!(content.contains("1 Tr") && !content.contains("2 Tr"));
        assert!(content.contains("0.5 w"));
        assert_eq!(canvas.fonts[&face.id].glyphs[&5].text, "a");
        let mut both = Pdf::new().page(100.0, 100.0);
        both.outlined_glyphs(
            &face,
            10.0,
            5.0,
            50.0,
            &[glyph],
            "a",
            Some(Color::WHITE),
            Color::BLACK,
            1.0,
        );
        assert!(text(&both.ops).contains("2 Tr"));
        let mut none = Pdf::new().page(100.0, 100.0);
        none.outlined_glyphs(
            &face,
            10.0,
            5.0,
            50.0,
            &[glyph],
            "a",
            None,
            Color::BLACK,
            f32::NAN,
        );
        assert!(text(&none.ops).is_empty());
    }

    #[test]
    fn to_unicode_maps_ligatures_and_spaces() {
        let mut glyphs = BTreeMap::new();
        glyphs.insert(
            5,
            GlyphInfo {
                width: 500,
                text: "fi".into(),
            },
        );
        glyphs.insert(
            6,
            GlyphInfo {
                width: 250,
                text: " ".into(),
            },
        );
        glyphs.insert(
            7,
            GlyphInfo {
                width: 250,
                text: String::new(),
            },
        );
        let cmap = text(&to_unicode(&glyphs));
        assert!(cmap.contains("2 beginbfchar\n<0005> <00660069>\n<0006> <0020>\n"));
        let mut widths = Vec::new();
        put_widths(&mut widths, &glyphs);
        assert_eq!(text(&widths), "5 [500 250 250]");
    }

    #[test]
    fn stops_are_kept_in_order_and_inside_the_unit_range() {
        let stops = prepare_stops(&Gradient {
            stops: vec![
                (0.3, Color::WHITE),
                (0.3, Color::BLACK),
                (f32::NAN, Color::BLACK),
                (2.0, Color::WHITE),
            ],
            kind: GradientKind::Radial {
                center: Point::default(),
                radius: 5.0,
            },
        });
        assert_eq!(stops.first().unwrap().0, 0.0);
        assert_eq!(stops.last().unwrap().0, 1.0);
        assert!(stops.windows(2).all(|pair| pair[0].0 < pair[1].0));
    }

    fn png_with_alpha(width: u32, height: u32, alpha: u8) -> Vec<u8> {
        use ::image::ImageEncoder;
        let pixels: Vec<u8> = (0..width * height)
            .flat_map(|at| [(at % 251) as u8, 40, 200, alpha])
            .collect();
        let mut out = Vec::new();
        ::image::codecs::png::PngEncoder::new(&mut out)
            .write_image(&pixels, width, height, ::image::ExtendedColorType::Rgba8)
            .expect("encodes");
        out
    }

    /// A page with `file` drawn `points` wide on it.
    fn slide_with(store: &Arc<Pictures>, file: &[u8], points: f32) -> String {
        let mut pdf = Pdf::with_pictures(Arc::clone(store));
        let picture = pdf.picture("/ppt/media/x.png", file).expect("picture");
        let mut canvas = pdf.page(400.0, 300.0);
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: points,
            height: points / 2.0,
        };
        canvas.picture(picture, area, 1.0);
        pdf.finish_page(canvas, &[]);
        text(&pdf.finish(false))
    }

    #[test]
    fn decoded_pictures_are_packed_kept_and_reused() {
        let store = Arc::new(Pictures::default());
        let file = png_with_alpha(64, 32, 128);
        let first = slide_with(&store, &file, 64.0);
        assert!(first.contains("/Predictor 15 /Colors 3"));
        assert!(first.contains("/SMask"));
        assert!(store.bytes() > 0);
        // The second slide takes the packed picture from the store: it needs
        // no decoding, so even a damaged file is not looked at again.
        let kept = store.bytes();
        let mut pdf = Pdf::with_pictures(Arc::clone(&store));
        let picture = pdf.picture("/ppt/media/x.png", &file[..40]);
        assert!(picture.is_none(), "a cut file has no readable size");
        assert_eq!(store.bytes(), kept);
    }

    #[test]
    fn an_opaque_picture_gets_no_mask() {
        let store = Arc::new(Pictures::default());
        let file = png_with_alpha(16, 8, 255);
        let big = slide_with(&store, &file, 300.0);
        assert!(!big.contains("/SMask"));
        assert!(!big.contains("/Interpolate"), "smoothing slows the drawing");
    }

    #[test]
    fn a_picture_far_denser_than_a_screen_needs_is_cut_down() {
        let store = Arc::new(Pictures::default());
        let file = png_with_alpha(2000, 1000, 255);
        // 100 points is 458 pixels at 330 to the inch.
        let first = slide_with(&store, &file, 100.0);
        assert!(
            first.contains("/Width 459 /Height 230") && !first.contains("/Predictor"),
            "at once, not packed"
        );
        // The next slide has the packed copy however far the packing was.
        let text = slide_with(&store, &file, 100.0);
        assert!(text.contains("/Width 459 /Height 230") && text.contains("/Predictor"));
        // Drawn so that 2000 pixels are under 25% more than needed, it is
        // kept whole, and the cut one stays for the slides that want it.
        let again = slide_with(&store, &file, 400.0);
        assert!(again.contains("/Width 2000 /Height 1000"));
        assert!(store.get("/ppt/media/x.png", (459, 230)).is_some());
    }

    #[test]
    fn the_first_slide_is_written_as_decoded_and_later_ones_from_the_pack() {
        let store = Arc::new(Pictures::default().never_inline());
        let file = png_with_alpha(64, 32, 128);
        let first = slide_with(&store, &file, 64.0);
        assert!(first.contains("/Width 64 /Height 32"));
        assert!(first.contains("/SMask"));
        assert!(!first.contains("/Predictor"), "not packed on the way");
        store.settle();
        assert!(store.bytes() > 0);
        let second = slide_with(&store, &file, 64.0);
        assert!(second.contains("/Predictor 15 /Colors 3"));
        assert!(second.contains("/SMask"));
        // The same pixels either way.
        let pixels = |text: &str| text.matches("/Width 64 /Height 32").count();
        assert_eq!(pixels(&first), pixels(&second));
    }

    #[test]
    fn what_a_slide_gets_does_not_depend_on_what_the_store_still_holds() {
        let file = png_with_alpha(400, 200, 128);
        let slides = |store: Arc<Pictures>| -> Vec<String> {
            [300.0, 40.0, 60.0, 300.0, 40.0, 60.0]
                .map(|points| slide_with(&store, &file, points))
                .to_vec()
        };
        let roomy = slides(Arc::new(Pictures::default().never_inline()));
        // Room for some of the sizes only.
        let packed =
            image::pack_shared(Arc::new(image::pixels(&file).expect("pixels")), (275, 138));
        let budget = packed.expect("packed").size() * 2;
        let tight = slides(Arc::new(Pictures::new(budget).never_inline()));
        let sizes = |all: &[String]| all.iter().map(String::len).collect::<Vec<_>>();
        assert_eq!(sizes(&roomy), sizes(&tight));
        assert!(roomy == tight);
    }

    #[test]
    fn a_store_dropped_while_a_picture_is_packing_is_not_kept_alive() {
        let store = Arc::new(Pictures::default().never_inline());
        let file = png_with_alpha(64, 32, 128);
        let first = slide_with(&store, &file, 64.0);
        assert!(first.contains("/Width 64"));
        let weak = Arc::downgrade(&store);
        drop(store);
        for _ in 0..400 {
            if weak.strong_count() == 0 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the job kept the store alive");
    }

    #[test]
    fn a_picture_being_packed_is_not_decoded_again() {
        let store = Arc::new(Pictures::default().never_inline());
        let file = png_with_alpha(1000, 400, 128);
        let opened = image::open(&file).expect("opens");
        let first = store.view("x", (1000, 400), opened.source);
        assert!(matches!(first, Some(image::Picked::Decoded(_))));
        // Whatever the second asker brings cannot be decoded: it must use the
        // pixels already there, or the packed copy.
        let asker = {
            let store = Arc::clone(&store);
            std::thread::spawn(move || {
                let unreadable = image::Source::Encoded(vec![0, 1, 2]);
                store.view("x", (1000, 400), unreadable).is_some()
            })
        };
        assert!(asker.join().expect("ran"));
        store.settle();
        assert!(store.get("x", (1000, 400)).is_some());
    }

    /// A 4 by 2 picture, red on the left and blue on the right, as `format`.
    fn small_picture(format: ::image::ImageFormat) -> Vec<u8> {
        let mut pixels = ::image::RgbaImage::new(4, 2);
        for (x, _, pixel) in pixels.enumerate_pixels_mut() {
            *pixel = if x < 2 {
                ::image::Rgba([255, 0, 0, 255])
            } else {
                ::image::Rgba([0, 0, 255, 255])
            };
        }
        let mut out = std::io::Cursor::new(Vec::new());
        ::image::DynamicImage::ImageRgba8(pixels)
            .write_to(&mut out, format)
            .expect("encodes");
        out.into_inner()
    }

    fn picture_text(file: &[u8]) -> Option<String> {
        let mut pdf = Pdf::new();
        let picture = pdf.picture("/ppt/media/x", file)?;
        let mut canvas = pdf.page(100.0, 100.0);
        canvas.picture(
            picture,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 40.0,
                height: 20.0,
            },
            1.0,
        );
        pdf.finish_page(canvas, &[]);
        Some(text(&pdf.finish(false)))
    }

    #[test]
    fn tiff_and_webp_pictures_are_read() {
        for format in [::image::ImageFormat::Tiff, ::image::ImageFormat::WebP] {
            let out = picture_text(&small_picture(format)).expect("read");
            assert!(out.contains("/Width 4 /Height 2"), "{format:?}");
        }
    }

    #[test]
    fn an_animated_gif_shows_its_first_frame() {
        use ::image::codecs::gif::GifEncoder;
        let frame = |color: [u8; 4]| {
            ::image::Frame::new(::image::RgbaImage::from_pixel(4, 2, ::image::Rgba(color)))
        };
        let mut file = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut file);
            encoder
                .encode_frames([frame([255, 0, 0, 255]), frame([0, 0, 255, 255])])
                .expect("encodes");
        }
        let mut pdf = Pdf::new();
        let opened = image::open(&file).expect("opens");
        assert_eq!((opened.width, opened.height), (4, 2));
        let source = opened.source;
        let image::Source::Encoded(bytes) = source else {
            panic!("a gif is decoded on use");
        };
        let samples = image::pixels(&bytes).expect("decodes");
        let image::Data::Samples(samples) = samples.data else {
            panic!("samples");
        };
        assert_eq!(&samples[..3], &[255, 0, 0], "the first frame, not the last");
        assert!(pdf.picture("/ppt/media/a.gif", &file).is_some());
    }

    #[test]
    fn an_svg_picture_with_a_png_beside_it_gives_either() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#f00"/></svg>"##;
        let mut pdf = Pdf::new();
        assert!(pdf.picture("/ppt/media/a.svg", svg).is_some());
        assert!(
            pdf.picture("/ppt/media/a.png", &png_with_alpha(8, 4, 255))
                .is_some()
        );
    }

    #[test]
    fn effects_change_the_pixels_once_and_not_the_plain_picture() {
        let file = png_with_alpha(8, 4, 255);
        let xml = "<a:blip xmlns:a=\"x\"><a:grayscl/></a:blip>";
        let document = roxmltree::Document::parse(xml).expect("xml");
        let effects = Effects::from_blip(document.root_element(), &|_| None);
        let mut pdf = Pdf::new();
        let plain = pdf
            .picture_with("a", &file, &Effects::default())
            .expect("plain");
        let gray = pdf.picture_with("a", &file, &effects).expect("gray");
        assert_ne!(plain.object, gray.object);
        assert_eq!(
            pdf.picture_with("a", &file, &effects)
                .expect("again")
                .object,
            gray.object
        );
        let mut canvas = pdf.page(50.0, 50.0);
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 8.0,
            height: 4.0,
        };
        canvas.picture(gray, area, 1.0);
        pdf.finish_page(canvas, &[]);
        let out = text(&pdf.finish(false));
        assert!(out.contains("/Width 8 /Height 4"));
    }

    #[test]
    fn the_store_forgets_the_oldest_when_it_is_over_budget() {
        let store = Pictures::new(100);
        let key = |name: &str| (name.to_owned(), 1u32, 1u32);
        let packed = |size: usize| {
            let mut color = image::decode(&png_with_alpha(4, 4, 255)).expect("png");
            color.data = image::Data::Dct(vec![0; size]);
            Arc::new(image::Prepared { color, mask: None })
        };
        store.keep(key("a"), &packed(40));
        store.keep(key("b"), &packed(40));
        assert!(store.get("a", (1, 1)).is_some());
        store.keep(key("c"), &packed(40));
        assert!(
            store.get("b", (1, 1)).is_none(),
            "b was used least recently"
        );
        assert!(store.get("a", (1, 1)).is_some() && store.get("c", (1, 1)).is_some());
        store.keep(key("huge"), &packed(80));
        assert!(store.get("huge", (1, 1)).is_none(), "too large to keep");
    }
}
