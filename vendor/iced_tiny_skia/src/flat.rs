//! Apochromatic: drawing pictures of whole pixels, such as glyphs, without
//! tiny-skia's own way, which is made for much more than that.
use crate::core::Rectangle;
#[cfg(test)]
use crate::reference;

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
}

/// Whether tiny-skia draws a rectangle, which it does not if it is all but
/// a line.
fn seen(left: f32, top: f32, right: f32, bottom: f32) -> bool {
    const NEARLY_ZERO: f32 = 1.0 / 4096.0;
    right - left > NEARLY_ZERO && bottom - top > NEARLY_ZERO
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
