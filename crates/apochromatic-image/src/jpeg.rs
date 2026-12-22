//! JPEG at full size, straight into RGBA: widening afterwards would take
//! another copy of the picture.

use std::io::Cursor;

use image::codecs::jpeg::JpegDecoder;
use image::metadata::Orientation;
use image::{DynamicImage, RgbaImage};
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;

use crate::color;
use crate::decode::{DecodeError, Frame, Result, read_still, to_frame};

fn invalid(error: impl std::fmt::Display) -> DecodeError {
    DecodeError::Invalid(error.to_string())
}

fn options(output: ColorSpace) -> DecoderOptions {
    DecoderOptions::default()
        .jpeg_set_out_colorspace(output)
        .set_strict_mode(false)
        .set_max_width(usize::MAX)
        .set_max_height(usize::MAX)
}

/// What the headers say about how to show the pixels.
pub(crate) struct Info {
    pub width: u32,
    pub height: u32,
    pub orientation: Orientation,
    pub profile: Option<Vec<u8>>,
    space: ColorSpace,
}

impl Info {
    pub(crate) fn read(bytes: &[u8]) -> Option<Self> {
        let mut decoder =
            zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes), options(ColorSpace::RGB));
        decoder.decode_headers().ok()?;
        let (width, height) = decoder.dimensions()?;
        Some(Self {
            width: width as u32,
            height: height as u32,
            orientation: decoder
                .exif()
                .and_then(|exif| Orientation::from_exif_chunk(exif))
                .unwrap_or(Orientation::NoTransforms),
            profile: decoder.icc_profile(),
            space: decoder.input_colorspace()?,
        })
    }

    /// Turns pixels as stored upright and into sRGB.
    pub(crate) fn finish(&self, width: u32, height: u32, rgba: Vec<u8>) -> Result<Frame> {
        let image = RgbaImage::from_raw(width, height, rgba)
            .ok_or_else(|| invalid("unexpected JPEG size"))?;
        let mut image = DynamicImage::ImageRgba8(image);
        image.apply_orientation(self.orientation);
        let mut frame = to_frame(image);
        if let Some(profile) = &self.profile {
            color::to_srgb(&mut frame.pixels, profile, self.space == ColorSpace::Luma);
        }
        Ok(frame)
    }
}

fn pixels(bytes: &[u8], output: ColorSpace) -> Result<Vec<u8>> {
    zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes), options(output))
        .decode()
        .map_err(invalid)
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Frame> {
    match Info::read(bytes) {
        Some(info) => decode_as(bytes, info),
        // For its error.
        None => read_still(JpegDecoder::new(Cursor::new(bytes))?),
    }
}

/// Decodes a file whose headers were read, or replaced, before.
pub(crate) fn decode_as(bytes: &[u8], mut info: Info) -> Result<Frame> {
    match info.space {
        ColorSpace::YCbCr | ColorSpace::Luma => {
            let rgba = pixels(bytes, ColorSpace::RGBA)?;
            return info.finish(info.width, info.height, rgba);
        }
        ColorSpace::CMYK | ColorSpace::YCCK
            if info.profile.as_deref().is_some_and(color::is_cmyk) =>
        {
            let mut inks = pixels(bytes, info.space)?;
            if info.space == ColorSpace::YCCK {
                inks_from_ycck(&mut inks);
            }
            // Files hold how much paper is left, not how much ink.
            inks.iter_mut().for_each(|ink| *ink = 255 - *ink);
            let profile = info.profile.take().unwrap_or_default();
            if color::cmyk_to_srgb(&mut inks, &profile) {
                return info.finish(info.width, info.height, inks);
            }
        }
        _ => {}
    }
    // Rare kinds.
    read_still(JpegDecoder::new(Cursor::new(bytes))?)
}

fn inks_from_ycck(pixels: &mut [u8]) {
    for [y, cb, cr, _] in pixels.as_chunks_mut::<4>().0 {
        let luma = f32::from(*y);
        let (blue, red) = (f32::from(*cb) - 128.0, f32::from(*cr) - 128.0);
        let byte = |value: f32| (value + 0.5) as u8;
        *y = byte(luma + 1.402 * red);
        *cb = byte(luma - 0.344_136 * blue - 0.714_136 * red);
        *cr = byte(luma + 1.772 * blue);
    }
}
