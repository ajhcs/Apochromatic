//! Photoshop v1 merged previews. Seek over the layer stack, even on disk.
//! See Adobe's Photoshop File Formats Specification, Image Data Section.

use std::fs::File;
use std::io::{self, BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use crate::decode::{DecodeError, Decoded, Frame, Result};

const MAX_PIXELS: usize = 32 * 1024 * 1024;

pub(super) fn decode_file(path: &Path) -> Result<Decoded> {
    let file = File::open(path).map_err(|e| DecodeError::Io(e.to_string()))?;
    read_composite(BufReader::new(file)).map_err(decode_error)
}

pub(super) fn decode(bytes: &[u8]) -> Result<Decoded> {
    read_composite(Cursor::new(bytes)).map_err(decode_error)
}

fn decode_error(error: io::Error) -> DecodeError {
    match error.kind() {
        io::ErrorKind::UnexpectedEof => DecodeError::Invalid("incomplete Photoshop image".into()),
        io::ErrorKind::InvalidData => DecodeError::Invalid(error.to_string()),
        _ => DecodeError::Io(error.to_string()),
    }
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

fn take<const N: usize>(reader: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn length(reader: &mut impl Read) -> io::Result<u64> {
    Ok(u32::from_be_bytes(take(reader)?) as u64)
}

// A document saved without Maximize Compatibility can contain placeholder
// pixels. Check the Version Info resource before trusting the image data.
fn resources(reader: &mut (impl Read + Seek)) -> io::Result<()> {
    let mut left = length(reader)?;
    for _ in 0..8192 {
        if left == 0 {
            return Ok(());
        }
        let signature = take::<4>(reader)?;
        if !matches!(&signature, b"8BIM" | b"MeSa") {
            return Err(invalid("invalid Photoshop resource"));
        }
        let id = u16::from_be_bytes(take(reader)?);
        let name_len = (u64::from(take::<1>(reader)?[0]) + 1).next_multiple_of(2);
        reader.seek_relative(name_len as i64 - 1)?;
        let size = length(reader)?;
        let padded = size.next_multiple_of(2);
        left = left
            .checked_sub(10 + name_len + padded)
            .ok_or_else(|| invalid("truncated Photoshop resource"))?;
        if id == 1057 {
            if size < 5 || take::<5>(reader)?[4] == 0 {
                return Err(invalid("Photoshop file has no merged preview"));
            }
            reader.seek_relative(padded as i64 - 5)?;
        } else {
            reader.seek_relative(padded as i64)?;
        }
    }
    Err(invalid("too many Photoshop resources"))
}

fn read_composite(mut reader: impl Read + Seek) -> io::Result<Decoded> {
    if take::<4>(&mut reader)? != *b"8BPS" || u16::from_be_bytes(take(&mut reader)?) != 1 {
        return Err(invalid("expected a PSD version 1 file"));
    }
    reader.seek_relative(6)?;
    let channels = usize::from(u16::from_be_bytes(take(&mut reader)?));
    let height = length(&mut reader)? as usize;
    let width = length(&mut reader)? as usize;
    if !(1..=30000).contains(&width)
        || !(1..=30000).contains(&height)
        || width * height > MAX_PIXELS
    {
        return Err(invalid("invalid or oversized Photoshop dimensions"));
    }
    let depth = u16::from_be_bytes(take(&mut reader)?);
    let mode = u16::from_be_bytes(take(&mut reader)?);
    let colors = match (depth, mode) {
        (8, 1) => 1,
        (8, 3) => 3,
        _ => {
            return Err(invalid(
                "expected an 8-bit RGB or grayscale Photoshop preview",
            ));
        }
    };
    if !(colors..=56).contains(&channels) {
        return Err(invalid("invalid number of Photoshop channels"));
    }
    let palette = length(&mut reader)?;
    reader.seek_relative(palette as i64)?;
    resources(&mut reader)?;
    // A negative layer count designates the first extra channel as merged
    // transparency. Do not turn a saved selection into image transparency.
    let layers = length(&mut reader)?;
    let mut alpha = false;
    if layers > 0 {
        let info = length(&mut reader)?;
        if layers < 4 + info || info == 1 {
            return Err(invalid("invalid Photoshop layer section"));
        }
        let mut consumed = 4;
        if info >= 2 {
            alpha = i16::from_be_bytes(take(&mut reader)?) < 0;
            consumed += 2;
        }
        reader.seek_relative((layers - consumed) as i64)?;
    }
    let displayed = colors + usize::from(alpha);
    if displayed > channels {
        return Err(invalid("missing Photoshop transparency channel"));
    }
    let compression = u16::from_be_bytes(take(&mut reader)?);
    let rows = channels * height;
    let mut sizes = Vec::new();
    let required = match compression {
        0 => rows as u64 * width as u64,
        1 => {
            sizes.resize(rows * 2, 0);
            reader.read_exact(&mut sizes)?;
            let mut total = 0u64;
            for &bytes in sizes.as_chunks::<2>().0 {
                let size = u16::from_be_bytes(bytes);
                // The worst useful encoding is a two-byte literal per pixel.
                // Allow padding, but bound work on rows full of no-op packets.
                if !(2 * width.div_ceil(128)..=2 * width + 32).contains(&usize::from(size)) {
                    return Err(invalid("invalid Photoshop RLE row length"));
                }
                total += u64::from(size);
            }
            total
        }
        _ => return Err(invalid("unsupported Photoshop composite compression")),
    };
    // Reject truncated input before allocating the display surface.
    let start = reader.stream_position()?;
    if reader.seek(SeekFrom::End(0))? < start + required {
        return Err(invalid("truncated Photoshop preview"));
    }
    reader.seek(SeekFrom::Start(start))?;
    let mut rgba = vec![0; width * height * 4];
    let mut row = vec![0; width];
    let mut packed = Vec::new();
    for channel in 0..displayed {
        for (y, line) in rgba.chunks_exact_mut(width * 4).enumerate() {
            if compression == 0 {
                reader.read_exact(&mut row)?;
            } else {
                let size = u16::from_be_bytes(sizes.as_chunks::<2>().0[channel * height + y]);
                packed.resize(usize::from(size), 0);
                reader.read_exact(&mut packed)?;
                unpack(&packed, &mut row)?;
            }
            let pixels = line.as_chunks_mut::<4>().0.iter_mut().zip(&row);
            if channel == 0 {
                // Set all four bytes on the first pass, leaving opaque alpha
                // in place when the composite has no transparency.
                for (pixel, &value) in pixels {
                    *pixel = [value, value, value, 255];
                }
            } else if channel == colors {
                for (pixel, &value) in pixels {
                    pixel[3] = value;
                    // Photoshop's merged RGB is matted against white. The
                    // viewer expects straight alpha, including partial edges.
                    if value != 0 && value != 255 {
                        for c in &mut pixel[..3] {
                            let premultiplied = c.saturating_sub(255 - value);
                            *c = (u16::from(premultiplied) * 255 / u16::from(value)) as u8;
                        }
                    }
                }
            } else {
                for (pixel, &value) in pixels {
                    pixel[channel] = value;
                }
            }
        }
    }
    Ok(Decoded {
        frames: vec![Frame {
            width: width as u32,
            height: height as u32,
            pixels: rgba,
            delay: Duration::ZERO,
        }],
    })
}

/// Each PackBits packet must fit entirely inside one scanline.
fn unpack(mut input: &[u8], mut output: &mut [u8]) -> io::Result<()> {
    let bad = || invalid("invalid Photoshop RLE data");
    while let Some((&code, rest)) = input.split_first() {
        input = rest;
        if code == 128 {
            continue;
        }
        let literal = code < 128;
        let count = if literal {
            code as usize + 1
        } else {
            257 - code as usize
        };
        let (chunk, remaining) = output.split_at_mut_checked(count).ok_or_else(bad)?;
        output = remaining;
        if literal {
            let (samples, rest) = input.split_at_checked(count).ok_or_else(bad)?;
            chunk.copy_from_slice(samples);
            input = rest;
        } else {
            let (&sample, rest) = input.split_first().ok_or_else(bad)?;
            chunk.fill(sample);
            input = rest;
        }
    }
    if !output.is_empty() {
        return Err(bad());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Two pixels in a single row, with a Version Info resource and a layer
    // section. Only the merged image is meaningful to the preview reader.
    fn fixture(mode: u16, channels: u16, count: i16, compression: u16, data: &[u8]) -> Vec<u8> {
        let mut bytes = b"8BPS\0\x01\0\0\0\0\0\0".to_vec();
        bytes.extend(channels.to_be_bytes());
        bytes.extend(1u32.to_be_bytes());
        bytes.extend(2u32.to_be_bytes());
        bytes.extend(8u16.to_be_bytes());
        bytes.extend(mode.to_be_bytes());
        bytes.extend(0u32.to_be_bytes());
        bytes.extend(18u32.to_be_bytes());
        bytes.extend(b"8BIM\x04\x21\0\0\0\0\0\x05\0\0\0\x01\x01\0");
        bytes.extend(10u32.to_be_bytes());
        bytes.extend(6u32.to_be_bytes());
        bytes.extend(count.to_be_bytes());
        bytes.extend([0x80; 4]);
        bytes.extend(compression.to_be_bytes());
        bytes.extend(data);
        bytes
    }

    #[test]
    fn raw_rgb_distinguishes_transparency_and_saved_selections() {
        let samples = [255, 1, 127, 2, 191, 3, 128, 255];
        for (count, expected) in [
            (-1, [255, 0, 127, 128, 1, 2, 3, 255]),
            (1, [255, 127, 191, 255, 1, 2, 3, 255]),
        ] {
            let bytes = fixture(3, 4, count, 0, &samples);
            assert_eq!(decode(&bytes).unwrap().frames[0].pixels, expected);
        }
    }

    #[test]
    fn grayscale_and_packbits_are_row_bounded() {
        let bytes = fixture(1, 1, 1, 1, &[0, 3, 128, 255, 40]);
        assert_eq!(
            decode(&bytes).unwrap().frames[0].pixels,
            [40, 40, 40, 255].repeat(2)
        );
        let bytes = fixture(1, 1, 1, 1, &[0, 3, 1, 10, 20]);
        assert_eq!(
            decode(&bytes).unwrap().frames[0].pixels,
            [10, 10, 10, 255, 20, 20, 20, 255]
        );
        for malformed in [&[254, 9][..], &[1, 9], &[0, 9], &[255, 9, 0, 9]] {
            assert!(unpack(malformed, &mut [0; 2]).is_err());
        }
    }

    #[test]
    fn rejects_missing_composites_invalid_layouts_and_truncation() {
        let valid = fixture(3, 3, 1, 0, &[0; 6]);
        for n in 0..valid.len() {
            assert!(decode(&valid[..n]).is_err());
        }
        for (index, value) in [(5, 2), (14, 255), (23, 16), (25, 4), (50, 0)] {
            let mut bytes = valid.clone();
            bytes[index] = value;
            assert!(decode(&bytes).is_err());
        }
        assert!(decode(&fixture(3, 3, -1, 0, &[0; 6])).is_err());
        assert!(decode(&fixture(3, 3, 1, 2, &[0; 6])).is_err());
    }
}
