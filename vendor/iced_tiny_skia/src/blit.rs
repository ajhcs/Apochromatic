//! Apochromatic: draws an upright picture on whole pixels, as the GPU renderer does.
//!
//! tiny-skia's own way takes 60 ns a pixel for a scaled picture, which is
//! 150 ms for one that fills a window, and moves it by up to a pixel of the
//! picture. This takes a few nanoseconds, shared by some threads.
use crate::core::Rectangle;
use crate::flat::Area;

use std::ops::Range;
use std::thread;

/// Pixels under which threads are not worth starting, which takes about as
/// long as mixing this many, or copying some times more.
const SMALL: usize = 128 * 1024;
const SMALL_COPY: usize = 8 * SMALL;
const MAX_THREADS: usize = 8;

/// Premultiplied pixels, a row after the other.
#[derive(Clone, Copy)]
pub struct Picture<'a> {
    pub pixels: &'a [u32],
    pub width: usize,
    /// No pixel lets anything through.
    pub opaque: bool,
    /// Opaque RGBA data from a handle, instead of converted BGRA.
    pub rgba: bool,
}

/// Where a pixel along one axis comes from: two pixels of the picture and
/// how much of the second, of 256.
type Sample = (usize, usize, u32);

/// Draws `picture` over `bounds` of the target, as far as `clip` reaches.
/// Both are in pixels.
pub fn draw(
    picture: Picture<'_>,
    bounds: Rectangle,
    clip: Rectangle,
    smooth: bool,
    target: &mut [u32],
    target_width: usize,
) {
    if picture.width == 0 || target_width == 0 {
        return;
    }
    let height = picture.pixels.len() / picture.width;
    let target_height = target.len() / target_width;
    let columns = samples(
        (bounds.x, bounds.width),
        (clip.x, clip.width),
        picture.width,
        target_width,
        smooth,
    );
    let rows = samples(
        (bounds.y, bounds.height),
        (clip.y, clip.height),
        height,
        target_height,
        smooth,
    );
    let (Some((left, columns)), Some((top, rows))) = (columns, rows) else {
        return;
    };
    let copies = columns.iter().chain(&rows).all(|&(_, _, share)| share == 0);
    let columns = Columns {
        across: left..left + columns.len(),
        samples: &columns,
        copies,
    };

    let size = columns.samples.len() * rows.len();
    let threads = if size < if copies { SMALL_COPY } else { SMALL } {
        1
    } else {
        thread::available_parallelism()
            .map_or(1, usize::from)
            .min(MAX_THREADS)
    };
    let share = rows.len().div_ceil(threads);
    let lines = &mut target[top * target_width..][..rows.len() * target_width];
    if threads == 1 {
        draw_rows(picture, &columns, &rows, lines, target_width);
        return;
    }
    thread::scope(|scope| {
        let parts = lines.chunks_mut(share * target_width);
        for (rows, lines) in rows.chunks(share).zip(parts) {
            let columns = &columns;
            let _ = scope.spawn(move || {
                draw_rows(picture, columns, rows, lines, target_width);
            });
        }
    });
}

struct Columns<'a> {
    across: Range<usize>,
    samples: &'a [Sample],
    /// No pixel is a mix of others.
    copies: bool,
}

fn draw_rows(
    picture: Picture<'_>,
    columns: &Columns<'_>,
    rows: &[Sample],
    lines: &mut [u32],
    target_width: usize,
) {
    let line =
        |row: usize| &picture.pixels[row * picture.width..][..picture.width];
    for (&(first, second, down), out) in
        rows.iter().zip(lines.chunks_mut(target_width))
    {
        let (first, second) = (line(first), line(second));
        let out = &mut out[columns.across.clone()];
        if columns.copies
            && let Some(row) = in_a_row(first, columns.samples)
            && (picture.opaque || row.iter().all(|color| color >> 24 == 255))
        {
            if picture.rgba {
                for (out, &color) in out.iter_mut().zip(row) {
                    *out = swap_rb(color);
                }
            } else {
                out.copy_from_slice(row);
            }
            continue;
        }
        for (&(left, right, across), out) in columns.samples.iter().zip(out) {
            let color = if columns.copies {
                first[left]
            } else {
                mix(
                    mix(first[left], first[right], across),
                    mix(second[left], second[right], across),
                    down,
                )
            };
            // The channels mix independently. Swap only the final pixel.
            *out = if picture.rgba {
                swap_rb(color)
            } else {
                over(color, *out)
            };
        }
    }
}

fn swap_rb(color: u32) -> u32 {
    let [r, g, b, a] = color.to_ne_bytes();
    u32::from_ne_bytes([b, g, r, a])
}

/// The pixels of `line` that `samples` copies, when they follow each other.
fn in_a_row<'a>(line: &'a [u32], samples: &[Sample]) -> Option<&'a [u32]> {
    let (first, last) = (samples.first()?.0, samples.last()?.0);
    (last + 1 - first == samples.len()).then(|| &line[first..=last])
}

/// The pixels a picture over `bounds` is drawn to.
pub fn area(bounds: Rectangle, clip: Rectangle, window: Area) -> Option<Area> {
    let across = ((bounds.x, bounds.width), (clip.x, clip.width));
    let down = ((bounds.y, bounds.height), (clip.y, clip.height));
    let (left, right) = reach(across.0, across.1, window.right)?;
    let (top, bottom) = reach(down.0, down.1, window.bottom)?;
    Some(Area {
        left,
        top,
        right,
        bottom,
    })
}

/// Halves go up on either side of zero, so that a picture moved by whole pixels
/// looks the same.
fn round(value: f32) -> f32 {
    (value + 0.5).floor()
}

/// The same along one axis.
fn reach(
    (start, length): (f32, f32),
    (clip_start, clip_length): (f32, f32),
    target: usize,
) -> Option<(usize, usize)> {
    let (from, to) = (round(start), round(start + length));
    let first = from.max(round(clip_start)).max(0.0) as usize;
    let end = to.min(round(clip_start + clip_length)).max(0.0) as usize;
    let end = end.min(target);
    (first < end && from < to).then_some((first, end))
}

/// The first pixel drawn along one axis, and what each one is made of.
fn samples(
    (start, length): (f32, f32),
    clip: (f32, f32),
    picture: usize,
    target: usize,
    smooth: bool,
) -> Option<(usize, Vec<Sample>)> {
    let (first, end) = reach((start, length), clip, target)?;
    if picture == 0 {
        return None;
    }
    let (from, to) = (round(start), round(start + length));

    let step = picture as f64 / f64::from(to - from);
    let last = picture - 1;
    let samples = (first..end)
        .map(|at| {
            let middle = (at as f64 + 0.5 - f64::from(from)) * step;
            if !smooth {
                let nearest = (middle as usize).min(last);
                return (nearest, nearest, 0);
            }
            let place = (middle - 0.5).max(0.0);
            let share = ((place - place.floor()) * 256.0).round() as u32;
            let pixel = (place as usize).min(last);
            (pixel, (pixel + 1).min(last), share)
        })
        .collect();
    Some((first, samples))
}

const ODD: u32 = 0x00ff_00ff;
const HALF: u32 = 0x0080_0080;

/// Between two colors, all four parts at once.
fn mix(a: u32, b: u32, share: u32) -> u32 {
    let rest = 256 - share;
    let low = ((a & ODD) * rest + (b & ODD) * share) >> 8;
    let high = ((a >> 8) & ODD) * rest + ((b >> 8) & ODD) * share;
    (low & ODD) | (high & !ODD)
}

/// A premultiplied color over another one.
fn over(color: u32, under: u32) -> u32 {
    let alpha = color >> 24;
    if alpha == 255 {
        return color;
    }
    // 255 has to count as all of it.
    let rest = 256 - (alpha + (alpha >> 7));
    // Rounded, so that what is under it stays opaque.
    let low = ((under & ODD) * rest + HALF) >> 8;
    let high = ((under >> 8) & ODD) * rest + HALF;
    color + ((low & ODD) | (high & !ODD))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: Rectangle = Rectangle {
        x: 0.0,
        y: 0.0,
        width: 4.0,
        height: 4.0,
    };

    fn drawn(
        picture: &[u32],
        width: usize,
        bounds: Rectangle,
        clip: Rectangle,
    ) -> Vec<u32> {
        let mut target = vec![0xff00_0000; 16];
        let pixels = picture;
        let picture = Picture {
            pixels,
            width,
            opaque: false,
            rgba: false,
        };
        draw(picture, bounds, clip, true, &mut target, 4);
        target
    }

    #[test]
    fn a_picture_in_its_own_size_is_copied_and_clipped() {
        let picture: Vec<u32> = (0..16).map(|n| 0xff00_0000 | n).collect();
        // As far off as rounding a scaled layout makes it.
        let near = Rectangle {
            x: 0.02,
            width: 3.99,
            ..WHOLE
        };
        assert_eq!(drawn(&picture, 4, near, WHOLE), picture);
        let clip = Rectangle {
            x: 1.0,
            y: 1.0,
            width: 2.0,
            height: 1.0,
        };
        let clipped = drawn(&picture, 4, WHOLE, clip);
        assert_eq!(clipped[5..7], picture[5..7]);
        let untouched = clipped.iter().filter(|&&pixel| pixel == 0xff00_0000);
        assert_eq!(untouched.count(), 14);
    }

    #[test]
    fn a_larger_picture_blends_and_reaches_past_the_target() {
        let picture = [0xff00_0000, 0xff00_00ff, 0xff00_0000, 0xff00_00ff];
        let row = &drawn(&picture, 2, WHOLE, WHOLE)[..4];
        assert_eq!(row[0], 0xff00_0000);
        assert!(row[1] < row[2] && row[2] < row[3]);
        assert_eq!(row[3], 0xff00_00ff);
        let past = Rectangle {
            x: -48.0,
            y: 2.0,
            width: 100.0,
            height: 100.0,
        };
        assert!(
            drawn(&picture, 2, past, past)
                .iter()
                .any(|&pixel| pixel != 0xff00_0000)
        );
        let away = Rectangle { x: 9.0, ..WHOLE };
        assert_eq!(drawn(&picture, 2, away, WHOLE), vec![0xff00_0000; 16]);
    }

    /// On a half as well, where rounding goes another way below zero.
    #[test]
    fn a_picture_past_the_edge_looks_as_it_does_inside() {
        let picture: Vec<u32> = (1..=9).map(|n| 0xff00_0000 | n * 20).collect();
        for at in [0.0, 0.25, 0.5, 0.75] {
            let inside = Rectangle {
                x: at,
                y: at,
                width: 3.5,
                height: 3.5,
            };
            let past = Rectangle {
                x: at - 1.0,
                y: at - 1.0,
                ..inside
            };
            let inside = drawn(&picture, 3, inside, WHOLE);
            let past = drawn(&picture, 3, past, WHOLE);
            for y in 0..3 {
                assert_eq!(
                    past[y * 4..][..3],
                    inside[(y + 1) * 4 + 1..][..3],
                    "{at}, row {y}"
                );
            }
        }
    }

    #[test]
    fn clear_pixels_show_what_is_under_them() {
        assert_eq!(over(0, 0xff12_3456), 0xff12_3456);
        assert_eq!(over(0xffab_cdef, 0xff12_3456), 0xffab_cdef);
        for alpha in 0..=255 {
            let color = alpha * 0x0101_0101;
            assert_eq!(over(color, 0xffff_ffff), 0xffff_ffff);
        }
    }

    #[test]
    fn threads_leave_no_row_out() {
        let picture = vec![0xffff_ffff; 100];
        let (width, height) = (700, 501);
        let mut target = vec![0; width * height];
        let bounds = Rectangle {
            width: width as f32,
            height: height as f32,
            ..WHOLE
        };
        let picture = Picture {
            pixels: &picture,
            width: 10,
            opaque: true,
            rgba: false,
        };
        draw(picture, bounds, bounds, true, &mut target, width);
        assert!(target.iter().all(|&pixel| pixel == 0xffff_ffff));
    }

    #[test]
    fn converting_opaque_channels_on_output_matches_converting_ahead() {
        let rgba: Vec<u32> = (0..16u8)
            .map(|i| u32::from_ne_bytes([i * 11, 255 - i * 5, 77 + i, 255]))
            .collect();
        let bgra: Vec<u32> = rgba.iter().copied().map(swap_rb).collect();
        for bounds in [
            WHOLE,
            Rectangle {
                x: -1.0,
                y: -0.3,
                width: 7.0,
                height: 9.0,
            },
            Rectangle {
                x: 1.0,
                y: 0.7,
                width: 2.0,
                height: 3.0,
            },
        ] {
            for smooth in [true, false] {
                for clip in [
                    WHOLE,
                    Rectangle {
                        x: 1.0,
                        width: 2.0,
                        ..WHOLE
                    },
                ] {
                    let rendered = |pixels: &[u32], rgba| {
                        let mut output = [0xff04_0513; 16];
                        let pic = Picture {
                            pixels,
                            width: 4,
                            opaque: true,
                            rgba,
                        };
                        draw(pic, bounds, clip, smooth, &mut output, 4);
                        output
                    };
                    assert_eq!(rendered(&rgba, true), rendered(&bgra, false));
                }
            }
        }
    }
}
