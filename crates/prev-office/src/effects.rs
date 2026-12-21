//! What the `a:blip` of a picture does to its colors: grayscale, black and
//! white, two-color recolor, one color made another or clear, brightness and
//! contrast, hue and saturation. They are applied once, when the picture is
//! decoded, so drawing costs nothing more.
//!
//! Artistic effects (`a14:imgEffect`) are not done here: PowerPoint writes
//! the finished picture as the blip's own image and keeps the original and the
//! effect list beside it, so using the blip's `r:embed` already shows them.

// The slide code is to call this; until it does, nothing here is used.
#![allow(dead_code)]

use roxmltree::Node;

use crate::image::{Data, Embedded, Space};
use crate::types::Color;

/// Most effects a blip is read for.
const MAX_EFFECTS: usize = 16;

#[derive(Debug, Clone, PartialEq)]
enum Effect {
    Gray,
    /// Black below this brightness, white from it.
    BiLevel(f32),
    /// Dark and light colors that brightness is mapped between.
    Duotone([f32; 3], [f32; 3]),
    /// Pixels of the first color get the second, and its opacity (0 to 255).
    Change([u8; 3], [u8; 3], u8),
    Brightness {
        bright: f32,
        contrast: f32,
    },
    Hsl {
        hue: f32,
        saturation: f32,
        luminance: f32,
    },
}

/// The effects of one picture, in the order the file lists them.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Effects(Vec<Effect>);

fn attribute(node: Node<'_, '_>, name: &str) -> Option<f32> {
    node.attribute(name)?
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
}

fn share(node: Node<'_, '_>, name: &str) -> f32 {
    attribute(node, name).unwrap_or(0.0) / 100_000.0
}

fn byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

impl Effects {
    /// None at all: the picture is used as it is.
    pub(crate) fn is_plain(&self) -> bool {
        self.0.is_empty()
    }

    /// Reads the effects of `blip`. `color` turns a color element (such as
    /// `a:schemeClr`, with its tints) into a color.
    pub(crate) fn from_blip(
        blip: Node<'_, '_>,
        color: &dyn Fn(Node<'_, '_>) -> Option<Color>,
    ) -> Self {
        let mut list = Vec::new();
        for node in blip.children().filter(Node::is_element) {
            if list.len() >= MAX_EFFECTS {
                break;
            }
            let colors: Vec<Color> = node
                .children()
                .filter(Node::is_element)
                .filter_map(color)
                .collect();
            let effect = match (node.tag_name().name(), colors.as_slice()) {
                ("grayscl", _) => Some(Effect::Gray),
                ("biLevel", _) => Some(Effect::BiLevel(
                    attribute(node, "thresh").map_or(0.5, |v| v / 100_000.0),
                )),
                ("duotone", [dark, light, ..]) => Some(Effect::Duotone(
                    [dark.red, dark.green, dark.blue],
                    [light.red, light.green, light.blue],
                )),
                ("lum", _) => Some(Effect::Brightness {
                    bright: share(node, "bright"),
                    contrast: share(node, "contrast"),
                }),
                ("hsl", _) => Some(Effect::Hsl {
                    hue: attribute(node, "hue").unwrap_or(0.0) / 60_000.0,
                    saturation: share(node, "sat"),
                    luminance: share(node, "lum"),
                }),
                ("clrChange", _) => Self::change(node, color),
                _ => None,
            };
            list.extend(effect);
        }
        Self(list)
    }

    /// `a:clrChange`: `clrFrom` and `clrTo`, the second maybe with an alpha.
    fn change(node: Node<'_, '_>, color: &dyn Fn(Node<'_, '_>) -> Option<Color>) -> Option<Effect> {
        let pick = |name: &str| {
            node.children()
                .find(|c| c.is_element() && c.tag_name().name() == name)
                .and_then(|holder| holder.children().find(Node::is_element))
                .and_then(color)
        };
        let (from, to) = (pick("clrFrom")?, pick("clrTo")?);
        let rgb = |c: Color| [byte(c.red), byte(c.green), byte(c.blue)];
        Some(Effect::Change(rgb(from), rgb(to), byte(to.alpha)))
    }

    /// Whether the effects can leave pixels clear that were not.
    #[cfg(test)]
    fn makes_clear(&self) -> bool {
        self.0
            .iter()
            .any(|e| matches!(e, Effect::Change(_, _, alpha) if *alpha < 255))
    }

    /// A short name for these effects, to tell a picture drawn with them from
    /// the same file drawn without.
    pub(crate) fn tag(&self) -> String {
        format!("{:?}", self.0)
    }

    /// Changes the colors of `picture`. Pictures that are not plain samples
    /// (palettes are opened up first) are left alone.
    pub(crate) fn apply(&self, picture: &mut Embedded) {
        if self.is_plain() || !matches!(picture.data, Data::Samples(_)) || picture.bits != 8 {
            return;
        }
        for effect in &self.0 {
            match effect {
                Effect::Gray | Effect::BiLevel(_) => gray_effect(picture, effect),
                _ => {
                    to_rgb(picture);
                    rgb_effect(picture, effect);
                }
            }
        }
    }
}

/// Brightness as the usual weights of red, green and blue give it.
fn luma([r, g, b]: [f32; 3]) -> f32 {
    0.299 * r + 0.587 * g + 0.114 * b
}

/// Effects of the brightness alone, which keep gray pictures gray.
fn gray_effect(picture: &mut Embedded, effect: &Effect) {
    to_samples_rgb_or_gray(picture);
    let Data::Samples(samples) = &mut picture.data else {
        return;
    };
    let step = if picture.space == Space::Rgb { 3 } else { 1 };
    for pixel in samples.chunks_exact_mut(step) {
        let value = if step == 3 {
            luma([
                f32::from(pixel[0]) / 255.0,
                f32::from(pixel[1]) / 255.0,
                f32::from(pixel[2]) / 255.0,
            ])
        } else {
            f32::from(pixel[0]) / 255.0
        };
        let out = match effect {
            Effect::BiLevel(threshold) => {
                if value >= *threshold {
                    255
                } else {
                    0
                }
            }
            _ => byte(value),
        };
        pixel.fill(out);
    }
}

fn to_samples_rgb_or_gray(picture: &mut Embedded) {
    if matches!(picture.space, Space::Indexed(_)) {
        to_rgb(picture);
    }
}

/// Opens a palette or gray picture up into red, green and blue samples.
fn to_rgb(picture: &mut Embedded) {
    let Data::Samples(samples) = &mut picture.data else {
        return;
    };
    match &picture.space {
        Space::Rgb => {}
        Space::Gray => {
            *samples = samples.iter().flat_map(|&v| [v, v, v]).collect();
            picture.space = Space::Rgb;
        }
        Space::Indexed(palette) => {
            let mut out = Vec::with_capacity(samples.len() * 3);
            for &index in samples.iter() {
                let at = usize::from(index) * 3;
                match palette.get(at..at + 3) {
                    Some(color) => out.extend_from_slice(color),
                    None => out.extend_from_slice(&[0, 0, 0]),
                }
            }
            *samples = out;
            picture.space = Space::Rgb;
        }
        Space::Cmyk => {}
    }
}

fn rgb_effect(picture: &mut Embedded, effect: &Effect) {
    if picture.space != Space::Rgb {
        return;
    }
    let pixels = picture.width as usize * picture.height as usize;
    let Data::Samples(samples) = &mut picture.data else {
        return;
    };
    match effect {
        Effect::Change(from, to, alpha) => {
            let clear = *alpha < 255;
            let mut opacity = picture.alpha.take();
            for (at, pixel) in samples.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                if pixel != from {
                    continue;
                }
                pixel.copy_from_slice(to);
                if clear {
                    let mask = opacity.get_or_insert_with(|| vec![255; pixels]);
                    if let Some(slot) = mask.get_mut(at) {
                        *slot = *alpha;
                    }
                }
            }
            picture.alpha = opacity;
        }
        Effect::Duotone(dark, light) => {
            for pixel in samples.as_chunks_mut::<3>().0.iter_mut() {
                let v = luma([
                    f32::from(pixel[0]) / 255.0,
                    f32::from(pixel[1]) / 255.0,
                    f32::from(pixel[2]) / 255.0,
                ]);
                for k in 0..3 {
                    pixel[k] = byte(dark[k] + (light[k] - dark[k]) * v);
                }
            }
        }
        Effect::Brightness { bright, contrast } => {
            // Contrast pivots on mid gray; the steepest it gets is 1 over
            // what is left of the range.
            let slope = if *contrast >= 0.0 {
                1.0 / (1.0 - contrast.min(0.99))
            } else {
                1.0 + contrast.max(-1.0)
            };
            let table: Vec<u8> = (0..=255u16)
                .map(|v| byte((f32::from(v) / 255.0 - 0.5) * slope + 0.5 + bright))
                .collect();
            for value in samples.iter_mut() {
                *value = table[usize::from(*value)];
            }
        }
        Effect::Hsl {
            hue,
            saturation,
            luminance,
        } => {
            for pixel in samples.as_chunks_mut::<3>().0.iter_mut() {
                let rgb = [pixel[0], pixel[1], pixel[2]].map(|v| f32::from(v) / 255.0);
                let (h, s, l) = to_hsl(rgb);
                let out = from_hsl(
                    (h + hue).rem_euclid(360.0),
                    (s * (1.0 + saturation)).clamp(0.0, 1.0),
                    (l + luminance).clamp(0.0, 1.0),
                );
                for k in 0..3 {
                    pixel[k] = byte(out[k]);
                }
            }
        }
        Effect::Gray | Effect::BiLevel(_) => {}
    }
}

fn to_hsl([r, g, b]: [f32; 3]) -> (f32, f32, f32) {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

fn from_hsl(h: f32, s: f32, l: f32) -> [f32; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colors(node: Node<'_, '_>) -> Option<Color> {
        let hex = node.attribute("val")?;
        let at = |n: usize| {
            u8::from_str_radix(hex.get(n..n + 2)?, 16)
                .ok()
                .map(|v| f32::from(v) / 255.0)
        };
        let alpha = node
            .children()
            .find(|c| c.tag_name().name() == "alpha")
            .and_then(|a| a.attribute("val"))
            .and_then(|v| v.parse::<f32>().ok())
            .map_or(1.0, |v| v / 100_000.0);
        Some(Color {
            red: at(0)?,
            green: at(2)?,
            blue: at(4)?,
            alpha,
        })
    }

    fn effects(inner: &str) -> Effects {
        let xml = format!(
            "<a:blip xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">{inner}</a:blip>"
        );
        let document = roxmltree::Document::parse(&xml).expect("xml");
        Effects::from_blip(document.root_element(), &colors)
    }

    fn picture(pixels: &[[u8; 3]]) -> Embedded {
        Embedded {
            width: pixels.len() as u32,
            height: 1,
            space: Space::Rgb,
            bits: 8,
            data: Data::Samples(pixels.concat()),
            inverted: false,
            alpha: None,
        }
    }

    fn samples(picture: &Embedded) -> &[u8] {
        match &picture.data {
            Data::Samples(bytes) => bytes,
            _ => &[],
        }
    }

    #[test]
    fn no_effects_leave_a_picture_alone() {
        assert!(effects("").is_plain());
        assert!(effects("<a:alphaModFix amt=\"50000\"/>").is_plain());
    }

    #[test]
    fn grayscale_and_black_and_white() {
        let mut pic = picture(&[[255, 0, 0], [200, 200, 200]]);
        effects("<a:grayscl/>").apply(&mut pic);
        assert_eq!(samples(&pic), &[76, 76, 76, 200, 200, 200]);
        let mut pic = picture(&[[10, 10, 10], [250, 250, 250]]);
        effects("<a:biLevel thresh=\"50000\"/>").apply(&mut pic);
        assert_eq!(samples(&pic), &[0, 0, 0, 255, 255, 255]);
    }

    #[test]
    fn duotone_maps_black_and_white_to_its_two_colors() {
        let mut pic = picture(&[[0, 0, 0], [255, 255, 255]]);
        effects("<a:duotone><a:srgbClr val=\"102030\"/><a:srgbClr val=\"F0E0D0\"/></a:duotone>")
            .apply(&mut pic);
        assert_eq!(samples(&pic), &[16, 32, 48, 240, 224, 208]);
    }

    #[test]
    fn a_color_changed_to_clear_leaves_an_opacity_mask() {
        let list = effects(
            "<a:clrChange><a:clrFrom><a:srgbClr val=\"FFFFFF\"/></a:clrFrom>\
             <a:clrTo><a:srgbClr val=\"FFFFFF\"><a:alpha val=\"0\"/></a:srgbClr></a:clrTo></a:clrChange>",
        );
        assert!(list.makes_clear());
        let mut pic = picture(&[[255, 255, 255], [10, 20, 30], [255, 255, 255]]);
        list.apply(&mut pic);
        assert_eq!(pic.alpha, Some(vec![0, 255, 0]));
        assert_eq!(&samples(&pic)[3..6], &[10, 20, 30]);
    }

    #[test]
    fn brightness_and_contrast_move_the_values() {
        let mut pic = picture(&[[100, 100, 100]]);
        effects("<a:lum bright=\"20000\"/>").apply(&mut pic);
        assert_eq!(samples(&pic), &[151, 151, 151]);
        let mut pic = picture(&[[0, 0, 0], [255, 255, 255]]);
        effects("<a:lum contrast=\"-100000\"/>").apply(&mut pic);
        assert_eq!(samples(&pic), &[128, 128, 128, 128, 128, 128]);
    }

    #[test]
    fn a_palette_picture_is_opened_up_and_a_hue_turn_changes_red() {
        let mut pic = Embedded {
            width: 1,
            height: 1,
            space: Space::Indexed(vec![255, 0, 0]),
            bits: 8,
            data: Data::Samples(vec![0]),
            inverted: false,
            alpha: None,
        };
        effects("<a:hsl hue=\"10800000\" sat=\"0\" lum=\"0\"/>").apply(&mut pic);
        assert_eq!(pic.space, Space::Rgb);
        assert_eq!(samples(&pic), &[0, 255, 255]);
    }
}
