//! Undoing the compression of a page. Output is held to the size the page
//! states, and memory is taken as it fills, not on the page's word.

use std::cell::RefCell;
use std::io::Read;

use ruzstd::decoding::FrameDecoder;

use crate::{Error, Result};

thread_local! {
    static ZSTD: RefCell<FrameDecoder> = RefCell::new(FrameDecoder::new());
}

fn damaged() -> Error {
    Error::Damaged("a compressed page is damaged".into())
}

pub(super) fn expand(codec: u8, data: &[u8], size: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(size.min(data.len().saturating_mul(32)).min(16 << 20));
    match codec {
        0 => out.extend_from_slice(data),
        1 => snappy(data, size, &mut out).ok_or_else(damaged)?,
        2 if data.starts_with(&[0x1F, 0x8B]) => {
            read(flate2::bufread::MultiGzDecoder::new(data), size, &mut out)?;
        }
        2 => read(flate2::bufread::ZlibDecoder::new(data), size, &mut out)?,
        3 => {
            return Err(Error::Unsupported(
                "columns compressed with LZO are not read".into(),
            ));
        }
        4 => read(
            brotli_decompressor::Decompressor::new(data, 16 << 10),
            size,
            &mut out,
        )?,
        5 => lz4_old(data, size, &mut out).ok_or_else(damaged)?,
        6 => {
            // The tables of a decoder take longer to make than a small page
            // does to read, so each thread keeps one.
            out = vec![0; size];
            let done = ZSTD.with_borrow_mut(|decoder| decoder.decode_all(data, &mut out));
            out.truncate(done.map_err(|_| damaged())?);
        }
        7 => lz4(data, size, &mut out).ok_or_else(damaged)?,
        _ => {
            return Err(Error::Unsupported(
                "the column is compressed in a way that is not known".into(),
            ));
        }
    }
    if out.len() != size {
        return Err(damaged());
    }
    Ok(out)
}

fn read(from: impl Read, size: usize, out: &mut Vec<u8>) -> Result<()> {
    from.take((size - out.len()) as u64)
        .read_to_end(out)
        .map(|_| ())
        .map_err(|_| damaged())
}

/// Repeats `len` bytes from `back` bytes before the end.
fn copy(out: &mut Vec<u8>, back: usize, len: usize) -> Option<()> {
    let start = out.len().checked_sub(back).filter(|_| back > 0)?;
    // It may run into what it writes: then all since `start` repeats.
    let mut left = len;
    while left > 0 {
        let piece = left.min(out.len() - start);
        out.extend_from_within(start..start + piece);
        left -= piece;
    }
    Some(())
}

fn little(data: &[u8], at: usize, bytes: usize) -> Option<usize> {
    let bytes = data.get(at..at + bytes)?.iter().rev();
    Some(bytes.fold(0, |value, &byte| value << 8 | usize::from(byte)))
}

fn snappy(data: &[u8], size: usize, out: &mut Vec<u8>) -> Option<()> {
    let mut at = data.iter().take(5).position(|&byte| byte < 0x80)? + 1;
    while at < data.len() {
        let tag = data[at];
        at += 1;
        let (len, back) = match tag & 3 {
            0 => {
                let mut len = usize::from(tag >> 2);
                if len >= 60 {
                    let bytes = len - 59;
                    len = little(data, at, bytes)?;
                    at += bytes;
                }
                len = len.checked_add(1)?;
                let end = at.checked_add(len)?;
                if len > size - out.len() {
                    return None;
                }
                out.extend_from_slice(data.get(at..end)?);
                at = end;
                continue;
            }
            1 => {
                let low = little(data, at, 1)?;
                at += 1;
                (
                    usize::from(tag >> 2 & 7) + 4,
                    usize::from(tag >> 5) << 8 | low,
                )
            }
            kind => {
                let bytes = if kind == 2 { 2 } else { 4 };
                let back = little(data, at, bytes)?;
                at += bytes;
                (usize::from(tag >> 2) + 1, back)
            }
        };
        if len > size - out.len() {
            return None;
        }
        copy(out, back, len)?;
    }
    Some(())
}

/// One block of LZ4, up to `size` bytes in all.
fn lz4(data: &[u8], size: usize, out: &mut Vec<u8>) -> Option<()> {
    let mut at = 0;
    let long = |at: &mut usize, mut len: usize| -> Option<usize> {
        while len >= 15 {
            let byte = *data.get(*at)?;
            *at += 1;
            len += usize::from(byte);
            if byte < 255 {
                break;
            }
        }
        Some(len)
    };
    while at < data.len() {
        let token = data[at];
        at += 1;
        let literal = long(&mut at, usize::from(token >> 4))?;
        let end = at.checked_add(literal)?;
        if literal > size - out.len() {
            return None;
        }
        out.extend_from_slice(data.get(at..end)?);
        at = end;
        if at == data.len() {
            break;
        }
        let back = little(data, at, 2)?;
        at += 2;
        let len = long(&mut at, usize::from(token & 15))? + 4;
        if len > size - out.len() {
            return None;
        }
        copy(out, back, len)?;
    }
    Some(())
}

type Attempt = fn(&[u8], usize, &mut Vec<u8>) -> Option<()>;

/// The first LZ4 codec was never specified: writers used Hadoop's blocks, the
/// LZ4 frame or a bare block.
fn lz4_old(data: &[u8], size: usize, out: &mut Vec<u8>) -> Option<()> {
    let attempts: [Attempt; 3] = [lz4_hadoop, lz4_frame, lz4];
    attempts.iter().find_map(|attempt| {
        out.clear();
        attempt(data, size, out).filter(|()| out.len() == size)
    })
}

fn lz4_hadoop(mut data: &[u8], size: usize, out: &mut Vec<u8>) -> Option<()> {
    let big = |data: &[u8]| Some(u32::from_be_bytes(*data.first_chunk()?) as usize);
    while !data.is_empty() {
        let whole = big(data)?;
        data = &data[4..];
        let end = out.len().checked_add(whole).filter(|&end| end <= size)?;
        while out.len() < end {
            let packed = big(data)?;
            let block = data.get(4..packed.checked_add(4)?)?;
            let before = out.len();
            lz4(block, end, out)?;
            if out.len() == before {
                return None;
            }
            data = &data[4 + packed..];
        }
    }
    Some(())
}

fn lz4_frame(data: &[u8], size: usize, out: &mut Vec<u8>) -> Option<()> {
    let rest = data.strip_prefix(&0x184D_2204_u32.to_le_bytes())?;
    let flags = *rest.first()?;
    let when = |bit: u8, bytes: usize| if flags & bit != 0 { bytes } else { 0 };
    let mut rest = rest.get(3 + when(8, 8) + when(1, 4)..)?;
    loop {
        let head = u32::from_le_bytes(*rest.first_chunk()?);
        if head == 0 {
            return Some(());
        }
        let len = (head & 0x7FFF_FFFF) as usize;
        let block = rest.get(4..len.checked_add(4)?)?;
        if head >> 31 == 1 {
            if len > size - out.len() {
                return None;
            }
            out.extend_from_slice(block);
        } else {
            lz4(block, size, out)?;
        }
        rest = rest.get(4 + len + when(16, 4)..)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_may_run_into_themselves() {
        // Snappy: 11 bytes; the literal "ab", then 9 bytes from 2 back.
        let data = [11, 1 << 2, b'a', b'b', (8 << 2) | 2, 2, 0];
        assert_eq!(expand(1, &data, 11).unwrap(), b"abababababa");
        // LZ4: "ab", then 4 + 5 bytes from 2 back, then no literals.
        let data = [0x25, b'a', b'b', 2, 0, 0];
        assert_eq!(expand(7, &data, 11).unwrap(), b"abababababa");
        assert_eq!(expand(5, &data, 11).unwrap(), b"abababababa");
        let mut hadoop = vec![0, 0, 0, 11, 0, 0, 0, 6];
        hadoop.extend(data);
        assert_eq!(expand(5, &hadoop, 11).unwrap(), b"abababababa");
    }

    #[test]
    fn a_wrong_size_or_place_is_an_error() {
        assert!(expand(1, &[11, 1 << 2, b'a', b'b', (8 << 2) | 2, 3, 0], 11).is_err());
        assert!(expand(7, &[0x2F, b'a', b'b', 2, 0, 255, 255, 255, 0], 11).is_err());
        assert!(expand(0, b"abc", 4).is_err());
        assert!(expand(6, b"not zstd", 4).is_err());
    }
}
