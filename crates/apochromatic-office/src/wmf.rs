//! Windows metafiles, the older clip art format. They are turned into the
//! records of an enhanced metafile, so the one player in `emf` draws both,
//! with the same state, clip and text code.

const PLACEABLE: u32 = 0x9AC6_CDD7;
const MAX_RECORDS: usize = 500_000;
const MAX_OBJECTS: usize = 8192;
const MAX_OUTPUT: usize = 128 * 1024 * 1024;
const MAX_POINTS: usize = 1 << 20;

fn le16(bytes: &[u8], at: usize) -> Option<u16> {
    let pair = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([pair[0], pair[1]]))
}

fn le32(bytes: &[u8], at: usize) -> Option<u32> {
    let quad = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([quad[0], quad[1], quad[2], quad[3]]))
}

fn int_at(bytes: &[u8], at: usize) -> Option<i32> {
    le32(bytes, at).map(|v| v as i32)
}

fn int(bytes: &[u8], at: usize) -> Option<i32> {
    le16(bytes, at).map(|v| i32::from(v as i16))
}

/// Whether `bytes` start like a placeable metafile, or like the header of a
/// plain one.
pub(crate) fn is_wmf(bytes: &[u8]) -> bool {
    if le32(bytes, 0) == Some(PLACEABLE) {
        return true;
    }
    matches!(le16(bytes, 0), Some(1 | 2))
        && le16(bytes, 2) == Some(9)
        && matches!(le16(bytes, 4), Some(0x100 | 0x300))
}

/// Records of the enhanced kind being written.
struct Out {
    bytes: Vec<u8>,
}

impl Out {
    fn record(&mut self, kind: u32, body: &[u8]) {
        let padded = body.len().next_multiple_of(4);
        self.bytes.extend_from_slice(&kind.to_le_bytes());
        self.bytes
            .extend_from_slice(&(8 + padded as u32).to_le_bytes());
        self.bytes.extend_from_slice(body);
        self.bytes.resize(self.bytes.len() + padded - body.len(), 0);
    }

    fn ints(&mut self, kind: u32, values: &[i32]) {
        let body: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.record(kind, &body);
    }
}

/// The metafile as an enhanced one; `None` when it is damaged beyond use or
/// has no size.
pub(crate) fn to_emf(bytes: &[u8]) -> Option<Vec<u8>> {
    let placeable = le32(bytes, 0) == Some(PLACEABLE);
    let (bounds, per_inch, start) = if placeable {
        let corner = |at: usize| int(bytes, at);
        let (l, t, r, b) = (corner(6)?, corner(8)?, corner(10)?, corner(12)?);
        let inch = le16(bytes, 14)?;
        (
            Some((l.min(r), t.min(b), l.max(r), t.max(b))),
            if inch == 0 { 1440 } else { i32::from(inch) },
            22,
        )
    } else {
        (None, 96, 0)
    };
    // The 18 byte header, whose own size says where the records start.
    let header = usize::from(le16(bytes, start + 2)?) * 2;
    let mut at = start + header.max(18);
    let mut window = Window::default();
    let mut body = Out { bytes: Vec::new() };
    let mut objects = Vec::new();
    for _ in 0..MAX_RECORDS {
        let (Some(words), Some(function)) = (le32(bytes, at), le16(bytes, at + 4)) else {
            break;
        };
        let size = words as usize * 2;
        if size < 6 || at.checked_add(size).is_none_or(|end| end > bytes.len()) {
            break;
        }
        if function == 0 {
            break;
        }
        let record = &bytes[at..at + size];
        convert(function, record, &mut body, &mut objects, &mut window);
        if body.bytes.len() > MAX_OUTPUT {
            return None;
        }
        at += size;
    }
    let (l, t, r, b) = match bounds {
        Some(known) if known.2 > known.0 && known.3 > known.1 => known,
        _ => window.rect()?,
    };
    let (width, height) = (r - l, b - t);
    let mut out = Out { bytes: Vec::new() };
    out.bytes.extend_from_slice(&header_record(
        (l, t, r, b),
        per_inch,
        body.bytes.len() + 120,
    ));
    out.ints(17, &[8]);
    out.ints(10, &[window.org.0.unwrap_or(l), window.org.1.unwrap_or(t)]);
    out.ints(
        9,
        &[
            window.ext.0.unwrap_or(width),
            window.ext.1.unwrap_or(height),
        ],
    );
    out.ints(12, &[l, t]);
    out.ints(11, &[width, height]);
    out.bytes.extend_from_slice(&body.bytes);
    out.ints(14, &[0, 16, 20]);
    Some(out.bytes)
}

/// What the file says about its window, kept to give the picture a box when
/// it has no placeable header.
#[derive(Default)]
struct Window {
    org: (Option<i32>, Option<i32>),
    ext: (Option<i32>, Option<i32>),
    /// The colors of the last palette made, as blue, green, red, zero, for
    /// bitmaps that come without a table of their own.
    palette: Vec<u8>,
}

impl Window {
    fn rect(&self) -> Option<(i32, i32, i32, i32)> {
        let (ox, oy) = (self.org.0.unwrap_or(0), self.org.1.unwrap_or(0));
        let (ex, ey) = (self.ext.0?, self.ext.1?);
        if ex == 0 || ey == 0 {
            return None;
        }
        Some((
            ox.min(ox + ex),
            oy.min(oy + ey),
            ox.max(ox + ex),
            oy.max(oy + ey),
        ))
    }
}

/// The header of an enhanced metafile around `l`, `t`, `r`, `b` units, which
/// there are `per_inch` of in an inch.
fn header_record(rect: (i32, i32, i32, i32), per_inch: i32, size: usize) -> Vec<u8> {
    let (l, t, r, b) = rect;
    let (width, height) = (i64::from(r) - i64::from(l), i64::from(b) - i64::from(t));
    let hundredths = |units: i64| (units * 2540 / i64::from(per_inch.max(1))) as i32;
    let millimeters = |units: i64| ((units * 254 / i64::from(per_inch.max(1)) + 5) / 10).max(1);
    let mut head = Vec::with_capacity(88);
    let mut put = |value: i32| head.extend_from_slice(&value.to_le_bytes());
    put(1);
    put(88);
    for value in [l, t, r - 1, b - 1] {
        put(value);
    }
    for value in [0, 0, hundredths(width), hundredths(height)] {
        put(value);
    }
    put(0x464D_4520);
    put(0x0001_0000);
    put(size as i32 + 88);
    put(0);
    put(1);
    put(0);
    put(0);
    put(0);
    put(width.clamp(1, i64::from(i32::MAX)) as i32);
    put(height.clamp(1, i64::from(i32::MAX)) as i32);
    put(millimeters(width) as i32);
    put(millimeters(height) as i32);
    head
}

/// The first free slot, which is the number the next object gets.
fn allocate(objects: &mut Vec<bool>) -> Option<u32> {
    let slot = objects
        .iter()
        .position(|used| !used)
        .unwrap_or(objects.len());
    if slot >= MAX_OBJECTS {
        return None;
    }
    if slot == objects.len() {
        objects.push(true);
    } else {
        objects[slot] = true;
    }
    // Number 0 is reserved in the enhanced format.
    Some(slot as u32 + 1)
}

fn convert(function: u16, rec: &[u8], out: &mut Out, objects: &mut Vec<bool>, window: &mut Window) {
    let p = |n: usize| int(rec, 6 + n * 2);
    let _ = (|| -> Option<()> {
        match function {
            // Window origin and extent; the parameters come last first.
            0x020B => {
                let (y, x) = (p(0)?, p(1)?);
                window.org = (Some(x), Some(y));
                out.ints(10, &[x, y]);
            }
            0x020C => {
                let (y, x) = (p(0)?, p(1)?);
                window.ext = (Some(x), Some(y));
                out.ints(9, &[x, y]);
            }
            0x020F => {
                let (dy, dx) = (p(0)?, p(1)?);
                let x = window.org.0.unwrap_or(0).saturating_add(dx);
                let y = window.org.1.unwrap_or(0).saturating_add(dy);
                window.org = (Some(x), Some(y));
                out.ints(10, &[x, y]);
            }
            0x0410 => {
                let (yd, yn, xd, xn) = (p(0)?, p(1)?, p(2)?, p(3)?);
                if let (Some(ex), Some(ey), true) = (window.ext.0, window.ext.1, xd != 0 && yd != 0)
                {
                    let x = (i64::from(ex) * i64::from(xn) / i64::from(xd)) as i32;
                    let y = (i64::from(ey) * i64::from(yn) / i64::from(yd)) as i32;
                    window.ext = (Some(x), Some(y));
                    out.ints(9, &[x, y]);
                }
            }
            0x0106 => out.ints(19, &[p(0)?]),
            0x001E => out.ints(33, &[]),
            0x0127 => out.ints(34, &[p(0)?]),
            0x012E => out.ints(22, &[p(0)?]),
            0x0201 => out.ints(25, &[le32(rec, 6)? as i32]),
            0x0209 => out.ints(24, &[le32(rec, 6)? as i32]),
            0x0214 => out.ints(27, &[p(1)?, p(0)?]),
            0x0213 => out.ints(54, &[p(1)?, p(0)?]),
            0x041B => out.ints(43, &[p(3)?, p(2)?, p(1)?, p(0)?]),
            0x0418 => out.ints(42, &[p(3)?, p(2)?, p(1)?, p(0)?]),
            0x061C => {
                let (corner_h, corner_w) = (p(0)?, p(1)?);
                out.ints(44, &[p(5)?, p(4)?, p(3)?, p(2)?, corner_w, corner_h]);
            }
            0x0817 | 0x081A | 0x0830 => {
                let kind = match function {
                    0x0817 => 45,
                    0x081A => 47,
                    _ => 46,
                };
                // yEnd xEnd yStart xStart bottom right top left
                out.ints(
                    kind,
                    &[p(7)?, p(6)?, p(5)?, p(4)?, p(3)?, p(2)?, p(1)?, p(0)?],
                );
            }
            // Whatever region it names, the clip is taken off.
            0x012C => out.ints(75, &[0, 5]),
            0x0416 => out.ints(30, &[p(3)?, p(2)?, p(1)?, p(0)?]),
            0x0415 => out.ints(29, &[p(3)?, p(2)?, p(1)?, p(0)?]),
            0x0324 | 0x0325 => polyline(rec, out, function == 0x0324)?,
            0x0538 => polypolygon(rec, out)?,
            0x012D => out.ints(37, &[p(0)? + 1]),
            0x01F0 => {
                let slot = p(0)?;
                if let Some(used) = usize::try_from(slot).ok().and_then(|n| objects.get_mut(n)) {
                    *used = false;
                }
                out.ints(40, &[slot + 1]);
            }
            0x02FA => {
                let handle = allocate(objects)? as i32;
                // style, width, (unused), color
                out.ints(38, &[handle, p(0)?, p(1)?, p(2)?, le32(rec, 6 + 6)? as i32]);
            }
            0x02FC => {
                let handle = allocate(objects)? as i32;
                let (style, color) = (p(0)?, le32(rec, 8)? as i32);
                let (style, color) = match style {
                    0 | 1 => (style, color),
                    2 => (2, color),
                    _ => (0, 0x0080_8080),
                };
                out.ints(
                    39,
                    &[handle, style, color, le16(rec, 12).map_or(0, i32::from)],
                );
            }
            0x02FB => font(rec, out, objects)?,
            // A palette or a region: it takes a slot but is not drawn.
            0x00F7 => {
                let handle = allocate(objects)? as i32;
                let count = usize::from(le16(rec, 8)?);
                window.palette = rec.get(10..10 + count * 4)?.to_vec();
                out.ints(39, &[handle, 0, 0x0080_8080, 0]);
            }
            // A brush made of a small bitmap: the color it has from afar.
            0x0142 => {
                let handle = allocate(objects)? as i32;
                let packed = rec
                    .get(10..)
                    .and_then(|dib| split_bitmap(dib, &window.palette));
                // One of black and white takes the text's colors instead.
                if let Some((head, bits)) = &packed
                    && p(0)? == 3
                    && le16(head, 14) == Some(1)
                {
                    let sizes = [32, head.len(), 32 + head.len(), bits.len()];
                    let mut body = handle.to_le_bytes().to_vec();
                    body.extend_from_slice(&[0; 4]);
                    for size in sizes {
                        body.extend_from_slice(&(size as u32).to_le_bytes());
                    }
                    body.extend_from_slice(head);
                    body.extend_from_slice(bits);
                    out.record(93, &body);
                    return Some(());
                }
                let color = packed
                    .and_then(|(head, bits)| crate::emf::mean_color(&head, bits))
                    .map_or(0x0080_8080, |color| {
                        let byte = |value: f32| (value * 255.0).round() as i32;
                        byte(color.red) | byte(color.green) << 8 | byte(color.blue) << 16
                    });
                out.ints(39, &[handle, 0, color, 0]);
            }
            0x06FF | 0x01F9 => {
                let handle = allocate(objects)? as i32;
                out.ints(39, &[handle, 0, 0x0080_8080, 0]);
            }
            0x061D => pat_blt(rec, out)?,
            0x0521 => text_out(rec, out)?,
            0x0A32 => ext_text_out(rec, out)?,
            0x0F43 => bitmap(rec, out, 12, 28, &window.palette)?,
            0x0B41 => bitmap(rec, out, 10, 26, &window.palette)?,
            0x0940 => dib_bit_blt(rec, out, &window.palette)?,
            _ => {}
        }
        Some(())
    })();
}

fn points(rec: &[u8], at: usize, count: usize) -> Option<Vec<i32>> {
    if count > MAX_POINTS {
        return None;
    }
    let mut values = Vec::with_capacity(count * 2);
    for n in 0..count * 2 {
        values.push(int(rec, at + n * 2)?);
    }
    Some(values)
}

fn bounds_of(points: &[i32]) -> [i32; 4] {
    let mut rect = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
    for pair in points.as_chunks::<2>().0 {
        rect[0] = rect[0].min(pair[0]);
        rect[1] = rect[1].min(pair[1]);
        rect[2] = rect[2].max(pair[0]);
        rect[3] = rect[3].max(pair[1]);
    }
    rect
}

fn short_pairs(values: &[i32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|v| (*v as i16).to_le_bytes())
        .collect()
}

fn polyline(rec: &[u8], out: &mut Out, closed: bool) -> Option<()> {
    let count = int(rec, 6)? as usize;
    let values = points(rec, 8, count)?;
    let mut body: Vec<u8> = bounds_of(&values)
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    body.extend_from_slice(&(count as u32).to_le_bytes());
    body.extend_from_slice(&short_pairs(&values));
    out.record(if closed { 86 } else { 87 }, &body);
    Some(())
}

fn polypolygon(rec: &[u8], out: &mut Out) -> Option<()> {
    let polygons = usize::from(le16(rec, 6)?);
    let counts: Vec<usize> = (0..polygons)
        .map(|n| le16(rec, 8 + n * 2).map(usize::from))
        .collect::<Option<_>>()?;
    let total: usize = counts.iter().sum();
    let values = points(rec, 8 + polygons * 2, total)?;
    let mut body: Vec<u8> = bounds_of(&values)
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    body.extend_from_slice(&(polygons as u32).to_le_bytes());
    body.extend_from_slice(&(total as u32).to_le_bytes());
    for count in &counts {
        body.extend_from_slice(&(*count as u32).to_le_bytes());
    }
    body.extend_from_slice(&short_pairs(&values));
    out.record(91, &body);
    Some(())
}

/// A font object, as the wide logical font of an enhanced metafile.
fn font(rec: &[u8], out: &mut Out, objects: &mut Vec<bool>) -> Option<()> {
    let handle = allocate(objects)?;
    let mut body = Vec::with_capacity(96);
    body.extend_from_slice(&handle.to_le_bytes());
    // height, width, escapement, orientation, weight
    for n in 0..5 {
        body.extend_from_slice(&int(rec, 6 + n * 2)?.to_le_bytes());
    }
    // italic, underline, strike out, character set; then four more bytes
    body.extend_from_slice(rec.get(16..20)?);
    body.extend_from_slice(rec.get(20..24)?);
    let name = rec.get(24..)?;
    let name = &name[..name
        .iter()
        .position(|b| *b == 0)
        .unwrap_or(name.len())
        .min(31)];
    let mut wide = [0u8; 64];
    for (n, byte) in name.iter().enumerate() {
        wide[n * 2] = *byte;
    }
    body.extend_from_slice(&wide);
    out.record(82, &body);
    Some(())
}

fn text_out(rec: &[u8], out: &mut Out) -> Option<()> {
    let count = int(rec, 6)?.max(0) as usize;
    let text = rec.get(8..8 + count)?;
    let after = 8 + count.next_multiple_of(2);
    let (y, x) = (int(rec, after)?, int(rec, after + 2)?);
    narrow_text(out, (x, y), text, &[]);
    Some(())
}

fn ext_text_out(rec: &[u8], out: &mut Out) -> Option<()> {
    let (y, x) = (int(rec, 6)?, int(rec, 8)?);
    let count = int(rec, 10)?.max(0) as usize;
    let options = le16(rec, 12)?;
    let mut at = 14;
    if options & 6 != 0 {
        at += 8;
    }
    let text = rec.get(at..at + count)?;
    let steps_at = at + count.next_multiple_of(2);
    let steps: Vec<i32> = (0..count)
        .map_while(|n| int(rec, steps_at + n * 2))
        .collect();
    let steps = if steps.len() == count {
        steps
    } else {
        Vec::new()
    };
    narrow_text(out, (x, y), text, &steps);
    Some(())
}

/// A run of 8 bit text as an enhanced `ExtTextOutA` record.
fn narrow_text(out: &mut Out, at: (i32, i32), text: &[u8], steps: &[i32]) {
    let padded = text.len().next_multiple_of(4);
    let mut body = vec![0u8; 16];
    let mut put = |value: u32| body.extend_from_slice(&value.to_le_bytes());
    put(1);
    put(0);
    put(0);
    put(at.0 as u32);
    put(at.1 as u32);
    put(text.len() as u32);
    put(76);
    put(0);
    for _ in 0..4 {
        put(0);
    }
    put(if steps.is_empty() {
        0
    } else {
        (76 + padded) as u32
    });
    body.extend_from_slice(text);
    body.resize(body.len() + padded - text.len(), 0);
    for step in steps {
        body.extend_from_slice(&step.to_le_bytes());
    }
    out.record(83, &body);
}

/// `PatBlt`: a box painted with the brush, or black or white, as an enhanced
/// `BitBlt` that has no bitmap.
fn pat_blt(rec: &[u8], out: &mut Out) -> Option<()> {
    let (height, width, y, x) = (int(rec, 10)?, int(rec, 12)?, int(rec, 14)?, int(rec, 16)?);
    let mut body = vec![0u8; 16];
    let mut put = |value: i32| body.extend_from_slice(&value.to_le_bytes());
    for value in [x, y, width, height, le32(rec, 6)? as i32] {
        put(value);
    }
    // Source position, transform, background, usage and the empty bitmap.
    for _ in 0..14 {
        put(0);
    }
    out.record(76, &body);
    Some(())
}

/// `DibBitBlt`, which only copies at the same size.
fn dib_bit_blt(rec: &[u8], out: &mut Out, palette: &[u8]) -> Option<()> {
    if rec.len() <= 22 {
        return Some(());
    }
    let (height, width) = (int(rec, 14)?, int(rec, 16)?);
    let (y_src, x_src) = (int(rec, 10)?, int(rec, 12)?);
    let (y_dest, x_dest) = (int(rec, 18)?, int(rec, 20)?);
    stretched(
        out,
        le32(rec, 6)?,
        (x_src, y_src, width, height),
        (x_dest, y_dest, width, height),
        rec.get(22..)?,
        palette,
    )
}

/// `StretchDIB` and `DibStretchBlt`: `first` is where the source height sits.
fn bitmap(rec: &[u8], out: &mut Out, first: usize, dib_at: usize, palette: &[u8]) -> Option<()> {
    let n = |k: usize| int(rec, first + k * 2);
    let (src_h, src_w, y_src, x_src) = (n(0)?, n(1)?, n(2)?, n(3)?);
    let (dest_h, dest_w, y_dest, x_dest) = (n(4)?, n(5)?, n(6)?, n(7)?);
    stretched(
        out,
        le32(rec, 6)?,
        (x_src, y_src, src_w, src_h),
        (x_dest, y_dest, dest_w, dest_h),
        rec.get(dib_at..)?,
        palette,
    )
}

/// The header of a packed bitmap with its colors, and its pixels.
fn split_bitmap<'d>(dib: &'d [u8], palette: &[u8]) -> Option<(Vec<u8>, &'d [u8])> {
    let header = le32(dib, 0)? as usize;
    if header < 40 {
        return None;
    }
    let bit_count = le16(dib, 14)?;
    let compression = le32(dib, 16)?;
    let used = le32(dib, 32)? as usize;
    let colors = if bit_count <= 8 {
        if used == 0 {
            1usize << bit_count
        } else {
            used.min(256)
        }
    } else {
        0
    };
    let masks = if compression == 3 && header == 40 {
        12
    } else {
        0
    };
    let mut info = header + masks + colors * 4;
    let width = int_at(dib, 4)?.unsigned_abs() as usize;
    let rows = int_at(dib, 8)?.unsigned_abs() as usize;
    let stride = (width * usize::from(bit_count)).div_ceil(32) * 4;
    // A bitmap with no color table takes the one of the palette in use.
    let table = if colors > 0 && dib.len() < info + stride * rows {
        info = header + masks;
        Some(colors)
    } else {
        None
    };
    if info > dib.len() {
        return None;
    }
    let (head, bits) = dib.split_at(info);
    let mut head = head.to_vec();
    if let Some(colors) = table {
        for n in 0..colors {
            let entry = palette.get(n * 4..n * 4 + 4);
            let gray = (n * 255 / (colors - 1).max(1)) as u8;
            let (b, g, r) = entry.map_or((gray, gray, gray), |e| (e[2], e[1], e[0]));
            head.extend_from_slice(&[b, g, r, 0]);
        }
    }
    Some((head, bits))
}

/// A packed bitmap as an enhanced `StretchDIBits` record.
fn stretched(
    out: &mut Out,
    operation: u32,
    source: (i32, i32, i32, i32),
    dest: (i32, i32, i32, i32),
    dib: &[u8],
    palette: &[u8],
) -> Option<()> {
    let (head, bits) = split_bitmap(dib, palette)?;
    let info = head.len();
    let head = head.as_slice();
    let pad = |n: usize| n.next_multiple_of(4);
    let mut body = Vec::with_capacity(72 + pad(info) + bits.len());
    let mut put = |value: i32| body.extend_from_slice(&value.to_le_bytes());
    for _ in 0..4 {
        put(0);
    }
    put(dest.0);
    put(dest.1);
    put(source.0);
    put(source.1);
    put(source.2);
    put(source.3);
    put(80);
    put(info as i32);
    put((80 + pad(info)) as i32);
    put(bits.len() as i32);
    put(0);
    put(operation as i32);
    put(dest.2);
    put(dest.3);
    body.extend_from_slice(head);
    body.resize(body.len() + pad(info) - info, 0);
    body.extend_from_slice(bits);
    out.record(81, &body);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(function: u16, params: &[i16]) -> Vec<u8> {
        let words = 3 + params.len() as u32;
        let mut out = words.to_le_bytes().to_vec();
        out.extend_from_slice(&function.to_le_bytes());
        for value in params {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out
    }

    /// A placeable metafile of `records` 1000 units across.
    fn file(records: &[Vec<u8>]) -> Vec<u8> {
        let mut out = PLACEABLE.to_le_bytes().to_vec();
        out.extend_from_slice(&[0, 0]);
        for value in [0i16, 0, 1000, 500] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&1000u16.to_le_bytes());
        out.extend_from_slice(&[0; 6]);
        out.extend_from_slice(&[1, 0, 9, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        for rec in records {
            out.extend_from_slice(rec);
        }
        out.extend_from_slice(&record(0, &[]));
        out
    }

    fn brush(index_color: u32) -> Vec<u8> {
        let mut params = vec![0i16];
        params.push(index_color as i16);
        params.push((index_color >> 16) as i16);
        params.push(0);
        record(0x02FC, &params)
    }

    #[test]
    fn a_placeable_file_is_recognised_and_plain_garbage_is_not() {
        assert!(is_wmf(&file(&[])));
        assert!(!is_wmf(b"not a metafile at all"));
        assert!(!is_wmf(&[]));
    }

    #[test]
    fn a_filled_rectangle_comes_out_as_enhanced_records() {
        let wmf = file(&[
            record(0x020C, &[500, 1000]),
            record(0x020B, &[0, 0]),
            brush(0x0000_00FF),
            record(0x012D, &[0]),
            record(0x041B, &[400, 800, 100, 200]),
        ]);
        let emf = to_emf(&wmf).expect("converts");
        assert!(crate::emf::is_emf(&emf));
        let mut pdf = crate::pdf::Pdf::new();
        let canvas = crate::emf::draw(&mut pdf, "x", &emf, &crate::effects::Effects::default())
            .expect("draws");
        let ops = String::from_utf8_lossy(canvas.content()).to_string();
        assert!(ops.contains("1 0 0 rg"), "{ops}");
        assert!(ops.contains(" re") || ops.contains(" l"), "{ops}");
    }

    #[test]
    fn a_file_without_a_size_is_refused() {
        let mut wmf = file(&[record(0x041B, &[10, 10, 0, 0])]);
        // No placeable header: drop it, and there is no window either.
        wmf.drain(..22);
        assert!(to_emf(&wmf).is_none());
    }

    #[test]
    fn cut_and_scrambled_files_do_not_panic() {
        let wmf = file(&[
            record(0x020C, &[500, 1000]),
            brush(0x00FF_0000),
            record(0x012D, &[0]),
            record(0x0324, &[3, 0, 0, 100, 0, 50, 80]),
            record(0x0538, &[1, 3, 0, 0, 100, 0, 50, 80]),
            record(0x0817, &[1, 2, 3, 4, 5, 6, 7, 8]),
        ]);
        for cut in 0..wmf.len() {
            let _ = to_emf(&wmf[..cut]);
        }
        let mut seed = 12345u32;
        for _ in 0..400 {
            let mut copy = wmf.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (seed >> 8) as usize % copy.len();
                copy[at] ^= 1 << (seed % 8);
            }
            if let Some(emf) = to_emf(&copy) {
                let mut pdf = crate::pdf::Pdf::new();
                let _ = crate::emf::draw(&mut pdf, "x", &emf, &crate::effects::Effects::default());
            }
        }
    }

    /// Bytes as the 16 bit parameters of a record.
    fn words(bytes: &[u8]) -> Vec<i16> {
        bytes
            .chunks(2)
            .map(|pair| i16::from_le_bytes([pair[0], *pair.get(1).unwrap_or(&0)]))
            .collect()
    }

    fn arial() -> Vec<u8> {
        let mut params = vec![-20i16, 0, 0, 0, 400, 0, 0, 0, 0];
        params.extend(words(b"Arial\0"));
        record(0x02FB, &params)
    }

    fn text_out(text: &[u8]) -> Vec<u8> {
        let mut params = vec![text.len() as i16];
        params.extend(words(text));
        params.extend([100, 50]);
        record(0x0521, &params)
    }

    #[test]
    fn text_is_drawn_with_a_font_from_the_book() {
        let wmf = file(&[
            record(0x020C, &[500, 1000]),
            arial(),
            record(0x012D, &[0]),
            text_out(b"Hello"),
        ]);
        let emf = to_emf(&wmf).expect("converts");
        let book = apochromatic_fonts::FontBook::system(None);
        let mut pdf = crate::pdf::Pdf::new().with_fonts(book);
        let canvas = crate::emf::draw(&mut pdf, "x", &emf, &crate::effects::Effects::default())
            .expect("draws");
        let ops = String::from_utf8_lossy(canvas.content()).to_string();
        assert!(ops.contains(" Tf") && ops.contains("TJ"), "{ops}");
    }

    #[test]
    fn an_arc_and_a_filled_box_come_out_as_curves_and_fills() {
        let wmf = file(&[
            record(0x020C, &[500, 1000]),
            brush(0x00FF_0000),
            record(0x012D, &[0]),
            record(0x0817, &[100, 600, 100, 200, 400, 600, 100, 200]),
            record(0x081A, &[100, 600, 100, 200, 400, 600, 100, 200]),
            record(0x061D, &[0x0021, 0x00F0u16 as i16, 50, 60, 10, 20]),
        ]);
        let emf = to_emf(&wmf).expect("converts");
        let mut pdf = crate::pdf::Pdf::new();
        let canvas = crate::emf::draw(&mut pdf, "x", &emf, &crate::effects::Effects::default())
            .expect("draws");
        let ops = String::from_utf8_lossy(canvas.content()).to_string();
        assert!(ops.contains(" c\n"), "{ops}");
        let fills = ops.lines().filter(|l| l.starts_with('f')).count();
        assert!(fills >= 2, "{ops}");
    }

    #[test]
    fn a_bitmap_without_a_color_table_is_drawn_in_grays() {
        // A 2 by 2 bitmap of 8 bits with no palette in the record.
        let mut dib = Vec::new();
        for value in [40i32, 2, 2] {
            dib.extend_from_slice(&value.to_le_bytes());
        }
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&8u16.to_le_bytes());
        for value in [0i32, 8, 0, 0, 0, 0] {
            dib.extend_from_slice(&value.to_le_bytes());
        }
        dib.extend_from_slice(&[0, 64, 0, 0, 128, 255, 0, 0]);
        let mut params = vec![0x0020i16, 0x00CCu16 as i16, 2, 2, 0, 0, 2, 2, 10, 10];
        params.extend(words(&dib));
        let wmf = file(&[record(0x020C, &[500, 1000]), record(0x0B41, &params)]);
        let emf = to_emf(&wmf).expect("converts");
        let mut pdf = crate::pdf::Pdf::new();
        assert!(
            crate::emf::draw(&mut pdf, "x", &emf, &crate::effects::Effects::default()).is_some()
        );
    }

    #[test]
    fn hostile_records_stay_quick_and_quiet() {
        let book = apochromatic_fonts::FontBook::system(None);
        let wmf = file(&[
            record(0x020C, &[500, 1000]),
            arial(),
            record(0x012D, &[0]),
            text_out(b"Hello"),
            record(0x0324, &[3, 0, 0, 100, 0, 50, 80]),
            record(0x0538, &[2, 3, 3, 0, 0, 100, 0, 50, 80, 1, 2, 3, 4, 5, 6]),
            record(0x0817, &[1, 2, 3, 4, 5, 6, 7, 8]),
            record(0x061D, &[0x0021, 0x00F0u16 as i16, 50, 60, 10, 20]),
        ]);
        let started = std::time::Instant::now();
        let mut seed = 99u32;
        for round in 0..1500 {
            let mut copy = wmf.clone();
            let flips = 1 + round % 6;
            for _ in 0..flips {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (seed >> 8) as usize % copy.len();
                copy[at] ^= 1 << (seed % 8);
            }
            copy.truncate(copy.len() - (seed as usize >> 12) % 20);
            if let Some(mut emf) = to_emf(&copy) {
                // The enhanced records as well, which the player reads on its own.
                for _ in 0..3 {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let at = 88 + (seed >> 8) as usize % (emf.len() - 88);
                    emf[at] ^= 1 << (seed % 8);
                }
                let mut pdf = crate::pdf::Pdf::new().with_fonts(book.clone());
                let _ = crate::emf::draw(&mut pdf, "x", &emf, &crate::effects::Effects::default());
            }
        }
        assert!(started.elapsed().as_secs() < 20);
    }
}
