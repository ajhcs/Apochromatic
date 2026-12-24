//! Camera RAW through rawler: decode the sensor data, develop it to linear
//! light with demosaicing, white balance and camera calibration, then give
//! it the camera's own look with a tone curve matched to the JPEG preview
//! the camera embeds in the file.

use std::sync::Arc;

use image::metadata::Orientation;
use image::{DynamicImage, ImageBuffer, Pixel, RgbaImage};
use rawler::decoders::RawDecodeParams;
use rawler::imgop::develop::{Intermediate, ProcessingStep, RawDevelop};
use rawler::imgop::sensor::SensorType;
use rawler::imgop::{Dim2, Point, Rect};
use rawler::rawimage::RawPhotometricInterpretation;
use rawler::rawsource::RawSource;
use rawler::{RawImage, RawImageData};
use rayon::prelude::*;

use crate::decode::{DecodeError, Decoded, Frame, to_frame};
use crate::jpeg::Info;
use crate::preview::{self, Preview};
use crate::threads;
use crate::tone::{ToneCurve, srgb_encode};

/// Pixels sampled from each image to build the histograms.
const SAMPLES: usize = 1 << 20;
/// Rows developed at a time. Each band takes about 45 bytes per pixel while
/// it is worked on, where a whole picture at once would take that for all.
const BAND_ROWS: usize = 64;
/// Bands in work at once, so that many cores do not mean much memory.
const BANDS_AT_ONCE: usize = 12;
/// Rows of the sensor read around a band. The demosaic looks two rows away
/// in each of its passes and treats the three rows at an edge differently.
const BAND_MARGIN: usize = 8;
/// Directories read of a file; real ones have fewer than ten.
const MOST_DIRECTORIES: usize = 32;

/// Everything but the final sRGB encoding: the curve does that.
const STEPS: [ProcessingStep; 7] = [
    ProcessingStep::Rescale,
    ProcessingStep::Demosaic,
    ProcessingStep::FujiRotate,
    ProcessingStep::CropActiveArea,
    ProcessingStep::WhiteBalance,
    ProcessingStep::Calibrate,
    ProcessingStep::CropDefault,
];

pub fn decode(bytes: Vec<u8>) -> Result<Decoded, DecodeError> {
    let source = RawSource::new_from_shared_vec(Arc::new(bytes));
    let params = RawDecodeParams { image_index: 0 };
    // The sensor data and the camera's JPEG each unpack on one core.
    let (raw, camera) = std::thread::scope(|scope| {
        let camera = scope.spawn(|| threads::run(|| camera_preview(&source, &params)));
        (
            threads::run(|| rawler::decode(&source, &params)).map_err(invalid),
            camera.join().unwrap_or_default(),
        )
    });
    let raw = raw?;
    let orientation = orientation(raw.orientation);
    let linear = develop(raw)?;
    let curves = camera
        .and_then(|camera| threads::run(|| matched_curves(&linear.sample, &camera)))
        .unwrap_or_else(|| std::array::from_fn(|_| ToneCurve::standard()));
    let (width, height) = (linear.width as u32, linear.height as u32);
    let image = RgbaImage::from_raw(width, height, threads::run(|| linear.encode(&curves)))
        .ok_or_else(|| DecodeError::Invalid("developed image has an unexpected size".into()))?;
    let mut image = DynamicImage::ImageRgba8(image);
    image.apply_orientation(orientation);
    Ok(Decoded {
        frames: vec![to_frame(image)],
    })
}

fn invalid(error: rawler::RawlerError) -> DecodeError {
    DecodeError::Invalid(error.to_string())
}

/// A developed picture in linear light. Sixteen bits per channel hold it in
/// half the memory of floats and index straight into the encoding table.
struct Linear {
    width: usize,
    height: usize,
    pixels: Vec<[u16; 3]>,
    /// Every nth pixel before rounding, for the histograms.
    sample: Vec<[f32; 3]>,
}

impl Linear {
    /// The pixels as sRGB bytes with a curve applied to each channel.
    fn encode(&self, curves: &[ToneCurve; 3]) -> Vec<u8> {
        let tables: Vec<Vec<u8>> = curves
            .par_iter()
            .map(|curve| {
                (0..=u16::MAX)
                    .map(|value| {
                        let linear = f32::from(value) / f32::from(u16::MAX);
                        (curve.at(srgb_encode(linear)) * 255.0 + 0.5) as u8
                    })
                    .collect()
            })
            .collect();
        let [red, green, blue]: [&[u8; 1 << 16]; 3] = std::array::from_fn(|channel| {
            tables[channel]
                .as_slice()
                .try_into()
                .expect("a byte for every 16 bit value")
        });
        let mut rgba = vec![0u8; self.pixels.len() * 4];
        let chunk = 1 << 16;
        rgba.par_chunks_mut(chunk * 4)
            .zip(self.pixels.par_chunks(chunk))
            .for_each(|(out, pixels)| {
                for (out, [r, g, b]) in out.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
                    *out = [
                        red[usize::from(*r)],
                        green[usize::from(*g)],
                        blue[usize::from(*b)],
                        255,
                    ];
                }
            });
        rgba
    }
}

fn to_u16(pixel: &[f32; 3]) -> [u16; 3] {
    pixel.map(|value| (value.clamp(0.0, 1.0) * f32::from(u16::MAX) + 0.5) as u16)
}

/// The step between sampled pixels of a picture of `count`.
fn sample_step(count: usize) -> usize {
    (count / SAMPLES).max(1)
}

fn develop(raw: RawImage) -> Result<Linear, DecodeError> {
    if let Some((active, crop)) = band_areas(&raw) {
        return develop_bands(raw, active, crop);
    }
    let (width, height, pixels) = match develop_whole(&raw)? {
        Intermediate::ThreeColor(pixels) => (pixels.width, pixels.height, pixels.data),
        Intermediate::Monochrome(pixels) => (
            pixels.width,
            pixels.height,
            pixels.data.into_iter().map(|value| [value; 3]).collect(),
        ),
        Intermediate::FourColor(_) => {
            return Err(DecodeError::Invalid(
                "four color sensors are not supported".into(),
            ));
        }
    };
    Ok(Linear {
        width,
        height,
        sample: sample(&pixels),
        pixels: threads::run(|| pixels.par_iter().map(to_u16).collect()),
    })
}

fn develop_whole(raw: &RawImage) -> Result<Intermediate, DecodeError> {
    threads::run(|| RawDevelop::new_with(&STEPS).develop_intermediate(raw)).map_err(invalid)
}

/// The usable and the shown part of the sensor, when the picture can be
/// developed in bands: an ordinary red, green and blue Bayer sensor with
/// areas that fit it.
fn band_areas(raw: &RawImage) -> Option<(Rect, Rect)> {
    let RawPhotometricInterpretation::Cfa(config) = &raw.photometric else {
        return None;
    };
    let bayer = config.sensor == SensorType::Bayer
        && config.cfa.is_rgb()
        && (config.cfa.width, config.cfa.height) == (2, 2);
    let samples = match &raw.data {
        RawImageData::Integer(data) => data.len(),
        RawImageData::Float(data) => data.len(),
    };
    if !bayer
        || raw.cpp != 1
        || raw.fuji_rotation_width.is_some()
        || samples != raw.width * raw.height
    {
        return None;
    }
    let whole = Rect::new(Point::new(0, 0), Dim2::new(raw.width, raw.height));
    let active = raw.active_area.unwrap_or(whole);
    let crop = raw.crop_area.unwrap_or(active);
    let within = |inner: &Rect, outer: &Rect| {
        inner.p.x >= outer.p.x
            && inner.p.y >= outer.p.y
            && inner.p.x + inner.d.w <= outer.p.x + outer.d.w
            && inner.p.y + inner.d.h <= outer.p.y + outer.d.h
    };
    let fits = within(&active, &whole)
        && within(&crop, &active)
        && crop.d.w > 0
        && crop.d.h > 0
        // Room for the edges of every band.
        && active.d.w > 2 * BAND_MARGIN
        && active.d.h > 2 * BAND_MARGIN;
    fits.then_some((active, crop))
}

/// Develops the sensor in bands of rows, each as a small RAW image of its
/// own with some rows around it, giving the same pixels as in one piece.
fn develop_bands(mut raw: RawImage, active: Rect, crop: Rect) -> Result<Linear, DecodeError> {
    let data = std::mem::replace(&mut raw.data, RawImageData::Integer(Vec::new()));
    let (width, height) = (crop.d.w, crop.d.h);
    let step = sample_step(width * height);
    let mut pixels = vec![[0u16; 3]; width * height];
    let bands: Vec<_> = pixels
        .chunks_mut(width * BAND_ROWS)
        .enumerate()
        .map(|(index, out)| (index * BAND_ROWS, out))
        .collect();
    let workers = threads::run(rayon::current_num_threads).clamp(1, BANDS_AT_ONCE);
    let count = bands.len();
    let queue = std::sync::Mutex::new(bands.into_iter());
    let next = || queue.lock().ok()?.next();
    let work = || {
        let mut samples = Vec::new();
        while let Some((first, out)) = next() {
            let band = sensor_band(&raw, &data, active, crop, first, out.len() / width);
            let Intermediate::ThreeColor(linear) = develop_whole(&band)? else {
                return Err(DecodeError::Invalid("unexpected sensor colors".into()));
            };
            if linear.data.len() != out.len() {
                return Err(DecodeError::Invalid(
                    "developed image has an unexpected size".into(),
                ));
            }
            for (out, pixel) in out.iter_mut().zip(&linear.data) {
                *out = to_u16(pixel);
            }
            // The first multiple of the step in this band.
            let skip = (step - first * width % step) % step;
            samples.extend(linear.data.iter().skip(skip).step_by(step));
        }
        Ok(samples)
    };
    let samples = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..workers.min(count)).map(|_| scope.spawn(work)).collect();
        threads
            .into_iter()
            .map(|thread| {
                thread
                    .join()
                    .unwrap_or_else(|_| Err(DecodeError::Invalid("development failed".into())))
            })
            .collect::<Result<Vec<Vec<[f32; 3]>>, _>>()
    })?;
    Ok(Linear {
        width,
        height,
        pixels,
        sample: samples.concat(),
    })
}

/// The part of the sensor that rows `first` to `first + rows` of the shown
/// picture are developed from.
fn sensor_band(
    raw: &RawImage,
    data: &RawImageData,
    active: Rect,
    crop: Rect,
    first: usize,
    rows: usize,
) -> RawImage {
    let top = crop.p.y + first;
    // Bands start on an even row, so the color pattern stays as it is.
    let start = top.saturating_sub(BAND_MARGIN).max(active.p.y) & !1;
    let active_end = active.p.y + active.d.h;
    let end = (top + rows + BAND_MARGIN).min(active_end);
    // Rows are rescaled in pairs.
    let data_end = end.next_multiple_of(2).min(raw.height);
    let range = start * raw.width..data_end * raw.width;
    let edge = active.p.y.saturating_sub(start);
    let mut band = raw.clone();
    band.data = match data {
        RawImageData::Integer(data) => RawImageData::Integer(data[range].to_vec()),
        RawImageData::Float(data) => RawImageData::Float(data[range].to_vec()),
    };
    band.height = data_end - start;
    band.active_area = Some(Rect::new(
        Point::new(active.p.x, edge),
        Dim2::new(active.d.w, end - start - edge),
    ));
    band.crop_area = Some(Rect::new(
        Point::new(crop.p.x, top - start),
        Dim2::new(crop.d.w, rows),
    ));
    band
}

/// A curve per channel, each matching the channel's histogram to the
/// camera's: they carry the camera's brightness, contrast and color
/// balance. Measured against the camera JPEGs of sample files, this comes
/// closer than one curve for all channels or a brightness curve alone.
fn matched_curves(raw: &[[f32; 3]], camera: &[[u8; 3]]) -> Option<[ToneCurve; 3]> {
    let curves: Vec<ToneCurve> = (0..3)
        .into_par_iter()
        .map(|channel| {
            ToneCurve::matched_channel(
                raw.iter().map(|pixel| pixel[channel]),
                camera.iter().map(|pixel| pixel[channel]),
            )
        })
        .collect::<Option<_>>()?;
    curves.try_into().ok()
}

/// Every nth pixel, about `SAMPLES` of them.
fn sample<T: Copy>(pixels: &[T]) -> Vec<T> {
    pixels
        .iter()
        .step_by(sample_step(pixels.len()))
        .copied()
        .collect()
}

/// Pixels sampled from the largest JPEG the camera stored with the RAW,
/// without black bars around it.
fn camera_preview(source: &RawSource, params: &RawDecodeParams) -> Option<Vec<[u8; 3]>> {
    let decoder = rawler::get_decoder(source).ok()?;
    let preview = [
        decoder.full_image(source, params),
        decoder.preview_image(source, params),
        decoder.thumbnail_image(source, params),
    ]
    .into_iter()
    .filter_map(|image| image.ok().flatten())
    .max_by_key(|image| u64::from(image.width()) * u64::from(image.height()))?
    .into_rgb8();
    let (left, top, width, height) = without_black_bars(&preview);
    let count = width as usize * height as usize;
    // Tiny thumbnails say little about the curve.
    (count >= 160 * 120).then(|| {
        (0..count)
            .step_by(sample_step(count))
            .map(|index| {
                let (x, y) = (index % width as usize, index / width as usize);
                preview.get_pixel(left + x as u32, top + y as u32).0
            })
            .collect()
    })
}

/// The camera's own JPEG, framed and turned like the developed picture: the
/// smallest with a long side of `target` or more, or else the largest there
/// is. `None` without one of at least `least`.
pub(crate) fn preview(bytes: &[u8], target: u32, least: u32) -> Option<Preview> {
    let source = RawSource::new_from_slice(bytes);
    // Everything about the picture except its pixels.
    let raw = rawler::decode_dummy(&source).ok()?;
    let mut stored: Vec<(&[u8], Info)> = stored_jpegs(bytes)
        .into_iter()
        .filter_map(|jpeg| Some((jpeg, Info::read(jpeg)?)))
        .filter(|(_, info)| info.width.max(info.height) >= least)
        .collect();
    stored.sort_by_key(|(_, info)| u64::from(info.width) * u64::from(info.height));
    let enough = stored.partition_point(|(_, info)| info.width.max(info.height) < target);
    let smaller = stored[..enough].iter().rev();
    let framed = |image| framed_like(image, &raw, least);
    stored[enough..]
        .iter()
        .chain(smaller)
        .find_map(|(jpeg, _)| {
            // The RAW file says how to turn it, not the JPEG.
            let mut info = Info::read(jpeg)?;
            info.orientation = Orientation::NoTransforms;
            let frame = preview::reduced(jpeg, &info, target);
            let frame = frame.or_else(|| crate::jpeg::decode_as(jpeg, info).ok())?;
            framed(RgbaImage::from_raw(
                frame.width,
                frame.height,
                frame.pixels,
            )?)
        })
        .or_else(|| {
            let decoder = rawler::get_decoder(&source).ok()?;
            let params = RawDecodeParams { image_index: 0 };
            let small = decoder.preview_image(&source, &params).ok().flatten();
            small
                .and_then(|image| framed(image.into_rgba8()))
                .or_else(|| {
                    let large = decoder.full_image(&source, &params).ok().flatten()?;
                    framed(large.into_rgba8())
                })
        })
}

/// A camera JPEG trimmed and turned to take the place of the developed
/// picture; `None` if it is too small, or of another shape and would jump.
fn framed_like(image: RgbaImage, raw: &RawImage, least: u32) -> Option<Preview> {
    let whole = Rect::new(Point::new(0, 0), Dim2::new(raw.width, raw.height));
    let area = raw.crop_area.or(raw.active_area).unwrap_or(whole);
    let (left, top, width, height) = without_black_bars(&image);
    let shape = f64::from(width) / f64::from(height) * area.d.h as f64 / area.d.w as f64;
    if !(0.985..1.015).contains(&shape) || width.max(height) < least {
        return None;
    }
    let mut image = DynamicImage::ImageRgba8(image);
    if (width, height) != (image.width(), image.height()) {
        image = image.crop_imm(left, top, width, height);
    }
    image.apply_orientation(orientation(raw.orientation));
    let frame: Frame = to_frame(image);
    let (long, short) = (area.d.w.max(area.d.h) as u32, area.d.w.min(area.d.h) as u32);
    let (width, height) = if frame.width > frame.height {
        (long, short)
    } else {
        (short, long)
    };
    Some(Preview {
        frame,
        width,
        height,
    })
}

/// The JPEG files inside a RAW file: named by the directories of the TIFF
/// based formats, or by the head of a Fujifilm file.
fn stored_jpegs(bytes: &[u8]) -> Vec<&[u8]> {
    if bytes.starts_with(b"FUJIFILM") {
        let word = |at: usize| {
            let word = bytes.get(at..at + 4)?.try_into().ok()?;
            Some(u32::from_be_bytes(word) as usize)
        };
        let jpeg = || slice(bytes, word(84)?, word(88)?);
        return jpeg().into_iter().collect();
    }
    let mut found = Vec::new();
    // Panasonic and Olympus have their own numbers in place of 42.
    let big = match bytes.get(..2) {
        Some(b"II") => false,
        Some(b"MM") => true,
        _ => return found,
    };
    let number = |at: usize, size: usize| {
        let bytes = bytes.get(at..at.checked_add(size)?)?;
        let add = |sum: usize, byte: &u8| sum << 8 | usize::from(*byte);
        Some(if big {
            bytes.iter().fold(0, add)
        } else {
            bytes.iter().rev().fold(0, add)
        })
    };
    let mut directories: Vec<usize> = number(4, 4).into_iter().collect();
    let mut next = 0;
    // Damaged files may name directories in a circle.
    while let Some(&directory) = directories.get(next).filter(|_| next < MOST_DIRECTORIES) {
        next += 1;
        let Some(count) = number(directory, 2) else {
            continue;
        };
        let (mut strip, mut old) = ([None; 2], [None; 2]);
        for index in 0..count {
            let entry = directory + 2 + index * 12;
            let (Some(tag), Some(kind), Some(values)) =
                (number(entry, 2), number(entry + 2, 2), number(entry + 4, 4))
            else {
                break;
            };
            let value = number(entry + 8, if kind == 3 { 2 } else { 4 });
            match tag {
                0x111 if values == 1 => strip[0] = value,
                0x117 if values == 1 => strip[1] = value,
                0x201 => old[0] = value,
                0x202 => old[1] = value,
                // Panasonic keeps the JPEG as the value of its own tag.
                0x2e => found.extend(value.and_then(|at| slice(bytes, at, values))),
                0x14a if values == 1 => directories.extend(value),
                0x14a => directories.extend(
                    (0..values.min(MOST_DIRECTORIES))
                        .filter_map(|index| number(value? + index * 4, 4)),
                ),
                _ => {}
            }
        }
        for place in [strip, old] {
            if let [Some(start), Some(length)] = place {
                found.extend(slice(bytes, start, length));
            }
        }
        directories.extend(number(directory + 2 + count * 12, 4).filter(|next| *next != 0));
    }
    found
}

/// `length` bytes from `start` on, if a JPEG begins there.
fn slice(bytes: &[u8], start: usize, length: usize) -> Option<&[u8]> {
    let bytes = bytes.get(start..start.checked_add(length)?)?;
    bytes.starts_with(&[0xff, 0xd8]).then_some(bytes)
}

/// The picture without rows and columns along the edges that are all but
/// black, which some cameras add to fit a preview to the screen's shape, as
/// left, top, width and height.
fn without_black_bars<P: Pixel<Subpixel = u8>>(
    image: &ImageBuffer<P, Vec<u8>>,
) -> (u32, u32, u32, u32) {
    let dark = |pixel: &P| pixel.to_rgb().0.iter().all(|channel| *channel < 12);
    let (width, height) = image.dimensions();
    let row_dark = |y: u32| (0..width).all(|x| dark(image.get_pixel(x, y)));
    let column_dark =
        |x: u32, top: u32, bottom: u32| (top..bottom).all(|y| dark(image.get_pixel(x, y)));
    let mut top = 0;
    while top < height / 3 && row_dark(top) {
        top += 1;
    }
    let mut bottom = height;
    while bottom > height * 2 / 3 && row_dark(bottom - 1) {
        bottom -= 1;
    }
    let mut left = 0;
    while left < width / 3 && column_dark(left, top, bottom) {
        left += 1;
    }
    let mut right = width;
    while right > width * 2 / 3 && column_dark(right - 1, top, bottom) {
        right -= 1;
    }
    (left, top, right - left, bottom - top)
}

fn orientation(orientation: rawler::Orientation) -> Orientation {
    use rawler::Orientation as Raw;
    match orientation {
        Raw::Normal | Raw::Unknown => Orientation::NoTransforms,
        Raw::HorizontalFlip => Orientation::FlipHorizontal,
        Raw::Rotate180 => Orientation::Rotate180,
        Raw::VerticalFlip => Orientation::FlipVertical,
        Raw::Transpose => Orientation::Rotate90FlipH,
        Raw::Rotate90 => Orientation::Rotate90,
        Raw::Transverse => Orientation::Rotate270FlipH,
        Raw::Rotate270 => Orientation::Rotate270,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garbage_is_an_error() {
        assert!(matches!(
            decode(b"II*\0 not really a raw file".to_vec()),
            Err(DecodeError::Invalid(_))
        ));
    }

    #[test]
    fn matched_curves_take_on_the_camera_color_balance() {
        // A RAW with a blue cast, and a camera JPEG of the same gray ramp
        // rendered neutral: after the curves, the channels agree.
        let raw: Vec<[f32; 3]> = (0..10_000)
            .map(|index| {
                let value = (index % 500) as f32 / 499.0 * 0.8;
                [value * 0.8, value, value * 1.2]
            })
            .collect();
        let camera: Vec<[u8; 3]> = raw
            .iter()
            .map(|pixel| {
                let byte = (srgb_encode(pixel[1]) * 255.0).round() as u8;
                [byte; 3]
            })
            .collect();
        let curves = matched_curves(&raw, &camera).unwrap();
        for pixel in raw.iter().step_by(97) {
            let out = [0, 1, 2].map(|channel| curves[channel].at(srgb_encode(pixel[channel])));
            assert!((out[0] - out[2]).abs() < 0.04, "{out:?} for {pixel:?}");
        }
    }

    /// A sensor with a pattern in every direction.
    fn sensor(width: usize, height: usize, active: Rect, crop: Rect) -> RawImage {
        let mut camera = rawler::decoders::Camera::new();
        camera.cfa = rawler::CFA::new("GBRG");
        let photometric = RawPhotometricInterpretation::Cfa(
            rawler::rawimage::CFAConfig::new_from_camera(&camera),
        );
        let mut state = 7u32;
        let data = (0..width * height)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                200 + (state >> 20) as u16
            })
            .collect();
        let mut raw = RawImage::new(
            camera,
            rawler::pixarray::PixU16::new_with(data, width, height),
            1,
            [2.0, 1.0, 1.5, f32::NAN],
            photometric,
            Some(rawler::rawimage::BlackLevel::new(&[150u16], 1, 1, 1)),
            Some(rawler::rawimage::WhiteLevel::new([4200])),
            false,
        );
        raw.active_area = Some(active);
        raw.crop_area = Some(crop);
        raw
    }

    #[test]
    fn bands_develop_like_the_whole_sensor() {
        let area = |x, y, w, h| Rect::new(Point::new(x, y), Dim2::new(w, h));
        for (active, crop) in [
            (area(0, 0, 90, 301), area(0, 0, 90, 301)),
            (area(5, 7, 80, 290), area(8, 12, 70, 275)),
            (area(4, 2, 80, 299), area(4, 3, 80, 298)),
        ] {
            let raw = sensor(90, 301, active, crop);
            let Intermediate::ThreeColor(whole) = develop_whole(&raw).unwrap() else {
                panic!("three colors expected");
            };
            let whole: Vec<_> = whole.data.iter().map(to_u16).collect();
            let bands = develop_bands(raw, active, crop).unwrap();
            assert_eq!((bands.width, bands.height), (crop.d.w, crop.d.h));
            assert!(bands.pixels == whole, "{active:?} {crop:?}");
        }
    }

    #[test]
    fn stored_jpegs_are_found_and_circles_end() {
        // One directory with a strip and a second directory that is itself.
        let mut file = b"II*\0\x08\0\0\0\x03\0".to_vec();
        for (tag, value) in [(0x111u16, 60u32), (0x117, 4), (0x14a, 8)] {
            file.extend(tag.to_le_bytes());
            file.extend([4, 0, 1, 0, 0, 0]);
            file.extend(value.to_le_bytes());
        }
        file.extend(8u32.to_le_bytes());
        file.resize(60, 0);
        file.extend([0xff, 0xd8, 1, 2]);
        let found = stored_jpegs(&file);
        assert!(!found.is_empty() && found.iter().all(|jpeg| *jpeg == [0xff, 0xd8, 1, 2]));
        for cut in 0..file.len() {
            assert!(stored_jpegs(&file[..cut]).is_empty());
        }
    }

    #[test]
    fn black_bars_are_trimmed() {
        let mut image = image::RgbImage::from_pixel(100, 60, image::Rgb([0, 0, 0]));
        for y in 10..50 {
            for x in 0..100 {
                image.put_pixel(x, y, image::Rgb([200, 120, 40]));
            }
        }
        assert_eq!(without_black_bars(&image), (0, 10, 100, 40));
    }
}
