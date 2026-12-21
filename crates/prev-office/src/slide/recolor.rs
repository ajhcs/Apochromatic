//! Pictures with their colors changed, kept with the file so a background
//! on every slide is worked out once.

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, GenericImageView, ImageEncoder, RgbaImage};

use super::Render;
use crate::effects::Effects;
use crate::pdf::Picture;

/// Larger pictures are not kept with the file, to bound the memory.
const MAX_PIXELS: u64 = 4_000_000;
/// A stretched picture is halved until it has no more pixels than this.
const STRETCHED_PIXELS: u64 = 600_000;

/// The picture `bytes`, from the part `key`, with `effects` applied. A tiled
/// picture keeps its size, since that sets the tile's; a stretched one may
/// be made smaller.
pub fn recolored(
    render: &mut Render<'_>,
    effects: &Effects,
    key: &str,
    bytes: &[u8],
    tiled: bool,
) -> Option<Picture> {
    if effects.is_plain() {
        return render.pdf.picture(key, bytes);
    }
    let name = format!("{key}~{}~{tiled}", effects.tag());
    match render
        .package
        .derived(&name, || recolor(bytes, effects, tiled))
    {
        Some(png) => render.pdf.picture(&name, &png),
        // Drawings, and pictures too large to keep.
        None => render.pdf.picture_with(key, bytes, effects),
    }
}

fn recolor(bytes: &[u8], effects: &Effects, tiled: bool) -> Option<Vec<u8>> {
    let source = image::load_from_memory(bytes).ok()?;
    let (width, height) = source.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return None;
    }
    let mut rgba = source.to_rgba8();
    // Averaged pixels would no longer be the exact color an effect replaces.
    if !tiled && !effects.replaces_a_color() {
        while u64::from(rgba.width()) * u64::from(rgba.height()) > STRETCHED_PIXELS
            && rgba.width() >= 2
            && rgba.height() >= 2
        {
            rgba = halved(&rgba);
        }
    }
    for pixel in rgba.pixels_mut() {
        pixel.0 = effects.pixel(pixel.0);
    }
    let mut out = Vec::new();
    PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Sub)
        .write_image(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
            ExtendedColorType::Rgba8,
        )
        .ok()?;
    Some(out)
}

/// Half the width and height, each pixel the average of four.
fn halved(source: &RgbaImage) -> RgbaImage {
    let (width, height) = (source.width() / 2, source.height() / 2);
    RgbaImage::from_fn(width, height, |x, y| {
        let mut sum = [0u32; 4];
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let pixel = source.get_pixel(x * 2 + dx, y * 2 + dy);
            for (total, value) in sum.iter_mut().zip(pixel.0) {
                *total += u32::from(value);
            }
        }
        image::Rgba(sum.map(|total| (total / 4) as u8))
    })
}
