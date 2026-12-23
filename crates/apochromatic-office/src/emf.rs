//! Enhanced metafiles that only hold a bitmap. Office writes many of these:
//! a header, one StretchDIBits record and the end. Drawn ones, with lines
//! and text, are not read and give `None`.

use std::rc::Rc;

use apochromatic_fonts::Style;

use crate::effects::Effects;
use crate::image::{self, Data, Embedded, Opened, Source, Space};
use crate::pdf::{Canvas, Pdf};
use crate::types::{Affine, Cap, Color, Join, Paint, Path, Point, Rect, Segment, Stroke};

const EMR_HEADER: u32 = 1;
const EMR_EOF: u32 = 14;
const EMR_STRETCHDIBITS: u32 = 81;
/// Records that set up state and draw nothing.
const QUIET: &[u32] = &[9, 10, 11, 12, 16, 17, 18, 19, 21, 22, 33, 34, 98, 115, 70];
const MAX_RECORDS: usize = 64;

fn le32(bytes: &[u8], at: usize) -> Option<u32> {
    let quad = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([quad[0], quad[1], quad[2], quad[3]]))
}

fn le16(bytes: &[u8], at: usize) -> Option<u16> {
    let pair = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([pair[0], pair[1]]))
}

fn le32i(bytes: &[u8], at: usize) -> Option<i32> {
    le32(bytes, at).map(|value| value as i32)
}

pub(crate) fn is_emf(bytes: &[u8]) -> bool {
    le32(bytes, 0) == Some(EMR_HEADER) && bytes.get(40..44) == Some(b" EMF")
}

/// The bitmap of a metafile made of nothing else.
pub(crate) fn decode(bytes: &[u8]) -> Option<Embedded> {
    let mut at = 0usize;
    let mut bitmap = None;
    for _ in 0..MAX_RECORDS {
        let kind = le32(bytes, at)?;
        let size = le32(bytes, at + 4)? as usize;
        if size < 8 || !size.is_multiple_of(4) {
            return None;
        }
        let record = bytes.get(at..at.checked_add(size)?)?;
        match kind {
            EMR_HEADER => {}
            EMR_EOF => return bitmap,
            EMR_STRETCHDIBITS if bitmap.is_none() => bitmap = Some(stretch_dibits(record)?),
            kind if QUIET.contains(&kind) => {}
            _ => return None,
        }
        at += size;
    }
    None
}

/// `record` is a whole EMR_STRETCHDIBITS.
fn stretch_dibits(record: &[u8]) -> Option<Embedded> {
    let source = [32, 36, 40, 44].map(|at| le32i(record, at));
    let [Some(x), Some(y), Some(width), Some(height)] = source else {
        return None;
    };
    let info = le32(record, 48)? as usize;
    let info_size = le32(record, 52)? as usize;
    let bits = le32(record, 56)? as usize;
    let bits_size = le32(record, 60)? as usize;
    let header = record.get(info..info.checked_add(info_size)?)?;
    let pixels = record.get(bits..bits.checked_add(bits_size)?)?;
    let crop = (
        x.max(0) as u32,
        y.max(0) as u32,
        width.max(0) as u32,
        height.max(0) as u32,
    );
    dib(header, pixels, crop)
}

/// A device independent bitmap: header, palette, and rows from the bottom
/// unless the height is negative. `crop` is x, y, width, height of the part
/// wanted, in rows from the top; zero size means all of it.
fn dib(header: &[u8], pixels: &[u8], crop: (u32, u32, u32, u32)) -> Option<Embedded> {
    let header_size = le32(header, 0)? as usize;
    if header_size < 40 {
        return None;
    }
    let width = le32i(header, 4)?;
    let raw_height = le32i(header, 8)?;
    let bit_count = le16(header, 14)?;
    let compression = le32(header, 16)?;
    let used = le32(header, 32)? as usize;
    match compression {
        // A picture file stored whole.
        4 | 5 => return image::decode(pixels),
        0 => {}
        3 if bit_count == 32 => {}
        _ => return None,
    }
    let top_down = raw_height < 0;
    let (width, height) = (width.unsigned_abs(), raw_height.unsigned_abs());
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 64 * 1024 * 1024 {
        return None;
    }
    let stride = (u64::from(width) * u64::from(bit_count)).div_ceil(32) as usize * 4;
    let needed = stride.checked_mul(height as usize)?;
    if pixels.len() < needed {
        return None;
    }
    let palette = palette(header, header_size, bit_count, used)?;
    let (x, y, crop_width, crop_height) = crop;
    let whole = crop_width == 0 || crop_height == 0;
    let (x, y, out_width, out_height) = if whole {
        (0, 0, width, height)
    } else {
        let x = x.min(width - 1);
        let y = y.min(height - 1);
        (x, y, crop_width.min(width - x), crop_height.min(height - y))
    };
    let mut rgb = Vec::with_capacity(out_width as usize * out_height as usize * 3);
    let mut alpha = Vec::new();
    let mut any_alpha = false;
    let mut indices = Vec::new();
    for row in 0..out_height {
        let from_top = y + row;
        let stored = if top_down {
            from_top
        } else {
            height - 1 - from_top
        };
        let line = pixels.get(stored as usize * stride..)?.get(..stride)?;
        match bit_count {
            24 => {
                for pixel in line[x as usize * 3..]
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .take(out_width as usize)
                {
                    rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
                }
            }
            32 => {
                for pixel in line[x as usize * 4..]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .take(out_width as usize)
                {
                    rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
                    alpha.push(pixel[3]);
                    any_alpha |= pixel[3] != 0;
                }
            }
            1 | 4 | 8 => {
                for column in x..x + out_width {
                    indices.push(index_at(line, column as usize, bit_count));
                }
            }
            _ => return None,
        }
    }
    let (space, samples, bits) = match bit_count {
        1 | 4 | 8 => (Space::Indexed(palette), indices, 8),
        _ => (Space::Rgb, rgb, 8),
    };
    Some(Embedded {
        width: out_width,
        height: out_height,
        space,
        bits,
        data: Data::Samples(samples),
        inverted: false,
        alpha: (bit_count == 32 && any_alpha).then_some(alpha),
    })
}

/// Palette entries as RGB, for bitmaps that have one.
fn palette(header: &[u8], header_size: usize, bit_count: u16, used: usize) -> Option<Vec<u8>> {
    if bit_count > 8 {
        return Some(Vec::new());
    }
    let entries = if used == 0 {
        1usize << bit_count
    } else {
        used.min(256)
    };
    let table = header.get(header_size..header_size.checked_add(entries * 4)?)?;
    Some(
        table
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|entry| [entry[2], entry[1], entry[0]])
            .collect(),
    )
}

fn index_at(line: &[u8], column: usize, bit_count: u16) -> u8 {
    let bits = usize::from(bit_count);
    let byte = line.get(column * bits / 8).copied().unwrap_or(0);
    let shift = 8 - bits - (column * bits) % 8;
    (byte >> shift) & (0xFFu8 >> (8 - bits))
}

// Drawn metafiles ---------------------------------------------------------

const MAX_DRAW_RECORDS: usize = 500_000;
const MAX_POINTS: usize = 4_000_000;
const MAX_OBJECTS: usize = 8192;
const MAX_SAVED: usize = 32;
const MAX_PAGE_POINTS: f64 = 14_400.0;
const MAX_BATCH: usize = 512;
const MAX_BITMAPS: usize = 64;
const MAX_TEXT_CHARS: usize = 4096;
const MAX_TEXT_RUNS: usize = 20_000;
const SRCCOPY: u32 = 0x00CC_0020;
const SRCAND: u32 = 0x0088_00C6;
const SRCINVERT: u32 = 0x0066_0046;
const SRCPAINT: u32 = 0x00EE_0086;

/// Left, top, width and height in the metafile's units.
type Box4 = (f64, f64, f64, f64);

/// The average color of a bitmap, for a brush made of it.
pub(crate) fn mean_color(header: &[u8], pixels: &[u8]) -> Option<Color> {
    let pixels = colors(&dib(header, pixels, (0, 0, 0, 0))?)?;
    let mut sum = [0u64; 3];
    for pixel in &pixels {
        for (total, value) in sum.iter_mut().zip(pixel) {
            *total += u64::from(*value);
        }
    }
    let mean = |total: u64| total as f32 / (pixels.len().max(1) as f32 * 255.0);
    Some(Color::rgb(mean(sum[0]), mean(sum[1]), mean(sum[2])))
}

/// The colors of a decoded bitmap, three bytes a pixel.
fn colors(bitmap: &Embedded) -> Option<Vec<[u8; 3]>> {
    let Data::Samples(samples) = &bitmap.data else {
        return None;
    };
    match &bitmap.space {
        Space::Rgb => Some(samples.as_chunks::<3>().0.to_vec()),
        Space::Indexed(palette) => {
            let palette = palette.as_chunks::<3>().0;
            Some(
                samples
                    .iter()
                    .map(|at| palette.get(usize::from(*at)).copied().unwrap_or_default())
                    .collect(),
            )
        }
        _ => None,
    }
}

/// `bitmap` with an opacity for each pixel.
fn with_alpha(size: (u32, u32), rgb: Vec<[u8; 3]>, alpha: Vec<u8>) -> Embedded {
    Embedded {
        width: size.0,
        height: size.1,
        space: Space::Rgb,
        bits: 8,
        data: Data::Samples(rgb.into_flattened()),
        inverted: false,
        alpha: Some(alpha),
    }
}

/// The picture of an icon: `colors` where `mask` is black.
fn masked(mask: &Embedded, icon: &Embedded) -> Option<Embedded> {
    let size = (icon.width, icon.height);
    if (mask.width, mask.height) != size {
        return None;
    }
    let alpha = colors(mask)?.into_iter().map(|[_, g, _]| 255 - g).collect();
    Some(with_alpha(size, colors(icon)?, alpha))
}

/// Black, as strong as `mask` is dark.
fn shadowed(mask: &Embedded) -> Option<Embedded> {
    let rgb = colors(mask)?;
    let alpha: Vec<u8> = rgb.iter().map(|[_, g, _]| 255 - g).collect();
    let black = vec![[0; 3]; rgb.len()];
    Some(with_alpha((mask.width, mask.height), black, alpha))
}
const KAPPA: f64 = 0.552_284_749_8;

/// A transform as `[a, b, c, d, e, f]`: `x' = a*x + c*y + e`.
type Mat = [f64; 6];
const IDENTITY: Mat = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// Applies `first`, then `next`.
fn then(first: Mat, next: Mat) -> Mat {
    let [a, b, c, d, e, f] = first;
    let [na, nb, nc, nd, ne, nf] = next;
    [
        a * na + b * nc,
        a * nb + b * nd,
        c * na + d * nc,
        c * nb + d * nd,
        e * na + f * nc + ne,
        e * nb + f * nd + nf,
    ]
}

#[derive(Clone)]
enum Dash {
    Solid,
    /// Lengths in pen widths.
    Pattern(&'static [f64]),
    /// Lengths in logical units.
    User(Vec<f64>),
}

#[derive(Clone)]
enum Pen {
    Null,
    Line {
        width: f64,
        color: Color,
        cap: Cap,
        join: Join,
        dash: Dash,
    },
}

#[derive(Clone)]
enum Object {
    Pen(Pen),
    Brush(Option<Color>),
    /// A black and white bitmap in the colors of the text and what is behind
    /// it: the share of the latter.
    Tone(f32),
    Font(Rc<FontSpec>),
}

/// A logical font as a metafile asks for it.
struct FontSpec {
    family: String,
    /// Negative: the height of a character; positive: of the whole line.
    height: f64,
    bold: bool,
    italic: bool,
    /// Tenths of a degree, counterclockwise.
    escapement: f64,
    underline: bool,
    strike_out: bool,
    charset: u8,
}

/// What `SaveDC` keeps.
#[derive(Clone)]
struct State {
    world: Mat,
    map_mode: u32,
    window_origin: (f64, f64),
    window_extent: (f64, f64),
    viewport_origin: (f64, f64),
    viewport_extent: (f64, f64),
    pen: Pen,
    brush: Option<Color>,
    even_odd: bool,
    /// Shapes the clip is the common part of, in points.
    clip: Vec<Rc<ClipPart>>,
    font: Option<Rc<FontSpec>>,
    text_color: Color,
    back_color: Color,
    text_align: u32,
    /// Arcs run clockwise instead of counterclockwise.
    clockwise: bool,
}

struct ClipPart {
    path: Path,
    even_odd: bool,
}

/// Fills of one color that touch nothing in common, drawn as one.
struct Batch {
    color: Color,
    even_odd: bool,
    segments: Vec<Segment>,
    boxes: Vec<[f32; 4]>,
}

struct Player<'a> {
    pdf: &'a mut Pdf,
    key: &'a str,
    /// What the picture's blip does to its colors.
    effects: &'a Effects,
    bitmaps: usize,
    texts: usize,
    canvas: Canvas,
    state: State,
    saved: Vec<State>,
    objects: Vec<Option<Object>>,
    /// Device pixels to points, and the device pixel the picture starts at.
    device: Mat,
    /// Device pixels per millimeter.
    density: (f64, f64),
    position: (f64, f64),
    building: bool,
    /// The next line starts a new figure.
    pen_up: bool,
    figure: Vec<Segment>,
    finished: Option<Vec<Segment>>,
    points: usize,
    dc_pen: Color,
    dc_brush: Color,
    batch: Option<Batch>,
    grid: f64,
    /// The clip the canvas has now, and whether it is inside a `q`.
    applied: Vec<Rc<ClipPart>>,
    clip_open: bool,
    /// The mask of an icon whose colors have not come yet.
    mask: Option<(Embedded, Box4)>,
}

/// Steps per point that give a picture 40000 across, which is more than a
/// screen shows even when zoomed, rounded to a power of ten.
fn grid_for(largest: f64) -> f64 {
    10f64.powi((40_000.0 / largest.max(1.0)).log10().ceil().clamp(0.0, 3.0) as i32)
}

/// The box around the points of `path`, controls included.
fn bounds(path: &Path) -> Option<[f32; 4]> {
    let mut found: Option<[f32; 4]> = None;
    let mut add = |p: &Point| {
        let b = found.get_or_insert([p.x, p.y, p.x, p.y]);
        *b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
    };
    for segment in &path.0 {
        match segment {
            Segment::Move(p) | Segment::Line(p) => add(p),
            Segment::Curve(a, b, c) => [a, b, c].into_iter().for_each(&mut add),
            Segment::Close => {}
        }
    }
    found
}

/// Two boxes with no point in common.
fn apart(a: &[f32; 4], b: &[f32; 4]) -> bool {
    a[2] < b[0] || b[2] < a[0] || a[3] < b[1] || b[3] < a[1]
}

fn colorref(value: u32) -> Color {
    let channel = |shift: u32| ((value >> shift) & 255) as f32 / 255.0;
    Color::rgb(channel(0), channel(8), channel(16))
}

fn point(x: f64, y: f64) -> Point {
    Point {
        x: x as f32,
        y: y as f32,
    }
}

/// Draws a metafile of lines, curves, filled shapes, text and bitmaps as a
/// picture. `None` when nothing is drawn.
pub(crate) fn draw(pdf: &mut Pdf, key: &str, bytes: &[u8], effects: &Effects) -> Option<Canvas> {
    let header = bytes.get(..88)?;
    let bounds = [8, 12, 16, 20].map(|at| le32i(header, at));
    let frame = [24, 28, 32, 36].map(|at| le32i(header, at));
    let [Some(bl), Some(bt), Some(br), Some(bb)] = bounds else {
        return None;
    };
    let [Some(fl), Some(ft), Some(fr), Some(fb)] = frame else {
        return None;
    };
    let device = (le32i(header, 72)?.max(1), le32i(header, 76)?.max(1));
    let millimeters = (le32i(header, 80)?.max(1), le32i(header, 84)?.max(1));
    let density = (
        f64::from(device.0) / f64::from(millimeters.0),
        f64::from(device.1) / f64::from(millimeters.1),
    );
    let (bw, bh) = (
        f64::from(br) - f64::from(bl) + 1.0,
        f64::from(bb) - f64::from(bt) + 1.0,
    );
    let (bw, bh, bl, bt) = if bw > 1.0 && bh > 1.0 {
        (bw, bh, f64::from(bl), f64::from(bt))
    } else {
        (f64::from(device.0), f64::from(device.1), 0.0, 0.0)
    };
    // The frame is in hundredths of a millimeter.
    let per_hundredth = 72.0 / 25.4 / 100.0;
    let mut width = (f64::from(fr) - f64::from(fl)) * per_hundredth;
    let mut height = (f64::from(fb) - f64::from(ft)) * per_hundredth;
    if !(width > 0.0 && height > 0.0) {
        width = bw / density.0 / 25.4 * 72.0;
        height = bh / density.1 / 25.4 * 72.0;
    }
    if !(width.is_finite() && height.is_finite() && width >= 0.5 && height >= 0.5)
        || width > MAX_PAGE_POINTS
        || height > MAX_PAGE_POINTS
    {
        return None;
    }
    let (sx, sy) = (width / bw, height / bh);
    let mut player = Player {
        pdf,
        key,
        effects,
        bitmaps: 0,
        texts: 0,
        canvas: Canvas::form(width as f32, height as f32),
        state: State {
            world: IDENTITY,
            map_mode: 1,
            window_origin: (0.0, 0.0),
            window_extent: (1.0, 1.0),
            viewport_origin: (0.0, 0.0),
            viewport_extent: (1.0, 1.0),
            pen: Pen::Line {
                width: 0.0,
                color: Color::BLACK,
                cap: Cap::Round,
                join: Join::Round,
                dash: Dash::Solid,
            },
            brush: Some(Color::WHITE),
            even_odd: true,
            clip: Vec::new(),
            font: None,
            text_color: Color::BLACK,
            back_color: Color::WHITE,
            text_align: 0,
            clockwise: false,
        },
        saved: Vec::new(),
        objects: Vec::new(),
        device: [sx, 0.0, 0.0, sy, -bl * sx, -bt * sy],
        density,
        position: (0.0, 0.0),
        building: false,
        pen_up: true,
        figure: Vec::new(),
        finished: None,
        points: 0,
        dc_pen: Color::BLACK,
        dc_brush: Color::WHITE,
        batch: None,
        grid: grid_for(width.max(height)),
        applied: Vec::new(),
        clip_open: false,
        mask: None,
    };
    player.play(bytes);
    let mask = player.mask.take();
    player.lone_mask(mask);
    player.flush();
    player.canvas.painted().then_some(player.canvas)
}

impl Player<'_> {
    fn play(&mut self, bytes: &[u8]) {
        let mut at = 0usize;
        for _ in 0..MAX_DRAW_RECORDS {
            let (Some(kind), Some(size)) = (le32(bytes, at), le32(bytes, at + 4)) else {
                return;
            };
            let size = size as usize;
            if size < 8 || !size.is_multiple_of(4) {
                return;
            }
            let Some(record) = bytes.get(at..at.saturating_add(size)) else {
                return;
            };
            if kind == EMR_EOF || self.points > MAX_POINTS {
                return;
            }
            let _ = self.record(kind, record);
            at += size;
        }
    }

    /// Logical units to points.
    fn transform(&self) -> Mat {
        let s = &self.state;
        let ratio = |extent: f64, other: f64| if extent == 0.0 { 1.0 } else { other / extent };
        let (kx, ky) = (
            ratio(s.window_extent.0, s.viewport_extent.0),
            ratio(s.window_extent.1, s.viewport_extent.1),
        );
        let to_device = [
            kx,
            0.0,
            0.0,
            ky,
            s.viewport_origin.0 - s.window_origin.0 * kx,
            s.viewport_origin.1 - s.window_origin.1 * ky,
        ];
        then(then(s.world, to_device), self.device)
    }

    /// A point in points, kept to `grid` steps per point: far finer than a
    /// screen shows, and shorter to write and read.
    fn at(&self, matrix: Mat, x: f64, y: f64) -> Point {
        let [a, b, c, d, e, f] = matrix;
        let snap = |value: f64| (value * self.grid).round() / self.grid;
        point(snap(a * x + c * y + e), snap(b * x + d * y + f))
    }

    fn record(&mut self, kind: u32, rec: &[u8]) -> Option<()> {
        let int = |at: usize| le32i(rec, at).map(f64::from);
        match kind {
            2..=6 => self.poly32(kind, rec, false)?,
            85..=89 => self.poly32(kind - 83, rec, true)?,
            7 | 8 => self.polypoly(kind == 8, rec, false)?,
            90 | 91 => self.polypoly(kind == 91, rec, true)?,
            56 => self.polydraw(rec, false)?,
            92 => self.polydraw(rec, true)?,
            9 => self.set_extent(true, (int(8)?, int(12)?)),
            10 => self.state.window_origin = (int(8)?, int(12)?),
            11 => self.set_extent(false, (int(8)?, int(12)?)),
            12 => self.state.viewport_origin = (int(8)?, int(12)?),
            17 => self.set_map_mode(le32(rec, 8)?),
            19 => self.state.even_odd = le32(rec, 8)? != 2,
            27 => {
                self.position = (int(8)?, int(12)?);
                self.pen_up = true;
            }
            31 | 32 => self.scale_extent(kind == 31, rec)?,
            33 => self.save(),
            34 => self.restore(le32i(rec, 8)?),
            35 => self.state.world = xform(rec, 8)?,
            36 => self.modify_world(rec)?,
            37 => self.select(le32(rec, 8)?),
            38 => self.create_pen(rec)?,
            39 => self.create_brush(rec)?,
            93 | 94 => self.create_pattern_brush(rec)?,
            40 => self.delete(le32(rec, 8)? as usize),
            42 => self.ellipse(rect_at(rec, 8)?),
            43 => self.rectangle(rect_at(rec, 8)?),
            44 => self.round_rectangle(rect_at(rec, 8)?, (int(24)?, int(28)?)),
            54 => self.line_to((int(8)?, int(12)?)),
            59 => {
                self.building = true;
                self.pen_up = true;
                self.figure.clear();
            }
            60 => {
                self.building = false;
                self.finished = Some(std::mem::take(&mut self.figure));
            }
            61 => {
                if self.building && !self.figure.is_empty() {
                    self.figure.push(Segment::Close);
                    self.pen_up = true;
                }
            }
            62 => self.paint_finished(true, false),
            63 => self.paint_finished(true, true),
            64 => self.paint_finished(false, true),
            67 => self.clip_to_finished(le32(rec, 8)?),
            75 => self.select_region(rec)?,
            68 => {
                self.building = false;
                self.figure.clear();
                self.finished = None;
            }
            29 | 30 => self.clip_rect(rect_at(rec, 8)?, kind == 30),
            95 => self.create_ext_pen(rec)?,
            45..=47 => self.arc(kind, rec)?,
            57 => self.state.clockwise = le32(rec, 8)? == 2,
            22 => self.state.text_align = le32(rec, 8)?,
            25 => self.state.back_color = colorref(le32(rec, 8)?),
            24 => self.state.text_color = colorref(le32(rec, 8)?),
            82 => self.create_font(rec)?,
            83 => self.text(rec, false)?,
            84 => self.text(rec, true)?,
            81 => self.bitmap(rec)?,
            76 => self.bit_blt(rec)?,
            122 => self.set_dc_color(le32(rec, 8)?, false),
            123 => self.set_dc_color(le32(rec, 8)?, true),
            _ => {}
        }
        Some(())
    }

    fn set_map_mode(&mut self, mode: u32) {
        self.state.map_mode = mode;
        let millimeters = match mode {
            2 => 0.1,
            3 => 0.01,
            4 => 0.254,
            5 => 0.0254,
            6 => 25.4 / 1440.0,
            _ => 0.0,
        };
        if mode == 1 {
            self.state.window_extent = (1.0, 1.0);
            self.state.viewport_extent = (1.0, 1.0);
        } else if millimeters > 0.0 {
            self.state.window_extent = (1.0, 1.0);
            self.state.viewport_extent =
                (millimeters * self.density.0, -millimeters * self.density.1);
        }
    }

    /// Extents can only be set freely in the modes that have none of their own.
    fn set_extent(&mut self, window: bool, extent: (f64, f64)) {
        if !matches!(self.state.map_mode, 7 | 8) {
            return;
        }
        if window {
            self.state.window_extent = extent;
        } else {
            self.state.viewport_extent = extent;
        }
    }

    fn scale_extent(&mut self, viewport: bool, rec: &[u8]) -> Option<()> {
        let [xn, xd, yn, yd] = [8, 12, 16, 20].map(|at| le32i(rec, at).map(f64::from));
        let (xn, xd, yn, yd) = (xn?, xd?, yn?, yd?);
        if xd == 0.0 || yd == 0.0 || !matches!(self.state.map_mode, 7 | 8) {
            return Some(());
        }
        let extent = if viewport {
            &mut self.state.viewport_extent
        } else {
            &mut self.state.window_extent
        };
        *extent = (extent.0 * xn / xd, extent.1 * yn / yd);
        Some(())
    }

    fn modify_world(&mut self, rec: &[u8]) -> Option<()> {
        let change = xform(rec, 8)?;
        let world = self.state.world;
        self.state.world = match le32(rec, 32)? {
            1 => IDENTITY,
            2 => then(change, world),
            3 => then(world, change),
            4 => change,
            _ => world,
        };
        Some(())
    }

    fn save(&mut self) {
        if self.saved.len() < MAX_SAVED {
            self.saved.push(self.state.clone());
        }
    }

    fn restore(&mut self, relative: i32) {
        self.flush();
        let depth = self.saved.len();
        let target = if relative < 0 {
            depth.saturating_sub(relative.unsigned_abs() as usize)
        } else {
            (relative as usize).saturating_sub(1)
        };
        while self.saved.len() > target {
            if let Some(state) = self.saved.pop() {
                self.state = state;
            }
        }
    }

    fn slot(&mut self, handle: usize, object: Object) {
        if handle >= MAX_OBJECTS {
            return;
        }
        if self.objects.len() <= handle {
            self.objects.resize(handle + 1, None);
        }
        self.objects[handle] = Some(object);
    }

    fn delete(&mut self, handle: usize) {
        if let Some(slot) = self.objects.get_mut(handle) {
            *slot = None;
        }
    }

    fn create_pen(&mut self, rec: &[u8]) -> Option<()> {
        let handle = le32(rec, 8)? as usize;
        let style = le32(rec, 12)?;
        let width = f64::from(le32i(rec, 16)?);
        let color = colorref(le32(rec, 24)?);
        let pen = simple_pen(style, width, color, true, Vec::new());
        self.slot(handle, Object::Pen(pen));
        Some(())
    }

    fn create_ext_pen(&mut self, rec: &[u8]) -> Option<()> {
        let handle = le32(rec, 8)? as usize;
        let style = le32(rec, 28)?;
        let width = f64::from(le32(rec, 32)?);
        let color = colorref(le32(rec, 40)?);
        let count = (le32(rec, 48)? as usize).min(16);
        let user: Vec<f64> = (0..count)
            .filter_map(|at| le32(rec, 52 + at * 4).map(f64::from))
            .collect();
        let geometric = style & 0x000F_0000 == 0x0001_0000;
        let pen = simple_pen(style, width, color, !geometric, user);
        self.slot(handle, Object::Pen(pen));
        Some(())
    }

    fn create_font(&mut self, rec: &[u8]) -> Option<()> {
        let handle = le32(rec, 8)? as usize;
        let name: Vec<u16> = (0..32)
            .map_while(|at| le16(rec, 40 + at * 2))
            .take_while(|unit| *unit != 0)
            .collect();
        let family = String::from_utf16_lossy(&name);
        let spec = FontSpec {
            family,
            height: f64::from(le32i(rec, 12)?),
            bold: le32i(rec, 28)? >= 600,
            italic: *rec.get(32)? != 0,
            escapement: f64::from(le32i(rec, 20)?),
            underline: *rec.get(33)? != 0,
            strike_out: *rec.get(34)? != 0,
            charset: *rec.get(35)?,
        };
        self.slot(handle, Object::Font(Rc::new(spec)));
        Some(())
    }

    fn create_brush(&mut self, rec: &[u8]) -> Option<()> {
        let handle = le32(rec, 8)? as usize;
        let brush = match le32(rec, 12)? {
            1 => None,
            // Thin lines eight pixels apart, on nothing: a light tone.
            2 => {
                let crossed = le32(rec, 20)? >= 4;
                Some(Color {
                    alpha: if crossed { 0.25 } else { 0.125 },
                    ..colorref(le32(rec, 16)?)
                })
            }
            _ => Some(colorref(le32(rec, 16)?)),
        };
        self.slot(handle, Object::Brush(brush));
        Some(())
    }

    /// Records 93 and 94: a brush made of a small bitmap, painted as the
    /// color it has from afar.
    fn create_pattern_brush(&mut self, rec: &[u8]) -> Option<()> {
        let handle = le32(rec, 8)? as usize;
        let (info, size) = (le32(rec, 16)? as usize, le32(rec, 20)? as usize);
        let (bits, length) = (le32(rec, 24)? as usize, le32(rec, 28)? as usize);
        let color = rec
            .get(info..info.checked_add(size)?)
            .zip(rec.get(bits..bits.checked_add(length)?))
            .and_then(|(header, pixels)| mean_color(header, pixels));
        let brush = match color {
            // Black shows as the text's color, white as the one behind it.
            Some(color) if le32(rec, 0)? == 93 => Object::Tone(color.green),
            color => Object::Brush(color.or(Some(Color::WHITE))),
        };
        self.slot(handle, brush);
        Some(())
    }

    fn select(&mut self, handle: u32) {
        if handle & 0x8000_0000 != 0 {
            match handle & 0x7FFF_FFFF {
                0 => self.state.brush = Some(Color::WHITE),
                1 => self.state.brush = Some(Color::rgb(0.75, 0.75, 0.75)),
                2 => self.state.brush = Some(Color::rgb(0.5, 0.5, 0.5)),
                3 => self.state.brush = Some(Color::rgb(0.25, 0.25, 0.25)),
                4 => self.state.brush = Some(Color::BLACK),
                5 => self.state.brush = None,
                6 => self.state.pen = simple_pen(0, 0.0, Color::WHITE, true, Vec::new()),
                7 => self.state.pen = simple_pen(0, 0.0, Color::BLACK, true, Vec::new()),
                8 => self.state.pen = Pen::Null,
                18 => self.state.brush = Some(self.dc_brush),
                19 => self.state.pen = simple_pen(0, 0.0, self.dc_pen, true, Vec::new()),
                _ => {}
            }
            return;
        }
        let object = self.objects.get(handle as usize).cloned().flatten();
        match object {
            Some(Object::Pen(pen)) => self.state.pen = pen,
            Some(Object::Brush(brush)) => self.state.brush = brush,
            Some(Object::Tone(share)) => {
                let (from, to) = (self.state.text_color, self.state.back_color);
                self.state.brush = Some(crate::slide::paint::mix(from, to, share));
            }
            Some(Object::Font(font)) => self.state.font = Some(font),
            _ => {}
        }
    }

    fn set_dc_color(&mut self, value: u32, pen: bool) {
        let color = colorref(value);
        if pen {
            self.dc_pen = color;
        } else {
            self.dc_brush = color;
        }
    }

    /// Points from `rec` at `start`: 32 bit pairs, or 16 bit when `short`.
    fn read_points(
        &mut self,
        rec: &[u8],
        start: usize,
        count: usize,
        short: bool,
    ) -> Vec<(f64, f64)> {
        let step = if short { 4 } else { 8 };
        let available = rec.len().saturating_sub(start) / step;
        let count = count.min(available);
        self.points += count;
        (0..count)
            .filter_map(|at| {
                let base = start + at * step;
                if short {
                    let x = le16(rec, base)? as i16;
                    let y = le16(rec, base + 2)? as i16;
                    Some((f64::from(x), f64::from(y)))
                } else {
                    Some((
                        f64::from(le32i(rec, base)?),
                        f64::from(le32i(rec, base + 4)?),
                    ))
                }
            })
            .collect()
    }

    /// Records 2 to 6: bezier, polygon, polyline, and the two that continue
    /// from the current position.
    fn poly32(&mut self, kind: u32, rec: &[u8], short: bool) -> Option<()> {
        let count = le32(rec, 24)? as usize;
        let points = self.read_points(rec, 28, count, short);
        let matrix = self.transform();
        let mapped: Vec<Point> = points.iter().map(|p| self.at(matrix, p.0, p.1)).collect();
        let last = *points.last()?;
        let mut segments = Vec::with_capacity(mapped.len() + 2);
        let continuing = kind == 5 || kind == 6;
        if continuing && (!self.building || self.pen_up) {
            segments.push(Segment::Move(self.at(
                matrix,
                self.position.0,
                self.position.1,
            )));
        }
        let curves = kind == 2 || kind == 5;
        let mut rest = mapped.as_slice();
        if !continuing {
            let (first, tail) = rest.split_first()?;
            segments.push(Segment::Move(*first));
            rest = tail;
        }
        if curves {
            let mut at = match segments.last() {
                Some(Segment::Move(p) | Segment::Curve(_, _, p)) => *p,
                _ => Point::default(),
            };
            for triple in rest.as_chunks::<3>().0 {
                // A curve that stays on one point draws nothing.
                if triple.iter().any(|p| *p != at) {
                    segments.push(Segment::Curve(triple[0], triple[1], triple[2]));
                }
                at = triple[2];
            }
        } else {
            let mut last = match segments.last() {
                Some(Segment::Move(p) | Segment::Line(p)) => Some(*p),
                _ => None,
            };
            // Points that land on the one before add nothing.
            for p in rest {
                if last != Some(*p) {
                    segments.push(Segment::Line(*p));
                    last = Some(*p);
                }
            }
        }
        if continuing {
            self.position = last;
            self.pen_up = false;
        }
        let closed = kind == 3;
        if closed {
            segments.push(Segment::Close);
        }
        self.shape(segments, closed, true, continuing);
        Some(())
    }

    fn polypoly(&mut self, closed: bool, rec: &[u8], short: bool) -> Option<()> {
        let polygons = (le32(rec, 24)? as usize).min(100_000);
        let total = le32(rec, 28)? as usize;
        let counts: Vec<usize> = (0..polygons)
            .filter_map(|at| le32(rec, 32 + at * 4).map(|n| n as usize))
            .collect();
        let points = self.read_points(rec, 32 + polygons * 4, total, short);
        let matrix = self.transform();
        let mut segments = Vec::with_capacity(points.len() + counts.len() * 2);
        let mut rest = points.as_slice();
        for count in counts {
            let take = count.min(rest.len());
            let (part, tail) = rest.split_at(take);
            rest = tail;
            for (at, p) in part.iter().enumerate() {
                let mapped = self.at(matrix, p.0, p.1);
                segments.push(if at == 0 {
                    Segment::Move(mapped)
                } else {
                    Segment::Line(mapped)
                });
            }
            if closed && !part.is_empty() {
                segments.push(Segment::Close);
            }
        }
        self.shape(segments, closed, true, false);
        Some(())
    }

    fn polydraw(&mut self, rec: &[u8], short: bool) -> Option<()> {
        let count = le32(rec, 24)? as usize;
        let points = self.read_points(rec, 28, count, short);
        let types = rec.get(28 + points.len() * if short { 4 } else { 8 }..)?;
        let matrix = self.transform();
        let mut segments = Vec::new();
        let mut pending: Vec<Point> = Vec::new();
        for (p, kind) in points.iter().zip(types) {
            let mapped = self.at(matrix, p.0, p.1);
            match kind & !1 {
                6 => segments.push(Segment::Move(mapped)),
                2 => segments.push(Segment::Line(mapped)),
                4 => {
                    pending.push(mapped);
                    if pending.len() == 3 {
                        segments.push(Segment::Curve(pending[0], pending[1], pending[2]));
                        pending.clear();
                    }
                }
                _ => {}
            }
            if kind & 1 != 0 {
                segments.push(Segment::Close);
            }
        }
        self.position = *points.last()?;
        self.shape(segments, false, true, false);
        Some(())
    }

    fn line_to(&mut self, to: (f64, f64)) {
        let matrix = self.transform();
        let mut segments = Vec::with_capacity(2);
        if !self.building || self.pen_up {
            segments.push(Segment::Move(self.at(
                matrix,
                self.position.0,
                self.position.1,
            )));
        }
        self.pen_up = false;
        segments.push(Segment::Line(self.at(matrix, to.0, to.1)));
        self.position = to;
        self.shape(segments, false, true, true);
    }

    fn rectangle(&mut self, rect: (f64, f64, f64, f64)) {
        let matrix = self.transform();
        let (l, t, r, b) = rect;
        let corner = |x, y| self.at(matrix, x, y);
        let segments = vec![
            Segment::Move(corner(l, t)),
            Segment::Line(corner(r, t)),
            Segment::Line(corner(r, b)),
            Segment::Line(corner(l, b)),
            Segment::Close,
        ];
        self.shape(segments, true, true, false);
    }

    fn ellipse(&mut self, rect: (f64, f64, f64, f64)) {
        let (l, t, r, b) = rect;
        let (cx, cy, rx, ry) = ((l + r) / 2.0, (t + b) / 2.0, (r - l) / 2.0, (b - t) / 2.0);
        let matrix = self.transform();
        let at = |x: f64, y: f64| self.at(matrix, cx + x * rx, cy + y * ry);
        let k = KAPPA;
        let segments = vec![
            Segment::Move(at(1.0, 0.0)),
            Segment::Curve(at(1.0, k), at(k, 1.0), at(0.0, 1.0)),
            Segment::Curve(at(-k, 1.0), at(-1.0, k), at(-1.0, 0.0)),
            Segment::Curve(at(-1.0, -k), at(-k, -1.0), at(0.0, -1.0)),
            Segment::Curve(at(k, -1.0), at(1.0, -k), at(1.0, 0.0)),
            Segment::Close,
        ];
        self.shape(segments, true, true, false);
    }

    fn round_rectangle(&mut self, rect: (f64, f64, f64, f64), corner: (f64, f64)) {
        let (l, t, r, b) = rect;
        let rx = (corner.0.abs() / 2.0).min((r - l).abs() / 2.0);
        let ry = (corner.1.abs() / 2.0).min((b - t).abs() / 2.0);
        let matrix = self.transform();
        let at = |x: f64, y: f64| self.at(matrix, x, y);
        let (kx, ky) = (rx * KAPPA, ry * KAPPA);
        let segments = vec![
            Segment::Move(at(l + rx, t)),
            Segment::Line(at(r - rx, t)),
            Segment::Curve(at(r - rx + kx, t), at(r, t + ry - ky), at(r, t + ry)),
            Segment::Line(at(r, b - ry)),
            Segment::Curve(at(r, b - ry + ky), at(r - rx + kx, b), at(r - rx, b)),
            Segment::Line(at(l + rx, b)),
            Segment::Curve(at(l + rx - kx, b), at(l, b - ry + ky), at(l, b - ry)),
            Segment::Line(at(l, t + ry)),
            Segment::Curve(at(l, t + ry - ky), at(l + rx - kx, t), at(l + rx, t)),
            Segment::Close,
        ];
        self.shape(segments, true, true, false);
    }

    /// Records 45 to 47: an arc of the ellipse in a box, alone, closed with a
    /// chord, or closed through the center as a pie.
    fn arc(&mut self, kind: u32, rec: &[u8]) -> Option<()> {
        let (l, t, r, b) = rect_at(rec, 8)?;
        let int = |at: usize| le32i(rec, at).map(f64::from);
        let (start, end) = ((int(24)?, int(28)?), (int(32)?, int(36)?));
        let (cx, cy, rx, ry) = ((l + r) / 2.0, (t + b) / 2.0, (r - l) / 2.0, (b - t) / 2.0);
        if rx <= 0.0 || ry <= 0.0 {
            return Some(());
        }
        let angle = |p: (f64, f64)| ((p.1 - cy) / ry).atan2((p.0 - cx) / rx);
        let (from, to) = (angle(start), angle(end));
        let matrix = self.transform();
        let flipped = matrix[0] * matrix[3] - matrix[1] * matrix[2] < 0.0;
        // Counterclockwise on screen is a falling angle when y points down.
        let rising = self.state.clockwise != flipped;
        let tau = std::f64::consts::TAU;
        let mut sweep = if rising { to - from } else { from - to };
        sweep = sweep.rem_euclid(tau);
        if sweep == 0.0 {
            sweep = tau;
        }
        if !rising {
            sweep = -sweep;
        }
        let pieces = ((sweep.abs() / std::f64::consts::FRAC_PI_2).ceil() as usize).clamp(1, 4);
        let step = sweep / pieces as f64;
        let k = 4.0 / 3.0 * (step / 4.0).tan();
        let on = |t: f64| (cx + rx * t.cos(), cy + ry * t.sin());
        let slope = |t: f64| (-rx * t.sin(), ry * t.cos());
        let begin = on(from);
        let mut segments = vec![Segment::Move(self.at(matrix, begin.0, begin.1))];
        for piece in 0..pieces {
            let (a, z) = (from + step * piece as f64, from + step * (piece + 1) as f64);
            let (p0, p3) = (on(a), on(z));
            let (d0, d3) = (slope(a), slope(z));
            let p1 = (p0.0 + k * d0.0, p0.1 + k * d0.1);
            let p2 = (p3.0 - k * d3.0, p3.1 - k * d3.1);
            segments.push(Segment::Curve(
                self.at(matrix, p1.0, p1.1),
                self.at(matrix, p2.0, p2.1),
                self.at(matrix, p3.0, p3.1),
            ));
        }
        match kind {
            47 => {
                segments.push(Segment::Line(self.at(matrix, cx, cy)));
                segments.push(Segment::Close);
            }
            46 => segments.push(Segment::Close),
            _ => {}
        }
        self.shape(segments, kind != 45, true, kind == 45);
        Some(())
    }

    /// Records 83 and 84: a run of text, 8 bit or 16 bit.
    fn text(&mut self, rec: &[u8], wide: bool) -> Option<()> {
        let reference = (f64::from(le32i(rec, 36)?), f64::from(le32i(rec, 40)?));
        let count = (le32(rec, 44)? as usize).min(MAX_TEXT_CHARS);
        let at = le32(rec, 48)? as usize;
        let characters: Vec<char> = if wide {
            let units: Vec<u16> = (0..count)
                .map_while(|n| le16(rec, at.checked_add(n * 2)?))
                .collect();
            char::decode_utf16(units)
                .map(|c| c.unwrap_or('\u{FFFD}'))
                .collect()
        } else {
            let (charset, family) = self
                .state
                .font
                .as_ref()
                .map_or((0, ""), |font| (font.charset, font.family.as_str()));
            crate::charset::decode(rec.get(at..at.checked_add(count)?)?, charset, family)
        };
        let spacing = le32(rec, 72)? as usize;
        let steps: Vec<f64> = if spacing == 0 {
            Vec::new()
        } else {
            let pair = if le32(rec, 52)? & 0x2000 != 0 { 2 } else { 1 };
            (0..characters.len())
                .map_while(|n| le32i(rec, spacing.checked_add(n * 4 * pair)?).map(f64::from))
                .collect()
        };
        self.draw_text(reference, &characters, &steps);
        Some(())
    }

    fn draw_text(&mut self, reference: (f64, f64), characters: &[char], steps: &[f64]) {
        let Some(book) = self.pdf.fonts().cloned() else {
            return;
        };
        let Some(spec) = self.state.font.clone() else {
            return;
        };
        if characters.is_empty() || spec.height == 0.0 || self.texts >= MAX_TEXT_RUNS {
            return;
        }
        self.texts += 1;
        self.flush();
        self.sync_clip();
        let style = Style {
            bold: spec.bold,
            italic: spec.italic,
        };
        let face = book.closest(&spec.family, style);
        let m = self.transform();
        let tall = if spec.height < 0.0 {
            -spec.height
        } else {
            spec.height / f64::from((face.ascent + face.descent).max(0.5))
        };
        let size = (tall * m[2].hypot(m[3])) as f32;
        let along = m[0].hypot(m[1]);
        let update = self.state.text_align & 1 != 0;
        let reference = if update { self.position } else { reference };
        let text: String = characters.iter().collect();
        // Each letter at its own place when the file spaces them.
        let runs: Vec<(String, f64)> = if steps.len() == characters.len() {
            let mut at = 0.0;
            characters
                .iter()
                .zip(steps)
                .map(|(c, step)| {
                    let run = (c.to_string(), at);
                    at += step;
                    run
                })
                .collect()
        } else {
            vec![(text.clone(), 0.0)]
        };
        let shaped: Vec<(Vec<apochromatic_fonts::Glyph>, f64)> = runs
            .iter()
            .map(|(piece, offset)| (face.shape(piece, false), *offset))
            .collect();
        let width = match (steps.len() == characters.len(), shaped.last()) {
            (true, Some((glyphs, offset))) => offset * along + f64::from(size) * run_width(glyphs),
            (_, Some((glyphs, _))) => f64::from(size) * run_width(glyphs),
            _ => 0.0,
        };
        let shift = match self.state.text_align & 6 {
            6 => -width / 2.0,
            2 => -width,
            _ => 0.0,
        };
        let lift = match self.state.text_align & 24 {
            24 => 0.0,
            8 => -f64::from(face.descent * size),
            _ => f64::from(face.ascent * size),
        };
        let color = self.shade(self.state.text_color);
        let [a, b, ..] = m;
        let angle = b.atan2(a) - (spec.escapement / 10.0).to_radians();
        let origin = (
            m[0] * reference.0 + m[2] * reference.1 + m[4],
            m[1] * reference.0 + m[3] * reference.1 + m[5],
        );
        let (sin, cos) = angle.sin_cos();
        let place = Affine([
            cos as f32,
            sin as f32,
            -sin as f32,
            cos as f32,
            origin.0 as f32,
            origin.1 as f32,
        ]);
        self.canvas.save();
        self.canvas.transform(place);
        for ((glyphs, offset), (piece, _)) in shaped.iter().zip(&runs) {
            let x = shift + offset * along;
            self.canvas
                .glyphs(&face, size, x as f32, lift as f32, glyphs, piece, color);
        }
        for (wanted, from_baseline) in [(spec.underline, 0.1), (spec.strike_out, -0.28)] {
            if wanted && width > 0.0 {
                let thickness = size * 0.065;
                let line = Rect {
                    x: shift as f32,
                    y: lift as f32 + size * from_baseline - thickness / 2.0,
                    width: width as f32,
                    height: thickness,
                };
                self.canvas
                    .fill(&Path::rect(line), &Paint::Solid(color), false);
            }
        }
        self.canvas.restore();
        if update && along > 0.0 {
            self.position.0 += width / along;
        }
    }

    /// Record 81: a bitmap, drawn into the box it is stretched to.
    fn bitmap(&mut self, rec: &[u8]) -> Option<()> {
        let int = |at: usize| le32i(rec, at).map(f64::from);
        let into = (int(24)?, int(28)?, int(72)?, int(76)?);
        let operation = le32(rec, 68)?;
        if matches!(operation, SRCCOPY | SRCAND | SRCINVERT | SRCPAINT) {
            self.combine(operation, stretch_dibits(rec)?, into);
        }
        Some(())
    }

    /// Record 76: a bitmap copied as it is, or a box painted with the brush,
    /// black or white when the operation says so.
    fn bit_blt(&mut self, rec: &[u8]) -> Option<()> {
        let int = |at: usize| le32i(rec, at).map(f64::from);
        let rect = (int(24)?, int(28)?, int(32)?, int(36)?);
        let operation = le32(rec, 40)?;
        let info_size = le32(rec, 88)? as usize;
        let copies = matches!(operation, SRCCOPY | SRCAND | SRCINVERT | SRCPAINT);
        if info_size == 0 || !copies {
            let color = match operation {
                0x00F0_0021 => self.state.brush,
                0x0000_0042 => Some(Color::BLACK),
                0x00FF_0062 => Some(Color::WHITE),
                _ => None,
            };
            if let Some(color) = color {
                let (x, y, w, h) = rect;
                self.rectangle_fill((x, y, x + w, y + h), color);
            }
            return Some(());
        }
        let info = le32(rec, 84)? as usize;
        let bits = le32(rec, 92)? as usize;
        let bits_size = le32(rec, 96)? as usize;
        let header = rec.get(info..info.checked_add(info_size)?)?;
        let pixels = rec.get(bits..bits.checked_add(bits_size)?)?;
        let crop = (
            le32i(rec, 44)?.max(0) as u32,
            le32i(rec, 48)?.max(0) as u32,
            rect.2.abs() as u32,
            rect.3.abs() as u32,
        );
        self.combine(operation, dib(header, pixels, crop)?, rect);
        Some(())
    }

    /// Puts a bitmap down as `operation` says. An icon comes as two: a mask
    /// that blackens where it will be, and then its colors laid into the
    /// black. The mask waits for the colors, to become their opacity.
    fn combine(&mut self, operation: u32, bitmap: Embedded, into: Box4) {
        let mask = self.mask.take();
        match operation {
            SRCAND => {
                self.lone_mask(mask);
                self.mask = Some((bitmap, into));
            }
            SRCCOPY => {
                self.lone_mask(mask);
                self.place(bitmap, into);
            }
            _ => match mask {
                Some((mask, place)) if place == into => {
                    if let Some(icon) = masked(&mask, &bitmap) {
                        self.place(icon, into);
                    }
                }
                // Laid over paper, these leave it as it is.
                other => self.lone_mask(other),
            },
        }
    }

    /// A mask that no colors followed: a shadow over what is there.
    fn lone_mask(&mut self, mask: Option<(Embedded, Box4)>) {
        if let Some((mask, into)) = mask
            && let Some(shadow) = shadowed(&mask)
        {
            self.place(shadow, into);
        }
    }

    /// Fills a box of the picture with one color.
    fn rectangle_fill(&mut self, rect: (f64, f64, f64, f64), color: Color) {
        let color = self.shade(color);
        if color.alpha <= 0.0 {
            return;
        }
        let (l, t, r, b) = rect;
        let m = self.transform();
        let corner = |x, y| self.at(m, x, y);
        let segments = vec![
            Segment::Move(corner(l, t)),
            Segment::Line(corner(r, t)),
            Segment::Line(corner(r, b)),
            Segment::Line(corner(l, b)),
            Segment::Close,
        ];
        self.add_fill(Path(segments), color);
    }

    /// Draws a bitmap into the box `x`, `y`, width, height of the metafile.
    fn place(&mut self, mut embedded: Embedded, (x, y, w, h): (f64, f64, f64, f64)) {
        if self.bitmaps >= MAX_BITMAPS {
            return;
        }
        self.effects.apply(&mut embedded);
        let m = self.transform();
        let map = |px: f64, py: f64| (m[0] * px + m[2] * py + m[4], m[1] * px + m[3] * py + m[5]);
        let (p, q) = (map(x, y), map(x + w, y + h));
        let (left, top) = (p.0.min(q.0), p.1.min(q.1));
        let (width, height) = ((p.0 - q.0).abs(), (p.1 - q.1).abs());
        if !(width > 0.0 && height > 0.0) {
            return;
        }
        self.flush();
        self.sync_clip();
        self.bitmaps += 1;
        let key = format!("{}#{}", self.key, self.bitmaps);
        let opened = Opened {
            width: embedded.width,
            height: embedded.height,
            source: Source::Decoded(embedded),
        };
        let picture = self.pdf.add_image(&key, opened);
        let into = Rect {
            x: left as f32,
            y: top as f32,
            width: width as f32,
            height: height as f32,
        };
        self.canvas.picture(picture, into, 1.0);
    }

    /// Adds `segments` to the path being built, or draws them now. A shape
    /// that is only a line (`open`) is stroked and never filled.
    fn shape(&mut self, segments: Vec<Segment>, fill: bool, stroke: bool, open: bool) {
        if segments.is_empty() {
            return;
        }
        if self.building {
            self.figure.extend(segments);
            return;
        }
        self.paint(Path(segments), fill && !open, stroke);
    }

    /// A color of the metafile as the picture's effects change it.
    fn shade(&self, color: Color) -> Color {
        if self.effects.is_plain() {
            color
        } else {
            self.effects.color(color)
        }
    }

    fn paint(&mut self, path: Path, fill: bool, stroke: bool) {
        let brush = self
            .state
            .brush
            .filter(|_| fill)
            .map(|color| self.shade(color))
            .filter(|color| color.alpha > 0.0);
        let line = if stroke { self.stroke() } else { None };
        if let (Some(color), None) = (brush, &line) {
            return self.add_fill(path, color);
        }
        self.flush();
        self.sync_clip();
        if let Some(color) = brush {
            self.canvas
                .fill(&path, &Paint::Solid(color), self.state.even_odd);
        }
        if let Some(line) = line {
            self.canvas.stroke(&path, &line);
        }
    }

    /// Holds a fill back to draw with the ones after it, when they cannot
    /// overlap: same color, same rule, and boxes that share no point.
    fn add_fill(&mut self, path: Path, color: Color) {
        let Some(area) = bounds(&path) else {
            return;
        };
        let even_odd = self.state.even_odd;
        let fits = self.batch.as_ref().is_some_and(|batch| {
            batch.color == color
                && batch.even_odd == even_odd
                && batch.boxes.len() < MAX_BATCH
                && batch.boxes.iter().all(|other| apart(other, &area))
        });
        if !fits {
            self.flush();
            self.batch = Some(Batch {
                color,
                even_odd,
                segments: Vec::new(),
                boxes: Vec::new(),
            });
        }
        if let Some(batch) = &mut self.batch {
            batch.boxes.push(area);
            // A fill closes its figures, so the closes are not written.
            batch
                .segments
                .extend(path.0.into_iter().filter(|s| !matches!(s, Segment::Close)));
        }
    }

    fn flush(&mut self) {
        let Some(batch) = self.batch.take() else {
            return;
        };
        self.sync_clip();
        self.canvas.fill(
            &Path(batch.segments),
            &Paint::Solid(batch.color),
            batch.even_odd,
        );
    }

    /// Makes the canvas clip what the metafile's clip is. A clip that only
    /// grew narrower is added to; any other change starts over.
    fn sync_clip(&mut self) {
        let wanted = &self.state.clip;
        let same = |a: &Rc<ClipPart>, b: &Rc<ClipPart>| Rc::ptr_eq(a, b);
        let common = self
            .applied
            .iter()
            .zip(wanted)
            .take_while(|(a, b)| same(a, b))
            .count();
        if common == wanted.len() && common == self.applied.len() {
            return;
        }
        let keep = if common == self.applied.len() {
            common
        } else {
            if self.clip_open {
                self.canvas.restore();
                self.clip_open = false;
            }
            0
        };
        if !wanted.is_empty() && !self.clip_open {
            self.canvas.save();
            self.clip_open = true;
        }
        for part in &wanted[keep..] {
            self.canvas.clip_rule(&part.path, part.even_odd);
        }
        self.applied = wanted.clone();
    }

    fn paint_finished(&mut self, fill: bool, stroke: bool) {
        if let Some(segments) = self.finished.take() {
            self.paint(Path(segments), fill, stroke);
        }
    }

    /// Combines `shape` with the clip the way `mode` says. Region modes that a
    /// clip made only of intersections cannot say are approximated: OR and
    /// XOR merge into one shape when the clip is a single one (XOR with the
    /// even odd rule, OR with nonzero), and otherwise the new shape replaces
    /// the clip; DIFF keeps the clip as it is.
    fn combine_clip(&mut self, shape: Vec<Segment>, even_odd: bool, mode: u32) {
        self.flush();
        let part = Rc::new(ClipPart {
            path: Path(shape),
            even_odd,
        });
        let clip = &mut self.state.clip;
        match mode {
            1 => clip.push(part),
            2 | 3 => {
                let merged = match clip.as_slice() {
                    [only] => {
                        let mut path = only.path.0.clone();
                        path.extend_from_slice(&part.path.0);
                        Some(ClipPart {
                            path: Path(path),
                            even_odd: mode == 3,
                        })
                    }
                    _ => None,
                };
                *clip = vec![merged.map_or(part, Rc::new)];
            }
            4 => {}
            _ => *clip = vec![part],
        }
    }

    fn clip_to_finished(&mut self, mode: u32) {
        if let Some(segments) = self.finished.take() {
            self.combine_clip(segments, self.state.even_odd, mode);
        }
    }

    /// ExtSelectClipRgn: rectangles, or nothing, which with a copy removes
    /// the clip.
    fn select_region(&mut self, rec: &[u8]) -> Option<()> {
        let size = le32(rec, 8)? as usize;
        let mode = le32(rec, 12)?;
        if size == 0 {
            if mode == 5 {
                self.flush();
                self.state.clip.clear();
            }
            return Some(());
        }
        let count = (le32(rec, 24)? as usize).min(100_000);
        let matrix = self.transform();
        let mut shape = Vec::with_capacity(count * 5);
        for at in 0..count {
            let base = 48 + at * 16;
            let rect = rect_at(rec, base)?;
            let (l, t, r, b) = rect;
            shape.push(Segment::Move(self.at(matrix, l, t)));
            shape.push(Segment::Line(self.at(matrix, r, t)));
            shape.push(Segment::Line(self.at(matrix, r, b)));
            shape.push(Segment::Line(self.at(matrix, l, b)));
            shape.push(Segment::Close);
        }
        self.points += count;
        self.combine_clip(shape, false, mode);
        Some(())
    }

    fn clip_rect(&mut self, rect: (f64, f64, f64, f64), intersect: bool) {
        // Cutting a hole is not done; only the intersection is.
        if !intersect {
            return;
        }
        let matrix = self.transform();
        let (l, t, r, b) = rect;
        let corner = |x, y| self.at(matrix, x, y);
        let shape = vec![
            Segment::Move(corner(l, t)),
            Segment::Line(corner(r, t)),
            Segment::Line(corner(r, b)),
            Segment::Line(corner(l, b)),
            Segment::Close,
        ];
        self.combine_clip(shape, false, 1);
    }

    /// The pen as the writer wants it, widths in points.
    fn stroke(&self) -> Option<Stroke> {
        let Pen::Line {
            width,
            color,
            cap,
            join,
            dash,
        } = &self.state.pen
        else {
            return None;
        };
        if self.shade(*color).alpha <= 0.0 {
            return None;
        }
        let m = self.transform();
        let scale = (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
        let pixel = self.device[0].abs();
        let points = if *width <= 0.0 { pixel } else { width * scale };
        let unit = points.max(pixel);
        let dash = match dash {
            Dash::Solid => Vec::new(),
            Dash::Pattern(pattern) => pattern.iter().map(|n| (n * unit) as f32).collect(),
            Dash::User(lengths) => lengths.iter().map(|n| (n * scale) as f32).collect(),
        };
        Some(Stroke {
            width: points as f32,
            paint: Paint::Solid(self.shade(*color)),
            cap: *cap,
            join: *join,
            dash,
        })
    }
}

/// The width of shaped glyphs, in em.
fn run_width(glyphs: &[apochromatic_fonts::Glyph]) -> f64 {
    glyphs.iter().map(|g| f64::from(g.advance)).sum()
}

fn simple_pen(style: u32, width: f64, color: Color, plain: bool, user: Vec<f64>) -> Pen {
    let dash = match style & 0xFF {
        1 => Dash::Pattern(&[3.0, 1.0]),
        2 => Dash::Pattern(&[1.0, 1.0]),
        3 => Dash::Pattern(&[3.0, 1.0, 1.0, 1.0]),
        4 => Dash::Pattern(&[3.0, 1.0, 1.0, 1.0, 1.0, 1.0]),
        7 if !user.is_empty() => Dash::User(user),
        5 => return Pen::Null,
        _ => Dash::Solid,
    };
    let (cap, join) = if plain {
        (Cap::Round, Join::Round)
    } else {
        let cap = match (style >> 8) & 0xF {
            1 => Cap::Square,
            2 => Cap::Butt,
            _ => Cap::Round,
        };
        let join = match (style >> 12) & 0xF {
            1 => Join::Bevel,
            2 => Join::Miter,
            _ => Join::Round,
        };
        (cap, join)
    };
    Pen::Line {
        width,
        color,
        cap,
        join,
        dash,
    }
}

fn xform(rec: &[u8], at: usize) -> Option<Mat> {
    let value = |n: usize| {
        let bits = le32(rec, at + n * 4)?;
        let float = f32::from_bits(bits);
        float.is_finite().then_some(f64::from(float))
    };
    // eM11 eM12 eM21 eM22 eDx eDy
    Some([
        value(0)?,
        value(1)?,
        value(2)?,
        value(3)?,
        value(4)?,
        value(5)?,
    ])
}

/// Left, top, right and bottom, ordered so that left <= right.
fn rect_at(rec: &[u8], at: usize) -> Option<(f64, f64, f64, f64)> {
    let value = |n: usize| le32i(rec, at + n * 4).map(f64::from);
    let (l, t, r, b) = (value(0)?, value(1)?, value(2)?, value(3)?);
    Some((l.min(r), t.min(b), l.max(r), t.max(b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(bytes: &[u8]) -> Option<Canvas> {
        draw(&mut Pdf::new(), "test", bytes, &Effects::default())
    }

    fn record(kind: u32, body: &[u8]) -> Vec<u8> {
        let mut out = kind.to_le_bytes().to_vec();
        out.extend_from_slice(&((body.len() + 8) as u32).to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    fn header_record() -> Vec<u8> {
        let mut body = vec![0u8; 80 - 8];
        body[32..36].copy_from_slice(b" EMF");
        record(EMR_HEADER, &body)
    }

    /// A 2x2 24 bit bitmap, bottom row first: red, green / blue, white.
    fn stretch_record(height: i32) -> Vec<u8> {
        let mut info = vec![0u8; 40];
        info[0..4].copy_from_slice(&40u32.to_le_bytes());
        info[4..8].copy_from_slice(&2i32.to_le_bytes());
        info[8..12].copy_from_slice(&height.to_le_bytes());
        info[14..16].copy_from_slice(&24u16.to_le_bytes());
        let rows: [[u8; 8]; 2] = [
            [255, 0, 0, 0, 255, 0, 0, 0],     // blue, green... as BGR
            [255, 255, 255, 0, 0, 255, 0, 0], // white, red
        ];
        let pixels: Vec<u8> = rows.concat();
        let mut body = vec![0u8; 80 - 8];
        body[32..36].copy_from_slice(&2i32.to_le_bytes());
        body[36..40].copy_from_slice(&2i32.to_le_bytes());
        let info_at = 80u32;
        body[40..44].copy_from_slice(&info_at.to_le_bytes());
        body[44..48].copy_from_slice(&40u32.to_le_bytes());
        body[48..52].copy_from_slice(&(info_at + 40).to_le_bytes());
        body[52..56].copy_from_slice(&(pixels.len() as u32).to_le_bytes());
        body.extend_from_slice(&info);
        body.extend_from_slice(&pixels);
        record(EMR_STRETCHDIBITS, &body)
    }

    fn file(records: &[Vec<u8>]) -> Vec<u8> {
        let mut out = header_record();
        for one in records {
            out.extend_from_slice(one);
        }
        out.extend_from_slice(&record(EMR_EOF, &[0; 12]));
        out
    }

    #[test]
    fn an_icon_takes_its_opacity_from_its_mask() {
        let mask = with_alpha((2, 1), vec![[0; 3], [255; 3]], Vec::new());
        let icon = with_alpha((2, 1), vec![[9, 8, 7], [0; 3]], Vec::new());
        let whole = masked(&mask, &icon).unwrap();
        assert_eq!(whole.alpha, Some(vec![255, 0]));
        assert_eq!(colors(&whole).unwrap()[0], [9, 8, 7]);
        let other = with_alpha((1, 1), vec![[0; 3]], Vec::new());
        assert!(masked(&other, &icon).is_none());
    }

    #[test]
    fn bottom_up_bitmap_is_flipped_to_top_down_rgb() {
        let bytes = file(&[stretch_record(2)]);
        assert!(is_emf(&bytes));
        let picture = decode(&bytes).expect("bitmap");
        assert_eq!((picture.width, picture.height), (2, 2));
        let Data::Samples(samples) = &picture.data else {
            panic!("samples");
        };
        // The stored last row is the top: white, red.
        assert_eq!(samples[..6], [255, 255, 255, 255, 0, 0]);
        assert_eq!(picture.alpha, None);
    }

    #[test]
    fn top_down_bitmap_keeps_its_order() {
        let picture = decode(&file(&[stretch_record(-2)])).expect("bitmap");
        let Data::Samples(samples) = &picture.data else {
            panic!("samples");
        };
        assert_eq!(samples[..3], [0, 0, 255]);
    }

    #[test]
    fn drawn_metafiles_and_garbage_are_refused() {
        let with_line = file(&[record(54, &[0; 8]), stretch_record(2)]);
        assert!(decode(&with_line).is_none());
        assert!(decode(&header_record()).is_none());
        let mut cut = file(&[stretch_record(2)]);
        cut.truncate(cut.len() - 30);
        assert!(decode(&cut).is_none());
    }

    /// A metafile 100 pixels wide and tall that is 72 points square.
    fn drawn(records: &[Vec<u8>]) -> Vec<u8> {
        let mut body = vec![0u8; 80];
        body[8..12].copy_from_slice(&99i32.to_le_bytes());
        body[12..16].copy_from_slice(&99i32.to_le_bytes());
        body[16..20].copy_from_slice(&2540i32.to_le_bytes());
        body[20..24].copy_from_slice(&2540i32.to_le_bytes());
        body[32..36].copy_from_slice(b" EMF");
        body[64..68].copy_from_slice(&1000i32.to_le_bytes());
        body[68..72].copy_from_slice(&1000i32.to_le_bytes());
        body[72..76].copy_from_slice(&254i32.to_le_bytes());
        body[76..80].copy_from_slice(&254i32.to_le_bytes());
        let mut out = record(EMR_HEADER, &body);
        for one in records {
            out.extend_from_slice(one);
        }
        out.extend_from_slice(&record(EMR_EOF, &[0; 12]));
        out
    }

    fn ints(values: &[i32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn content(bytes: &[u8]) -> String {
        let canvas = show(bytes).expect("a drawing");
        String::from_utf8_lossy(canvas.content()).into_owned()
    }

    fn red_brush_and_pen() -> Vec<Vec<u8>> {
        vec![
            record(39, &ints(&[1, 0, 0x0000FF, 0])),
            record(37, &ints(&[1])),
            record(38, &ints(&[2, 0, 4, 0, 0xFF0000])),
            record(37, &ints(&[2])),
        ]
    }

    #[test]
    fn a_filled_path_lands_in_points_with_the_brush_color() {
        let mut records = red_brush_and_pen();
        records.push(record(59, &[]));
        records.push(record(27, &ints(&[10, 10])));
        records.push(record(
            89,
            &[ints(&[0, 0, 0, 0, 2]), vec![50, 0, 10, 0, 50, 0, 50, 0]].concat(),
        ));
        records.push(record(61, &[]));
        records.push(record(60, &[]));
        records.push(record(62, &[]));
        let text = content(&drawn(&records));
        // 100 pixels are 72 points: 10 -> 7.2, 50 -> 36.
        assert!(
            text.contains("1 0 0 rg\n7.2 7.2 m\n36 7.2 l\n36 36 l\nf*\n"),
            "{text}"
        );
    }

    #[test]
    fn rectangles_use_pen_and_brush_and_world_transform_applies() {
        let mut records = red_brush_and_pen();
        let scale = [2.0f32, 0.0, 0.0, 2.0, 0.0, 0.0]
            .map(f32::to_bits)
            .map(|b| b as i32);
        records.push(record(35, &ints(&scale)));
        records.push(record(43, &ints(&[0, 0, 10, 10])));
        let text = content(&drawn(&records));
        assert!(
            text.contains("0 0 m\n14.4 0 l\n14.4 14.4 l\n0 14.4 l\nh\nf*"),
            "{text}"
        );
        // A 4 unit pen at twice the scale is 4 * 2 * 0.72 points wide, blue.
        assert!(text.contains("5.76 w"), "{text}");
        assert!(text.contains("0 0 1 RG"), "{text}");
    }

    /// A clip path of the rectangle, selected with `mode`, then a fill of
    /// the whole picture.
    fn clip_and_fill(mode: i32, rect: [i32; 4]) -> Vec<Vec<u8>> {
        vec![
            record(59, &[]),
            record(43, &ints(&rect)),
            record(60, &[]),
            record(67, &ints(&[mode])),
            record(43, &ints(&[0, 0, 99, 99])),
        ]
    }

    fn red_brush_only() -> Vec<Vec<u8>> {
        vec![
            record(39, &ints(&[1, 0, 0x0000FF, 0])),
            record(37, &ints(&[1])),
            record(37, &[0x08, 0, 0, 0x80]),
        ]
    }

    #[test]
    fn two_clip_copies_in_a_row_each_replace_the_clip() {
        let mut records = red_brush_only();
        records.extend(clip_and_fill(5, [0, 0, 30, 30]));
        records.extend(clip_and_fill(5, [60, 60, 90, 90]));
        let text = content(&drawn(&records));
        let first = text.find("W* n").expect("first clip");
        let second = text.rfind("W* n").expect("second clip");
        assert!(first < second);
        // The first clip is closed before the second is made.
        assert!(text[first..second].contains("Q\n"), "{text}");
        assert_eq!(text.matches("f*").count(), 2, "{text}");
        assert!(text[first..second].contains("43.2 43.2 m"), "{text}");
    }

    #[test]
    fn an_and_clip_narrows_what_is_already_there() {
        let mut records = red_brush_only();
        records.extend(clip_and_fill(1, [0, 0, 60, 60]));
        records.extend(clip_and_fill(1, [30, 30, 90, 90]));
        let text = content(&drawn(&records));
        let first = text.find("W* n").expect("first clip");
        let second = text.rfind("W* n").expect("second clip");
        assert!(first < second);
        assert!(!text[first..second].contains("Q\n"), "{text}");
    }

    #[test]
    fn a_copy_without_a_region_removes_the_clip_and_restore_brings_it_back() {
        let mut records = red_brush_only();
        records.extend(clip_and_fill(1, [0, 0, 30, 30]));
        records.push(record(33, &[]));
        records.push(record(75, &ints(&[0, 5])));
        records.push(record(43, &ints(&[0, 0, 98, 98])));
        records.push(record(34, &ints(&[-1])));
        records.push(record(43, &ints(&[1, 1, 97, 97])));
        let text = content(&drawn(&records));
        // Clipped, then free, then clipped again.
        assert_eq!(text.matches("W* n").count(), 2, "{text}");
        assert_eq!(text.matches("q\n").count(), text.matches("Q\n").count() + 1);
    }

    #[test]
    fn fills_that_cannot_overlap_are_merged_and_those_that_can_are_not() {
        let mut records = red_brush_only();
        records.push(record(43, &ints(&[0, 0, 10, 10])));
        records.push(record(43, &ints(&[20, 20, 30, 30])));
        records.push(record(43, &ints(&[25, 25, 40, 40])));
        let text = content(&drawn(&records));
        // The first two are one fill; the third overlaps the second.
        let fills = text.matches("f*").count();
        assert_eq!(fills, 2, "{text}");
    }

    #[test]
    fn damaged_or_hostile_files_return_quickly_without_panicking() {
        let polygon = |count: u32| {
            let mut body = ints(&[0, 0, 0, 0]);
            body.extend_from_slice(&count.to_le_bytes());
            body.extend_from_slice(&ints(&[1, 1]));
            record(86, &body)
        };
        // A count far past the data, many saves, and a record of size zero.
        let mut records = vec![polygon(u32::MAX)];
        records.extend((0..1000).map(|_| record(33, &[])));
        records.push(record(34, &ints(&[i32::MIN])));
        records.push(record(35, &ints(&[0; 6])));
        records.push(record(43, &ints(&[0, 0, 10, 10])));
        let mut bytes = drawn(&records);
        let _ = show(&bytes);
        bytes.truncate(bytes.len() / 2);
        let _ = show(&bytes);
        let mut broken = drawn(&records);
        broken[88 + 4..88 + 8].copy_from_slice(&0u32.to_le_bytes());
        assert!(show(&broken).is_none());
        assert!(show(&[0; 10]).is_none());
    }
}
