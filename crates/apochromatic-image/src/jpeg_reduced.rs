//! JPEG at a half, a quarter or an eighth of its size, for showing a large
//! photo at once. Only the lowest frequencies of each block are kept and
//! transformed, as libjpeg does when scaling, so little is left to do but
//! unpack the Huffman codes, and that is split over the cores.
//!
//! A scan has no marks to start in the middle from. But Huffman codes fall
//! back into step after a wrong start, usually within a few blocks, so each
//! thread starts at an arbitrary byte and notes where its blocks begin. The
//! thread before it decodes past its own end until it meets one of those
//! places, and from there on the two agree.
//!
//! Only the common kind of file is read here: Huffman coded, eight bits,
//! gray or three colors in one scan, undamaged. For others `decode` returns
//! `None`, and the full decoder takes over.

use std::ops::Range;

use rayon::prelude::*;

/// Bits looked up at once. Longer codes are rare and searched for.
const LOOK: u32 = 11;
/// A block takes at most 64 codes of 16 bits with 15 more each.
const LONGEST_BLOCK_BYTES: usize = 64 * 31 / 8 + 16;
/// Less data than this per thread is not worth a thread, and gives a wrong
/// start too little room to fall into step.
const LEAST_CHUNK: usize = 128 * 1024;
const LARGEST_SCAN: usize = 256 * 1024 * 1024;

/// Where the coefficients of a block are, by their order in the file.
const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

pub(crate) struct Reduced {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone)]
struct Huffman {
    /// For the next `LOOK` bits: code length, zero run and value size, or
    /// zero for a longer code.
    fast: Vec<Entry>,
    /// Longer codes: for each length, the first code past it, aligned to 16
    /// bits, and what to add to a code for its place in `symbols`.
    past: [u32; 17],
    offset: [i32; 17],
    symbols: Vec<u8>,
}

#[derive(Clone, Copy, Default)]
struct Entry {
    length: u8,
    run: u8,
    size: u8,
}

impl Entry {
    fn new(length: u32, symbol: u8) -> Self {
        Self {
            length: length as u8,
            run: symbol >> 4,
            size: symbol & 15,
        }
    }
}

impl Huffman {
    fn new(counts: &[u8; 16], symbols: &[u8]) -> Option<Self> {
        let mut table = Self {
            fast: vec![Entry::default(); 1 << LOOK],
            past: [0; 17],
            offset: [0; 17],
            symbols: symbols.to_vec(),
        };
        let mut code = 0u32;
        let mut index = 0usize;
        for length in 1..=16u32 {
            let count = u32::from(counts[length as usize - 1]);
            table.offset[length as usize] = index as i32 - code as i32;
            for _ in 0..count {
                let symbol = *symbols.get(index)?;
                if length <= LOOK {
                    let first = (code << (LOOK - length)) as usize;
                    let same = 1usize << (LOOK - length);
                    table
                        .fast
                        .get_mut(first..first + same)?
                        .fill(Entry::new(length, symbol));
                }
                code += 1;
                index += 1;
            }
            if code > 1 << length {
                return None;
            }
            table.past[length as usize] = code << (16 - length);
            code <<= 1;
        }
        Some(table)
    }

    /// The code at the top of `bits`.
    #[inline(always)]
    fn entry(&self, bits: u64) -> Option<Entry> {
        let entry = self.fast[(bits >> (64 - LOOK)) as usize];
        if entry.length != 0 {
            return Some(entry);
        }
        self.long_entry(bits)
    }

    #[cold]
    fn long_entry(&self, bits: u64) -> Option<Entry> {
        let top = (bits >> 48) as u32;
        let length = (LOOK + 1..=16).find(|length| top < self.past[*length as usize])?;
        let index = (top >> (16 - length)) as i32 + self.offset[length as usize];
        Some(Entry::new(length, *self.symbols.get(index as usize)?))
    }
}

/// One color of the picture as the file stores it.
struct Component {
    id: u8,
    /// Blocks per unit of the scan.
    across: usize,
    down: usize,
    quant: [f32; 64],
    dc: Huffman,
    ac: Huffman,
    /// Output pixels per block, 1 to 8.
    wide: usize,
    high: usize,
    /// Where each coefficient, in file order, is kept; `UNUSED` if not.
    slots: [u8; 64],
    /// Its first value in a unit's coefficients.
    start: usize,
}

const UNUSED: u8 = 255;

struct Header<'a> {
    width: usize,
    height: usize,
    components: Vec<Component>,
    /// The scan's component for each block of a unit, with the place of its
    /// coefficients.
    blocks: Vec<(usize, usize)>,
    /// Coefficients kept per unit.
    unit: usize,
    units_across: usize,
    units_down: usize,
    restart: usize,
    ycc: bool,
    scan: &'a [u8],
}

fn u16_at(bytes: &[u8], at: usize) -> Option<usize> {
    let pair = bytes.get(at..at + 2)?;
    Some(usize::from(pair[0]) << 8 | usize::from(pair[1]))
}

impl<'a> Header<'a> {
    fn read(bytes: &'a [u8], reduce: usize) -> Option<Self> {
        if !bytes.starts_with(&[0xff, 0xd8]) {
            return None;
        }
        let mut quants: [Option<[f32; 64]>; 4] = [None; 4];
        let mut dc: [Option<Huffman>; 4] = [const { None }; 4];
        let mut ac: [Option<Huffman>; 4] = [const { None }; 4];
        let mut frame: Option<(usize, usize, Vec<[u8; 4]>)> = None;
        let mut restart = 0;
        let mut adobe = None;
        let mut jfif = false;
        let mut at = 2;
        loop {
            while *bytes.get(at)? == 0xff && *bytes.get(at + 1)? == 0xff {
                at += 1;
            }
            if bytes[at] != 0xff {
                return None;
            }
            let marker = *bytes.get(at + 1)?;
            let length = u16_at(bytes, at + 2)?;
            let segment = bytes.get(at + 4..at + 2 + length)?;
            at += 2 + length;
            match marker {
                0xc0 | 0xc1 => {
                    if frame.is_some() || segment.first() != Some(&8) {
                        return None;
                    }
                    let count = usize::from(*segment.get(5)?);
                    let components = (0..count)
                        .map(|index| {
                            let part = segment.get(6 + index * 3..9 + index * 3)?;
                            Some([part[0], part[1] >> 4, part[1] & 15, part[2]])
                        })
                        .collect::<Option<_>>()?;
                    frame = Some((u16_at(segment, 3)?, u16_at(segment, 1)?, components));
                }
                // Progressive, lossless and arithmetic coded files.
                0xc2 | 0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => return None,
                0xc4 => {
                    let mut rest = segment;
                    while let Some((&kind, tail)) = rest.split_first() {
                        let counts: &[u8; 16] = tail.first_chunk()?;
                        let total: usize = counts.iter().map(|count| usize::from(*count)).sum();
                        let symbols = tail.get(16..16 + total)?;
                        let table = Huffman::new(counts, symbols)?;
                        let slot = usize::from(kind & 15);
                        match kind >> 4 {
                            0 => *dc.get_mut(slot)? = Some(table),
                            1 => *ac.get_mut(slot)? = Some(table),
                            _ => return None,
                        }
                        rest = &tail[16 + total..];
                    }
                }
                0xdb => {
                    let mut rest = segment;
                    while let Some((&kind, tail)) = rest.split_first() {
                        let size = if kind >> 4 == 0 { 1 } else { 2 };
                        let values = tail.get(..64 * size)?;
                        let mut table = [0.0; 64];
                        for (index, value) in values.chunks_exact(size).enumerate() {
                            table[index] = value
                                .iter()
                                .fold(0.0, |sum, byte| sum * 256.0 + f32::from(*byte));
                        }
                        *quants.get_mut(usize::from(kind & 15))? = Some(table);
                        rest = &tail[64 * size..];
                    }
                }
                0xdd => restart = u16_at(segment, 0)?,
                0xe0 => jfif |= segment.starts_with(b"JFIF"),
                0xee if segment.starts_with(b"Adobe") => adobe = segment.get(11).copied(),
                0xda => {
                    let (width, height, parts) = frame?;
                    let count = parts.len();
                    if !matches!(count, 1 | 3)
                        || width == 0
                        || height == 0
                        || usize::from(*segment.first()?) != count
                    {
                        return None;
                    }
                    let ids: Vec<u8> = parts.iter().map(|part| part[0]).collect();
                    let ycc = match adobe {
                        Some(transform) => transform != 0,
                        // Without a word on the colors, names decide.
                        None if ids == *b"RGB" && !jfif => return None,
                        None => true,
                    };
                    let largest = |index: usize| parts.iter().map(|part| part[index]).max();
                    let (most_across, most_down) = if count == 1 {
                        (1, 1)
                    } else {
                        (usize::from(largest(1)?), usize::from(largest(2)?))
                    };
                    let mut header = Self {
                        width,
                        height,
                        components: Vec::new(),
                        blocks: Vec::new(),
                        unit: 0,
                        units_across: width.div_ceil(8 * most_across),
                        units_down: height.div_ceil(8 * most_down),
                        restart,
                        ycc,
                        scan: bytes.get(at..)?,
                    };
                    for (index, part) in parts.iter().enumerate() {
                        let choice = segment.get(1 + index * 2..3 + index * 2)?;
                        if choice[0] != part[0] {
                            return None;
                        }
                        let (across, down) = if count == 1 {
                            (1, 1)
                        } else {
                            (usize::from(part[1]), usize::from(part[2]))
                        };
                        let mut component = Component {
                            id: part[0],
                            across,
                            down,
                            quant: (*quants.get(usize::from(part[3]))?)?,
                            dc: dc.get(usize::from(choice[1] >> 4))?.clone()?,
                            ac: ac.get(usize::from(choice[1] & 15))?.clone()?,
                            wide: output_size(most_across, across, reduce)?,
                            high: output_size(most_down, down, reduce)?,
                            slots: [UNUSED; 64],
                            start: header.unit,
                        };
                        for (order, place) in ZIGZAG.iter().enumerate() {
                            let (x, y) = (usize::from(place % 8), usize::from(place / 8));
                            if x < component.wide && y < component.high {
                                component.slots[order] = (y * component.wide + x) as u8;
                            }
                        }
                        let kept = component.wide * component.high;
                        for block in 0..across * down {
                            header.blocks.push((index, header.unit + block * kept));
                        }
                        header.unit += across * down * kept;
                        header.components.push(component);
                    }
                    let distinct =
                        |a: usize, b: usize| header.components[a].id != header.components[b].id;
                    if count == 3 && !(distinct(0, 1) && distinct(1, 2) && distinct(0, 2)) {
                        return None;
                    }
                    return Some(header);
                }
                // End of the image, restarts and other marks without data.
                0x01 | 0xd0..=0xd9 => return None,
                _ => {}
            }
        }
    }

    fn units(&self) -> usize {
        self.units_across * self.units_down
    }
}

/// Output pixels along one side of a block of a component sampled `times`
/// per unit where the finest is sampled `most` times.
fn output_size(most: usize, times: usize, reduce: usize) -> Option<usize> {
    if times == 0 || !(8 * most).is_multiple_of(times * reduce) {
        return None;
    }
    Some(8 * most / (times * reduce)).filter(|size| size.is_power_of_two() && *size <= 8)
}

/// The coded data without the zero bytes that follow every 0xff, padded to
/// be read past its end, and where each restart interval lies in it.
fn unstuffed(scan: &[u8]) -> Option<(Vec<u8>, Vec<Range<usize>>)> {
    let mut data = Vec::with_capacity(scan.len() + LONGEST_BLOCK_BYTES);
    let mut pieces = Vec::new();
    let mut piece = 0;
    let mut rest = scan;
    loop {
        let mark = memchr::memchr(0xff, rest)?;
        data.extend_from_slice(&rest[..mark]);
        let next = *rest.get(mark + 1)?;
        match next {
            0 => data.push(0xff),
            0xff => {
                rest = &rest[mark + 1..];
                continue;
            }
            0xd0..=0xd7 => {
                pieces.push(piece..data.len());
                piece = data.len();
            }
            // Anything but the end of the image is another scan.
            0xd9 => break,
            _ => return None,
        }
        rest = &rest[mark + 2..];
    }
    pieces.push(piece..data.len());
    data.resize(data.len() + LONGEST_BLOCK_BYTES, 0);
    (data.len() <= LARGEST_SCAN).then_some((data, pieces))
}

/// Units of the scan decoded one after another.
#[derive(Default)]
struct Run {
    /// Kept coefficients, `Header::unit` per unit. The first of each block
    /// is a running sum from the start of the run, wrapping around.
    values: Vec<i16>,
    /// The bit each unit starts at.
    starts: Vec<u32>,
    /// The bit after the last unit.
    end: usize,
    sums: [i16; 3],
}

impl Run {
    fn at(bit: usize) -> Self {
        Self {
            end: bit,
            ..Self::default()
        }
    }

    /// Decodes the next unit. After `None` the run is as it was, except for
    /// its running sums.
    fn step(&mut self, header: &Header, data: &[u8]) -> Option<()> {
        let from = self.values.len();
        self.values.resize(from + header.unit, 0);
        let mut bit = self.end;
        for (component, start) in &header.blocks {
            let sum = &mut self.sums[*component];
            let component = &header.components[*component];
            let kept = component.wide * component.high;
            let out = &mut self.values[from + start..][..kept];
            let Some(end) = block(component, data, bit, sum, out) else {
                self.values.truncate(from);
                return None;
            };
            bit = end;
        }
        self.starts.push(self.end as u32);
        self.end = bit;
        Some(())
    }
}

impl Run {
    /// The running sums before a unit.
    fn sums_before(&self, header: &Header, unit: usize) -> [i16; 3] {
        let mut sums = [0; 3];
        if let Some(before) = unit.checked_sub(1) {
            for (component, start) in &header.blocks {
                sums[*component] = self.values[before * header.unit + start];
            }
        }
        sums
    }
}

/// The 64 bits from `bit` on, of which at least 57 count.
#[inline(always)]
fn bits_at(data: &[u8], bit: usize) -> Option<u64> {
    let bytes = data.get(bit >> 3..)?.first_chunk::<8>()?;
    Some(u64::from_be_bytes(*bytes) << (bit & 7))
}

/// The value of `size` bits at the top of `bits`: small ones stand for
/// negative values.
#[inline(always)]
fn value(bits: u64, size: u32) -> i32 {
    let raw = (bits >> 1 >> (63 - size)) as i32;
    let negative = (bits >> 63) == 0;
    raw - if negative { (1 << size) - 1 } else { 0 }
}

/// Decodes a block from `bit` on and returns the bit after it, or `None`
/// for codes that cannot be right.
#[inline(always)]
fn block(
    component: &Component,
    data: &[u8],
    mut bit: usize,
    sum: &mut i16,
    out: &mut [i16],
) -> Option<usize> {
    let bits = bits_at(data, bit)?;
    let code = component.dc.entry(bits)?;
    let size = u32::from(code.size);
    if code.run != 0 || size > 11 {
        return None;
    }
    *sum = sum.wrapping_add(value(bits << code.length, size) as i16);
    out[0] = *sum;
    bit += usize::from(code.length) + size as usize;
    let mut order = 1;
    while order < 64 {
        let bits = bits_at(data, bit)?;
        let code = component.ac.entry(bits)?;
        bit += usize::from(code.length) + usize::from(code.size);
        if code.size == 0 {
            if code.run != 15 {
                break;
            }
            order += 16;
            continue;
        }
        order += usize::from(code.run);
        let slot = *component.slots.get(order)?;
        if slot != UNUSED {
            out[usize::from(slot)] = value(bits << code.length, u32::from(code.size)) as i16;
        }
        order += 1;
    }
    (order <= 64).then_some(bit)
}

/// A stretch of units whose place in the picture is known.
struct Piece {
    values: Vec<i16>,
    /// Units at the start of `values` to leave out.
    skip: usize,
    units: usize,
    /// What the running sums lack.
    add: [i16; 3],
}

/// Decodes intervals between restarts, which start afresh.
fn restarts(header: &Header, data: &[u8], pieces: &[Range<usize>]) -> Option<Vec<Piece>> {
    let units = header.units();
    if pieces.len() != units.div_ceil(header.restart) {
        return None;
    }
    pieces
        .par_iter()
        .enumerate()
        .map(|(index, range)| {
            let units = header.restart.min(units - index * header.restart);
            let mut run = Run::at(range.start * 8);
            for _ in 0..units {
                run.step(header, data)?;
            }
            (run.end <= range.end * 8).then_some(Piece {
                values: run.values,
                skip: 0,
                units,
                add: [0; 3],
            })
        })
        .collect()
}

/// Decodes one long stretch on several threads, as described at the top.
fn speculative(header: &Header, data: &[u8], end: usize, chunks: usize) -> Option<Vec<Piece>> {
    let size = end.div_ceil(chunks);
    let limit = end * 8;
    let runs: Vec<Run> = (0..chunks)
        .into_par_iter()
        .map(|index| {
            let stop = ((index + 1) * size * 8).min(limit);
            let mut run = Run::at(index * size * 8);
            while run.end < stop {
                let start = run.end;
                if run.step(header, data).is_some() && run.end <= limit {
                    continue;
                }
                // Up to seven bits fill the last byte.
                if start + 8 > limit {
                    break;
                }
                if index == 0 {
                    return None;
                }
                // Not in step yet. Try from the next bit.
                // Speculative starts can miss repeatedly. Keep the storage
                // but discard all coefficients, offsets and partial DC sums.
                run.values.clear();
                run.starts.clear();
                run.sums = [0; 3];
                run.end = start + 1;
            }
            Some(run)
        })
        .collect::<Option<_>>()?;
    // Each run but the last goes on until it meets the next one.
    let meets: Vec<(Run, usize)> = (0..chunks - 1)
        .into_par_iter()
        .map(|index| {
            let next = &runs[index + 1];
            let mut run = Run::at(runs[index].end);
            run.sums = runs[index].sums;
            loop {
                if let Ok(unit) = next.starts.binary_search(&(run.end as u32)) {
                    return Some((run, unit));
                }
                if run.end >= next.end {
                    return None;
                }
                run.step(header, data)?;
            }
        })
        .collect::<Option<_>>()?;
    // Where two runs meet, the true sums are known from the earlier one,
    // and the later one is off by the same amount from there on.
    let mut pieces = Vec::new();
    let mut skip = 0;
    let mut add = [0i16; 3];
    let mut meets = meets.into_iter();
    let mut runs = runs.into_iter().peekable();
    while let Some(run) = runs.next() {
        pieces.push(Piece {
            units: run.starts.len().checked_sub(skip)?,
            values: run.values,
            skip,
            add,
        });
        let (Some(next), Some((join, unit))) = (runs.peek(), meets.next()) else {
            break;
        };
        skip = unit;
        let sums = next.sums_before(header, unit);
        let next_add = std::array::from_fn(|color| {
            add[color]
                .wrapping_add(join.sums[color])
                .wrapping_sub(sums[color])
        });
        pieces.push(Piece {
            units: join.starts.len(),
            values: join.values,
            skip: 0,
            add,
        });
        add = next_add;
    }
    Some(pieces)
}

fn unpack(header: &Header) -> Option<Vec<Piece>> {
    let (data, pieces) = unstuffed(header.scan)?;
    if header.restart > 0 {
        return restarts(header, &data, &pieces);
    }
    let [whole] = pieces.as_slice() else {
        return None;
    };
    // Places are counted in bits.
    u32::try_from(whole.end * 8).ok()?;
    let chunks = (whole.end / LEAST_CHUNK).clamp(1, rayon::current_num_threads());
    let enough = |pieces: &Vec<Piece>| {
        let units: usize = pieces.iter().map(|piece| piece.units).sum();
        units >= header.units()
    };
    // A file whose codes do not fall into step is read in one go.
    speculative(header, &data, whole.end, chunks)
        .filter(enough)
        .or_else(|| speculative(header, &data, whole.end, 1).filter(enough))
}

/// The inverse transform of `size` low frequencies to as many pixels: what
/// each frequency adds to each pixel.
fn waves(size: usize) -> [[f32; 8]; 8] {
    let mut waves = [[0.0; 8]; 8];
    for (pixel, wave) in waves.iter_mut().enumerate().take(size) {
        wave[0] = 0.125f32.sqrt();
        for (frequency, value) in wave.iter_mut().enumerate().take(size).skip(1) {
            let turn = (2 * pixel + 1) as f32 * frequency as f32 / (2 * size) as f32;
            *value = 0.5 * (turn * std::f32::consts::PI).cos();
        }
    }
    waves
}

/// What turning a component's blocks into pixels needs.
struct Transform {
    across: [[f32; 8]; 8],
    down: [[f32; 8]; 8],
    /// Quantization by place in the kept coefficients.
    quant: [f32; 64],
}

impl Transform {
    fn new(component: &Component) -> Self {
        let mut quant = [0.0; 64];
        for (slot, value) in component.slots.iter().zip(&component.quant) {
            if *slot != UNUSED {
                quant[usize::from(*slot)] = *value;
            }
        }
        Self {
            across: waves(component.wide),
            down: waves(component.high),
            quant,
        }
    }

    /// Writes a block's pixels into `plane` from `at` on.
    fn run(
        &self,
        component: &Component,
        values: &[i16],
        add: i16,
        plane: &mut [f32],
        at: usize,
        stride: usize,
    ) {
        let (wide, high) = (component.wide, component.high);
        let mean = f32::from(values[0].wrapping_add(add)) * self.quant[0];
        if values[1..].iter().all(|value| *value == 0) {
            for y in 0..high {
                plane[at + y * stride..][..wide].fill(mean / 8.0);
            }
            return;
        }
        let mut rows = [[0.0f32; 8]; 8];
        for (y, row) in rows.iter_mut().enumerate().take(high) {
            for x in 0..wide {
                let place = y * wide + x;
                let value = if place == 0 {
                    mean
                } else {
                    f32::from(values[place]) * self.quant[place]
                };
                if value != 0.0 {
                    for (pixel, out) in row.iter_mut().enumerate().take(wide) {
                        *out += value * self.across[pixel][x];
                    }
                }
            }
        }
        for y in 0..high {
            let mut line = [0.0f32; 8];
            for (row, wave) in rows.iter().zip(&self.down[y]).take(high) {
                for (out, value) in line.iter_mut().zip(row) {
                    *out += value * wave;
                }
            }
            plane[at + y * stride..][..wide].copy_from_slice(&line[..wide]);
        }
    }
}

fn byte(value: f32) -> u8 {
    (value + 0.5) as u8
}

/// The picture at one `reduce`th of its size, 2, 4 or 8, rounded up. `None`
/// for a file this does not read, and for a damaged one.
pub(crate) fn decode(bytes: &[u8], reduce: usize) -> Option<Reduced> {
    let header = Header::read(bytes, reduce)?;
    let pieces = unpack(&header)?;
    // The number of each piece's first unit.
    let mut firsts = Vec::with_capacity(pieces.len());
    let mut units = 0;
    for piece in &pieces {
        firsts.push(units);
        units += piece.units;
    }
    let transforms: Vec<Transform> = header.components.iter().map(Transform::new).collect();
    let first = &header.components[0];
    let unit_wide = first.across * first.wide;
    let unit_high = first.down * first.high;
    let stride = header.units_across * unit_wide;
    let (width, height) = (
        header.width.div_ceil(reduce),
        header.height.div_ceil(reduce),
    );
    let mut rgba = vec![0u8; width * height * 4];
    rgba.par_chunks_mut(width * 4 * unit_high)
        .enumerate()
        .for_each_init(
            || vec![vec![0.0f32; stride * unit_high]; header.components.len()],
            |planes, (row, out)| {
                let start = row * header.units_across;
                let mut piece = firsts.partition_point(|first| *first <= start) - 1;
                for column in 0..header.units_across {
                    let unit = start + column;
                    while unit >= firsts[piece] + pieces[piece].units {
                        piece += 1;
                    }
                    let place = pieces[piece].skip + unit - firsts[piece];
                    let values = &pieces[piece].values[place * header.unit..][..header.unit];
                    for (index, component) in header.components.iter().enumerate() {
                        let kept = component.wide * component.high;
                        for block in 0..component.across * component.down {
                            let x = block % component.across * component.wide;
                            let y = block / component.across * component.high;
                            transforms[index].run(
                                component,
                                &values[component.start + block * kept..][..kept],
                                pieces[piece].add[index],
                                &mut planes[index],
                                y * stride + column * unit_wide + x,
                                stride,
                            );
                        }
                    }
                }
                for (y, line) in out.chunks_exact_mut(width * 4).enumerate() {
                    let part = |index: usize| &planes[index][y * stride..][..width];
                    let line = line.as_chunks_mut::<4>().0;
                    if planes.len() == 1 {
                        for (out, gray) in line.iter_mut().zip(part(0)) {
                            let gray = byte(gray + 128.0);
                            *out = [gray, gray, gray, 255];
                        }
                        continue;
                    }
                    let colors = part(0).iter().zip(part(1)).zip(part(2));
                    for (out, ((a, b), c)) in line.iter_mut().zip(colors) {
                        *out = if header.ycc {
                            let luma = a + 128.0;
                            [
                                byte(luma + 1.402 * c),
                                byte(luma - 0.344_136 * b - 0.714_136 * c),
                                byte(luma + 1.772 * b),
                                255,
                            ]
                        } else {
                            [byte(a + 128.0), byte(b + 128.0), byte(c + 128.0), 255]
                        };
                    }
                }
            },
        );
    Some(Reduced {
        width: width as u32,
        height: height as u32,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::jpeg::{JpegEncoder, PixelDensity};
    use image::{ExtendedColorType, RgbImage};

    /// Smooth shapes with some texture, large enough for several threads.
    fn picture(width: u32, height: u32) -> RgbImage {
        let mut seed = 3u32;
        RgbImage::from_fn(width, height, |x, y| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let noise = ((seed >> 16) & 31) as f32;
            let wave =
                |scale: f32, by: u32| ((by as f32 / scale).sin() * 90.0 + 110.0 + noise) as u8;
            image::Rgb([wave(90.0, x), wave(70.0, y), wave(130.0, x + y)])
        })
    }

    fn jpeg(image: &RgbImage) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut bytes, 90);
        encoder.set_pixel_density(PixelDensity::dpi(72));
        encoder
            .encode(
                image,
                image.width(),
                image.height(),
                ExtendedColorType::Rgb8,
            )
            .unwrap();
        bytes
    }

    /// The mean and largest difference to averages of the full picture.
    fn difference(bytes: &[u8], reduce: usize) -> (f64, u8) {
        let full = image::load_from_memory(bytes).unwrap().into_rgb8();
        let small = decode(bytes, reduce).unwrap();
        assert_eq!(small.width, full.width().div_ceil(reduce as u32));
        assert_eq!(small.height, full.height().div_ceil(reduce as u32));
        let (mut total, mut worst, mut count) = (0u64, 0, 0u64);
        for y in 0..full.height() / reduce as u32 {
            for x in 0..full.width() / reduce as u32 {
                let place = ((y * small.width + x) * 4) as usize;
                for channel in 0..3 {
                    let mut sum = 0u32;
                    for inner in 0..(reduce * reduce) as u32 {
                        let (dx, dy) = (inner % reduce as u32, inner / reduce as u32);
                        let pixel = full.get_pixel(x * reduce as u32 + dx, y * reduce as u32 + dy);
                        sum += u32::from(pixel.0[channel]);
                    }
                    let mean = (sum / (reduce * reduce) as u32) as u8;
                    let off = mean.abs_diff(small.rgba[place + channel]);
                    total += u64::from(off);
                    worst = worst.max(off);
                    count += 1;
                }
            }
        }
        (total as f64 / count as f64, worst)
    }

    #[test]
    fn reduced_pictures_match_averages_of_the_full_one() {
        let bytes = jpeg(&picture(1501, 1203));
        assert!(bytes.len() > 4 * LEAST_CHUNK, "enough for several threads");
        for reduce in [2, 4, 8] {
            let (mean, worst) = difference(&bytes, reduce);
            assert!(mean < 2.5 && worst < 40, "1/{reduce}: {mean} {worst}");
        }
    }

    #[test]
    fn threads_agree_with_one_reading() {
        let bytes = jpeg(&picture(1501, 1203));
        let header = Header::read(&bytes, 4).unwrap();
        let (data, pieces) = unstuffed(header.scan).unwrap();
        let end = pieces[0].end;
        let flat = |pieces: Vec<Piece>| {
            let mut all = Vec::new();
            for piece in pieces {
                for unit in piece
                    .values
                    .chunks_exact(header.unit)
                    .skip(piece.skip)
                    .take(piece.units)
                {
                    let mut unit = unit.to_vec();
                    for (component, start) in &header.blocks {
                        unit[*start] = unit[*start].wrapping_add(piece.add[*component]);
                    }
                    all.extend(unit);
                }
            }
            all.truncate(header.units() * header.unit);
            all
        };
        let one = flat(speculative(&header, &data, end, 1).unwrap());
        for chunks in [2, 3, 7, 16] {
            assert!(flat(speculative(&header, &data, end, chunks).unwrap()) == one);
        }
    }

    #[test]
    fn damaged_and_foreign_files_are_left_alone() {
        let bytes = jpeg(&picture(301, 203));
        assert!(decode(&bytes, 2).is_some());
        for cut in [2, 40, 300, bytes.len() / 2, bytes.len() - 2] {
            assert!(decode(&bytes[..cut], 2).is_none(), "cut at {cut}");
        }
        // Any byte may be wrong; none may cause a panic.
        for at in (0..bytes.len()).step_by(97) {
            for value in [0, 0x55, 0xff] {
                let mut bad = bytes.clone();
                bad[at] = value;
                let _ = decode(&bad, 8);
            }
        }
        assert!(decode(b"\x89PNG", 2).is_none());
    }
}
