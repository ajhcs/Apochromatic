//! The compression of `.iwa` files: Snappy blocks, each after a zero byte
//! and its packed length in three bytes, without the usual checksums.

/// The most one file may unpack to.
const MAX_UNPACKED: usize = 512 << 20;

/// Unpacks a whole `.iwa` file. Damage ends it early, with what came before.
pub fn unpack(mut data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len().saturating_mul(3).min(MAX_UNPACKED));
    while let [0, a, b, c, rest @ ..] = data {
        let length = u32::from_le_bytes([*a, *b, *c, 0]) as usize;
        let block = &rest[..length.min(rest.len())];
        if unpack_block(block, &mut out).is_none() || length > rest.len() {
            break;
        }
        data = &rest[length..];
    }
    out
}

fn take(data: &mut &[u8], count: usize) -> Option<usize> {
    let (bytes, rest) = data.split_at_checked(count)?;
    *data = rest;
    let value = bytes
        .iter()
        .rev()
        .fold(0, |value, byte| (value << 8) | usize::from(*byte));
    Some(value)
}

fn unpack_block(mut data: &[u8], out: &mut Vec<u8>) -> Option<()> {
    let start = out.len();
    let mut size = 0usize;
    for shift in 0..5 {
        let byte = take(&mut data, 1)?;
        size |= (byte & 0x7f) << (7 * shift);
        if byte < 0x80 {
            break;
        }
    }
    // A copy gives at most 64 bytes for three.
    let end = start.checked_add(size.min(data.len().saturating_mul(32)))?;
    if end > MAX_UNPACKED {
        return None;
    }
    while !data.is_empty() {
        let tag = take(&mut data, 1)?;
        let (length, distance) = match tag & 3 {
            0 => {
                let mut length = tag >> 2;
                if length >= 60 {
                    length = take(&mut data, length - 59)?;
                }
                let (bytes, rest) = data.split_at_checked(length.checked_add(1)?)?;
                if out.len() + bytes.len() > end {
                    return None;
                }
                out.extend_from_slice(bytes);
                data = rest;
                continue;
            }
            1 => ((tag >> 2 & 7) + 4, (tag >> 5) << 8 | take(&mut data, 1)?),
            2 => ((tag >> 2) + 1, take(&mut data, 2)?),
            _ => ((tag >> 2) + 1, take(&mut data, 4)?),
        };
        let from = out.len().checked_sub(distance).filter(|at| *at >= start)?;
        if distance == 0 || out.len() + length > end {
            return None;
        }
        if distance >= length {
            out.extend_from_within(from..from + length);
        } else {
            // The copy runs into what it writes, repeating it.
            for at in from..from + length {
                out.push(out[at]);
            }
        }
    }
    Some(())
}

/// Packs `data` as literals only, for tests to build files with.
#[cfg(test)]
pub fn pack(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for chunk in data.chunks(60_000) {
        let mut block = crate::wire::Make::default();
        block.raw(chunk.len() as u64);
        let mut block = block.0;
        block.push(61 << 2);
        block.extend_from_slice(&((chunk.len() - 1) as u16).to_le_bytes());
        block.extend_from_slice(chunk);
        out.push(0);
        out.extend_from_slice(&(block.len() as u32).to_le_bytes()[..3]);
        out.extend_from_slice(&block);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_may_overlap_what_they_write() {
        // Eleven bytes: "ab", then nine more from two back.
        let block = [11, 1 << 2, b'a', b'b', 5 << 2 | 1, 2];
        let mut file = vec![0, block.len() as u8, 0, 0];
        file.extend_from_slice(&block);
        assert_eq!(unpack(&file), b"abababababa");
    }

    #[test]
    fn damage_never_reads_outside() {
        let data: Vec<u8> = (0..5000u32).flat_map(u32::to_le_bytes).collect();
        let file = pack(&data);
        assert_eq!(unpack(&file), data);
        for cut in 0..64 {
            unpack(&file[..cut]);
        }
        for at in 0..40 {
            for bit in 0..8 {
                let mut broken = file.clone();
                broken[at] ^= 1 << bit;
                unpack(&broken);
            }
        }
        // A copy from before the start of its block.
        assert_eq!(unpack(&[0, 5, 0, 0, 8, 0, 7, 1 << 2 | 1, 9]), [7]);
    }
}
