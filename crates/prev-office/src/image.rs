//! Picture files as PDF image objects, decoded only when they must be.
//!
//! JPEG and plain PNG data goes into the PDF as it is: the viewer's PDF
//! engine decodes it when the page is drawn, and only if it is drawn.

use std::io::{Cursor, Read};

use image::{DynamicImage, ImageDecoder};

use crate::emf;

/// Pictures larger than this are refused instead of filling memory.
const MAX_PIXELS: u64 = 64 * 1024 * 1024;
/// What a gzip wrapped picture may grow to.
const MAX_UNPACKED: u64 = 128 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Space {
    Gray,
    Rgb,
    Cmyk,
    /// Sample values index these RGB triples.
    Indexed(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Data {
    /// Rows of samples, no filter.
    Samples(Vec<u8>),
    /// A JPEG file.
    Dct(Vec<u8>),
    /// The joined IDAT data of a PNG: zlib with a PNG predictor per row.
    Png { idat: Vec<u8>, colors: u8 },
}

/// A picture ready to be written as an image XObject.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Embedded {
    pub width: u32,
    pub height: u32,
    pub space: Space,
    pub bits: u8,
    pub data: Data,
    /// The Decode array is flipped, for the inverted CMYK Adobe writes.
    pub inverted: bool,
    /// One byte of opacity per pixel.
    pub alpha: Option<Vec<u8>>,
}

/// Reads whatever picture format `bytes` is; `None` when it is not one that
/// is supported or is damaged.
pub(crate) fn decode(bytes: &[u8]) -> Option<Embedded> {
    decode_depth(bytes, 0)
}

fn decode_depth(bytes: &[u8], depth: u8) -> Option<Embedded> {
    match bytes {
        [0xFF, 0xD8, ..] => jpeg(bytes).or_else(|| raster(bytes)),
        [0x89, b'P', b'N', b'G', ..] => png(bytes).or_else(|| raster(bytes)),
        [0x1F, 0x8B, ..] if depth == 0 => {
            let unpacked = gunzip(bytes)?;
            decode_depth(&unpacked, 1)
        }
        _ if emf::is_emf(bytes) => emf::decode(bytes),
        [b'G', b'I', b'F', ..]
        | [b'B', b'M', ..]
        | [b'I', b'I', 42, 0, ..]
        | [b'M', b'M', 0, 42, ..] => raster(bytes),
        _ => None,
    }
}

/// The unpacked data when `bytes` is gzip, `Some(None)` when it is not, and
/// `None` when it is damaged or too large.
pub(crate) fn gunzip_if_packed(bytes: &[u8]) -> Option<Option<Vec<u8>>> {
    match bytes {
        [0x1F, 0x8B, ..] => gunzip(bytes).map(Some),
        _ => Some(None),
    }
}

fn gunzip(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .take(MAX_UNPACKED)
        .read_to_end(&mut out)
        .ok()?;
    Some(out)
}

fn be16(bytes: &[u8], at: usize) -> Option<u32> {
    let pair = bytes.get(at..at.checked_add(2)?)?;
    Some(u32::from(pair[0]) << 8 | u32::from(pair[1]))
}

fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    let quad = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([quad[0], quad[1], quad[2], quad[3]]))
}

fn within_limit(width: u32, height: u32) -> bool {
    width > 0 && height > 0 && u64::from(width) * u64::from(height) <= MAX_PIXELS
}

/// Size and components from the frame header, and whether Adobe made it.
fn jpeg_header(bytes: &[u8]) -> Option<(u32, u32, u8, bool)> {
    let mut at = 2;
    let mut adobe = false;
    loop {
        while *bytes.get(at)? != 0xFF {
            at += 1;
        }
        while *bytes.get(at)? == 0xFF {
            at += 1;
        }
        let marker = *bytes.get(at)?;
        at += 1;
        match marker {
            0x00 | 0x01 | 0xD0..=0xD8 => continue,
            0xD9 | 0xDA => return None,
            _ => {}
        }
        let length = be16(bytes, at)? as usize;
        let segment = bytes.get(at + 2..at.checked_add(length)?)?;
        match marker {
            0xEE if segment.starts_with(b"Adobe") => adobe = true,
            // Baseline, extended sequential and progressive, 8 bits.
            0xC0..=0xC2 => {
                let [precision, h1, h2, w1, w2, components, ..] = *segment else {
                    return None;
                };
                if precision != 8 {
                    return None;
                }
                let height = u32::from(h1) << 8 | u32::from(h2);
                let width = u32::from(w1) << 8 | u32::from(w2);
                return Some((width, height, components, adobe));
            }
            // Lossless, arithmetic coded and hierarchical files.
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return None,
            _ => {}
        }
        at += length;
    }
}

fn jpeg(bytes: &[u8]) -> Option<Embedded> {
    let (width, height, components, adobe) = jpeg_header(bytes)?;
    if !within_limit(width, height) {
        return None;
    }
    let (space, inverted) = match components {
        1 => (Space::Gray, false),
        3 => (Space::Rgb, false),
        4 => (Space::Cmyk, adobe),
        _ => return None,
    };
    Some(Embedded {
        width,
        height,
        space,
        bits: 8,
        data: Data::Dct(bytes.to_vec()),
        inverted,
        alpha: None,
    })
}

struct Chunks<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Iterator for Chunks<'a> {
    type Item = ([u8; 4], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let length = be32(self.bytes, self.at)? as usize;
        let kind = self.bytes.get(self.at + 4..self.at + 8)?;
        let start = self.at + 8;
        let data = self.bytes.get(start..start.checked_add(length)?)?;
        self.at = start.checked_add(length)?.checked_add(4)?;
        Some(([kind[0], kind[1], kind[2], kind[3]], data))
    }
}

/// Plain PNGs, without transparency or interlacing, whose pixel data the PDF
/// can read as it is. `None` for the rest; they go through `raster`.
fn png(bytes: &[u8]) -> Option<Embedded> {
    let chunks = Chunks { bytes, at: 8 };
    let mut header = None;
    let mut palette: &[u8] = &[];
    let mut idat = Vec::new();
    for (kind, data) in chunks {
        match &kind {
            b"IHDR" => header = Some(data),
            b"PLTE" => palette = data,
            // Any transparency needs a mask; let the decoder do it.
            b"tRNS" => return None,
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
    }
    let header = header?;
    let width = be32(header, 0)?;
    let height = be32(header, 4)?;
    let bits = *header.get(8)?;
    let (color_type, interlace) = (*header.get(9)?, *header.get(12)?);
    if interlace != 0 || idat.is_empty() || !within_limit(width, height) {
        return None;
    }
    let (space, colors) = match (color_type, bits) {
        (0, 1 | 2 | 4 | 8 | 16) => (Space::Gray, 1),
        (2, 8 | 16) => (Space::Rgb, 3),
        (3, 1 | 2 | 4 | 8) => {
            let count = (palette.len() / 3).min(1 << bits);
            if count == 0 {
                return None;
            }
            (Space::Indexed(palette[..count * 3].to_vec()), 1)
        }
        _ => return None,
    };
    Some(Embedded {
        width,
        height,
        space,
        bits,
        data: Data::Png { idat, colors },
        inverted: false,
        alpha: None,
    })
}

/// Any format the `image` crate reads, as 8 bit samples.
fn raster(bytes: &[u8]) -> Option<Embedded> {
    let reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let decoder = reader.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    if !within_limit(width, height) {
        return None;
    }
    let decoded = DynamicImage::from_decoder(decoder).ok()?;
    Some(from_dynamic(decoded))
}

fn from_dynamic(decoded: DynamicImage) -> Embedded {
    let (width, height) = (decoded.width(), decoded.height());
    let (space, samples, alpha) = if decoded.color().has_alpha() {
        split_alpha(decoded.into_rgba8().into_raw())
    } else {
        let rgb = decoded.into_rgb8().into_raw();
        let (space, samples) = shrink_gray(rgb);
        (space, samples, None)
    };
    Embedded {
        width,
        height,
        space,
        bits: 8,
        data: Data::Samples(samples),
        inverted: false,
        alpha,
    }
}

/// RGB samples as gray when every pixel is.
fn shrink_gray(rgb: Vec<u8>) -> (Space, Vec<u8>) {
    let gray = rgb
        .as_chunks::<3>()
        .0
        .iter()
        .all(|p| p[0] == p[1] && p[1] == p[2]);
    if gray {
        (
            Space::Gray,
            rgb.as_chunks::<3>().0.iter().map(|p| p[0]).collect(),
        )
    } else {
        (Space::Rgb, rgb)
    }
}

/// RGBA into color samples and a mask, which is `None` when all is opaque.
fn split_alpha(rgba: Vec<u8>) -> (Space, Vec<u8>, Option<Vec<u8>>) {
    let mut rgb = Vec::with_capacity(rgba.len() / 4 * 3);
    let mut alpha = Vec::with_capacity(rgba.len() / 4);
    let mut opaque = true;
    for pixel in rgba.as_chunks::<4>().0.iter() {
        rgb.extend_from_slice(&pixel[..3]);
        alpha.push(pixel[3]);
        opaque &= pixel[3] == 255;
    }
    let (space, samples) = shrink_gray(rgb);
    (space, samples, (!opaque).then_some(alpha))
}

impl Embedded {
    /// Image dictionary entries up to and including the filter, for a stream
    /// that holds `self.data` in whatever form it has.
    pub(crate) fn dictionary(&self, alpha_object: Option<u32>) -> Vec<u8> {
        let mut out = Vec::with_capacity(160);
        out.extend_from_slice(b"/Type /XObject /Subtype /Image /Width ");
        push_int(&mut out, u64::from(self.width));
        out.extend_from_slice(b" /Height ");
        push_int(&mut out, u64::from(self.height));
        out.extend_from_slice(b" /ColorSpace ");
        match &self.space {
            Space::Gray => out.extend_from_slice(b"/DeviceGray"),
            Space::Rgb => out.extend_from_slice(b"/DeviceRGB"),
            Space::Cmyk => out.extend_from_slice(b"/DeviceCMYK"),
            Space::Indexed(palette) => {
                out.extend_from_slice(b"[/Indexed /DeviceRGB ");
                push_int(&mut out, (palette.len() / 3).saturating_sub(1) as u64);
                out.extend_from_slice(b" <");
                for byte in palette {
                    out.extend_from_slice(&hex(*byte));
                }
                out.extend_from_slice(b">]");
            }
        }
        out.extend_from_slice(b" /BitsPerComponent ");
        push_int(&mut out, u64::from(self.bits));
        if self.inverted {
            out.extend_from_slice(b" /Decode [1 0 1 0 1 0 1 0]");
        }
        if let Some(object) = alpha_object {
            out.extend_from_slice(b" /SMask ");
            push_int(&mut out, u64::from(object));
            out.extend_from_slice(b" 0 R");
        }
        match &self.data {
            Data::Samples(_) => {}
            Data::Dct(_) => out.extend_from_slice(b" /Filter /DCTDecode"),
            Data::Png { colors, .. } => {
                out.extend_from_slice(
                    b" /Filter /FlateDecode /DecodeParms << /Predictor 15 /Colors ",
                );
                push_int(&mut out, u64::from(*colors));
                out.extend_from_slice(b" /BitsPerComponent ");
                push_int(&mut out, u64::from(self.bits));
                out.extend_from_slice(b" /Columns ");
                push_int(&mut out, u64::from(self.width));
                out.extend_from_slice(b" >>");
            }
        }
        out
    }

    /// The mask as a picture of its own.
    pub(crate) fn alpha_picture(&self) -> Option<Embedded> {
        Some(Embedded {
            width: self.width,
            height: self.height,
            space: Space::Gray,
            bits: 8,
            data: Data::Samples(self.alpha.clone()?),
            inverted: false,
            alpha: None,
        })
    }

    /// Whether the data is raw samples that deflating can shrink.
    pub(crate) fn is_raw(&self) -> bool {
        matches!(self.data, Data::Samples(_))
    }

    pub(crate) fn payload(&self) -> &[u8] {
        match &self.data {
            Data::Samples(bytes) | Data::Dct(bytes) => bytes,
            Data::Png { idat, .. } => idat,
        }
    }
}

fn hex(byte: u8) -> [u8; 2] {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    [
        DIGITS[usize::from(byte >> 4)],
        DIGITS[usize::from(byte & 15)],
    ]
}

pub(crate) fn push_int(out: &mut Vec<u8>, mut value: u64) {
    let mut digits = [0u8; 20];
    let mut at = digits.len();
    loop {
        at -= 1;
        digits[at] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    out.extend_from_slice(&digits[at..]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        out.extend_from_slice(&[0; 4]);
    }

    fn png_bytes(color_type: u8, bits: u8, interlace: u8, extra: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut header = Vec::new();
        header.extend_from_slice(&3u32.to_be_bytes());
        header.extend_from_slice(&2u32.to_be_bytes());
        header.extend_from_slice(&[bits, color_type, 0, 0, interlace]);
        chunk(&mut out, b"IHDR", &header);
        for (kind, data) in extra {
            chunk(&mut out, kind, data);
        }
        chunk(&mut out, b"IDAT", b"abc");
        chunk(&mut out, b"IDAT", b"def");
        chunk(&mut out, b"IEND", b"");
        out
    }

    #[test]
    fn plain_png_passes_through_joined() {
        let bytes = png_bytes(2, 8, 0, &[]);
        let picture = decode(&bytes).expect("png");
        assert_eq!((picture.width, picture.height), (3, 2));
        assert_eq!(picture.space, Space::Rgb);
        assert_eq!(picture.payload(), b"abcdef");
        let dict = String::from_utf8(picture.dictionary(None)).unwrap();
        assert!(dict.contains("/Predictor 15 /Colors 3 /BitsPerComponent 8 /Columns 3"));
    }

    #[test]
    fn palette_png_becomes_indexed() {
        let bytes = png_bytes(3, 2, 0, &[(b"PLTE", &[1, 2, 3, 4, 5, 6])]);
        let picture = decode(&bytes).expect("png");
        let dict = String::from_utf8(picture.dictionary(None)).unwrap();
        assert!(dict.contains("[/Indexed /DeviceRGB 1 <010203040506>]"));
    }

    #[test]
    fn transparent_or_interlaced_png_is_not_passed_through() {
        assert!(png(&png_bytes(2, 8, 0, &[(b"tRNS", &[0; 6])])).is_none());
        assert!(png(&png_bytes(2, 8, 1, &[])).is_none());
        assert!(png(&png_bytes(6, 8, 0, &[])).is_none());
    }

    #[test]
    fn jpeg_is_embedded_untouched() {
        let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xEE, 0, 14];
        bytes.extend_from_slice(b"Adobe\0\0\0\0\0\0\0");
        bytes.extend_from_slice(&[0xFF, 0xC0, 0, 17, 8, 0, 20, 0, 30, 4]);
        bytes.extend_from_slice(&[1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0, 4, 0x11, 0]);
        bytes.extend_from_slice(&[0xFF, 0xDA, 0, 2, 9, 9]);
        let picture = decode(&bytes).expect("jpeg");
        assert_eq!((picture.width, picture.height), (30, 20));
        assert_eq!(picture.space, Space::Cmyk);
        assert!(picture.inverted);
        assert_eq!(picture.payload(), &bytes[..]);
    }

    #[test]
    fn arithmetic_coded_jpeg_is_refused() {
        let bytes = [0xFF, 0xD8, 0xFF, 0xC9, 0, 11, 8, 0, 1, 0, 1, 1, 1, 0x11, 0];
        assert!(jpeg_header(&bytes).is_none());
    }

    #[test]
    fn truncated_files_do_not_panic() {
        assert!(decode(&[0xFF, 0xD8, 0xFF]).is_none());
        assert!(decode(b"\x89PNG\r\n\x1a\n\0\0").is_none());
        assert!(decode(b"BM").is_none());
        assert!(decode(b"").is_none());
    }

    #[test]
    fn mask_is_dropped_when_opaque_and_gray_is_detected() {
        let (space, samples, alpha) = split_alpha(vec![5, 5, 5, 255, 9, 9, 9, 255]);
        assert_eq!((space, samples, alpha), (Space::Gray, vec![5, 9], None));
        let (space, samples, alpha) = split_alpha(vec![5, 5, 5, 255, 9, 8, 9, 7]);
        assert_eq!(space, Space::Rgb);
        assert_eq!(samples.len(), 6);
        assert_eq!(alpha, Some(vec![255, 7]));
    }
}
