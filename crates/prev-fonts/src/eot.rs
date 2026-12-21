//! Fonts embedded in Office files: plain fonts, or the Embedded OpenType
//! wrapper (`.fntdata`), possibly scrambled and possibly MicroType compressed.
//!
//! Written from the public W3C member submission "Embedded OpenType (EOT)
//! File Format". The font is only ever held in memory.

use crate::mtx;

const XOR_KEY: u8 = 0x50;
const FLAG_COMPRESSED: u32 = 0x4;
const FLAG_XOR: u32 = 0x1000_0000;
const MAGIC: u16 = 0x504C;

/// The bytes of an ordinary TrueType or OpenType font from an embedded font
/// part, or `None` when it cannot be read or its licence says not to use it.
pub fn unwrap(bytes: &[u8]) -> Option<Vec<u8>> {
    if is_font(bytes) {
        return allowed(bytes).then(|| bytes.to_vec());
    }
    let word = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    let total = (word(0)? as usize).min(bytes.len());
    let size = word(4)? as usize;
    let flags = word(12)?;
    let fs_type = u16::from_le_bytes(bytes.get(32..34)?.try_into().ok()?);
    let magic = u16::from_le_bytes(bytes.get(34..36)?.try_into().ok()?);
    if magic != MAGIC || size == 0 || !embedding_ok(fs_type) {
        return None;
    }
    let mut data = bytes.get(total.checked_sub(size)?..total)?.to_vec();
    if flags & FLAG_XOR != 0 {
        data.iter_mut().for_each(|byte| *byte ^= XOR_KEY);
    }
    if flags & FLAG_COMPRESSED != 0 {
        data = mtx::decompress(&data)?;
    }
    (is_font(&data) && allowed(&data)).then_some(data)
}

fn is_font(bytes: &[u8]) -> bool {
    matches!(
        bytes.get(..4),
        Some([0, 1, 0, 0] | b"OTTO" | b"true" | b"ttcf")
    )
}

/// The font's own embedding rule, from its `fsType`: only the restricted
/// licence, or outlines left out, forbid use. The least restrictive of
/// bits 0 to 3 counts.
fn embedding_ok(fs_type: u16) -> bool {
    let levels = fs_type & 0x000E;
    (levels == 0 || levels != 0x0002) && fs_type & 0x0200 == 0
}

/// The `OS/2` table's `fsType`, when the font has one.
fn allowed(font: &[u8]) -> bool {
    let table = |tag: &[u8; 4]| -> Option<&[u8]> {
        let count = usize::from(u16::from_be_bytes(font.get(4..6)?.try_into().ok()?));
        (0..count.min(256)).find_map(|n| {
            let record = font.get(12 + n * 16..28 + n * 16)?;
            (record[..4] == tag[..]).then(|| {
                let offset = u32::from_be_bytes(record[8..12].try_into().ok()?) as usize;
                let length = u32::from_be_bytes(record[12..16].try_into().ok()?) as usize;
                font.get(offset..offset.checked_add(length)?)
            })?
        })
    };
    if font.get(..4) == Some(b"ttcf") {
        return true;
    }
    match table(b"OS/2").and_then(|os2| os2.get(8..10)) {
        Some(found) => embedding_ok(u16::from_be_bytes([found[0], found[1]])),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn wrap(data: &[u8], flags: u32, fs_type: u16) -> Vec<u8> {
        let mut file = vec![0u8; 36];
        file[4..8].copy_from_slice(&(data.len() as u32).to_le_bytes());
        file[12..16].copy_from_slice(&flags.to_le_bytes());
        file[32..34].copy_from_slice(&fs_type.to_le_bytes());
        file[34..36].copy_from_slice(&MAGIC.to_le_bytes());
        file.extend_from_slice(&[7u8; 20]);
        file.extend_from_slice(data);
        let total = file.len() as u32;
        file[0..4].copy_from_slice(&total.to_le_bytes());
        file
    }

    fn plain() -> Vec<u8> {
        mtx::tests::font_with(vec![0; 8], 1)
    }

    #[test]
    fn plain_scrambled_and_licensed() {
        let font = plain();
        assert_eq!(unwrap(&wrap(&font, 0, 0)), Some(font.clone()));
        let scrambled: Vec<u8> = font.iter().map(|byte| byte ^ XOR_KEY).collect();
        assert_eq!(unwrap(&wrap(&scrambled, FLAG_XOR, 8)), Some(font.clone()));
        assert_eq!(unwrap(&wrap(&font, 0, 2)), None);
        assert_eq!(unwrap(&wrap(&font, 0, 0x202)), None);
        assert!(unwrap(&wrap(&font, 0, 0x0004)).is_some());
        assert_eq!(unwrap(&font), Some(font));
        assert_eq!(unwrap(&[1, 2, 3]), None);
    }

    #[test]
    fn compressed_fonts_come_out_as_fonts() {
        let ctf = mtx::tests::tiny_ctf();
        let file = mtx::tests::mtx_file([&ctf, b"x", b"y"]);
        let font = unwrap(&wrap(&file, FLAG_COMPRESSED, 0)).expect("decodes");
        assert!(is_font(&font));
        let scrambled: Vec<u8> = file.iter().map(|byte| byte ^ XOR_KEY).collect();
        let both = unwrap(&wrap(&scrambled, FLAG_COMPRESSED | FLAG_XOR, 0));
        assert_eq!(both, Some(font));
        assert_eq!(unwrap(&wrap(&file[..30], FLAG_COMPRESSED, 0)), None);
    }
}
