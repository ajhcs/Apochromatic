//! Encoding edited images, and carrying the original's metadata over.

use std::borrow::Cow;
use std::io::Cursor;

use bytes::Bytes;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::{DynamicImage, ExtendedColorType, ImageBuffer, ImageEncoder, Rgba};
use img_parts::{DynImage, ImageEXIF, ImageICC};

use crate::ImageFormat;
use crate::color;
use crate::decode::Frame;
use crate::png::{self, Channels};

pub const DEFAULT_JPEG_QUALITY: u8 = 92;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveFormat {
    Png,
    Jpeg {
        quality: u8,
    },
    /// Lossless; the `image` crate has no lossy WebP encoder.
    WebP,
    Tiff,
    Bmp,
    Tga,
    Qoi,
    Pnm,
    OpenExr,
}

impl SaveFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg { .. } => "jpg",
            Self::WebP => "webp",
            Self::Tiff => "tiff",
            Self::Bmp => "bmp",
            Self::Tga => "tga",
            Self::Qoi => "qoi",
            Self::Pnm => "ppm",
            Self::OpenExr => "exr",
        }
    }

    /// The format an edited file is written back in, or `None` when it can
    /// only be exported: formats Apochromatic cannot encode, would lose range in
    /// (HDR, RAW), or animations.
    pub fn for_saving(format: ImageFormat, animated: bool) -> Option<Self> {
        if animated {
            return None;
        }
        Some(match format {
            ImageFormat::Png => Self::Png,
            ImageFormat::Jpeg => Self::Jpeg {
                quality: DEFAULT_JPEG_QUALITY,
            },
            ImageFormat::WebP => Self::WebP,
            ImageFormat::Tiff => Self::Tiff,
            ImageFormat::Bmp => Self::Bmp,
            ImageFormat::Tga => Self::Tga,
            ImageFormat::Qoi => Self::Qoi,
            ImageFormat::Pnm => Self::Pnm,
            ImageFormat::OpenExr => Self::OpenExr,
            ImageFormat::Gif
            | ImageFormat::Avif
            | ImageFormat::Heif
            | ImageFormat::Ico
            | ImageFormat::Hdr
            | ImageFormat::Jpeg2000
            | ImageFormat::Dicom
            | ImageFormat::JpegXl
            | ImageFormat::Psd
            | ImageFormat::Farbfeld
            | ImageFormat::Raw => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodeError(pub String);

impl std::fmt::Display for EncodeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "cannot encode the image: {}", self.0)
    }
}

impl std::error::Error for EncodeError {}

impl From<image::ImageError> for EncodeError {
    fn from(error: image::ImageError) -> Self {
        Self(error.to_string())
    }
}

type RgbaView<'a> = ImageBuffer<Rgba<u8>, &'a [u8]>;

fn validate_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<(), EncodeError> {
    let (pixels, remainder) = rgba.as_chunks::<4>();
    if pixels.is_empty()
        || !remainder.is_empty()
        || pixels.len() as u64 != u64::from(width) * u64::from(height)
    {
        return Err(EncodeError("frame pixels do not match its size".into()));
    }
    Ok(())
}

/// Composites onto white, for formats without transparency.
fn flatten(image: &RgbaView<'_>) -> image::RgbImage {
    image::RgbImage::from_fn(image.width(), image.height(), |x, y| {
        let [red, green, blue, alpha] = image.get_pixel(x, y).0;
        let over_white = |channel: u8| {
            ((u16::from(channel) * u16::from(alpha) + 255 * (255 - u16::from(alpha)) + 127) / 255)
                as u8
        };
        image::Rgb([over_white(red), over_white(green), over_white(blue)])
    })
}

fn srgb_to_linear(value: u8) -> f32 {
    let value = f32::from(value) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// Export display pixels without any source metadata. A grayscale
/// scan needs one byte per pixel for PNG. Preserve color edits and alpha.
pub fn display_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, EncodeError> {
    validate_rgba(width, height, rgba)?;
    let pixels = rgba.as_chunks::<4>().0;
    let gray = pixels
        .iter()
        .all(|&[r, g, b, a]| r == g && g == b && a == 255);
    if !gray {
        return color_png(width, height, rgba);
    }
    if let Some(out) = png::encode(width, height, rgba, Channels::Gray) {
        return Ok(out);
    }
    let gray: Vec<_> = pixels.iter().map(|p| p[0]).collect();
    let mut out = Vec::new();
    PngEncoder::new(&mut out).write_image(&gray, width, height, ExtendedColorType::L8)?;
    Ok(out)
}

fn opaque(rgba: &[u8]) -> bool {
    // Only the fourth byte of each pixel matters. Avoid unpacking RGB.
    let (blocks, tail) = rgba.as_chunks::<32>();
    let white = wide::u8x32::splat(255);
    const ALPHAS: u32 = 0x8888_8888;
    blocks
        .iter()
        .all(|bytes| wide::u8x32::from_array(*bytes).simd_eq(white).to_bitmask() & ALPHAS == ALPHAS)
        && tail.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255)
}

/// A PNG in color, without an alpha channel when every pixel is opaque.
fn color_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, EncodeError> {
    let channels = if opaque(rgba) {
        Channels::Rgb
    } else {
        Channels::Rgba
    };
    if let Some(out) = png::encode(width, height, rgba, channels) {
        return Ok(out);
    }
    let mut out = Vec::new();
    PngEncoder::new(&mut out).write_image(rgba, width, height, ExtendedColorType::Rgba8)?;
    Ok(out)
}

pub fn encode(frame: &Frame, format: SaveFormat) -> Result<Vec<u8>, EncodeError> {
    encode_rgba(frame.width, frame.height, &frame.pixels, format)
}

/// Encode straight RGBA8 directly from a display buffer or an edited frame.
pub fn encode_rgba(
    width: u32,
    height: u32,
    pixels: &[u8],
    format: SaveFormat,
) -> Result<Vec<u8>, EncodeError> {
    validate_rgba(width, height, pixels)?;
    let image = RgbaView::from_raw(width, height, pixels)
        .ok_or_else(|| EncodeError("frame pixels do not match its size".into()))?;
    let mut out = Vec::new();
    match format {
        SaveFormat::Jpeg { quality } => {
            let rgb = flatten(&image);
            JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100)).write_image(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                ExtendedColorType::Rgb8,
            )?;
        }
        SaveFormat::WebP => WebPEncoder::new_lossless(&mut out).write_image(
            pixels,
            width,
            height,
            ExtendedColorType::Rgba8,
        )?,
        SaveFormat::Pnm => DynamicImage::ImageRgb8(flatten(&image))
            .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Pnm)?,
        SaveFormat::OpenExr => {
            // EXR holds linear light. Evaluate the transfer curve once per
            // possible channel value and reuse the result for every pixel.
            let levels: [f32; 256] = std::array::from_fn(|i| srgb_to_linear(i as u8));
            let linear = image::Rgba32FImage::from_fn(image.width(), image.height(), |x, y| {
                let [red, green, blue, alpha] = image.get_pixel(x, y).0;
                image::Rgba([
                    levels[red as usize],
                    levels[green as usize],
                    levels[blue as usize],
                    f32::from(alpha) / 255.0,
                ])
            });
            DynamicImage::ImageRgba32F(linear)
                .write_to(&mut Cursor::new(&mut out), image::ImageFormat::OpenExr)?;
        }
        SaveFormat::Png => out = color_png(width, height, pixels)?,
        SaveFormat::Tiff | SaveFormat::Bmp | SaveFormat::Tga | SaveFormat::Qoi => {
            let target = match format {
                SaveFormat::Tiff => image::ImageFormat::Tiff,
                SaveFormat::Bmp => image::ImageFormat::Bmp,
                SaveFormat::Tga => image::ImageFormat::Tga,
                _ => image::ImageFormat::Qoi,
            };
            image.write_to(&mut Cursor::new(&mut out), target)?;
        }
    }
    Ok(out)
}

/// Copies EXIF, an sRGB color profile and XMP from `original` into
/// `encoded`, and resets the EXIF orientation because edits apply to the
/// upright image. JPEG, PNG, WebP and TIFF; other formats keep none.
pub fn carry_metadata(original: &[u8], encoded: Vec<u8>) -> Vec<u8> {
    carry_metadata_bytes(Cow::Borrowed(original), encoded)
}

/// Reuse a source file already read into memory when parsing metadata.
pub fn carry_metadata_owned(original: Vec<u8>, encoded: Vec<u8>) -> Vec<u8> {
    carry_metadata_bytes(Cow::Owned(original), encoded)
}

fn carry_metadata_bytes(original: Cow<'_, [u8]>, encoded: Vec<u8>) -> Vec<u8> {
    if crate::tiff_meta::is_tiff(&original) && crate::tiff_meta::is_tiff(&encoded) {
        return crate::tiff_meta::carry(&original, &encoded).unwrap_or(encoded);
    }
    let original = Bytes::from(original.into_owned());
    let Ok(Some(source)) = DynImage::from_bytes(original) else {
        return encoded;
    };
    let encoded = Bytes::from(encoded);
    let Ok(Some(mut target)) = DynImage::from_bytes(encoded.clone()) else {
        return encoded.into();
    };
    drop(encoded);
    let jpeg = matches!(target, DynImage::Jpeg(_));
    // The pixels are sRGB by now, so a profile of other colors stays behind.
    let profile = source.icc_profile();
    let spent = profile.as_deref().is_some_and(color::is_spent);
    target.set_icc_profile(profile.filter(|_| !spent));
    target.set_exif(source.exif().map(|exif| {
        let mut exif = exif.to_vec();
        crate::exif_edit::reset_orientation(&mut exif);
        if spent {
            crate::exif_edit::set_srgb(&mut exif);
        }
        Bytes::from(exif)
    }));
    let packet = crate::xmp::extract_image(&source);
    drop(source);
    let mut out = target.encoder().bytes().into();
    if let Some(packet) = packet {
        out = crate::xmp::embed(out, &packet);
    }
    if jpeg {
        crate::xmp::normalize_jpeg(out)
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::decode;
    use image::RgbaImage;
    use std::time::Duration;

    #[test]
    fn opacity_checks_each_alpha_lane_and_partial_block() {
        for n in 1..=25 {
            let mut pixels = [0, 1, 254, 255].repeat(n);
            assert!(opaque(&pixels));
            for i in 0..n {
                pixels[i * 4 + 3] = 254;
                assert!(!opaque(&pixels));
                pixels[i * 4 + 3] = 255;
            }
        }
    }

    fn frame() -> Frame {
        let image = RgbaImage::from_fn(8, 6, |x, y| {
            image::Rgba([x as u8 * 30, y as u8 * 40, 90, 255])
        });
        Frame {
            width: 8,
            height: 6,
            pixels: image.into_raw(),
            delay: Duration::ZERO,
        }
    }

    #[test]
    fn lossless_formats_round_trip() {
        for (format, source) in [
            (SaveFormat::Png, ImageFormat::Png),
            (SaveFormat::WebP, ImageFormat::WebP),
            (SaveFormat::Tiff, ImageFormat::Tiff),
            (SaveFormat::Bmp, ImageFormat::Bmp),
            (SaveFormat::Tga, ImageFormat::Tga),
            (SaveFormat::Qoi, ImageFormat::Qoi),
            (SaveFormat::Pnm, ImageFormat::Pnm),
            (SaveFormat::OpenExr, ImageFormat::OpenExr),
        ] {
            let bytes =
                encode(&frame(), format).unwrap_or_else(|error| panic!("{format:?}: {error}"));
            let decoded =
                decode(&bytes, source).unwrap_or_else(|error| panic!("{format:?}: {error}"));
            let worst = decoded.frames[0]
                .pixels
                .iter()
                .zip(&frame().pixels)
                .map(|(a, b)| a.abs_diff(*b))
                .max();
            assert!(worst <= Some(1), "{format:?} differs by {worst:?}");
        }
    }

    #[test]
    fn borrowed_rgba_preserves_transparent_and_translucent_pixels() {
        let pixels = [20, 30, 40, 0, 50, 60, 70, 127, 80, 90, 100, 255];
        for (format, source) in [
            (SaveFormat::Png, ImageFormat::Png),
            (SaveFormat::Tiff, ImageFormat::Tiff),
            (SaveFormat::Tga, ImageFormat::Tga),
            (SaveFormat::Bmp, ImageFormat::Bmp),
            (SaveFormat::Qoi, ImageFormat::Qoi),
        ] {
            let bytes = encode_rgba(3, 1, &pixels, format).unwrap();
            assert_eq!(
                decode(&bytes, source).unwrap().frames[0].pixels,
                pixels,
                "{format:?}"
            );
        }
    }

    #[test]
    fn borrowed_rgba_checks_dimensions_before_encoding() {
        for (w, h, len) in [
            (0, 0, 0),
            (1, 1, 3),
            (1, 1, 5),
            (1, 1, 8),
            (u32::MAX, u32::MAX, 4),
        ] {
            assert!(encode_rgba(w, h, &[0; 8][..len], SaveFormat::WebP).is_err());
        }
    }

    #[test]
    fn jpeg_is_close_and_flattens_alpha() {
        let mut transparent = frame();
        transparent
            .pixels
            .iter_mut()
            .skip(3)
            .step_by(4)
            .for_each(|alpha| *alpha = 0);
        let bytes = encode(&transparent, SaveFormat::Jpeg { quality: 95 }).unwrap();
        let decoded = decode(&bytes, ImageFormat::Jpeg).unwrap();
        assert!(
            decoded.frames[0].pixels[..3]
                .iter()
                .all(|channel| *channel > 240),
            "transparent becomes white"
        );
    }

    #[test]
    fn saving_formats() {
        assert_eq!(
            SaveFormat::for_saving(ImageFormat::Jpeg, false),
            Some(SaveFormat::Jpeg {
                quality: DEFAULT_JPEG_QUALITY
            })
        );
        assert_eq!(
            SaveFormat::for_saving(ImageFormat::Png, true),
            None,
            "animations are export only"
        );
        assert_eq!(SaveFormat::for_saving(ImageFormat::Heif, false), None);
        assert_eq!(SaveFormat::for_saving(ImageFormat::Raw, false), None);
    }

    /// A JPEG with EXIF (camera make, orientation 6), an ICC profile and XMP.
    fn original_jpeg() -> Vec<u8> {
        let bytes = encode(&frame(), SaveFormat::Jpeg { quality: 90 }).unwrap();
        let mut jpeg = DynImage::from_bytes(Bytes::from(bytes)).unwrap().unwrap();
        jpeg.set_exif(Some(Bytes::from(crate::exif_edit::fixture::exif(6))));
        jpeg.set_icc_profile(Some(Bytes::from_static(b"fake icc profile")));
        crate::xmp::embed(jpeg.encoder().bytes().to_vec(), b"<x:xmpmeta/>")
    }

    #[test]
    fn metadata_is_carried_and_orientation_reset() {
        let original = original_jpeg();
        let edited = encode(&frame(), SaveFormat::Jpeg { quality: 90 }).unwrap();
        let saved = carry_metadata_owned(original, edited);

        let exif = exif::Reader::new()
            .read_from_container(&mut Cursor::new(&saved))
            .unwrap();
        let make = exif
            .get_field(exif::Tag::Make, exif::In::PRIMARY)
            .unwrap()
            .display_value()
            .to_string();
        assert_eq!(make, "\"testcam\"");
        let orientation = exif
            .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
            .unwrap();
        assert_eq!(orientation.value.get_uint(0), Some(1));

        let parsed = DynImage::from_bytes(Bytes::from(saved.clone()))
            .unwrap()
            .unwrap();
        assert_eq!(
            parsed.icc_profile().as_deref(),
            Some(&b"fake icc profile"[..])
        );
        let DynImage::Jpeg(jpeg) = &parsed else {
            panic!("not a JPEG")
        };
        let order: Vec<u8> = jpeg
            .segments()
            .iter()
            .map(|segment| segment.marker())
            .collect();
        let first_non_app = order
            .iter()
            .position(|marker| !(0xE0..=0xEF).contains(marker))
            .unwrap();
        assert!(
            order[first_non_app..]
                .iter()
                .all(|marker| !(0xE0..=0xEF).contains(marker)),
            "{order:02X?}"
        );
        assert_eq!(order[0], 0xE0, "JFIF comes first: {order:02X?}");
        assert_eq!(
            crate::xmp::extract(&saved).as_deref(),
            Some(&b"<x:xmpmeta/>"[..])
        );
        assert!(decode(&saved, ImageFormat::Jpeg).is_ok());
    }

    #[test]
    fn converted_pictures_leave_their_profile_behind() {
        let shown = |bytes: &[u8]| decode(bytes, ImageFormat::Png).unwrap().frames[0].clone();
        let tagged = |profile: Vec<u8>| {
            let bytes = Bytes::from(encode(&frame(), SaveFormat::Png).unwrap());
            let mut png = DynImage::from_bytes(bytes).unwrap().unwrap();
            png.set_icc_profile(Some(profile.into()));
            png.encoder().bytes().to_vec()
        };
        for (profile, kept) in [
            (color::tests::display_p3(), false),
            (color::tests::srgb(), true),
        ] {
            let original = tagged(profile);
            let before = shown(&original);
            assert_eq!(before.pixels == frame().pixels, kept);
            // Saved twice, the picture still looks as it did when opened.
            let mut saved = original;
            for _ in 0..2 {
                let edited = encode(&shown(&saved), SaveFormat::Png).unwrap();
                saved = carry_metadata(&saved, edited);
                assert!(shown(&saved) == before);
            }
            let png = DynImage::from_bytes(saved.into()).unwrap().unwrap();
            assert_eq!(png.icc_profile().is_some(), kept);
        }
    }

    #[test]
    fn xmp_survives_owned_exports_between_containers() {
        let packet = b"<x:xmpmeta/>";
        for (source, target) in [
            (SaveFormat::Png, SaveFormat::WebP),
            (SaveFormat::WebP, SaveFormat::Png),
        ] {
            let original = crate::xmp::embed(encode(&frame(), source).unwrap(), packet);
            let edited = encode(&frame(), target).unwrap();
            let saved = carry_metadata_owned(original, edited);
            assert_eq!(crate::xmp::extract(&saved).as_deref(), Some(&packet[..]));
            assert_eq!(
                image::load_from_memory(&saved).unwrap().to_rgba8().as_raw(),
                &frame().pixels
            );
        }
    }

    #[test]
    fn metadata_free_originals_are_fine() {
        let plain = encode(&frame(), SaveFormat::Png).unwrap();
        let saved = carry_metadata(&plain, plain.clone());
        assert!(decode(&saved, ImageFormat::Png).is_ok());
        assert_eq!(carry_metadata(b"garbage", plain.clone()), plain);
    }
}
