//! Enhanced metafiles that only hold a bitmap. Office writes many of these:
//! a header, one StretchDIBits record and the end. Drawn ones, with lines
//! and text, are not read and give `None`.

use crate::image::{self, Data, Embedded, Space};

const EMR_HEADER: u32 = 1;
const EMR_EOF: u32 = 14;
const EMR_STRETCHDIBITS: u32 = 81;
/// Records that set up state and draw nothing.
const QUIET: &[u32] = &[9, 10, 11, 12, 16, 17, 18, 19, 21, 22, 33, 34, 98, 115, 70];
const MAX_RECORDS: usize = 64;

fn le32(bytes: &[u8], at: usize) -> Option<u32> {
    let quad = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([quad[0], quad[1], quad[2], quad[3]]))
}

fn le16(bytes: &[u8], at: usize) -> Option<u16> {
    let pair = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([pair[0], pair[1]]))
}

fn le32i(bytes: &[u8], at: usize) -> Option<i32> {
    le32(bytes, at).map(|value| value as i32)
}

pub(crate) fn is_emf(bytes: &[u8]) -> bool {
    le32(bytes, 0) == Some(EMR_HEADER) && bytes.get(40..44) == Some(b" EMF")
}

/// The bitmap of a metafile made of nothing else.
pub(crate) fn decode(bytes: &[u8]) -> Option<Embedded> {
    let mut at = 0usize;
    let mut bitmap = None;
    for _ in 0..MAX_RECORDS {
        let kind = le32(bytes, at)?;
        let size = le32(bytes, at + 4)? as usize;
        if size < 8 || !size.is_multiple_of(4) {
            return None;
        }
        let record = bytes.get(at..at.checked_add(size)?)?;
        match kind {
            EMR_HEADER => {}
            EMR_EOF => return bitmap,
            EMR_STRETCHDIBITS if bitmap.is_none() => bitmap = Some(stretch_dibits(record)?),
            kind if QUIET.contains(&kind) => {}
            _ => return None,
        }
        at += size;
    }
    None
}

/// `record` is a whole EMR_STRETCHDIBITS.
fn stretch_dibits(record: &[u8]) -> Option<Embedded> {
    let source = [32, 36, 40, 44].map(|at| le32i(record, at));
    let [Some(x), Some(y), Some(width), Some(height)] = source else {
        return None;
    };
    let info = le32(record, 48)? as usize;
    let info_size = le32(record, 52)? as usize;
    let bits = le32(record, 56)? as usize;
    let bits_size = le32(record, 60)? as usize;
    let header = record.get(info..info.checked_add(info_size)?)?;
    let pixels = record.get(bits..bits.checked_add(bits_size)?)?;
    let crop = (
        x.max(0) as u32,
        y.max(0) as u32,
        width.max(0) as u32,
        height.max(0) as u32,
    );
    dib(header, pixels, crop)
}

/// A device independent bitmap: header, palette, and rows from the bottom
/// unless the height is negative. `crop` is x, y, width, height of the part
/// wanted, in rows from the top; zero size means all of it.
fn dib(header: &[u8], pixels: &[u8], crop: (u32, u32, u32, u32)) -> Option<Embedded> {
    let header_size = le32(header, 0)? as usize;
    if header_size < 40 {
        return None;
    }
    let width = le32i(header, 4)?;
    let raw_height = le32i(header, 8)?;
    let bit_count = le16(header, 14)?;
    let compression = le32(header, 16)?;
    let used = le32(header, 32)? as usize;
    match compression {
        // A picture file stored whole.
        4 | 5 => return image::decode(pixels),
        0 => {}
        3 if bit_count == 32 => {}
        _ => return None,
    }
    let top_down = raw_height < 0;
    let (width, height) = (width.unsigned_abs(), raw_height.unsigned_abs());
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 64 * 1024 * 1024 {
        return None;
    }
    let stride = (u64::from(width) * u64::from(bit_count)).div_ceil(32) as usize * 4;
    let needed = stride.checked_mul(height as usize)?;
    if pixels.len() < needed {
        return None;
    }
    let palette = palette(header, header_size, bit_count, used)?;
    let (x, y, crop_width, crop_height) = crop;
    let whole = crop_width == 0 || crop_height == 0;
    let (x, y, out_width, out_height) = if whole {
        (0, 0, width, height)
    } else {
        let x = x.min(width - 1);
        let y = y.min(height - 1);
        (x, y, crop_width.min(width - x), crop_height.min(height - y))
    };
    let mut rgb = Vec::with_capacity(out_width as usize * out_height as usize * 3);
    let mut alpha = Vec::new();
    let mut any_alpha = false;
    let mut indices = Vec::new();
    for row in 0..out_height {
        let from_top = y + row;
        let stored = if top_down {
            from_top
        } else {
            height - 1 - from_top
        };
        let line = pixels.get(stored as usize * stride..)?.get(..stride)?;
        match bit_count {
            24 => {
                for pixel in line[x as usize * 3..]
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .take(out_width as usize)
                {
                    rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
                }
            }
            32 => {
                for pixel in line[x as usize * 4..]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .take(out_width as usize)
                {
                    rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
                    alpha.push(pixel[3]);
                    any_alpha |= pixel[3] != 0;
                }
            }
            1 | 4 | 8 => {
                for column in x..x + out_width {
                    indices.push(index_at(line, column as usize, bit_count));
                }
            }
            _ => return None,
        }
    }
    let (space, samples, bits) = match bit_count {
        1 | 4 | 8 => (Space::Indexed(palette), indices, 8),
        _ => (Space::Rgb, rgb, 8),
    };
    Some(Embedded {
        width: out_width,
        height: out_height,
        space,
        bits,
        data: Data::Samples(samples),
        inverted: false,
        alpha: (bit_count == 32 && any_alpha).then_some(alpha),
    })
}

/// Palette entries as RGB, for bitmaps that have one.
fn palette(header: &[u8], header_size: usize, bit_count: u16, used: usize) -> Option<Vec<u8>> {
    if bit_count > 8 {
        return Some(Vec::new());
    }
    let entries = if used == 0 {
        1usize << bit_count
    } else {
        used.min(256)
    };
    let table = header.get(header_size..header_size.checked_add(entries * 4)?)?;
    Some(
        table
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|entry| [entry[2], entry[1], entry[0]])
            .collect(),
    )
}

fn index_at(line: &[u8], column: usize, bit_count: u16) -> u8 {
    let bits = usize::from(bit_count);
    let byte = line.get(column * bits / 8).copied().unwrap_or(0);
    let shift = 8 - bits - (column * bits) % 8;
    (byte >> shift) & (0xFFu8 >> (8 - bits))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(kind: u32, body: &[u8]) -> Vec<u8> {
        let mut out = kind.to_le_bytes().to_vec();
        out.extend_from_slice(&((body.len() + 8) as u32).to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    fn header_record() -> Vec<u8> {
        let mut body = vec![0u8; 80 - 8];
        body[32..36].copy_from_slice(b" EMF");
        record(EMR_HEADER, &body)
    }

    /// A 2x2 24 bit bitmap, bottom row first: red, green / blue, white.
    fn stretch_record(height: i32) -> Vec<u8> {
        let mut info = vec![0u8; 40];
        info[0..4].copy_from_slice(&40u32.to_le_bytes());
        info[4..8].copy_from_slice(&2i32.to_le_bytes());
        info[8..12].copy_from_slice(&height.to_le_bytes());
        info[14..16].copy_from_slice(&24u16.to_le_bytes());
        let rows: [[u8; 8]; 2] = [
            [255, 0, 0, 0, 255, 0, 0, 0],     // blue, green... as BGR
            [255, 255, 255, 0, 0, 255, 0, 0], // white, red
        ];
        let pixels: Vec<u8> = rows.concat();
        let mut body = vec![0u8; 80 - 8];
        body[32..36].copy_from_slice(&2i32.to_le_bytes());
        body[36..40].copy_from_slice(&2i32.to_le_bytes());
        let info_at = 80u32;
        body[40..44].copy_from_slice(&info_at.to_le_bytes());
        body[44..48].copy_from_slice(&40u32.to_le_bytes());
        body[48..52].copy_from_slice(&(info_at + 40).to_le_bytes());
        body[52..56].copy_from_slice(&(pixels.len() as u32).to_le_bytes());
        body.extend_from_slice(&info);
        body.extend_from_slice(&pixels);
        record(EMR_STRETCHDIBITS, &body)
    }

    fn file(records: &[Vec<u8>]) -> Vec<u8> {
        let mut out = header_record();
        for one in records {
            out.extend_from_slice(one);
        }
        out.extend_from_slice(&record(EMR_EOF, &[0; 12]));
        out
    }

    #[test]
    fn bottom_up_bitmap_is_flipped_to_top_down_rgb() {
        let bytes = file(&[stretch_record(2)]);
        assert!(is_emf(&bytes));
        let picture = decode(&bytes).expect("bitmap");
        assert_eq!((picture.width, picture.height), (2, 2));
        let Data::Samples(samples) = &picture.data else {
            panic!("samples");
        };
        // The stored last row is the top: white, red.
        assert_eq!(samples[..6], [255, 255, 255, 255, 0, 0]);
        assert_eq!(picture.alpha, None);
    }

    #[test]
    fn top_down_bitmap_keeps_its_order() {
        let picture = decode(&file(&[stretch_record(-2)])).expect("bitmap");
        let Data::Samples(samples) = &picture.data else {
            panic!("samples");
        };
        assert_eq!(samples[..3], [0, 0, 255]);
    }

    #[test]
    fn drawn_metafiles_and_garbage_are_refused() {
        let with_line = file(&[record(54, &[0; 8]), stretch_record(2)]);
        assert!(decode(&with_line).is_none());
        assert!(decode(&header_record()).is_none());
        let mut cut = file(&[stretch_record(2)]);
        cut.truncate(cut.len() - 30);
        assert!(decode(&cut).is_none());
    }
}
