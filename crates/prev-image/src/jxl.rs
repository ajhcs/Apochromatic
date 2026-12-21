//! JPEG XL stills, converted to oriented sRGB pixels by the decoder.

use std::time::Duration;

use jxl_oxide::{AllocTracker, EnumColourEncoding, JxlImage, RenderingIntent};

use crate::decode::{DecodeError, Decoded, Frame, Result};

const MAX_PIXELS: u64 = 32 * 1024 * 1024;
const MAX_GRID_BYTES: usize = 512 * 1024 * 1024;

fn invalid(error: impl std::fmt::Display) -> DecodeError {
    DecodeError::Invalid(error.to_string())
}

pub(super) fn decode(bytes: &[u8]) -> Result<Decoded> {
    decode_reader(bytes)
}

pub(super) fn decode_reader(reader: impl std::io::Read) -> Result<Decoded> {
    let mut image = JxlImage::builder()
        .alloc_tracker(AllocTracker::with_limit(MAX_GRID_BYTES))
        .read(reader)
        .map_err(invalid)?;
    if image.image_header().metadata.animation.is_some() || image.num_loaded_keyframes() > 1 {
        return Err(DecodeError::AnimatedJpegXl);
    }
    if !image.is_loading_done() || image.num_loaded_keyframes() != 1 {
        return Err(invalid("incomplete JPEG XL image"));
    }
    let (width, height) = (image.width(), image.height());
    let count = u64::from(width) * u64::from(height);
    if !(1..=MAX_PIXELS).contains(&count) || width > 65535 || height > 65535 {
        return Err(invalid("JPEG XL dimensions exceed the preview limit"));
    }
    let associated = image
        .image_header()
        .metadata
        .ec_info
        .iter()
        .find_map(|channel| channel.alpha_associated())
        .unwrap_or(false);
    let encoding = if image.pixel_format().is_grayscale() {
        EnumColourEncoding::gray_srgb(RenderingIntent::Relative)
    } else {
        EnumColourEncoding::srgb(RenderingIntent::Relative)
    };
    image.request_color_encoding(encoding);
    let render = image.render_frame(0).map_err(invalid)?;
    // stream() applies codestream orientation. Do not rotate again from EXIF.
    let mut stream = render.stream();
    let channels = stream.channels() as usize;
    if (stream.width(), stream.height()) != (width, height) || !(1..=4).contains(&channels) {
        return Err(invalid("unexpected JPEG XL pixel layout"));
    }
    let mut pixels = vec![0u8; count as usize * 4];
    if channels == 4 && !associated {
        if stream.write_to_buffer(&mut pixels) != pixels.len() {
            return Err(invalid("incomplete JPEG XL pixels"));
        }
    } else {
        // Expand a row at a time to avoid a second full-size image. Use float
        // samples only when removing premultiplication before quantization.
        let stride = width as usize * channels;
        let mut row = vec![0.0f32; if associated { stride } else { 0 }];
        for dst in pixels.chunks_exact_mut(width as usize * 4) {
            if associated {
                if !matches!(channels, 2 | 4) || stream.write_to_buffer(&mut row) != stride {
                    return Err(invalid("invalid JPEG XL alpha channel"));
                }
                for (src, out) in row
                    .chunks_exact(channels)
                    .zip(dst.as_chunks_mut::<4>().0.iter_mut())
                {
                    let alpha = src[channels - 1];
                    let scale = if alpha > 0.0 { 255.0 / alpha } else { 0.0 };
                    for c in 0..3 {
                        out[c] = (src[if channels == 2 { 0 } else { c }] * scale).round() as u8;
                    }
                    out[3] = (alpha * 255.0).round() as u8;
                }
            } else {
                if stream.write_to_buffer(&mut dst[..stride]) != stride {
                    return Err(invalid("incomplete JPEG XL pixels"));
                }
                // Expand backwards so the output never overwrites unread input.
                for x in (0..width as usize).rev() {
                    let i = x * channels;
                    let rgba = match channels {
                        1 => [dst[i], dst[i], dst[i], 255],
                        2 => [dst[i], dst[i], dst[i], dst[i + 1]],
                        _ => [dst[i], dst[i + 1], dst[i + 2], 255],
                    };
                    dst[x * 4..][..4].copy_from_slice(&rgba);
                }
            }
        }
    }
    Ok(Decoded {
        frames: vec![Frame {
            width,
            height,
            pixels,
            delay: Duration::ZERO,
        }],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Small lossless fixtures encoded from the sample arrays with libjxl 0.13.
    #[test]
    fn straight_alpha_and_gray_samples() {
        let rgba = [
            0xff, 0x0a, 0x00, 0x00, 0x04, 0x80, 0x95, 0x08, 0x00, 0x10, 0x00, 0x68, 0x00, 0x4b,
            0x18, 0x8b, 0x15, 0xc2, 0x09, 0x78, 0x93, 0x72, 0xad, 0x0b, 0xc8, 0x00, 0x50, 0xc1,
            0x47, 0x30, 0x1f, 0xf4, 0x0e, 0xc0, 0x4f, 0x7f, 0xbd, 0x16, 0x03,
        ];
        let image = decode(&rgba).unwrap();
        assert_eq!(
            image.frames[0].pixels,
            [17, 30, 2, 0, 3, 6, 12, 128, 1, 2, 3, 255]
        );
        let gray = [
            0xff, 0x0a, 0x08, 0x40, 0x10, 0x14, 0x37, 0x02, 0x08, 0x00, 0x01, 0x00, 0x40, 0x00,
            0x4b, 0x18, 0x8b, 0x15, 0xc2, 0x49, 0xd3, 0x61, 0x1a, 0x94, 0x62, 0x35, 0x83, 0xd6,
            0xa7, 0x00,
        ];
        let image = decode(&gray).unwrap();
        let frame = &image.frames[0];
        assert_eq!((frame.width, frame.height), (3, 2));
        assert_eq!(
            frame.pixels,
            [5, 74, 255, 6, 9, 33]
                .map(|v| [v, v, v, 255])
                .as_flattened()
        );
    }

    #[test]
    fn animation_is_not_silently_flattened() {
        let animation = [
            0xff, 0x0a, 0x00, 0x10, 0x41, 0x13, 0x00, 0x88, 0x09, 0x08, 0x00, 0x01, 0x00, 0x20,
            0x00, 0x4b, 0x18, 0x8b, 0x15, 0xc2, 0x58, 0x3e, 0xa4, 0x08, 0x00, 0x05, 0x00, 0x24,
            0x00, 0x4b, 0x18, 0x8b, 0x15, 0x42, 0x21, 0x38, 0x10, 0x01,
        ];
        assert!(matches!(
            decode(&animation),
            Err(DecodeError::AnimatedJpegXl)
        ));
    }

    #[test]
    fn truncated_jxl_fails() {
        for data in [&b""[..], b"\xff\x0a", b"\x00\x00\x00\x0cJXL \r\n\x87\n"] {
            assert!(decode(data).is_err());
        }
    }
}
