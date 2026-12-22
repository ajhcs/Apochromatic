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
/// Points one pixel may cover before it shows as a square.
const COARSE: f32 = 2.5;
/// Points one pixel covers afterwards, when the size allows it.
const SMOOTH: f32 = 1.5;
/// The largest picture that is enlarged.
const COARSE_PIXELS: u64 = 60_000;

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
    encode(&rgba)
}

/// A PNG made quickly; it only lives in memory.
pub fn encode(rgba: &RgbaImage) -> Option<Vec<u8>> {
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

/// The picture `known`, made of `bytes`, for a place `drawn` points in size.
/// Far too few pixels for the place are filled in smoothly: the viewer would
/// show each as a square, and PowerPoint does not.
pub fn smoothed(
    render: &mut Render<'_>,
    known: Picture,
    effects: &Effects,
    key: &str,
    bytes: &[u8],
    drawn: (f32, f32),
) -> Picture {
    let pixels = u64::from(known.width) * u64::from(known.height);
    let coarse = (drawn.0 / known.width.max(1) as f32).max(drawn.1 / known.height.max(1) as f32);
    if pixels == 0 || pixels > COARSE_PIXELS || !coarse.is_finite() || coarse <= COARSE {
        return known;
    }
    let most = (STRETCHED_PIXELS as f32 / pixels as f32).sqrt();
    let factor = (coarse / SMOOTH).min(most).clamp(2.0, 512.0) as u32;
    let name = format!("{key}~{}~smooth{factor}", effects.tag());
    let enlarged = render.package.derived(&name, || {
        let mut source = crate::image::small_rgba(bytes, COARSE_PIXELS)?;
        // One plain color has no steps to hide.
        let first = source.pixels().next()?.0;
        if source.pixels().all(|pixel| pixel.0 == first) {
            return None;
        }
        for pixel in source.pixels_mut() {
            pixel.0 = effects.pixel(pixel.0);
        }
        encode(&image::imageops::resize(
            &source,
            source.width() * factor,
            source.height() * factor,
            image::imageops::FilterType::CatmullRom,
        ))
    });
    enlarged
        .and_then(|png| render.pdf.picture(&name, &png))
        .unwrap_or(known)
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
