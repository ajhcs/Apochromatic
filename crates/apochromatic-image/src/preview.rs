//! A picture to show while the real one is still being read: a JPEG decoded
//! at a fraction of its size, or the JPEG a camera stores with its RAW data.

use std::path::Path;

use rayon::prelude::*;

use crate::ImageFormat;
use crate::decode::{Decoded, Frame, decode_with};
use crate::jpeg::Info;
use crate::{jpeg_reduced, threads};

/// JPEG files of fewer pixels are read whole at about the same speed.
const LEAST_PIXELS: u64 = 6_000_000;

/// A smaller picture and the size of the one it stands in for.
#[derive(Debug, Clone)]
pub struct Preview {
    pub frame: Frame,
    pub width: u32,
    pub height: u32,
}

/// What a file has to show at first.
#[derive(Debug, Clone)]
pub enum First {
    /// A stand-in; reading the whole picture takes far longer.
    Preview(Preview),
    Whole(Decoded),
}

/// Reads a stand-in with a long side of `target` pixels or more where that
/// is much faster than the whole picture, and else the picture itself.
pub fn first(path: &Path, format: ImageFormat, target: u32) -> crate::decode::Result<First> {
    if !matches!(format, ImageFormat::Jpeg | ImageFormat::Raw) {
        return crate::decode::decode_file(path, format).map(First::Whole);
    }
    let bytes =
        std::fs::read(path).map_err(|error| crate::decode::DecodeError::Io(error.to_string()))?;
    let preview = match format {
        #[cfg(feature = "raw")]
        ImageFormat::Raw => crate::raw::preview(&bytes, target, target / 2),
        ImageFormat::Jpeg => jpeg(&bytes, target),
        _ => None,
    };
    match preview {
        Some(preview) => Ok(First::Preview(preview)),
        None => decode_with(bytes, format).map(First::Whole),
    }
}

/// The JPEG the camera stored in a RAW file, with a long side of `target` if
/// there is one, and else the largest. `None` if none has `least`, and only
/// developing the RAW data gives as many pixels.
pub fn camera(path: &Path, target: u32, least: u32) -> crate::decode::Result<Option<Preview>> {
    #[cfg(feature = "raw")]
    {
        let bytes = std::fs::read(path)
            .map_err(|error| crate::decode::DecodeError::Io(error.to_string()))?;
        Ok(crate::raw::preview(&bytes, target, least))
    }
    #[cfg(not(feature = "raw"))]
    {
        let _ = (path, target, least);
        Ok(None)
    }
}

fn jpeg(bytes: &[u8], target: u32) -> Option<Preview> {
    let info = Info::read(bytes)?;
    if u64::from(info.width) * u64::from(info.height) < LEAST_PIXELS {
        return None;
    }
    let frame = reduced(bytes, &info, target)?;
    let (mut width, mut height) = (info.width, info.height);
    // Upright, the sides may have changed places.
    if (width > height) != (frame.width > frame.height) {
        std::mem::swap(&mut width, &mut height);
    }
    Some(Preview {
        frame,
        width,
        height,
    })
}

/// A picture `times` smaller on each side: every pixel the average of a
/// square. `None` if the pixels do not fit the size.
pub fn average(rgba: &[u8], width: u32, height: u32, times: u32) -> Option<Frame> {
    let (wide, times) = (width as usize, times as usize);
    if times == 0 || width == 0 || height == 0 || rgba.len() != wide * height as usize * 4 {
        return None;
    }
    let across = wide.div_ceil(times);
    let down = (height as usize).div_ceil(times);
    let mut pixels = vec![0u8; across * down * 4];
    let squares = pixels
        .par_chunks_exact_mut(across * 4)
        .zip(rgba.par_chunks(wide * times * 4));
    threads::run(|| {
        squares.for_each_init(
            || vec![[0u32; 4]; across],
            |sums, (out, rows)| {
                sums.fill([0; 4]);
                for row in rows.chunks_exact(wide * 4) {
                    for (sum, square) in sums.iter_mut().zip(row.chunks(times * 4)) {
                        for pixel in square.as_chunks::<4>().0 {
                            for (sum, value) in sum.iter_mut().zip(pixel) {
                                *sum += u32::from(*value);
                            }
                        }
                    }
                }
                let high = rows.len() / (wide * 4);
                for (index, (out, sum)) in
                    out.as_chunks_mut::<4>().0.iter_mut().zip(sums).enumerate()
                {
                    // Squares at the right and bottom edge may be cut off.
                    let count = (times.min(wide - index * times) * high) as u32;
                    *out = sum.map(|sum| ((sum + count / 2) / count) as u8);
                }
            },
        )
    });
    Some(Frame {
        width: across as u32,
        height: down as u32,
        pixels,
        delay: std::time::Duration::ZERO,
    })
}

/// A JPEG at the smallest size with a long side of at least `target`.
pub(crate) fn reduced(bytes: &[u8], info: &Info, target: u32) -> Option<Frame> {
    let long = info.width.max(info.height);
    let reduce = [8, 4, 2]
        .into_iter()
        .find(|reduce| long / reduce >= target)?;
    let small = threads::run(|| jpeg_reduced::decode(bytes, reduce as usize))?;
    info.finish(small.width, small.height, small.rgba).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode::{SaveFormat, encode_rgba};

    fn sideways() -> Vec<u8> {
        // Dark on the left, light on the right, and turned by EXIF.
        let (width, height) = (3200u32, 2000u32);
        let rgba: Vec<u8> = (0..width * height)
            .flat_map(|at| [if at % width < width / 2 { 40 } else { 220 }, 90, 60, 255])
            .collect();
        let bytes = encode_rgba(width, height, &rgba, SaveFormat::Jpeg { quality: 90 }).unwrap();
        let exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        let mut turned = bytes[..2].to_vec();
        turned.extend([0xff, 0xe1, 0, exif.len() as u8 + 2]);
        turned.extend(exif);
        turned.extend(&bytes[2..]);
        turned
    }

    #[test]
    fn averages_include_cut_off_squares() {
        // 3 by 3 pixels: 0, 10, 20 and so on.
        let rgba: Vec<u8> = (0..9).flat_map(|at| [at * 10, 0, 9, 255]).collect();
        let small = average(&rgba, 3, 3, 2).unwrap();
        assert_eq!((small.width, small.height), (2, 2));
        let red: Vec<u8> = small.pixels.iter().step_by(4).copied().collect();
        assert_eq!(red, [20, 35, 65, 80]);
        assert_eq!(small.pixels[2..4], [9, 255]);
        assert!(average(&rgba, 4, 3, 2).is_none());
        assert!(average(&rgba, 3, 3, 0).is_none());
    }

    #[test]
    fn large_jpegs_have_an_upright_stand_in_of_the_right_shape() {
        let bytes = sideways();
        let preview = jpeg(&bytes, 700).unwrap();
        assert_eq!((preview.width, preview.height), (2000, 3200));
        assert_eq!((preview.frame.width, preview.frame.height), (500, 800));
        let whole = crate::decode::decode(&bytes, ImageFormat::Jpeg).unwrap();
        assert_eq!((whole.width(), whole.height()), (2000, 3200));
        for y in [10, 790] {
            let small = preview.frame.pixels[y * 500 * 4 + 400];
            let full = whole.frames[0].pixels[y * 4 * 2000 * 4 + 1600];
            assert!(small.abs_diff(full) <= 2, "{small} {full}");
        }
        assert!(jpeg(&bytes, 4000).is_none(), "no smaller than needed");
    }
}
