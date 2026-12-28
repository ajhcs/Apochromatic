//! Keep the exact pixels of earlier pages for a sharp return. Typical text
//! has large stretches of white and opaque gray. Photos can stay as drawn.

use std::sync::OnceLock;

use iced::widget::image::Handle;

pub(super) enum Tile {
    New(Handle),
    Color(Handle),
    Packed {
        width: u32,
        height: u32,
        bytes: Box<[u8]>,
        image: OnceLock<Handle>,
    },
}

impl Tile {
    pub(super) fn image(&self) -> &Handle {
        match self {
            Self::New(image) | Self::Color(image) => image,
            Self::Packed {
                width,
                height,
                bytes,
                image,
            } => image.get_or_init(|| {
                let len = *width as usize * *height as usize * 4;
                Handle::from_rgba(*width, *height, unpack(bytes, len))
            }),
        }
    }

    /// On the first trip past the page, try to pack each tile once.
    /// Next time only the unpacked copy needs to go.
    pub(super) fn put_away(&mut self) {
        match self {
            Self::New(image) => {
                if let Handle::Rgba {
                    width,
                    height,
                    pixels,
                    ..
                } = image
                    && let Some(len) = width.checked_mul(*height).and_then(|n| n.checked_mul(4))
                    && pixels.len() == len as usize
                    && let Some(bytes) = pack(pixels)
                {
                    *self = Self::Packed {
                        width: *width,
                        height: *height,
                        bytes,
                        image: OnceLock::new(),
                    };
                } else {
                    *self = Self::Color(image.clone());
                }
            }
            Self::Packed { image, .. } => {
                image.take();
            }
            Self::Color(_) => {}
        }
    }
}

// Sixteen pixels fit a cache line and are often all white. Keep a final
// short group as it is. These bytes never leave the viewer.
const WHITE: u8 = 0;
const GRAY: u8 = 1;
const RGBA: u8 = 2;

fn gray(block: &[u8; 64]) -> Option<[u8; 16]> {
    let mut values = [0; 16];
    let mut difference = 0;
    for (value, &[r, g, b, a]) in values.iter_mut().zip(block.as_chunks::<4>().0) {
        *value = r;
        difference |= (r ^ g) | (r ^ b) | !a;
    }
    (difference == 0).then_some(values)
}

fn pack(pixels: &[u8]) -> Option<Box<[u8]>> {
    let (blocks, end) = pixels.as_chunks::<64>();
    // Avoid allocating or scanning the rest of a photo.
    let mut sample = blocks.iter().step_by((blocks.len() / 16).max(1)).take(16);
    if !sample.any(|block| gray(block).is_some()) {
        return None;
    }
    let mut bytes = Vec::with_capacity(pixels.len() / 6);
    for block in blocks {
        if *block == [255; 64] {
            bytes.push(WHITE);
        } else if let Some(values) = gray(block) {
            bytes.push(GRAY);
            bytes.extend_from_slice(&values);
        } else {
            bytes.push(RGBA);
            bytes.extend_from_slice(block);
        }
        if bytes.len() + end.len() > pixels.len() / 2 {
            return None;
        }
    }
    bytes.extend_from_slice(end);
    Some(bytes.into_boxed_slice())
}

fn unpack(mut bytes: &[u8], len: usize) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(len);
    for _ in 0..len / 64 {
        let tag = bytes[0];
        bytes = &bytes[1..];
        match tag {
            WHITE => pixels.extend_from_slice(&[255; 64]),
            GRAY => {
                for &v in &bytes[..16] {
                    pixels.extend_from_slice(&[v, v, v, 255]);
                }
                bytes = &bytes[16..];
            }
            _ => {
                pixels.extend_from_slice(&bytes[..64]);
                bytes = &bytes[64..];
            }
        }
    }
    pixels.extend_from_slice(bytes);
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_gray_color_transparency_and_short_rows_round_trip() {
        let mut all = vec![255; 64 * 17];
        for value in 0..=255 {
            all.extend_from_slice(&[value, value, value, 255]);
        }
        all.extend_from_slice(&[1, 2, 3, 255].repeat(16));
        all.extend_from_slice(&[5, 5, 5, 254].repeat(16));
        for _ in 0..16 {
            let packed = pack(&all).unwrap();
            assert_eq!(unpack(&packed, all.len()), all);
            all.extend_from_slice(&[45, 100, 99, 3]);
        }
    }

    #[test]
    fn attempts_once_and_reopens_at_original_resolution() {
        let data = [20, 20, 20, 255].repeat(510 * 77);
        let mut tile = Tile::New(Handle::from_rgba(510, 77, data.clone()));
        for _ in 0..2 {
            tile.put_away();
            assert!(matches!(&tile, Tile::Packed { image, .. } if image.get().is_none()));
            let Handle::Rgba {
                width,
                height,
                pixels,
                ..
            } = tile.image()
            else {
                panic!()
            };
            assert_eq!((*width, *height), (510, 77));
            assert_eq!(pixels.as_ref(), data.as_slice());
        }
        let data = [20, 40, 60, 255].repeat(120 * 33);
        let mut photo = Tile::New(Handle::from_rgba(120, 33, data));
        photo.put_away();
        assert!(matches!(photo, Tile::Color(_)));
    }
}
