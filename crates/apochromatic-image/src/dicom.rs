//! Single-frame DICOM Part 10 previews. Only display pixels leave this module.

use std::io::{Read, Seek, SeekFrom};

use dicom_object::{OpenFileOptions, Tag};
use dicom_pixeldata::{
    ConvertOptions, DecodedPixelData, Lut, PhotometricInterpretation, PixelDecoder,
    PixelRepresentation, VoiLutFunction, WindowLevelTransform,
};

use crate::decode::{DecodeError, Decoded, Frame, Result, to_frame};

const PIXEL_DATA: Tag = Tag(0x7fe0, 0x0010);
// Limit the input and the final RGBA surface independently of compression.
const MAX_INPUT: u64 = 256 * 1024 * 1024;
const MAX_PIXELS: u32 = 32 * 1024 * 1024;

fn invalid(reason: &str) -> DecodeError {
    DecodeError::Invalid(reason.into())
}

pub(super) fn decode(mut reader: impl Read + Seek) -> Result<Decoded> {
    let io = |e: std::io::Error| DecodeError::Io(e.to_string());
    if reader.seek(SeekFrom::End(0)).map_err(io)? > MAX_INPUT {
        return Err(invalid("DICOM file exceeds the preview size limit"));
    }
    reader.rewind().map_err(io)?;
    // Read directly from the file. Do not copy the entire file into a Vec first,
    // and do not read trailing private elements after the image.
    let object = OpenFileOptions::new()
        .read_to(PIXEL_DATA)
        .from_reader(reader.take(MAX_INPUT))
        .map_err(|_| invalid("cannot read DICOM image data"))?;
    let number = |name| object.element_by_name(name).ok()?.to_int::<u16>().ok();
    if let Some(frames) = object.element_by_name_opt("NumberOfFrames").ok().flatten()
        && frames.to_int::<u32>().ok() != Some(1)
    {
        return Err(DecodeError::MultiFrameDicom);
    }
    let width = u32::from(number("Columns").unwrap_or(0));
    let height = u32::from(number("Rows").unwrap_or(0));
    if !(1..=MAX_PIXELS).contains(&(width * height)) {
        return Err(invalid("invalid or oversized DICOM dimensions"));
    }
    let allocated = number("BitsAllocated").unwrap_or(0);
    let stored = number("BitsStored").unwrap_or(0);
    if !matches!(allocated, 8 | 16)
        || !(1..=allocated).contains(&stored)
        || number("HighBit") != Some(stored - 1)
        || !matches!(number("SamplesPerPixel"), Some(1 | 3))
    {
        return Err(invalid("unsupported DICOM sample layout"));
    }
    let pixels = object
        .decode_pixel_data_frame(0)
        .map_err(|_| DecodeError::DicomCompression)?;
    // Common radiographs: map samples straight to display pixels, without
    // allocating a u16 copy, a transformed grayscale image and an inverted copy.
    let invert = match pixels.photometric_interpretation() {
        PhotometricInterpretation::Monochrome1 => true,
        PhotometricInterpretation::Monochrome2 => false,
        _ if pixels.samples_per_pixel() == 3 => false,
        _ => return Err(invalid("unsupported DICOM color model")),
    };
    if pixels.samples_per_pixel() == 1
        && allocated == 16
        && pixels.voi_lut_sequence().is_ok_and(|lut| lut.is_none())
    {
        let frame = grayscale(&pixels, invert)?;
        return Ok(Decoded {
            frames: vec![frame],
        });
    }
    // Leave color conversion, explicit VOI tables and 8-bit images to DICOM-rs.
    let image = pixels
        .to_dynamic_image_with_options(0, &ConvertOptions::new().force_8bit())
        .map_err(|_| invalid("cannot render DICOM pixels"))?;
    drop(pixels);
    drop(object);
    Ok(Decoded {
        frames: vec![to_frame(image)],
    })
}

fn grayscale(pixels: &DecodedPixelData<'_>, invert: bool) -> Result<Frame> {
    let bad = || invalid("invalid DICOM display parameters");
    let data = pixels.frame_data(0).map_err(|_| bad())?;
    let words = data.as_chunks::<2>().0;
    let bits = pixels.bits_stored();
    let signed = pixels.pixel_representation() == PixelRepresentation::Signed;
    let rescale = *pixels
        .rescale()
        .map_err(|_| bad())?
        .first()
        .ok_or_else(bad)?;
    let window = pixels.window().map_err(|_| bad())?.and_then(|v| v.first());
    let lut = if let Some(&window) = window {
        let function = pixels
            .voi_lut_function()
            .map_err(|_| bad())?
            .and_then(|v| v.first().copied())
            .unwrap_or(VoiLutFunction::Linear);
        let transform = WindowLevelTransform::new(function, window);
        Lut::<u8>::new_with_fn(bits, signed, |value| {
            transform.apply(rescale.apply(value), 255.).round()
        })
    } else {
        // No window supplied. Determine the actual range, ignoring unused high
        // bits and sign-extending from BitsStored, then round just once.
        let shift = 16 - bits;
        let (min, max) = words
            .iter()
            .fold((i32::MAX, i32::MIN), |(min, max), &pair| {
                let raw = u16::from_ne_bytes(pair) << shift;
                let value = if signed {
                    i32::from((raw as i16) >> shift)
                } else {
                    i32::from(raw >> shift)
                };
                (min.min(value), max.max(value))
            });
        let (a, b) = (rescale.apply(f64::from(min)), rescale.apply(f64::from(max)));
        let scale = if a == b { 0. } else { 255. / (b - a).abs() };
        Lut::<u8>::new_with_fn(bits, signed, |value| {
            ((rescale.apply(value) - a.min(b)) * scale)
                .clamp(0., 255.)
                .round()
        })
    }
    .map_err(|_| bad())?;
    let mask = if invert { 255 } else { 0 };
    let mut rgba = Vec::with_capacity(words.len() * 4);
    for &pair in words {
        let v = lut.get(u16::from_ne_bytes(pair)) ^ mask;
        rgba.extend_from_slice(&[v, v, v, 255]);
    }
    Ok(Frame {
        width: pixels.columns(),
        height: pixels.rows(),
        pixels: rgba,
        delay: std::time::Duration::ZERO,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ImageFormat, encode::SaveFormat};
    use dicom_core::{DataElement, PrimitiveValue, VR};
    use dicom_object::{InMemDicomObject, meta::FileMetaTableBuilder};
    use std::io::Cursor;

    fn fixture(invert: bool, frames: u16, window: bool) -> Vec<u8> {
        let mut obj = InMemDicomObject::new_empty();
        for (id, value) in [
            (2, 1u16),
            (16, 1),
            (17, 4),
            (256, 16),
            (257, 12),
            (258, 11),
            (259, 1),
        ] {
            obj.put(DataElement::new(
                Tag(0x28, id),
                VR::US,
                PrimitiveValue::from(value),
            ));
        }
        obj.put_str(
            Tag(0x28, 4),
            VR::CS,
            if invert { "MONOCHROME1" } else { "MONOCHROME2" },
        );
        obj.put_str(Tag(0x28, 8), VR::IS, frames.to_string());
        if window {
            obj.put_str(Tag(0x28, 0x1050), VR::DS, "10");
            obj.put_str(Tag(0x28, 0x1051), VR::DS, "5");
            obj.put_str(Tag(0x28, 0x1052), VR::DS, "10");
            obj.put_str(Tag(0x28, 0x1053), VR::DS, "2");
        }
        // Signed 12-bit samples -2, -1, 0, 1, with mixed unused high bits.
        let words = PrimitiveValue::U16([0x0ffe, 0xffff, 0, 1].into_iter().collect());
        obj.put(DataElement::new(PIXEL_DATA, VR::OW, words));
        let file = obj
            .with_meta(
                FileMetaTableBuilder::new()
                    .media_storage_sop_class_uid("1.2.840.10008.5.1.4.1.1.7")
                    .media_storage_sop_instance_uid("2.25.1")
                    .transfer_syntax("1.2.840.10008.1.2.1"),
            )
            .unwrap();
        let mut bytes = Vec::new();
        file.write_all(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn signed_window_rescale_and_polarity() {
        for (invert, window, expected) in [
            (false, true, [0, 32, 159, 255]),
            (true, true, [255, 223, 96, 0]),
            (false, false, [0, 85, 170, 255]),
        ] {
            let decoded =
                crate::decode::decode(&fixture(invert, 1, window), ImageFormat::Dicom).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (4, 1));
            assert_eq!(
                decoded.frames[0].pixels,
                expected.map(|v| [v, v, v, 255]).as_flattened()
            );
        }
        assert_eq!(SaveFormat::for_saving(ImageFormat::Dicom, false), None);
    }

    #[test]
    fn incomplete_and_multiframe_inputs_are_rejected() {
        let mut bytes = fixture(false, 1, true);
        bytes.truncate(bytes.len() - 4);
        assert!(decode(Cursor::new(bytes)).is_err());
        assert!(decode(Cursor::new(fixture(false, 2, true))).is_err());
    }
}
