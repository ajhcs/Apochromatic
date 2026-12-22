//! Picture fills repeated over a shape, as `a:tile` lays them out.
//!
//! A tile is as big as its picture says it is, in the picture's own
//! resolution. Many small tiles are first joined to one larger picture, kept
//! with the file, so a fine texture costs a handful of drawings and shows no
//! seams.

use image::RgbaImage;

use super::Render;
use super::recolor::encode;
use crate::effects::Effects;
use crate::package::{Node, number};
use crate::pdf::Picture;
use crate::types::{EMU, Rect};

/// The most drawings one fill may take.
const MAX_TILES: usize = 2_500;
/// Small tiles are joined until they are about this many pixels long.
const BLOCK_SIDE: u32 = 512;
/// The most pixels of a joined picture.
const MAX_BLOCK: u64 = 4_000_000;
/// Points by which large tiles reach over the next, so that nothing shows
/// between them where the edge falls inside a screen pixel.
const LAP: f32 = 0.3;
/// So few tiles are drawn one by one.
const FEW: f32 = 16.0;

/// How an `a:tile` repeats its picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tiling {
    scale: (f32, f32),
    offset: (f32, f32),
    /// Where the first tile sits in the area: 0 left or top, 1 right or bottom.
    anchor: (f32, f32),
    /// Whether every other tile is mirrored, across and down.
    flip: (bool, bool),
}

impl Tiling {
    pub fn read(tile: Node<'_>) -> Self {
        let value = |name: &str, other: f32| {
            number(tile, name)
                .filter(|value| value.is_finite())
                .unwrap_or(other)
        };
        let anchor = match tile.attribute("algn").unwrap_or("tl") {
            "t" => (0.5, 0.0),
            "tr" => (1.0, 0.0),
            "l" => (0.0, 0.5),
            "ctr" => (0.5, 0.5),
            "r" => (1.0, 0.5),
            "bl" => (0.0, 1.0),
            "b" => (0.5, 1.0),
            "br" => (1.0, 1.0),
            _ => (0.0, 0.0),
        };
        let flip = tile.attribute("flip").unwrap_or("none");
        Self {
            scale: (
                value("sx", 100_000.0) / 100_000.0,
                value("sy", 100_000.0) / 100_000.0,
            ),
            offset: (value("tx", 0.0) / EMU, value("ty", 0.0) / EMU),
            anchor,
            flip: (matches!(flip, "x" | "xy"), matches!(flip, "y" | "xy")),
        }
    }

    /// One tile's size in points.
    fn tile_size(&self, picture: Picture, bytes: &[u8]) -> (f32, f32) {
        let (across, down) = crate::image::density(bytes).unwrap_or((96.0, 96.0));
        (
            (picture.width as f32 * 72.0 / across * self.scale.0.abs()).max(1.0),
            (picture.height as f32 * 72.0 / down * self.scale.1.abs()).max(1.0),
        )
    }
}

/// Fills `area` with `picture`, which `bytes` of the part `key` make.
pub fn draw(
    render: &mut Render<'_>,
    tiling: Tiling,
    picture: Picture,
    (key, bytes, effects): (&str, &[u8], &Effects),
    area: Rect,
    opacity: f32,
) {
    let (width, height) = tiling.tile_size(picture, bytes);
    let first = (
        area.x + (area.width - width) * tiling.anchor.0 + tiling.offset.0,
        area.y + (area.height - height) * tiling.anchor.1 + tiling.offset.1,
    );
    let across = repeats(picture.width, area.width / width, tiling.flip.0);
    let down = repeats(picture.height, area.height / height, tiling.flip.1);
    let many = (area.width / width) * (area.height / height) > FEW;
    let mirrored = tiling.flip.0 || tiling.flip.1;
    let joined = ((many || mirrored) && (across, down) != (1, 1))
        .then(|| block(render, (key, bytes, effects), (across, down), tiling.flip))
        .flatten();
    let (picture, width, height) = match joined {
        Some(joined) => (joined, width * across as f32, height * down as f32),
        None => (picture, width, height),
    };
    let lap = if opacity >= 1.0 && width.min(height) > 32.0 {
        LAP
    } else {
        0.0
    };
    let xs = starts(first.0, width, area.x, area.width);
    let ys = starts(first.1, height, area.y, area.height);
    for (x, y) in ys
        .flat_map(|y| xs.clone().map(move |x| (x, y)))
        .take(MAX_TILES)
    {
        let into = Rect {
            x,
            y,
            width: width + lap,
            height: height + lap,
        };
        render.canvas.picture(picture, into, opacity);
    }
}

/// Where tiles `size` long start so that they cover `length` from `from`,
/// one of them at `first`.
fn starts(first: f32, size: f32, from: f32, length: f32) -> impl Iterator<Item = f32> + Clone {
    let start = from - (from - first).rem_euclid(size);
    (0..MAX_TILES)
        .map(move |at| start + at as f32 * size)
        .take_while(move |at| *at < from + length)
}

/// How many tiles to join along one side: enough for a good size, no more
/// than are seen, and an even number when they alternate.
fn repeats(pixels: u32, seen: f32, flip: bool) -> u32 {
    let wanted = (BLOCK_SIDE / pixels.max(1)).max(1);
    let count = wanted.min(seen.ceil().clamp(1.0, 512.0) as u32);
    if flip {
        count.next_multiple_of(2)
    } else {
        count
    }
}

/// The picture repeated `across` by `down` times. `None` for a drawing or a
/// picture too large to repeat.
fn block(
    render: &mut Render<'_>,
    (key, bytes, effects): (&str, &[u8], &Effects),
    (across, down): (u32, u32),
    flip: (bool, bool),
) -> Option<Picture> {
    let name = format!("{key}~{}~{across}x{down}~{flip:?}", effects.tag());
    let png = render.package.derived(&name, || {
        let mut tile = crate::image::small_rgba(bytes, MAX_BLOCK)?;
        if !effects.is_plain() {
            for pixel in tile.pixels_mut() {
                pixel.0 = effects.pixel(pixel.0);
            }
        }
        encode(&joined(&tile, (across, down), flip)?)
    })?;
    render.pdf.picture(&name, &png)
}

fn joined(tile: &RgbaImage, (across, down): (u32, u32), flip: (bool, bool)) -> Option<RgbaImage> {
    let (width, height) = tile.dimensions();
    let (whole_width, whole_height) = (width.checked_mul(across)?, height.checked_mul(down)?);
    if width == 0 || height == 0 || u64::from(whole_width) * u64::from(whole_height) > MAX_BLOCK {
        return None;
    }
    let place = |at: u32, size: u32, flip: bool| {
        let within = at % size;
        if flip && (at / size) % 2 == 1 {
            size - 1 - within
        } else {
            within
        }
    };
    Some(RgbaImage::from_fn(whole_width, whole_height, |x, y| {
        *tile.get_pixel(place(x, width, flip.0), place(y, height, flip.1))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_cover_the_area_and_pass_through_the_anchored_one() {
        let at: Vec<f32> = starts(25.0, 10.0, 0.0, 30.0).collect();
        assert_eq!(at, vec![-5.0, 5.0, 15.0, 25.0]);
        assert_eq!(starts(0.0, 10.0, 0.0, 30.0).count(), 3);
    }

    #[test]
    fn mirrored_tiles_alternate() {
        let tile = RgbaImage::from_fn(2, 1, |x, _| image::Rgba([x as u8, 0, 0, 255]));
        let whole = joined(&tile, (3, 1), (true, false)).unwrap();
        let row: Vec<u8> = whole.pixels().map(|pixel| pixel.0[0]).collect();
        assert_eq!(row, vec![0, 1, 1, 0, 0, 1]);
        assert!(joined(&tile, (u32::MAX, 2), (false, false)).is_none());
    }

    #[test]
    fn a_mirrored_block_holds_whole_pairs() {
        assert_eq!(repeats(200, 9.0, false), 2);
        assert_eq!(repeats(600, 9.0, true), 2);
        assert_eq!(repeats(16, 3.2, false), 4);
    }

    #[test]
    fn alignment_and_scale_are_read() {
        let document =
            roxmltree::Document::parse(r#"<t sx="50000" tx="12700" algn="b" flip="xy"/>"#).unwrap();
        let tiling = Tiling::read(document.root_element());
        assert_eq!(tiling.scale, (0.5, 1.0));
        assert_eq!(tiling.offset, (1.0, 0.0));
        assert_eq!(tiling.anchor, (0.5, 1.0));
        assert_eq!(tiling.flip, (true, true));
    }
}
