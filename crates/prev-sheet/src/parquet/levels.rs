//! Small numbers packed in bits or as runs of one value: the levels that say
//! where nulls and lists are, and places in a dictionary. They are not
//! unpacked; marks let a reader begin near any of them.

/// Values between marks.
const EVERY: u32 = 1024;

/// The `width` bits (64 at most) from bit `at` on, lowest first; 0 beyond the
/// end.
pub(super) fn bits(data: &[u8], at: u64, width: u32) -> u64 {
    if width == 0 {
        return 0;
    }
    let byte = (at / 8) as usize;
    let shift = (at % 8) as u32;
    let mask = u64::MAX >> (64 - width);
    if width + shift <= 64
        && let Some(word) = data.get(byte..).and_then(|rest| rest.first_chunk::<8>())
    {
        return u64::from_le_bytes(*word) >> shift & mask;
    }
    let mut word = 0u128;
    for (place, &byte) in data.iter().skip(byte).take(9).enumerate() {
        word |= u128::from(byte) << (8 * place);
    }
    (word >> shift) as u64 & mask
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Run {
    Same(u32),
    /// The bit the next value is at.
    Packed(u64),
    /// As `Packed`, with the highest bit first, as old files have it.
    Reversed(u64),
}

/// A place among the numbers.
#[derive(Debug, Clone, Copy)]
pub(super) struct Place {
    next: usize,
    left: u32,
    run: Run,
}

/// Numbers of `width` bits in a stretch of a page's bytes.
#[derive(Debug, Clone)]
pub(super) struct Packed {
    end: usize,
    width: u32,
    first: Place,
    marks: Vec<Place>,
}

impl Packed {
    /// `None` when the width is impossible.
    pub fn new(start: usize, end: usize, width: u32) -> Option<Self> {
        (width <= 32).then_some(Self {
            end,
            width,
            first: Place {
                next: start,
                left: 0,
                run: Run::Same(0),
            },
            marks: Vec::new(),
        })
    }

    /// The old form without runs, highest bit first.
    pub fn reversed(start: usize, end: usize, width: u32, count: u32) -> Option<Self> {
        let mut packed = Self::new(start, end, width)?;
        packed.first = Place {
            next: end,
            left: count,
            run: Run::Reversed(start as u64 * 8),
        };
        Some(packed)
    }

    pub fn first(&self) -> Place {
        self.first
    }

    /// Goes to the next run if this one is used up. False at the end.
    fn ready(&self, data: &[u8], place: &mut Place) -> bool {
        while place.left == 0 {
            let mut head = 0u64;
            let mut shift = 0;
            loop {
                if place.next >= self.end || shift > 28 {
                    return false;
                }
                let Some(&byte) = data.get(place.next) else {
                    return false;
                };
                place.next += 1;
                head |= u64::from(byte & 0x7F) << shift;
                shift += 7;
                if byte < 0x80 {
                    break;
                }
            }
            let count = head >> 1;
            if head & 1 == 1 {
                // Groups of eight. The last may be cut where the data ends.
                let count = (count * 8).min(u64::from(u32::MAX));
                let have = (self.end - place.next) as u64;
                let bytes = (count * u64::from(self.width)).div_ceil(8).min(have);
                place.run = Run::Packed(place.next as u64 * 8);
                place.left = (bytes * 8)
                    .checked_div(u64::from(self.width))
                    .map_or(count, |fit| fit.min(count)) as u32;
                place.next += bytes as usize;
            } else {
                let bytes = self.width.div_ceil(8) as usize;
                let Some(value) = data
                    .get(place.next..place.next + bytes)
                    .filter(|_| place.next + bytes <= self.end)
                else {
                    return false;
                };
                place.run = Run::Same(
                    value
                        .iter()
                        .rev()
                        .fold(0, |all, &byte| all << 8 | u32::from(byte)),
                );
                place.next += bytes;
                place.left = count.min(u64::from(u32::MAX)) as u32;
            }
        }
        true
    }

    /// Passes over up to `most` values of one run. Returns how many, and the
    /// value if they are all the same.
    pub fn pass(&self, data: &[u8], place: &mut Place, most: u32) -> Option<(u32, Option<u32>)> {
        if !self.ready(data, place) {
            return None;
        }
        let count = place.left.min(most);
        place.left -= count;
        let bits = u64::from(count) * u64::from(self.width);
        Some(match &mut place.run {
            Run::Same(value) => (count, Some(*value)),
            Run::Packed(at) | Run::Reversed(at) => {
                *at += bits;
                (count, None)
            }
        })
    }

    pub fn next(&self, data: &[u8], place: &mut Place) -> Option<u32> {
        if !self.ready(data, place) {
            return None;
        }
        place.left -= 1;
        Some(match &mut place.run {
            Run::Same(value) => *value,
            Run::Packed(at) => {
                let value = bits(data, *at, self.width) as u32;
                *at += u64::from(self.width);
                value
            }
            Run::Reversed(at) => {
                let end = *at + u64::from(self.width);
                let value = (*at..end).fold(0, |value, bit| {
                    let byte = data.get((bit / 8) as usize).copied().unwrap_or(0);
                    value << 1 | u32::from(byte >> (7 - bit % 8) & 1)
                });
                *at = end;
                value
            }
        })
    }

    /// Makes the marks for `count` values.
    pub fn mark(&mut self, data: &[u8], count: u32) {
        let mut place = self.first;
        let mut done = 0;
        while done < count {
            self.marks.push(place);
            let mut left = EVERY.min(count - done);
            done += left;
            while left > 0 {
                match self.pass(data, &mut place, left) {
                    Some((passed, _)) => left -= passed,
                    None => return,
                }
            }
        }
    }

    /// The place of value `index`, going on from `near` if that is close
    /// before it.
    pub fn seek(&self, data: &[u8], index: u32, near: Option<(u32, Place)>) -> Option<Place> {
        let (mut at, mut place) = match near {
            Some((at, place)) if at <= index && index - at < EVERY => (at, place),
            _ => {
                let mark = index / EVERY;
                (mark * EVERY, *self.marks.get(mark as usize)?)
            }
        };
        while at < index {
            at += self.pass(data, &mut place, index - at)?.0;
        }
        Some(place)
    }

    pub fn weight(&self) -> usize {
        self.marks.capacity() * size_of::<Place>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_and_packed_values_are_read_from_any_place() {
        // 3000 times 5, then 0..8 packed in 3 bits, then 2000 times 1.
        let mut data = vec![0xF0, 0x2E, 5, 3, 0x88, 0xC6, 0xFA, 0xA0, 0x1F, 1];
        let expected: Vec<u32> = std::iter::repeat_n(5, 3000)
            .chain(0..8)
            .chain(std::iter::repeat_n(1, 2000))
            .collect();
        let count = expected.len() as u32;
        let mut packed = Packed::new(0, data.len(), 3).unwrap();
        packed.mark(&data, count);
        let mut place = packed.first();
        let read: Vec<u32> = std::iter::from_fn(|| packed.next(&data, &mut place)).collect();
        assert_eq!(read, expected);
        for index in [0, 1023, 1024, 2999, 3003, 3008, count - 1] {
            let mut place = packed.seek(&data, index, None).unwrap();
            assert_eq!(
                packed.next(&data, &mut place),
                Some(expected[index as usize])
            );
        }
        data.truncate(5);
        let mut cut = Packed::new(0, data.len(), 3).unwrap();
        cut.mark(&data, count);
        assert!(cut.seek(&data, count - 1, None).is_none());
    }

    #[test]
    fn old_levels_have_the_highest_bit_first() {
        let packed = Packed::reversed(0, 3, 3, 8).unwrap();
        let mut place = packed.first();
        let data = [0b0000_0101, 0b0011_1001, 0b0111_0111];
        let read: Vec<u32> = std::iter::from_fn(|| packed.next(&data, &mut place)).collect();
        assert_eq!(read, [0, 1, 2, 3, 4, 5, 6, 7]);
    }
}
