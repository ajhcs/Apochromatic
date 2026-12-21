//! A picture recolored by `a:duotone`: its brightness picks a color between
//! the two the effect names. The result is a new picture, made once per
//! source picture and color pair.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, GenericImageView, ImageEncoder, RgbaImage};

use super::Render;
use crate::package::Node;
use crate::pdf::Picture;
use crate::types::Color;

/// Pictures past this many pixels are left as they are, to bound the time.
const MAX_PIXELS: u64 = 4_000_000;
/// A stretched picture is halved until it has no more pixels than this.
const STRETCHED_PIXELS: u64 = 600_000;

/// The recolored picture for `effect`, made once per slide and once
/// per file in the package. A tiled picture keeps its size, since the size
/// sets the tile's; a stretched one may be made smaller.
pub fn recolored(
    render: &mut Render<'_>,
    effect: Node<'_>,
    placeholder: Option<Color>,
    key: &str,
    bytes: &[u8],
    keep_size: bool,
) -> Option<Picture> {
    let colors: Vec<Color> = effect
        .children()
        .filter(|node| node.is_element())
        .filter_map(|node| render.palette.color(node, placeholder))
        .take(2)
        .collect();
    let [dark, light] = colors[..] else {
        return None;
    };
    let mut hasher = DefaultHasher::new();
    for value in [dark, light].iter().flat_map(|c| [c.red, c.green, c.blue]) {
        value.to_bits().hash(&mut hasher);
    }
    keep_size.hash(&mut hasher);
    let name = format!("duotone:{key}:{:x}", hasher.finish());
    if let Some(done) = render.duotones.get(&name) {
        return *done;
    }
    let png = render
        .package
        .derived(&name, || recolor(bytes, [dark, light], keep_size));
    let picture = png.and_then(|png| render.pdf.picture(&name, &png));
    render.duotones.insert(name, picture);
    picture
}

fn recolor(bytes: &[u8], [dark, light]: [Color; 2], keep_size: bool) -> Option<Vec<u8>> {
    let source = image::load_from_memory(bytes).ok()?;
    let (width, height) = source.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return None;
    }
    let mut rgba = source.to_rgba8();
    if !keep_size {
        while u64::from(rgba.width()) * u64::from(rgba.height()) > STRETCHED_PIXELS
            && rgba.width() >= 2
            && rgba.height() >= 2
        {
            rgba = halved(&rgba);
        }
    }
    for pixel in rgba.pixels_mut() {
        let [red, green, blue, alpha] = pixel.0;
        let luma = (0.2126 * f32::from(red) + 0.7152 * f32::from(green) + 0.0722 * f32::from(blue))
            / 255.0;
        let mix = |from: f32, to: f32| {
            ((from + (to - from) * luma).clamp(0.0, 1.0) * 255.0).round() as u8
        };
        pixel.0 = [
            mix(dark.red, light.red),
            mix(dark.green, light.green),
            mix(dark.blue, light.blue),
            alpha,
        ];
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
