//! MicroType Express (MTX), the compression PowerPoint puts on embedded fonts.
//!
//! Written from the public W3C member submission "MicroType Express (MTX) Font
//! Format" and nothing else. A file is three LZCOMP blocks: the font tables
//! with glyph outlines in a compact form, and then the hinting data (initial
//! pushes and instructions) of the glyphs. The result here is an ordinary
//! TrueType font without hinting: the third and second blocks are never read,
//! and `hdmx`, `VDMX`, `cvt `, `fpgm`, `prep` and `DSIG` are left out. Viewers
//! that draw at any size do not use them, and not decoding two of the three
//! blocks is most of the time saved.

use std::collections::BTreeMap;

use crate::subset::assemble_as;

/// Largest block taken after decompression.
const MAX_BLOCK: usize = 48 << 20;
/// Largest glyph table written.
const MAX_GLYF: usize = 48 << 20;
const MAX_TABLES: usize = 128;
const MAX_CONTOURS: usize = 16_384;
const MAX_POINTS: usize = 65_535;
const MAX_COMPONENTS: usize = 256;
/// Bytes every block starts with in its copy window, as the format defines.
const PRELOAD: usize = 2 * 32 * 96 + 4 * 256;

/// A TrueType font made from an MTX file, `None` if it is not a good one.
pub(crate) fn decompress(data: &[u8]) -> Option<Vec<u8>> {
    let version = *data.first()?;
    let be24 = |at: usize| -> Option<usize> {
        let bytes = data.get(at..at + 3)?;
        Some(usize::from(bytes[0]) << 16 | usize::from(bytes[1]) << 8 | usize::from(bytes[2]))
    };
    let (second, third) = (be24(4)?, be24(7)?);
    if !(10..=second).contains(&second) || second > third || third > data.len() {
        return None;
    }
    let first = data.get(10..second)?;
    rebuild(&lzcomp(first, version)?)
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<u32> {
        let byte = *self.data.get(self.at >> 3)?;
        let bit = (byte >> (7 - (self.at & 7))) & 1;
        self.at += 1;
        Some(u32::from(bit))
    }

    fn value(&mut self, count: u32) -> Option<u32> {
        (0..count).try_fold(0u32, |value, _| Some(value << 1 | self.bit()?))
    }
}

#[derive(Clone, Copy, Default)]
struct Node {
    up: u16,
    left: u16,
    right: u16,
    /// Below zero for an inner node.
    code: i16,
    weight: u32,
}

/// An adaptive Huffman code: the tree is reshaped after every symbol, in the
/// same way by whoever wrote the data.
struct Adaptive {
    tree: Vec<Node>,
    index: Vec<usize>,
}

const ROOT: usize = 1;

impl Adaptive {
    fn new(range: usize) -> Adaptive {
        let mut tree = vec![Node::default(); 2 * range];
        for (at, node) in tree.iter_mut().enumerate().skip(2) {
            node.up = (at / 2) as u16;
            node.weight = 1;
        }
        for (at, node) in tree.iter_mut().enumerate().take(range).skip(1) {
            node.left = (2 * at) as u16;
            node.right = (2 * at + 1) as u16;
        }
        let mut index = vec![0; range];
        for symbol in 0..range {
            tree[symbol].code = -1;
            tree[range + symbol].code = symbol as i16;
            index[symbol] = range + symbol;
        }
        let mut model = Adaptive { tree, index };
        model.sum_weights(ROOT);
        if range > 256 && range < 512 {
            for symbol in [256, 257] {
                model.update(model.index[symbol]);
            }
            for _ in 0..12 {
                model.update(model.index[range - 3]);
            }
            for _ in 0..6 {
                model.update(model.index[range - 2]);
            }
        } else {
            for _ in 0..2 {
                for symbol in 0..range {
                    model.update(model.index[symbol]);
                }
            }
        }
        model
    }

    fn sum_weights(&mut self, at: usize) -> u32 {
        if self.tree[at].code < 0 {
            let (left, right) = (
                usize::from(self.tree[at].left),
                usize::from(self.tree[at].right),
            );
            self.tree[at].weight = self.sum_weights(left) + self.sum_weights(right);
        }
        self.tree[at].weight
    }

    fn swap(&mut self, a: usize, b: usize) {
        let (up_a, up_b) = (self.tree[a].up, self.tree[b].up);
        self.tree.swap(a, b);
        self.tree[a].up = up_a;
        self.tree[b].up = up_b;
        for at in [a, b] {
            let node = self.tree[at];
            if node.code < 0 {
                self.tree[usize::from(node.left)].up = at as u16;
                self.tree[usize::from(node.right)].up = at as u16;
            } else {
                self.index[node.code as usize] = at;
            }
        }
    }

    fn update(&mut self, start: usize) {
        let mut a = start;
        while a != ROOT {
            let weight = self.tree[a].weight;
            let mut b = a - 1;
            if self.tree[b].weight == weight {
                while b > ROOT && self.tree[b].weight == weight {
                    b -= 1;
                }
                if self.tree[b].weight != weight {
                    b += 1;
                }
                if b > ROOT && b != a {
                    self.swap(a, b);
                    a = b;
                }
            }
            self.tree[a].weight = weight + 1;
            a = usize::from(self.tree[a].up);
        }
        self.tree[ROOT].weight += 1;
    }

    fn read(&mut self, bits: &mut Bits<'_>) -> Option<usize> {
        let mut at = ROOT;
        let mut steps = 0;
        loop {
            at = usize::from(if bits.bit()? == 1 {
                self.tree[at].right
            } else {
                self.tree[at].left
            });
            let code = self.tree[at].code;
            if code >= 0 {
                self.update(at);
                return Some(code as usize);
            }
            steps += 1;
            if steps > 64 {
                return None;
            }
        }
    }
}

/// Reads one LZCOMP block: a copy window primed with fixed data, adaptive
/// Huffman coded literals and copies, and optionally run lengths on top.
fn lzcomp(data: &[u8], version: u8) -> Option<Vec<u8>> {
    let mut bits = Bits { data, at: 0 };
    let run_lengths = version != 1 && bits.bit()? == 1;
    let mut distance_code = Adaptive::new(8);
    let mut length_code = Adaptive::new(8);
    let out_len = bits.value(24)? as usize;
    if out_len > MAX_BLOCK {
        return None;
    }
    let mut ranges = 1;
    while (1usize << (3 * ranges)) < out_len {
        ranges += 1;
    }
    let dup2 = 256 + 8 * ranges;
    let mut symbols = Adaptive::new(dup2 + 3);

    let mut window: Vec<u8> = Vec::with_capacity(PRELOAD + out_len);
    for k in 0..32u8 {
        for j in 0..96u8 {
            window.extend_from_slice(&[k, j]);
        }
    }
    for j in 0..=255u8 {
        window.extend_from_slice(&[j; 4]);
    }
    debug_assert_eq!(window.len(), PRELOAD);

    while window.len() - PRELOAD < out_len {
        let symbol = symbols.read(&mut bits)?;
        let here = window.len();
        if symbol < 256 {
            window.push(symbol as u8);
        } else if symbol >= dup2 {
            let back = 2 * (symbol - dup2 + 1);
            window.push(*window.get(here.checked_sub(back)?)?);
        } else {
            let mut first = symbol - 256;
            let distance_ranges = first / 8 + 1;
            first %= 8;
            let mut length = 0usize;
            let mut pieces = first;
            for round in 0.. {
                if round > 12 {
                    return None;
                }
                let done = pieces & 4 == 0;
                length = length << 2 | (pieces & 3);
                if done {
                    break;
                }
                pieces = length_code.read(&mut bits)?;
            }
            length += 2;
            let mut distance = 0usize;
            for _ in 0..distance_ranges {
                distance = distance << 3 | distance_code.read(&mut bits)?;
            }
            distance += 1;
            if distance >= 512 {
                length += 1;
            }
            if window.len() - PRELOAD + length > out_len {
                return None;
            }
            let start = here.checked_sub(distance + length - 1)?;
            for offset in 0..length {
                window.push(window[start + offset]);
            }
        }
    }
    let packed = &window[PRELOAD..];
    if run_lengths {
        expand_runs(packed)
    } else {
        Some(packed.to_vec())
    }
}

/// The run length layer: the first byte says which byte marks a run.
fn expand_runs(packed: &[u8]) -> Option<Vec<u8>> {
    let (&escape, rest) = packed.split_first()?;
    let mut out = Vec::with_capacity(rest.len() * 2);
    let mut bytes = rest.iter();
    while let Some(&byte) = bytes.next() {
        if byte != escape {
            out.push(byte);
            continue;
        }
        let count = *bytes.next()?;
        if count == 0 {
            out.push(escape);
        } else {
            let value = *bytes.next()?;
            out.resize(out.len() + usize::from(count), value);
        }
        if out.len() > MAX_BLOCK {
            return None;
        }
    }
    Some(out)
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn u8(&mut self) -> Option<u8> {
        let byte = *self.data.get(self.at)?;
        self.at += 1;
        Some(byte)
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from(self.u8()?) << 8 | u16::from(self.u8()?))
    }

    fn i16(&mut self) -> Option<i16> {
        self.u16().map(|value| value as i16)
    }

    fn take(&mut self, count: usize) -> Option<&[u8]> {
        let bytes = self.data.get(self.at..self.at.checked_add(count)?)?;
        self.at += count;
        Some(bytes)
    }

    /// The 255USHORT of the format: small numbers in a byte.
    fn u255(&mut self) -> Option<usize> {
        Some(match self.u8()? {
            253 => usize::from(self.u16()?),
            255 => 253 + usize::from(self.u8()?),
            254 => 506 + usize::from(self.u8()?),
            code => usize::from(code),
        })
    }
}

/// How one coordinate byte pair of a point is made: bytes in all, bits of
/// x and y, what to add, and whether each is negative.
const TRIPLETS: [(u8, u8, u8, u16, u16, bool, bool); 128] = [
    (2, 0, 8, 0, 0, false, true),
    (2, 0, 8, 0, 0, false, false),
    (2, 0, 8, 0, 256, false, true),
    (2, 0, 8, 0, 256, false, false),
    (2, 0, 8, 0, 512, false, true),
    (2, 0, 8, 0, 512, false, false),
    (2, 0, 8, 0, 768, false, true),
    (2, 0, 8, 0, 768, false, false),
    (2, 0, 8, 0, 1024, false, true),
    (2, 0, 8, 0, 1024, false, false),
    (2, 8, 0, 0, 0, true, false),
    (2, 8, 0, 0, 0, false, false),
    (2, 8, 0, 256, 0, true, false),
    (2, 8, 0, 256, 0, false, false),
    (2, 8, 0, 512, 0, true, false),
    (2, 8, 0, 512, 0, false, false),
    (2, 8, 0, 768, 0, true, false),
    (2, 8, 0, 768, 0, false, false),
    (2, 8, 0, 1024, 0, true, false),
    (2, 8, 0, 1024, 0, false, false),
    (2, 4, 4, 1, 1, true, true),
    (2, 4, 4, 1, 1, false, true),
    (2, 4, 4, 1, 1, true, false),
    (2, 4, 4, 1, 1, false, false),
    (2, 4, 4, 1, 17, true, true),
    (2, 4, 4, 1, 17, false, true),
    (2, 4, 4, 1, 17, true, false),
    (2, 4, 4, 1, 17, false, false),
    (2, 4, 4, 1, 33, true, true),
    (2, 4, 4, 1, 33, false, true),
    (2, 4, 4, 1, 33, true, false),
    (2, 4, 4, 1, 33, false, false),
    (2, 4, 4, 1, 49, true, true),
    (2, 4, 4, 1, 49, false, true),
    (2, 4, 4, 1, 49, true, false),
    (2, 4, 4, 1, 49, false, false),
    (2, 4, 4, 17, 1, true, true),
    (2, 4, 4, 17, 1, false, true),
    (2, 4, 4, 17, 1, true, false),
    (2, 4, 4, 17, 1, false, false),
    (2, 4, 4, 17, 17, true, true),
    (2, 4, 4, 17, 17, false, true),
    (2, 4, 4, 17, 17, true, false),
    (2, 4, 4, 17, 17, false, false),
    (2, 4, 4, 17, 33, true, true),
    (2, 4, 4, 17, 33, false, true),
    (2, 4, 4, 17, 33, true, false),
    (2, 4, 4, 17, 33, false, false),
    (2, 4, 4, 17, 49, true, true),
    (2, 4, 4, 17, 49, false, true),
    (2, 4, 4, 17, 49, true, false),
    (2, 4, 4, 17, 49, false, false),
    (2, 4, 4, 33, 1, true, true),
    (2, 4, 4, 33, 1, false, true),
    (2, 4, 4, 33, 1, true, false),
    (2, 4, 4, 33, 1, false, false),
    (2, 4, 4, 33, 17, true, true),
    (2, 4, 4, 33, 17, false, true),
    (2, 4, 4, 33, 17, true, false),
    (2, 4, 4, 33, 17, false, false),
    (2, 4, 4, 33, 33, true, true),
    (2, 4, 4, 33, 33, false, true),
    (2, 4, 4, 33, 33, true, false),
    (2, 4, 4, 33, 33, false, false),
    (2, 4, 4, 33, 49, true, true),
    (2, 4, 4, 33, 49, false, true),
    (2, 4, 4, 33, 49, true, false),
    (2, 4, 4, 33, 49, false, false),
    (2, 4, 4, 49, 1, true, true),
    (2, 4, 4, 49, 1, false, true),
    (2, 4, 4, 49, 1, true, false),
    (2, 4, 4, 49, 1, false, false),
    (2, 4, 4, 49, 17, true, true),
    (2, 4, 4, 49, 17, false, true),
    (2, 4, 4, 49, 17, true, false),
    (2, 4, 4, 49, 17, false, false),
    (2, 4, 4, 49, 33, true, true),
    (2, 4, 4, 49, 33, false, true),
    (2, 4, 4, 49, 33, true, false),
    (2, 4, 4, 49, 33, false, false),
    (2, 4, 4, 49, 49, true, true),
    (2, 4, 4, 49, 49, false, true),
    (2, 4, 4, 49, 49, true, false),
    (2, 4, 4, 49, 49, false, false),
    (3, 8, 8, 1, 1, true, true),
    (3, 8, 8, 1, 1, false, true),
    (3, 8, 8, 1, 1, true, false),
    (3, 8, 8, 1, 1, false, false),
    (3, 8, 8, 1, 257, true, true),
    (3, 8, 8, 1, 257, false, true),
    (3, 8, 8, 1, 257, true, false),
    (3, 8, 8, 1, 257, false, false),
    (3, 8, 8, 1, 513, true, true),
    (3, 8, 8, 1, 513, false, true),
    (3, 8, 8, 1, 513, true, false),
    (3, 8, 8, 1, 513, false, false),
    (3, 8, 8, 257, 1, true, true),
    (3, 8, 8, 257, 1, false, true),
    (3, 8, 8, 257, 1, true, false),
    (3, 8, 8, 257, 1, false, false),
    (3, 8, 8, 257, 257, true, true),
    (3, 8, 8, 257, 257, false, true),
    (3, 8, 8, 257, 257, true, false),
    (3, 8, 8, 257, 257, false, false),
    (3, 8, 8, 257, 513, true, true),
    (3, 8, 8, 257, 513, false, true),
    (3, 8, 8, 257, 513, true, false),
    (3, 8, 8, 257, 513, false, false),
    (3, 8, 8, 513, 1, true, true),
    (3, 8, 8, 513, 1, false, true),
    (3, 8, 8, 513, 1, true, false),
    (3, 8, 8, 513, 1, false, false),
    (3, 8, 8, 513, 257, true, true),
    (3, 8, 8, 513, 257, false, true),
    (3, 8, 8, 513, 257, true, false),
    (3, 8, 8, 513, 257, false, false),
    (3, 8, 8, 513, 513, true, true),
    (3, 8, 8, 513, 513, false, true),
    (3, 8, 8, 513, 513, true, false),
    (3, 8, 8, 513, 513, false, false),
    (4, 12, 12, 0, 0, true, true),
    (4, 12, 12, 0, 0, false, true),
    (4, 12, 12, 0, 0, true, false),
    (4, 12, 12, 0, 0, false, false),
    (5, 16, 16, 0, 0, true, true),
    (5, 16, 16, 0, 0, false, true),
    (5, 16, 16, 0, 0, true, false),
    (5, 16, 16, 0, 0, false, false),
];

/// A point's step, from its flag byte and the bytes after it.
fn triplet(reader: &mut Reader<'_>, flag: u8) -> Option<(i32, i32)> {
    let (bytes, x_bits, y_bits, x_add, y_add, x_negative, y_negative) =
        TRIPLETS[usize::from(flag & 0x7F)];
    let count = usize::from(bytes) - 1;
    let data = reader
        .take(count)?
        .iter()
        .fold(0u32, |data, &byte| data << 8 | u32::from(byte));
    let total = count as u32 * 8;
    let x = (data >> (total - u32::from(x_bits))) & ((1u32 << x_bits) - 1);
    let y = (data >> (total - u32::from(x_bits) - u32::from(y_bits))) & ((1u32 << y_bits) - 1);
    let (x, y) = (x as i32 + i32::from(x_add), y as i32 + i32::from(y_add));
    Some((
        if x_negative { -x } else { x },
        if y_negative { -y } else { y },
    ))
}

fn put_i16(out: &mut Vec<u8>, value: i16) {
    out.extend_from_slice(&value.to_be_bytes());
}

/// A glyph in compact form, as the TrueType glyph record it stands for. The
/// hinting that came with it is dropped.
fn glyph(reader: &mut Reader<'_>) -> Option<Vec<u8>> {
    let contours = reader.i16()?;
    let mut out = Vec::new();
    if contours == -1 {
        put_i16(&mut out, -1);
        for _ in 0..4 {
            put_i16(&mut out, reader.i16()?);
        }
        let mut flags;
        let mut parts = 0;
        loop {
            flags = reader.u16()?;
            parts += 1;
            if parts > MAX_COMPONENTS {
                return None;
            }
            out.extend_from_slice(&(flags & !0x0100).to_be_bytes());
            out.extend_from_slice(reader.take(2)?);
            let args = if flags & 0x1 != 0 { 4 } else { 2 };
            let transform = match flags & 0x00C8 {
                0x08 => 2,
                0x40 => 4,
                0x80 => 8,
                _ => 0,
            };
            out.extend_from_slice(reader.take(args + transform)?);
            if flags & 0x20 == 0 {
                break;
            }
        }
        if flags & 0x0100 != 0 {
            reader.u255()?;
            reader.u255()?;
        }
        return Some(out);
    }
    if contours < 0 {
        return None;
    }
    let (mut count, mut bounds) = (contours, None);
    if contours == 0x7FFF {
        count = reader.i16()?;
        bounds = Some([reader.i16()?, reader.i16()?, reader.i16()?, reader.i16()?]);
    }
    let count = usize::try_from(count).ok().filter(|&n| n <= MAX_CONTOURS)?;
    if count == 0 {
        return Some(out);
    }
    let mut ends: Vec<u16> = Vec::with_capacity(count);
    let mut end = 0usize;
    for contour in 0..count {
        let step = reader.u255()?;
        end = if contour == 0 {
            step
        } else {
            end.checked_add(step)?
        };
        ends.push(u16::try_from(end).ok()?);
    }
    let points = end + 1;
    if points > MAX_POINTS {
        return None;
    }
    let flags = reader.take(points)?.to_vec();
    let mut steps = Vec::with_capacity(points);
    let (mut x, mut y) = (0i32, 0i32);
    for &flag in &flags {
        let (dx, dy) = triplet(reader, flag)?;
        x += dx;
        y += dy;
        i16::try_from(x).ok()?;
        i16::try_from(y).ok()?;
        steps.push((dx, dy));
    }
    reader.u255()?;
    reader.u255()?;
    let bounds = bounds.unwrap_or_else(|| {
        let (mut low, mut high) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
        let (mut x, mut y) = (0i32, 0i32);
        for &(dx, dy) in &steps {
            x += dx;
            y += dy;
            low = (low.0.min(x), low.1.min(y));
            high = (high.0.max(x), high.1.max(y));
        }
        [low.0, low.1, high.0, high.1].map(|value| value as i16)
    });
    put_i16(&mut out, count as i16);
    for value in bounds {
        put_i16(&mut out, value);
    }
    for end in &ends {
        out.extend_from_slice(&end.to_be_bytes());
    }
    out.extend_from_slice(&[0, 0]);
    let (mut flag_bytes, mut x_bytes, mut y_bytes) = (Vec::new(), Vec::new(), Vec::new());
    for (&flag, &(dx, dy)) in flags.iter().zip(&steps) {
        let mut bits = u8::from(flag & 0x80 == 0);
        coordinate(dx, 0x02, 0x10, &mut bits, &mut x_bytes);
        coordinate(dy, 0x04, 0x20, &mut bits, &mut y_bytes);
        flag_bytes.push(bits);
    }
    out.extend(flag_bytes);
    out.extend(x_bytes);
    out.extend(y_bytes);
    Some(out)
}

/// One coordinate of a TrueType glyph: nothing when unchanged, a byte when
/// small, two bytes otherwise.
fn coordinate(delta: i32, short: u8, same: u8, bits: &mut u8, out: &mut Vec<u8>) {
    if delta == 0 {
        *bits |= same;
    } else if delta.abs() <= 255 {
        *bits |= short;
        if delta > 0 {
            *bits |= same;
        }
        out.push(delta.unsigned_abs() as u8);
    } else {
        out.extend_from_slice(&(delta as i16).to_be_bytes());
    }
}

/// The font tables of the first block, with the glyphs in TrueType form.
fn rebuild(ctf: &[u8]) -> Option<Vec<u8>> {
    let count = usize::from(u16::from_be_bytes(ctf.get(4..6)?.try_into().ok()?));
    if count == 0 || count > MAX_TABLES {
        return None;
    }
    let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    for record in 0..count {
        let at = 12 + record * 16;
        let tag: [u8; 4] = ctf.get(at..at + 4)?.try_into().ok()?;
        let offset = u32::from_be_bytes(ctf.get(at + 8..at + 12)?.try_into().ok()?) as usize;
        let length = u32::from_be_bytes(ctf.get(at + 12..at + 16)?.try_into().ok()?) as usize;
        let body = if length == 0 {
            &[][..]
        } else {
            ctf.get(offset..offset.checked_add(length)?)?
        };
        tables.insert(tag, body.to_vec());
    }
    let version = u32::from_be_bytes(ctf.get(..4)?.try_into().ok()?);
    let mut long = false;
    if let Some(compact) = tables.remove(b"glyf") {
        let glyph_count = usize::from(u16::from_be_bytes(
            tables.get(b"maxp")?.get(4..6)?.try_into().ok()?,
        ));
        let (glyf, loca, wide) = glyphs(&compact, glyph_count)?;
        long = wide;
        tables.insert(*b"loca", loca);
        tables.insert(*b"glyf", glyf);
    } else if !tables.contains_key(b"CFF ") && !tables.contains_key(b"CFF2") {
        return None;
    }
    for dropped in [b"hdmx", b"VDMX", b"cvt ", b"fpgm", b"prep", b"DSIG"] {
        tables.remove(dropped);
    }
    let head = tables.get_mut(b"head")?;
    head.get_mut(8..12)?.fill(0);
    head.get_mut(50..52)?
        .copy_from_slice(&u16::from(long).to_be_bytes());
    Some(assemble_as(version, &tables))
}

/// The glyph and location tables for this many compact glyphs, and whether
/// the locations are the long kind.
fn glyphs(compact: &[u8], count: usize) -> Option<(Vec<u8>, Vec<u8>, bool)> {
    let mut reader = Reader {
        data: compact,
        at: 0,
    };
    let mut glyf: Vec<u8> = Vec::new();
    let mut offsets = Vec::with_capacity(count + 1);
    for _ in 0..count {
        offsets.push(glyf.len());
        glyf.extend(glyph(&mut reader)?);
        glyf.resize(glyf.len().next_multiple_of(4), 0);
        if glyf.len() > MAX_GLYF {
            return None;
        }
    }
    offsets.push(glyf.len());
    let long = glyf.len() >= 0x20000;
    let mut loca = Vec::new();
    for offset in offsets {
        if long {
            loca.extend_from_slice(&(offset as u32).to_be_bytes());
        } else {
            loca.extend_from_slice(&((offset / 2) as u16).to_be_bytes());
        }
    }
    Some((glyf, loca, long))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    impl Adaptive {
        /// The writer's half, for building test input.
        fn write(&mut self, symbol: usize, out: &mut BitWriter) {
            let mut at = self.index[symbol];
            let mut path = Vec::new();
            while at != ROOT {
                let up = usize::from(self.tree[at].up);
                path.push(usize::from(self.tree[up].right) == at);
                at = up;
            }
            for &bit in path.iter().rev() {
                out.bit(bit);
            }
            self.update(self.index[symbol]);
        }
    }

    #[derive(Default)]
    struct BitWriter {
        bytes: Vec<u8>,
        used: u32,
    }

    impl BitWriter {
        fn bit(&mut self, bit: bool) {
            if self.used.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if bit {
                *self.bytes.last_mut().unwrap() |= 0x80 >> (self.used % 8);
            }
            self.used += 1;
        }

        fn value(&mut self, value: u32, count: u32) {
            for shift in (0..count).rev() {
                self.bit(value >> shift & 1 == 1);
            }
        }
    }

    /// LZCOMP with literals only, which any decoder must accept.
    pub(crate) fn literal_block(data: &[u8]) -> Vec<u8> {
        let mut out = BitWriter::default();
        out.bit(false);
        let (mut distance, mut length) = (Adaptive::new(8), Adaptive::new(8));
        let _ = (&mut distance, &mut length);
        out.value(data.len() as u32, 24);
        let mut ranges = 1;
        while (1usize << (3 * ranges)) < data.len() {
            ranges += 1;
        }
        let mut symbols = Adaptive::new(256 + 8 * ranges + 3);
        for &byte in data {
            symbols.write(usize::from(byte), &mut out);
        }
        out.bytes
    }

    /// An MTX file whose three blocks are `blocks`.
    pub(crate) fn mtx_file(blocks: [&[u8]; 3]) -> Vec<u8> {
        let packed: Vec<Vec<u8>> = blocks.iter().map(|block| literal_block(block)).collect();
        let second = 10 + packed[0].len();
        let third = second + packed[1].len();
        let mut file = vec![3, 0, 0, 0];
        for offset in [second, third] {
            file.extend_from_slice(&(offset as u32).to_be_bytes()[1..]);
        }
        file.extend_from_slice(&packed[0]);
        file.extend_from_slice(&packed[1]);
        file.extend_from_slice(&packed[2]);
        file
    }

    #[test]
    fn literal_blocks_round_trip() {
        let data: Vec<u8> = (0..5000u32).map(|n| (n * 7 % 251) as u8).collect();
        assert_eq!(lzcomp(&literal_block(&data), 3).unwrap(), data);
        assert_eq!(lzcomp(&literal_block(&[]), 3).unwrap(), Vec::<u8>::new());
    }

    #[test]
    fn copies_and_runs_expand() {
        // A hand written block: literal 'a', then the symbol that repeats the
        // byte two back, run length off.
        let mut out = BitWriter::default();
        out.bit(false);
        Adaptive::new(8);
        out.value(3, 24);
        let mut symbols = Adaptive::new(256 + 8 + 3);
        symbols.write(usize::from(b'a'), &mut out);
        symbols.write(usize::from(b'b'), &mut out);
        symbols.write(256 + 8, &mut out); // the byte two back: 'a'
        assert_eq!(lzcomp(&out.bytes, 3).unwrap(), b"aba");
        assert_eq!(
            expand_runs(&[9, 1, 9, 0, 9, 4, 7, 2]).unwrap(),
            [1, 9, 7, 7, 7, 7, 2]
        );
        assert!(expand_runs(&[9, 9]).is_none());
    }

    #[test]
    fn damaged_data_is_refused_not_panicked_on() {
        let font = tiny_ctf();
        let file = mtx_file([&font, &[], &[]]);
        assert!(decompress(&file).is_some());
        for cut in [0, 5, 9, 10, 11, file.len() / 2, file.len() - 1] {
            let _ = decompress(&file[..cut]);
        }
        let mut seed = 0x1234_5678u32;
        for _ in 0..300 {
            let mut noisy = file.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (seed >> 8) as usize % noisy.len();
                noisy[at] ^= (seed >> 3) as u8 | 1;
            }
            let _ = decompress(&noisy);
        }
        let mut huge = file;
        huge[10..13].copy_from_slice(&[0xFF, 0xFF, 0xFF]);
        let _ = decompress(&huge);
    }

    /// One glyph by hand: a triangle, then a glyph made of it.
    pub(crate) fn tiny_ctf() -> Vec<u8> {
        let mut glyf: Vec<u8> = Vec::new();
        // glyph 0: no contours, which is all there is to say.
        glyf.extend_from_slice(&[0, 0]);
        // glyph 1: one contour of three points, ending at point 2. Flag 11 is
        // an x step by one byte, 1 a y step by one byte, 3 a y step of 256
        // plus a byte.
        glyf.extend_from_slice(&1i16.to_be_bytes());
        glyf.push(2);
        glyf.extend_from_slice(&[11, 1, 3]);
        glyf.extend_from_slice(&[100, 50, 7]);
        glyf.extend_from_slice(&[0, 0]);
        // glyph 2: glyph 1 moved by (10, 20), with instructions to skip.
        glyf.extend_from_slice(&(-1i16).to_be_bytes());
        for value in [0i16, 0, 100, 307] {
            glyf.extend_from_slice(&value.to_be_bytes());
        }
        glyf.extend_from_slice(&0x0102u16.to_be_bytes());
        glyf.extend_from_slice(&1u16.to_be_bytes());
        glyf.extend_from_slice(&[10, 20]);
        glyf.extend_from_slice(&[1, 4]);
        font_with(glyf, 3)
    }

    /// A font directory with these glyph bytes.
    pub(crate) fn font_with(glyf: Vec<u8>, glyphs: u16) -> Vec<u8> {
        let mut head = vec![0u8; 54];
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());
        let mut hhea = vec![0u8; 36];
        hhea[34..36].copy_from_slice(&glyphs.to_be_bytes());
        let mut maxp = vec![0, 0, 0x50, 0, 0, 0];
        maxp[4..6].copy_from_slice(&glyphs.to_be_bytes());
        let hmtx: Vec<u8> = (0..glyphs).flat_map(|_| [2, 88, 0, 0]).collect();
        let tables: Vec<([u8; 4], Vec<u8>)> = vec![
            (*b"glyf", glyf),
            (*b"head", head),
            (*b"hhea", hhea),
            (*b"hmtx", hmtx),
            (*b"loca", Vec::new()),
            (*b"maxp", maxp),
            (*b"hdmx", vec![1, 2, 3, 4]),
        ];
        let mut out = vec![0, 1, 0, 0];
        out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
        out.extend_from_slice(&[0; 6]);
        let mut offset = 12 + 16 * tables.len();
        for (tag, body) in &tables {
            out.extend_from_slice(tag);
            out.extend_from_slice(&[0; 4]);
            let at = if body.is_empty() { 0 } else { offset };
            out.extend_from_slice(&(at as u32).to_be_bytes());
            out.extend_from_slice(&(body.len() as u32).to_be_bytes());
            offset += body.len();
        }
        for (_, body) in tables {
            out.extend(body);
        }
        out
    }

    #[test]
    fn rebuilds_outlines_and_drops_hinting() {
        use rustybuzz::ttf_parser::{Face, GlyphId, OutlineBuilder};
        struct Points(Vec<(f32, f32)>);
        impl OutlineBuilder for Points {
            fn move_to(&mut self, x: f32, y: f32) {
                self.0.push((x, y));
            }
            fn line_to(&mut self, x: f32, y: f32) {
                self.0.push((x, y));
            }
            fn quad_to(&mut self, _: f32, _: f32, x: f32, y: f32) {
                self.0.push((x, y));
            }
            fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, x: f32, y: f32) {
                self.0.push((x, y));
            }
            fn close(&mut self) {}
        }
        let file = mtx_file([&tiny_ctf(), b"unused", b"unused"]);
        let font = decompress(&file).expect("decodes");
        let face = Face::parse(&font, 0).expect("is a font");
        assert_eq!(face.number_of_glyphs(), 3);
        assert!(
            face.raw_face()
                .table(rustybuzz::ttf_parser::Tag::from_bytes(b"hdmx"))
                .is_none()
        );
        let mut points = Points(Vec::new());
        let rect = face
            .outline_glyph(GlyphId(1), &mut points)
            .expect("triangle");
        assert_eq!(points.0[..3], [(100.0, 0.0), (100.0, 50.0), (100.0, 313.0)]);
        assert_eq!(
            (rect.x_min, rect.y_min, rect.x_max, rect.y_max),
            (100, 0, 100, 313)
        );
        let mut moved = Points(Vec::new());
        face.outline_glyph(GlyphId(2), &mut moved)
            .expect("composite");
        assert_eq!(moved.0[0], (110.0, 20.0));
        assert!(
            face.outline_glyph(GlyphId(0), &mut Points(Vec::new()))
                .is_none()
        );
    }
}
