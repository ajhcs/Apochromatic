//! Cutting a font down to the glyphs a PDF draws.
//!
//! Glyph numbers stay as they are, so the PDF can refer to the same ones. The
//! outlines of glyphs that are not used are dropped, and everything after
//! the last used glyph goes with them.

use std::collections::BTreeMap;

use rustybuzz::ttf_parser::{Face, RawFace, Tag};

use crate::Subset;

/// How deep composite glyphs are followed.
const MAX_DEPTH: usize = 8;
const MAX_COMPONENTS: usize = 256;

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        data.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        data.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn put_u16(data: &mut [u8], at: usize, value: u16) -> Option<()> {
    data.get_mut(at..at.checked_add(2)?)?
        .copy_from_slice(&value.to_be_bytes());
    Some(())
}

fn tag(name: &[u8; 4]) -> Tag {
    Tag::from_bytes(name)
}

/// `glyphs` of the face at `index` in `data`. Empty bytes when the font has
/// no outlines this can cut.
pub(crate) fn subset(data: &[u8], index: u32, glyphs: &[u16]) -> Subset {
    let Ok(face) = Face::parse(data, index) else {
        return Subset::TrueType(Vec::new());
    };
    let raw = face.raw_face();
    if let Some(cff) = raw.table(tag(b"CFF ")) {
        return Subset::Cff(cff.to_vec());
    }
    Subset::TrueType(truetype(raw, glyphs).unwrap_or_default())
}

/// Glyph numbers a glyph is made of, when it is a composite.
fn components(glyph: &[u8]) -> Vec<u16> {
    let mut found = Vec::new();
    let Some(contours) = u16_at(glyph, 0) else {
        return found;
    };
    if (contours as i16) >= 0 {
        return found;
    }
    let mut at = 10;
    while found.len() < MAX_COMPONENTS {
        let (Some(flags), Some(id)) = (u16_at(glyph, at), u16_at(glyph, at + 2)) else {
            break;
        };
        found.push(id);
        at += 4 + if flags & 0x1 != 0 { 4 } else { 2 };
        at += match flags & 0x00C8 {
            0x08 => 2,
            0x40 => 4,
            0x80 => 8,
            _ => 0,
        };
        if flags & 0x20 == 0 {
            break;
        }
    }
    found
}

struct Outlines<'a> {
    loca: &'a [u8],
    glyf: &'a [u8],
    long: bool,
    count: usize,
}

impl Outlines<'_> {
    fn glyph(&self, id: usize) -> &[u8] {
        let read = |at: usize| {
            if self.long {
                u32_at(self.loca, at * 4).map(|v| v as usize)
            } else {
                u16_at(self.loca, at * 2).map(|v| usize::from(v) * 2)
            }
        };
        match (read(id), read(id + 1)) {
            (Some(start), Some(end)) if start <= end => self.glyf.get(start..end).unwrap_or(&[]),
            _ => &[],
        }
    }

    /// Which glyphs are needed for `wanted`, with the parts of composites.
    fn closure(&self, wanted: &[u16]) -> Vec<bool> {
        let mut used = vec![false; self.count];
        let mut pending: Vec<(usize, usize)> = vec![(0, 0)];
        pending.extend(wanted.iter().map(|&id| (usize::from(id), 0)));
        while let Some((id, depth)) = pending.pop() {
            let Some(seen) = used.get_mut(id) else {
                continue;
            };
            if std::mem::replace(seen, true) && depth > 0 {
                continue;
            }
            if depth < MAX_DEPTH {
                for part in components(self.glyph(id)) {
                    if !used.get(usize::from(part)).copied().unwrap_or(true) {
                        pending.push((usize::from(part), depth + 1));
                    }
                }
            }
        }
        used
    }
}

fn truetype(raw: &RawFace<'_>, wanted: &[u16]) -> Option<Vec<u8>> {
    let table = |name: &[u8; 4]| raw.table(tag(name));
    let (head, maxp, hhea) = (table(b"head")?, table(b"maxp")?, table(b"hhea")?);
    let (hmtx, loca, glyf) = (table(b"hmtx")?, table(b"loca")?, table(b"glyf")?);
    if head.len() < 54 || hhea.len() < 36 {
        return None;
    }
    let outlines = Outlines {
        loca,
        glyf,
        long: u16_at(head, 50)? != 0,
        count: usize::from(u16_at(maxp, 4)?),
    };
    let used = outlines.closure(wanted);
    let count = used.iter().rposition(|&u| u)? + 1;

    let mut new_glyf: Vec<u8> = Vec::new();
    let mut offsets: Vec<usize> = Vec::with_capacity(count + 1);
    for (id, &keep) in used.iter().enumerate().take(count) {
        offsets.push(new_glyf.len());
        if keep {
            new_glyf.extend_from_slice(outlines.glyph(id));
            new_glyf.resize(new_glyf.len().next_multiple_of(4), 0);
        }
    }
    offsets.push(new_glyf.len());
    let long = new_glyf.len() >= 0x20000;
    let mut new_loca = Vec::new();
    for offset in offsets {
        if long {
            new_loca.extend_from_slice(&(offset as u32).to_be_bytes());
        } else {
            new_loca.extend_from_slice(&((offset / 2) as u16).to_be_bytes());
        }
    }

    let full_metrics = usize::from(u16_at(hhea, 34)?);
    if full_metrics == 0 {
        return None;
    }
    let kept_metrics = full_metrics.min(count);
    let mut new_hmtx = Vec::new();
    for id in 0..count {
        let (from, length) = if id < kept_metrics {
            (id * 4, 4)
        } else {
            (full_metrics * 4 + (id - full_metrics) * 2, 2)
        };
        match hmtx.get(from..from + length) {
            Some(bytes) => new_hmtx.extend_from_slice(bytes),
            None => new_hmtx.resize(new_hmtx.len() + length, 0),
        }
    }

    let (mut new_head, mut new_maxp, mut new_hhea) = (head.to_vec(), maxp.to_vec(), hhea.to_vec());
    new_head.get_mut(8..12)?.fill(0);
    put_u16(&mut new_head, 50, u16::from(long))?;
    put_u16(&mut new_maxp, 4, u16::try_from(count).ok()?)?;
    put_u16(&mut new_hhea, 34, u16::try_from(kept_metrics).ok()?)?;

    let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    tables.insert(*b"head", new_head);
    tables.insert(*b"hhea", new_hhea);
    tables.insert(*b"maxp", new_maxp);
    tables.insert(*b"hmtx", new_hmtx);
    tables.insert(*b"loca", new_loca);
    tables.insert(*b"glyf", new_glyf);
    for name in [b"cvt ", b"fpgm", b"prep"] {
        if let Some(bytes) = table(name) {
            tables.insert(*name, bytes.to_vec());
        }
    }
    Some(assemble(&tables))
}

fn checksum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0u32, |sum, chunk| {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

/// The tables as a font file with correct checksums.
pub(crate) fn assemble(tables: &BTreeMap<[u8; 4], Vec<u8>>) -> Vec<u8> {
    assemble_as(0x0001_0000, tables)
}

/// The same, with the file's own `sfnt` version (`OTTO` for CFF outlines).
pub(crate) fn assemble_as(version: u32, tables: &BTreeMap<[u8; 4], Vec<u8>>) -> Vec<u8> {
    let count = tables.len() as u16;
    let selector = count.max(1).ilog2() as u16;
    let range = (1u16 << selector) * 16;
    let mut out = Vec::new();
    out.extend_from_slice(&version.to_be_bytes());
    for value in [count, range, selector, count * 16 - range] {
        out.extend_from_slice(&value.to_be_bytes());
    }
    let mut offset = 12 + tables.len() * 16;
    let mut head_at = None;
    for (name, bytes) in tables {
        if name == b"head" {
            head_at = Some(offset);
        }
        out.extend_from_slice(name);
        out.extend_from_slice(&checksum(bytes).to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        offset += bytes.len().next_multiple_of(4);
    }
    for bytes in tables.values() {
        out.extend_from_slice(bytes);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    if let Some(at) = head_at {
        let adjustment = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
        out[at + 8..at + 12].copy_from_slice(&adjustment.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use rustybuzz::ttf_parser::{GlyphId, OutlineBuilder};

    use super::*;

    const ROBOTO: &[u8] = include_bytes!("../../../vendor/scramble-ui/assets/fonts/RobotoFlex.ttf");

    struct Nothing;
    impl OutlineBuilder for Nothing {
        fn move_to(&mut self, _: f32, _: f32) {}
        fn line_to(&mut self, _: f32, _: f32) {}
        fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
        fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
        fn close(&mut self) {}
    }

    fn bounds(face: &Face<'_>, id: u16) -> Option<(i16, i16, i16, i16)> {
        let rect = face.outline_glyph(GlyphId(id), &mut Nothing)?;
        Some((rect.x_min, rect.y_min, rect.x_max, rect.y_max))
    }

    fn id_of(face: &Face<'_>, c: char) -> u16 {
        face.glyph_index(c).expect("glyph in test font").0
    }

    #[test]
    fn keeps_wanted_glyphs_and_their_parts_only() {
        let original = Face::parse(ROBOTO, 0).unwrap();
        let (a, accented) = (id_of(&original, 'A'), id_of(&original, 'é'));
        let (b, tail) = (id_of(&original, 'B'), id_of(&original, 'z'));
        let wanted = [a.min(accented), a.max(accented)];
        let Subset::TrueType(bytes) = subset(ROBOTO, 0, &wanted) else {
            panic!("outlines are TrueType");
        };
        let cut = Face::parse(&bytes, 0).expect("subset is a font");
        assert!(cut.number_of_glyphs() > a.max(accented));
        assert!(cut.number_of_glyphs() <= original.number_of_glyphs());
        for id in [a, accented] {
            assert_eq!(bounds(&cut, id), bounds(&original, id));
        }
        assert!(bounds(&original, b).is_some() && bounds(&original, tail).is_some());
        if b < cut.number_of_glyphs() && ![a, accented].contains(&b) {
            assert_eq!(bounds(&cut, b), None, "unused glyphs are emptied");
        }
        assert!(bytes.len() < ROBOTO.len() / 4);
        assert_eq!(checksum(&bytes), 0xB1B0_AFBA, "file checksum adds up");
        let advance = |face: &Face<'_>| face.glyph_hor_advance(GlyphId(a));
        assert_eq!(advance(&cut), advance(&original));
    }

    #[test]
    fn composite_parts_are_followed() {
        let face = Face::parse(ROBOTO, 0).unwrap();
        let accented = id_of(&face, 'é');
        let raw = face.raw_face();
        let outlines = Outlines {
            loca: raw.table(tag(b"loca")).unwrap(),
            glyf: raw.table(tag(b"glyf")).unwrap(),
            long: u16_at(raw.table(tag(b"head")).unwrap(), 50).unwrap() != 0,
            count: usize::from(face.number_of_glyphs()),
        };
        let parts = components(outlines.glyph(usize::from(accented)));
        assert!(!parts.is_empty(), "é is a composite in this font");
        let used = outlines.closure(&[accented]);
        assert!(parts.iter().all(|&part| used[usize::from(part)]));
        assert!(used[0]);
    }

    #[test]
    fn bad_input_gives_empty_bytes_not_a_panic() {
        for data in [
            &b""[..],
            &b"OTTO"[..],
            &ROBOTO[..200],
            &ROBOTO[..ROBOTO.len() / 2],
        ] {
            let _ = subset(data, 0, &[1, 2, 3]);
        }
        let Subset::TrueType(bytes) = subset(ROBOTO, 7, &[1]) else {
            panic!();
        };
        assert!(bytes.is_empty());
        let Subset::TrueType(bytes) = subset(ROBOTO, 0, &[60000, 65535]) else {
            panic!();
        };
        assert!(
            Face::parse(&bytes, 0).is_ok(),
            "out of range ids leave glyph 0"
        );
    }
}
