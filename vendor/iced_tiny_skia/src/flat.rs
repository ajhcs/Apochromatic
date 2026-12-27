//! Apochromatic: plain upright rectangles, which is most of what fills a
//! window, without a path for each.
//!
//! Every pixel gets the very color tiny-skia gives it. That looks at each
//! pixel in 4 by 4 places and mixes with whole numbers, which is as easily
//! done here for a rectangle, as all rows but the first and the last are the
//! same.
use crate::core::Rectangle;
use crate::reference;

/// Sizes tiny-skia draws in one piece. Larger ones it cuts up.
const LARGEST: u32 = 8191;

/// Pixels under which looking for what is hidden is not worth it. The frames
/// of tests are small.
const LARGE: usize = if cfg!(test) { 1 << 10 } else { 1 << 16 };

/// Whole pixels, up to but without `right` and `bottom`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Area {
    pub left: usize,
    pub top: usize,
    pub right: usize,
    pub bottom: usize,
}

impl Area {
    pub fn of(pixels: &tiny_skia::PixmapMut<'_>) -> Self {
        Self::with_size(pixels.width(), pixels.height())
    }

    pub fn with_size(width: u32, height: u32) -> Self {
        Self {
            left: 0,
            top: 0,
            right: width as usize,
            bottom: height as usize,
        }
    }

    /// The pixels a clip lets through: those tiny-skia fills without soft
    /// edges.
    pub fn clip(bounds: Rectangle, window: Self) -> Self {
        let pixel = |edge: f32, end: usize| {
            ((edge.clamp(0.0, end as f32) * 64.0) as usize + 32) >> 6
        };
        let (right, bottom) =
            (bounds.x + bounds.width, bounds.y + bounds.height);
        if !seen(bounds.x, bounds.y, right, bottom) {
            return Self::default();
        }
        Self {
            left: pixel(bounds.x, window.right),
            top: pixel(bounds.y, window.bottom),
            right: pixel(right, window.right),
            bottom: pixel(bottom, window.bottom),
        }
    }

    /// All pixels that `bounds` touches, and one more to each side.
    pub fn around(bounds: Rectangle, window: Self) -> Self {
        // Saturates, and so stays inside the window.
        let low = |edge: f32| (edge.floor() - 1.0) as usize;
        let high = |edge: f32| (edge.ceil() + 1.0) as usize;
        Self {
            left: low(bounds.x),
            top: low(bounds.y),
            right: high(bounds.x + bounds.width),
            bottom: high(bounds.y + bounds.height),
        }
        .and(window)
    }

    pub fn and(self, other: Self) -> Self {
        let left = self.left.max(other.left);
        let top = self.top.max(other.top);
        Self {
            left,
            top,
            right: self.right.min(other.right).max(left),
            bottom: self.bottom.min(other.bottom).max(top),
        }
    }

    pub fn len(self) -> usize {
        (self.right - self.left) * (self.bottom - self.top)
    }

    /// The bounds that let through just these pixels.
    pub fn bounds(self) -> Rectangle {
        Rectangle {
            x: self.left as f32,
            y: self.top as f32,
            width: (self.right - self.left) as f32,
            height: (self.bottom - self.top) as f32,
        }
    }

    /// What is left of it without `hole`, in up to four parts.
    fn without(self, hole: Self) -> impl Iterator<Item = Self> {
        let hole = self.and(hole);
        let parts = if hole.len() == 0 {
            [self, Self::default(), Self::default(), Self::default()]
        } else {
            let beside = Self {
                top: hole.top,
                bottom: hole.bottom,
                ..self
            };
            [
                Self {
                    bottom: hole.top,
                    ..self
                },
                Self {
                    right: hole.left,
                    ..beside
                },
                Self {
                    left: hole.right,
                    ..beside
                },
                Self {
                    top: hole.bottom,
                    ..self
                },
            ]
        };
        parts.into_iter().filter(|part| part.len() > 0)
    }
}

/// Whether tiny-skia draws a rectangle, which it does not if it is all but
/// a line.
fn seen(left: f32, top: f32, right: f32, bottom: f32) -> bool {
    const NEARLY_ZERO: f32 = 1.0 / 4096.0;
    right - left > NEARLY_ZERO && bottom - top > NEARLY_ZERO
}

/// A rectangle of one color.
#[derive(Debug, Clone, Copy)]
pub struct Flat {
    /// The edges, in quarters of a pixel.
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
    /// Nothing is drawn outside.
    clip: Area,
    /// Premultiplied, in the order the pixels have.
    color: [u8; 4],
    /// Hides what is under it.
    opaque: bool,
    /// Opaque and not clipped, for which tiny-skia mixes soft edges in
    /// another way, a shade apart.
    replaces: bool,
}

impl Flat {
    /// `edges` are the left, top, right and bottom ones. With a `clip` only
    /// what it lets through is drawn. None if tiny-skia has to draw it.
    pub fn new(
        [left, top, right, bottom]: [f32; 4],
        color: tiny_skia::Color,
        clip: Option<Rectangle>,
        window: Area,
    ) -> Option<Self> {
        let whole = left <= right && top <= bottom;
        let largest = window.right.max(window.bottom);
        if !whole || largest > LARGEST as usize {
            return None;
        }
        let quarter = |edge: f32, end: usize| {
            ((edge.clamp(0.0, end as f32) * 256.0) as usize + 32) >> 6
        };
        let clipped = clip.is_some();
        let clip = clip.map_or(window, |clip| Area::clip(clip, window));
        let color_u8 = color.premultiply().to_color_u8();
        let drawn = seen(left, top, right, bottom) && color_u8.alpha() > 0;
        Some(Self {
            left: quarter(left, window.right),
            top: quarter(top, window.bottom),
            right: quarter(right, window.right),
            bottom: quarter(bottom, window.bottom),
            clip: if drawn { clip } else { Area::default() },
            color: bytemuck::cast(color_u8),
            opaque: color.is_opaque(),
            replaces: color.is_opaque() && !clipped,
        })
    }

    /// Sets all pixels of `area`, whatever the color.
    pub fn ground(area: Area, color: tiny_skia::Color) -> Self {
        Self {
            left: area.left * 4,
            top: area.top * 4,
            right: area.right * 4,
            bottom: area.bottom * 4,
            clip: area,
            color: bytemuck::cast(color.premultiply().to_color_u8()),
            opaque: true,
            replaces: true,
        }
    }

    /// The pixels under it that nobody sees.
    pub fn hides(&self) -> Option<Area> {
        let inside = Area {
            left: self.left.div_ceil(4),
            top: self.top.div_ceil(4),
            right: self.right / 4,
            bottom: self.bottom / 4,
        };
        let ordered = inside.left < inside.right && inside.top < inside.bottom;
        (self.opaque && ordered)
            .then(|| inside.and(self.clip))
            .filter(|area| area.len() > 0)
    }

    /// Draws all of it that `clip` lets through.
    pub fn draw(&self, pixels: &mut tiny_skia::PixmapMut<'_>) {
        let width = pixels.width() as usize;
        let words: &mut [u32] = bytemuck::cast_slice_mut(pixels.data_mut());
        let from = self.clip.top.max(self.top / 4);
        let to = self.clip.bottom.min(self.bottom.div_ceil(4));
        let mut row = from;
        while row < to {
            // How many of the four lines of places in this row it covers,
            // of which the last counts one less.
            let (first, end) =
                (self.top.max(row * 4), self.bottom.min(row * 4 + 4));
            let lines = end.saturating_sub(first);
            let last = usize::from(end == row * 4 + 4);
            let next = if lines == 4 {
                to.min((self.bottom / 4).max(row + 1))
            } else {
                row + 1
            };
            if lines > 0 {
                let rows = &mut words[row * width..next * width];
                self.draw_alike(rows, width, lines, last);
            }
            row = next;
        }
    }

    /// Draws rows that are covered alike.
    fn draw_alike(
        &self,
        rows: &mut [u32],
        width: usize,
        lines: usize,
        last: usize,
    ) {
        let (first, end) = (self.left.div_ceil(4), self.right / 4);
        let edge = |covered| lines * covered * 16;
        let full = lines * 64 - last;
        let spans = if first > end {
            // Inside one pixel.
            [
                (end, first, edge(self.right - self.left)),
                (0, 0, 0),
                (0, 0, 0),
            ]
        } else {
            [
                (self.left / 4, first, edge(first * 4 - self.left)),
                (first, end, full),
                (end, self.right.div_ceil(4), edge(self.right - end * 4)),
            ]
        };
        for (left, right, share) in spans {
            let left = left.max(self.clip.left);
            let right = right.min(self.clip.right);
            if left >= right || share == 0 {
                continue;
            }
            let mix = self.mix(share as u16);
            for row in rows.chunks_exact_mut(width) {
                mix.draw(&mut row[left..right]);
            }
        }
    }

    /// How a pixel of which `share` of 255 is covered changes.
    fn mix(&self, share: u16) -> Mix {
        let color = self.color.map(u16::from);
        if self.replaces && share < 255 {
            return Mix {
                add: color.map(|part| part * share + 255),
                keep: 255 - share,
            };
        }
        let color = color.map(|part| (part * share + 255) >> 8);
        Mix {
            add: color.map(|part| part * 256 + 255),
            keep: 255 - color[3],
        }
    }
}

/// Each part of a pixel times `keep` plus its own of `add`, of 256. That
/// never exceeds 16 bits, as no part of a color is above its opacity.
struct Mix {
    add: [u16; 4],
    keep: u16,
}

impl Mix {
    #[inline]
    fn draw(&self, row: &mut [u32]) {
        if self.keep == 0 {
            row.fill(bytemuck::cast(self.add.map(|part| (part >> 8) as u8)));
            return;
        }
        let mix = |pixel: &mut [u8]| {
            for (part, add) in pixel.iter_mut().zip(self.add) {
                *part = ((u16::from(*part) * self.keep + add) >> 8) as u8;
            }
        };
        let [a, b, c, d] = self.add;
        let adds = [a, b, c, d, a, b, c, d, a, b, c, d, a, b, c, d];
        let mut fours = row.chunks_exact_mut(4);
        for four in &mut fours {
            let four: &mut [u8] = bytemuck::cast_slice_mut(four);
            for (part, add) in four.iter_mut().zip(adds) {
                *part = ((u16::from(*part) * self.keep + add) >> 8) as u8;
            }
        }
        for pixel in fours.into_remainder() {
            mix(bytemuck::bytes_of_mut(pixel));
        }
    }
}

/// Areas that something opaque covers later, each with its place in the
/// order of drawing.
#[derive(Debug, Default)]
pub struct Hidden(Vec<(usize, Area)>);

impl Hidden {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn push(&mut self, place: usize, area: Option<Area>) {
        if let Some(area) = area.filter(|area| area.len() >= LARGE)
            && !reference::on()
        {
            self.0.push((place, area));
        }
    }

    /// Draws what can be seen of a rectangle at `place` in the order of
    /// drawing.
    pub fn draw(
        &self,
        flat: Flat,
        place: usize,
        pixels: &mut tiny_skia::PixmapMut<'_>,
    ) {
        for clip in self.seen(flat.clip, place) {
            Flat { clip, ..flat }.draw(pixels);
        }
    }

    /// The parts of an area drawn at `place` that nothing covers later.
    pub fn seen(&self, area: Area, place: usize) -> Vec<Area> {
        let mut seen = vec![area];
        if area.len() < LARGE {
            return seen;
        }
        for &(other, hole) in &self.0 {
            if other > place {
                seen = seen
                    .into_iter()
                    .flat_map(|area| area.without(hole))
                    .collect();
            }
        }
        seen
    }
}

/// Draws premultiplied pixels, such as those of a glyph, with their corner
/// at `x` and `y`: as far as `clip` lets through, and the very colors
/// tiny-skia mixes.
pub fn stamp(
    picture: &[u32],
    width: usize,
    x: i32,
    y: i32,
    opacity: f32,
    clip: Area,
    pixels: &mut tiny_skia::PixmapMut<'_>,
) {
    let height = picture.len().checked_div(width).unwrap_or_default();
    #[cfg(test)]
    if reference::on() {
        return stamp_by_tiny_skia(picture, width, x, y, opacity, clip, pixels);
    }
    let (x, y) = (x as isize, y as isize);
    // From and up to which pixel of the picture, along one axis. Where it
    // starts before the window, tiny-skia rounds the wrong way and repeats
    // the last one.
    let part = |at: isize, length: usize, first: usize, end: usize| {
        let from = (first as isize - at).max(0);
        let to = (end as isize - at).min(length as isize + isize::from(at < 0));
        (from < to).then_some(from as usize..to as usize)
    };
    let (Some(columns), Some(rows)) = (
        part(x, width, clip.left, clip.right),
        part(y, height, clip.top, clip.bottom),
    ) else {
        return;
    };
    let target_width = pixels.width() as usize;
    let target: &mut [u32] = bytemuck::cast_slice_mut(pixels.data_mut());
    let left = (x + columns.start as isize) as usize;
    for row in rows {
        let from = &picture[row.min(height - 1) * width..][..width];
        let start = (y + row as isize) as usize * target_width + left;
        let to = &mut target[start..][..columns.len()];
        let last = from[width - 1];
        let from = &from[columns.start..columns.end.min(width)];
        let (to, repeated) = to.split_at_mut(from.len());
        if opacity >= 1.0 {
            for (&color, under) in from.iter().zip(to) {
                *under = over(color, *under);
            }
            for under in repeated {
                *under = over(last, *under);
            }
        } else {
            for (&color, under) in from.iter().zip(to) {
                *under = faded_over(color, opacity, *under);
            }
            for under in repeated {
                *under = faded_over(last, opacity, *under);
            }
        }
    }
}

/// A premultiplied color over another one, each part rounded to the nearest.
#[inline]
fn over(color: u32, under: u32) -> u32 {
    const ODD: u32 = 0x00ff_00ff;
    const HALF: u32 = 0x0080_0080;
    let [_, _, _, alpha] = color.to_ne_bytes();
    let rest = u32::from(255 - alpha);
    // Two parts at once, divided by 255.
    let low = (under & ODD) * rest + HALF;
    let low = ((low + ((low >> 8) & ODD)) >> 8) & ODD;
    let high = ((under >> 8) & ODD) * rest + HALF;
    let high = (high + ((high >> 8) & ODD)) & !ODD;
    color + (low | high)
}

/// The same for a color of which only `opacity` is drawn, step for step as
/// tiny-skia works it out.
#[inline]
fn faded_over(color: u32, opacity: f32, under: u32) -> u32 {
    /// Added to a small number, this leaves its nearest whole one in the
    /// last bits.
    const ROUND: f32 = (3 << 22) as f32;
    let part = |part: u8| f32::from(part) * (1.0 / 255.0);
    let color = color.to_ne_bytes().map(|value| part(value) * opacity);
    let rest = 1.0 - color[3];
    let mut mixed = under.to_ne_bytes();
    for (under, color) in mixed.iter_mut().zip(color) {
        let mix = (part(*under) * rest + color).clamp(0.0, 1.0);
        *under = (mix * 255.0 + ROUND).to_bits() as u8;
    }
    u32::from_ne_bytes(mixed)
}

/// What `stamp` has to look like.
#[cfg(test)]
fn stamp_by_tiny_skia(
    picture: &[u32],
    width: usize,
    x: i32,
    y: i32,
    opacity: f32,
    clip: Area,
    pixels: &mut tiny_skia::PixmapMut<'_>,
) {
    let height = picture.len() / width;
    let mut mask =
        tiny_skia::Mask::new(pixels.width(), pixels.height()).unwrap();
    let mask_width = mask.width() as usize;
    let rows = mask.data_mut().chunks_exact_mut(mask_width);
    for row in rows.take(clip.bottom).skip(clip.top) {
        row[clip.left..clip.right].fill(255);
    }
    pixels.draw_pixmap(
        x,
        y,
        tiny_skia::PixmapRef::from_bytes(
            bytemuck::cast_slice(picture),
            width as u32,
            height as u32,
        )
        .unwrap(),
        &tiny_skia::PixmapPaint {
            opacity,
            ..tiny_skia::PixmapPaint::default()
        },
        tiny_skia::Transform::identity(),
        Some(&mask),
    );
}
