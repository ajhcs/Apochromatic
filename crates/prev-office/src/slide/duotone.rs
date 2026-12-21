//! A picture recolored by `a:duotone`: its brightness picks a color between
//! the two the effect names. The result is a new picture, made once per
//! source picture and color pair.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use crate::package::Node;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, GenericImageView, ImageEncoder};

use crate::color::Palette;
use crate::pdf::{Pdf, Picture};
use crate::types::Color;

/// Pictures past this many pixels are left as they are, to bound the time.
const MAX_PIXELS: u64 = 4_000_000;

pub fn recolored(
    pdf: &mut Pdf,
    palette: &Palette,
    effect: Node<'_>,
    placeholder: Option<Color>,
    key: &str,
    bytes: &[u8],
) -> Option<Picture> {
    let colors: Vec<Color> = effect
        .children()
        .filter(|node| node.is_element())
        .filter_map(|node| palette.color(node, placeholder))
        .take(2)
        .collect();
    let [dark, light] = colors[..] else {
        return None;
    };
    let mut hasher = DefaultHasher::new();
    for value in [dark, light].iter().flat_map(|c| [c.red, c.green, c.blue]) {
        value.to_bits().hash(&mut hasher);
    }
    let name = format!("duotone:{key}:{:x}", hasher.finish());
    let source = image::load_from_memory(bytes).ok()?;
    let (width, height) = source.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return None;
    }
    let mut rgba = source.to_rgba8();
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
    PngEncoder::new(&mut out)
        .write_image(rgba.as_raw(), width, height, ExtendedColorType::Rgba8)
        .ok()?;
    pdf.picture(&name, &out)
}
