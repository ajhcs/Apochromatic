//! PNG on every processor core. The picture is cut into bands of rows, each
//! filtered and compressed on its own, and the compressed bands are joined
//! into the one zlib stream a PNG holds. The compressor is the one the
//! `png` crate uses at its fast setting; it never refers back to earlier
//! rows, so cutting costs a few dozen bytes per band.

use std::sync::OnceLock;

use fdeflate::Compressor;
use rayon::prelude::*;

/// Uncompressed bytes per band: enough to make the join free, small enough
/// to keep all cores busy to the end.
const BAND_BYTES: usize = 1 << 20;
/// What fdeflate writes around the data: the zlib header with its Huffman
/// tables, and the end mark, in bits.
const HEADER_BITS: usize = 53 * 8 + 5;
const END_BITS: usize = 12;
/// An empty stored block after its three bit header, which brings a deflate
/// stream back to a whole byte.
const STORED_EMPTY: [u8; 4] = [0, 0, 0xff, 0xff];
const ADLER: u32 = 65_521;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Channels {
    Gray = 1,
    Rgb = 3,
    Rgba = 4,
}

struct Band {
    /// A deflate stream: the first band's starts with the zlib header, and
    /// all but the last end with a block that more can follow.
    deflate: Vec<u8>,
    adler: u32,
    length: usize,
}

/// `rgba` as a PNG of the given channels, or `None` when it would come out
/// larger than uncompressed or the bands cannot be joined; the caller then
/// uses the plain encoder.
pub(crate) fn encode(width: u32, height: u32, rgba: &[u8], channels: Channels) -> Option<Vec<u8>> {
    let trailing = *trailing_zeros()?;
    let stride = width as usize * 4;
    let line = width as usize * channels as usize + 1;
    if stride == 0 || rgba.len() != stride * height as usize {
        return None;
    }
    let rows = (BAND_BYTES / line).max(1);
    let count = (height as usize).div_ceil(rows);
    let encode_band = |scratch: &mut Filters, index: usize| {
        let start = index * rows;
        let end = (start + rows).min(height as usize);
        let previous = start
            .checked_sub(1)
            .map(|row| &rgba[row * stride..start * stride]);
        filter(
            scratch,
            &rgba[start * stride..end * stride],
            previous,
            channels,
            stride,
        );
        band(&scratch.out, index == 0, index + 1 == count, trailing)
    };
    // One band has no independent work to schedule.
    let bands: Vec<Band> = if count == 1 {
        vec![encode_band(&mut Filters::default(), 0)?]
    } else {
        crate::threads::run(|| {
            (0..count)
                .into_par_iter()
                .map_init(Filters::default, encode_band)
                .collect::<Option<_>>()
        })?
    };
    let size: usize = bands.iter().map(|band| band.deflate.len() + 12).sum();
    if size > line * height as usize {
        return None;
    }
    let adler = bands.iter().fold(1, |adler, band| {
        joined_adler(adler, band.adler, band.length)
    });
    let mut out = Vec::with_capacity(size + 80);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut header = [0; 13];
    header[..4].copy_from_slice(&width.to_be_bytes());
    header[4..8].copy_from_slice(&height.to_be_bytes());
    header[8] = 8;
    header[9] = match channels {
        Channels::Gray => 0,
        Channels::Rgb => 2,
        Channels::Rgba => 6,
    };
    chunk(&mut out, b"IHDR", &header);
    for band in bands {
        chunk(&mut out, b"IDAT", &band.deflate);
    }
    chunk(&mut out, b"IDAT", &adler.to_be_bytes());
    chunk(&mut out, b"IEND", &[]);
    Some(out)
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32fast::hash(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn compress(data: &[u8]) -> Option<Vec<u8>> {
    let mut compressor = Compressor::new(Vec::with_capacity(data.len() / 2 + 64)).ok()?;
    compressor.write_data(data).ok()?;
    compressor.finish().ok()
}

/// How many bits a stream of `bytes` holds up to its last one bit.
fn last_one(bytes: &[u8]) -> Option<usize> {
    let last = bytes.iter().rposition(|byte| *byte != 0)?;
    Some(last * 8 + 8 - bytes[last].leading_zeros() as usize)
}

/// Compresses a band and makes its stream one that can be joined.
fn band(data: &[u8], first: bool, last: bool, trailing: usize) -> Option<Band> {
    let mut deflate = compress(data)?;
    let adler = u32::from_be_bytes(*deflate.last_chunk::<4>()?);
    deflate.truncate(deflate.len() - 4);
    if !last {
        // The block is no longer the final one, and an empty stored block
        // after it fills up the last byte.
        deflate[2] &= !1;
        let bits = last_one(&deflate)? + trailing;
        deflate.resize((bits + 3).div_ceil(8), 0);
        deflate.extend_from_slice(&STORED_EMPTY);
    }
    if !first {
        deflate.drain(..2);
    }
    Some(Band {
        deflate,
        adler,
        length: data.len(),
    })
}

/// The zero bits at the end of fdeflate's end mark, which the output alone
/// does not tell from padding. `None` when this fdeflate writes streams the
/// joining does not fit, found by joining and reading a small sample.
fn trailing_zeros() -> Option<&'static usize> {
    static TRAILING: OnceLock<Option<usize>> = OnceLock::new();
    TRAILING
        .get_or_init(|| {
            let empty = compress(&[])?;
            let last = last_one(empty.get(..empty.len().checked_sub(4)?)?)?;
            let trailing = (HEADER_BITS + END_BITS).checked_sub(last)?;
            // Eight lengths, so the end mark meets every bit of a byte.
            let sample: Vec<Vec<u8>> = (0..8).map(|len| vec![1; len]).collect();
            let mut joined = Vec::new();
            let mut adler = 1;
            for (index, data) in sample.iter().enumerate() {
                let band = band(data, index == 0, index == 7, trailing)?;
                joined.extend(band.deflate);
                adler = joined_adler(adler, band.adler, band.length);
            }
            joined.extend(adler.to_be_bytes());
            let read = fdeflate::decompress_to_vec(&joined).ok()?;
            (read == sample.concat()).then_some(trailing)
        })
        .as_ref()
}

/// The checksum of two pieces from the checksum of each, as zlib's
/// adler32_combine; `length` is the second piece's.
fn joined_adler(first: u32, second: u32, length: usize) -> u32 {
    let length = (length % ADLER as usize) as u32;
    let (a1, b1) = (first & 0xffff, first >> 16);
    let (a2, b2) = (second & 0xffff, second >> 16);
    let a = (a1 + a2 + ADLER - 1) % ADLER;
    let moved = u64::from(length) * u64::from(a1 + ADLER - 1) % u64::from(ADLER);
    let b = (b1 + b2 + moved as u32) % ADLER;
    (b << 16) | a
}

/// Copies a row of RGBA into `line`, which starts with `lead` zero bytes
/// standing for the pixel left of the row.
fn unpack(rgba: &[u8], channels: Channels, line: &mut [u8], lead: usize) {
    let line = &mut line[lead..];
    let pixels = rgba.as_chunks::<4>().0;
    match channels {
        Channels::Rgba => line.copy_from_slice(rgba),
        Channels::Rgb => {
            for (out, pixel) in line.as_chunks_mut::<3>().0.iter_mut().zip(pixels) {
                *out = [pixel[0], pixel[1], pixel[2]];
            }
        }
        Channels::Gray => {
            for (out, pixel) in line.iter_mut().zip(pixels) {
                *out = pixel[0];
            }
        }
    }
}

fn paeth(left: u8, up: u8, corner: u8) -> u8 {
    let (a, b, c) = (i16::from(left), i16::from(up), i16::from(corner));
    let (pa, pb, pc) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
    let other = if pb <= pc { b } else { c };
    (if pa <= pb && pa <= pc { a } else { other }) as u8
}

#[derive(Default)]
struct Filters {
    up: Vec<u8>,
    row: Vec<u8>,
    best: Vec<u8>,
    candidate: Vec<u8>,
    out: Vec<u8>,
}

/// Filters rows of RGBA, choosing for each row the filter whose output is
/// smallest in absolute value, as the `png` crate's adaptive filter does.
fn filter(
    scratch: &mut Filters,
    rgba: &[u8],
    previous: Option<&[u8]>,
    channels: Channels,
    stride: usize,
) {
    let Filters {
        up,
        row,
        best,
        candidate,
        out,
    } = scratch;
    let lead = channels as usize;
    let length = stride / 4 * lead;
    up.resize(lead + length, 0);
    row.resize(lead + length, 0);
    up[..lead].fill(0);
    row[..lead].fill(0);
    if let Some(previous) = previous {
        unpack(previous, channels, up, lead);
    } else {
        up[lead..].fill(0);
    }
    best.resize(length, 0);
    candidate.resize(length, 0);
    out.clear();
    out.reserve((length + 1) * (rgba.len() / stride));
    for pixels in rgba.chunks_exact(stride) {
        unpack(pixels, channels, row, lead);
        let mut winner = (u64::MAX, 0);
        for kind in 0..5 {
            let output = &mut candidate[..length];
            // Slices of one length let the compiler drop the bounds checks.
            let (x, a) = (&row[lead..][..length], &row[..length]);
            let (b, c) = (&up[lead..][..length], &up[..length]);
            match kind {
                0 => output.copy_from_slice(x),
                1 => (0..length).for_each(|i| output[i] = x[i].wrapping_sub(a[i])),
                2 => (0..length).for_each(|i| output[i] = x[i].wrapping_sub(b[i])),
                3 => (0..length).for_each(|i| {
                    let average = (u16::from(a[i]) + u16::from(b[i])) / 2;
                    output[i] = x[i].wrapping_sub(average as u8);
                }),
                _ => {
                    (0..length).for_each(|i| output[i] = x[i].wrapping_sub(paeth(a[i], b[i], c[i])))
                }
            }
            let cost: u64 = output
                .chunks(128)
                .map(|part| {
                    let sum: u16 = part
                        .iter()
                        .map(|byte| u16::from((*byte as i8).unsigned_abs()))
                        .sum();
                    u64::from(sum)
                })
                .sum();
            if cost < winner.0 {
                winner = (cost, kind);
                std::mem::swap(best, candidate);
            }
        }
        out.push(winner.1);
        out.extend_from_slice(best);
        std::mem::swap(up, row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noise over a gradient, so no two bands end on the same bit.
    fn picture(width: u32, height: u32, alpha: bool) -> Vec<u8> {
        let mut seed = 7u32;
        (0..width * height)
            .flat_map(|index| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let noise = (seed >> 16) as u8 & 15;
                let shade = (index / width) as u8;
                let opacity = if alpha { shade | 1 } else { 255 };
                [shade.wrapping_add(noise), noise, shade, opacity]
            })
            .collect()
    }

    #[test]
    fn reused_filter_storage_matches_fresh_storage() {
        let mut shared = Filters::default();
        for (width, channels) in [
            (613, Channels::Rgba),
            (221, Channels::Gray),
            (989, Channels::Rgb),
        ] {
            let data = picture(width, 37, true);
            let stride = width as usize * 4;
            let (first, rest) = data.split_at(stride);
            for previous in [Some(first), None] {
                filter(&mut shared, rest, previous, channels, stride);
                let mut fresh = Filters::default();
                filter(&mut fresh, rest, previous, channels, stride);
                assert_eq!(shared.out, fresh.out);
            }
        }
    }

    #[test]
    fn joined_bands_are_one_valid_stream() {
        for (channels, alpha) in [(Channels::Rgba, true), (Channels::Rgb, false)] {
            // Several bands, and a last one shorter than the others.
            let (width, height) = (701, 1203);
            let rgba = picture(width, height, alpha);
            let png = encode(width, height, &rgba, channels).unwrap();
            // The reader checks chunk checksums; the zlib stream is checked
            // on its own, because PNG readers may skip its checksum.
            let back = image::load_from_memory(&png).unwrap();
            assert_eq!(back.color().has_alpha(), alpha);
            assert_eq!(back.into_rgba8().as_raw(), &rgba);
            let mut stream = Vec::new();
            let mut at = 8;
            let mut parts = 0;
            while at < png.len() {
                let length = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
                if &png[at + 4..at + 8] == b"IDAT" {
                    stream.extend_from_slice(&png[at + 8..at + 8 + length]);
                    parts += 1;
                }
                at += length + 12;
            }
            assert!(parts > 3, "{parts} parts");
            let mut lines = Vec::new();
            std::io::Read::read_to_end(
                &mut flate2::read::ZlibDecoder::new(stream.as_slice()),
                &mut lines,
            )
            .unwrap();
            let line = width as usize * channels as usize + 1;
            assert_eq!(lines.len(), line * height as usize);
        }
    }

    #[test]
    fn joining_works_with_this_fdeflate() {
        assert!(trailing_zeros().is_some());
    }

    #[test]
    fn checksums_combine() {
        let data: Vec<u8> = (0..200_000u32).map(|value| (value * 7) as u8).collect();
        let adler = |data: &[u8]| {
            let stream = compress(data).unwrap();
            u32::from_be_bytes(stream[stream.len() - 4..].try_into().unwrap())
        };
        for cut in [0, 1, 65_521, 131_042, 200_000] {
            let (head, tail) = data.split_at(cut);
            assert_eq!(
                joined_adler(adler(head), adler(tail), tail.len()),
                adler(&data)
            );
        }
    }

    #[test]
    fn noise_is_left_to_the_plain_encoder() {
        let mut seed = 1u32;
        let rgba: Vec<u8> = (0..64 * 64 * 4)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (seed >> 16) as u8
            })
            .collect();
        assert!(encode(64, 64, &rgba, Channels::Rgba).is_none());
    }
}
