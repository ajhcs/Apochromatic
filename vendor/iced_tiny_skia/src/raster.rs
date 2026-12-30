use crate::core::image as raster;
use crate::core::{Bytes, Rectangle, Size};
use crate::graphics;

use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::RefCell;

#[derive(Debug)]
pub struct Pipeline {
    cache: RefCell<Cache>,
}

impl Pipeline {
    pub fn new() -> Self {
        Self {
            cache: RefCell::new(Cache::default()),
        }
    }

    pub fn load(
        &self,
        handle: &raster::Handle,
    ) -> Result<raster::Allocation, raster::Error> {
        let size = self.size(handle)?;

        #[allow(unsafe_code)]
        // SAFETY: size() validates the resident RGBA pixels or loads
        // the encoded picture. The allocation holds the handle itself.
        Ok(unsafe { raster::allocate(handle, size) })
    }

    pub fn dimensions(&self, handle: &raster::Handle) -> Option<Size<u32>> {
        self.size(handle).ok()
    }

    fn size(
        &self,
        handle: &raster::Handle,
    ) -> Result<Size<u32>, raster::Error> {
        // Apochromatic: iced routes allocation requests to the first
        // window. It may never draw this picture or trim its cache.
        // RGBA pixels are already in memory. Validate their backing
        // bytes here and cache only in the window that draws them.
        if let raster::Handle::Rgba { .. } = handle {
            let (width, height) = graphics::image::load(handle)?.dimensions();
            if width == 0 || height == 0 {
                return Err(raster::Error::Empty);
            }
            return Ok(Size::new(width, height));
        }

        let mut cache = self.cache.borrow_mut();
        let image = cache.allocate(handle)?;
        Ok(Size::new(image.width, image.height))
    }

    pub fn draw(
        &mut self,
        handle: &raster::Handle,
        filter_method: raster::FilterMethod,
        bounds: Rectangle,
        opacity: f32,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        transform: tiny_skia::Transform,
        clip_mask: Option<&tiny_skia::Mask>,
    ) {
        let mut cache = self.cache.borrow_mut();

        let Ok(image) = cache.allocate(handle) else {
            return;
        };

        let image = image.pixmap();
        let width_scale = bounds.width / image.width() as f32;
        let height_scale = bounds.height / image.height() as f32;

        // Apochromatic: just where it belongs. Its place was cut down to whole
        // pixels of the picture, which are many of the window for an enlarged one.
        let transform = transform
            .pre_translate(bounds.x, bounds.y)
            .pre_scale(width_scale, height_scale);

        let quality = match filter_method {
            raster::FilterMethod::Linear => tiny_skia::FilterQuality::Bilinear,
            raster::FilterMethod::Nearest => tiny_skia::FilterQuality::Nearest,
        };

        pixels.draw_pixmap(
            0,
            0,
            image,
            &tiny_skia::PixmapPaint {
                quality,
                opacity,
                ..Default::default()
            },
            transform,
            clip_mask,
        );
    }

    /// Apochromatic: whether nothing shows through a picture.
    pub fn is_opaque(&self, handle: &raster::Handle) -> bool {
        let mut cache = self.cache.borrow_mut();
        cache.allocate(handle).is_ok_and(|entry| entry.opaque)
    }

    /// Apochromatic: draws an upright picture by way of `blit`. Bounds are
    /// in pixels.
    pub fn draw_upright(
        &mut self,
        handle: &raster::Handle,
        filter_method: raster::FilterMethod,
        bounds: Rectangle,
        clip_bounds: Rectangle,
        pixels: &mut tiny_skia::PixmapMut<'_>,
    ) {
        let mut cache = self.cache.borrow_mut();
        let Ok(image) = cache.allocate(handle) else {
            return;
        };
        let target_width = pixels.width() as usize;
        crate::blit::draw(
            image.picture(),
            bounds,
            clip_bounds,
            filter_method == raster::FilterMethod::Linear,
            bytemuck::cast_slice_mut(pixels.data_mut()),
            target_width,
        );
    }

    pub fn trim_cache(&mut self) {
        self.cache.borrow_mut().trim();
    }
}

#[derive(Debug, Default)]
struct Cache {
    entries: FxHashMap<raster::Id, Result<Entry, raster::Error>>,
    hits: FxHashSet<raster::Id>,
}

impl Cache {
    fn allocate(
        &mut self,
        handle: &raster::Handle,
    ) -> Result<&mut Entry, raster::Error> {
        let id = handle.id();
        let _ = self.hits.insert(id);
        self.entries
            .entry(id)
            .or_insert_with(|| Entry::load(handle))
            .as_mut()
            .map_err(|error| error.clone())
    }

    fn trim(&mut self) {
        self.entries.retain(|key, _| self.hits.contains(key));
        self.hits.clear();
    }
}

#[derive(Debug)]
struct Entry {
    width: u32,
    height: u32,
    opaque: bool,
    pixels: Pixels,
}

#[derive(Debug)]
enum Pixels {
    /// Apochromatic: share an opaque picture with its handle. Swap red and
    /// blue on the way to the screen instead of keeping a second picture.
    OpaqueRgba(Bytes),
    /// tiny-skia also needs a premultiplied pixmap for the transformed path.
    Bgra(Vec<u32>),
}

impl Entry {
    fn load(handle: &raster::Handle) -> Result<Self, raster::Error> {
        let image = graphics::image::load(handle)?;
        let (width, height) = image.dimensions();
        if width == 0 || height == 0 {
            return Err(raster::Error::Empty);
        }

        // load validated the dimensions. Ignore any trailing storage.
        let len = width as usize * height as usize * 4;
        let mut bytes = image.into_raw();
        bytes.truncate(len);
        let opaque = bytes.chunks_exact(4).all(|pixel| pixel[3] == 255);
        let pixels =
            if opaque && bytemuck::try_cast_slice::<u8, u32>(&bytes).is_ok() {
                Pixels::OpaqueRgba(bytes)
            } else {
                Pixels::Bgra(bgra(&bytes))
            };
        Ok(Self {
            width,
            height,
            opaque,
            pixels,
        })
    }

    fn picture(&self) -> crate::blit::Picture<'_> {
        let (pixels, rgba) = match &self.pixels {
            Pixels::OpaqueRgba(bytes) => (bytemuck::cast_slice(bytes), true),
            Pixels::Bgra(pixels) => (pixels.as_slice(), false),
        };
        crate::blit::Picture {
            pixels,
            width: self.width as usize,
            opaque: self.opaque,
            rgba,
        }
    }

    fn pixmap(&mut self) -> tiny_skia::PixmapRef<'_> {
        if let Pixels::OpaqueRgba(bytes) = &self.pixels {
            self.pixels = Pixels::Bgra(bgra(bytes));
        }
        tiny_skia::PixmapRef::from_bytes(
            bytemuck::cast_slice(self.picture().pixels),
            self.width,
            self.height,
        )
        .expect("Build pixmap from image bytes")
    }
}

fn bgra(bytes: &[u8]) -> Vec<u32> {
    bytes
        .chunks_exact(4)
        .map(|pixel| match *pixel {
            [r, g, b, 255] => bytemuck::cast([b, g, r, 255u8]),
            [r, g, b, a] => bytemuck::cast(
                tiny_skia::ColorU8::from_rgba(b, g, r, a).premultiply(),
            ),
            _ => unreachable!(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opaque_picture_shares_until_a_transformation_needs_the_pixmap() {
        static ALIGNED: [u32; 2] = [
            u32::from_ne_bytes([24, 42, 235, 255]),
            u32::from_ne_bytes([90, 50, 81, 255]),
        ];
        let bytes = Bytes::from_static(bytemuck::cast_slice(&ALIGNED));
        let handle = raster::Handle::from_rgba(2, 1, bytes.clone());
        let mut entry = Entry::load(&handle).unwrap();
        let picture = entry.picture();
        assert!(picture.opaque && picture.rgba);
        assert_eq!(picture.pixels.as_ptr().cast::<u8>(), bytes.as_ptr());
        assert_eq!(entry.pixmap().data(), &[235, 42, 24, 255, 81, 50, 90, 255]);
        let picture = entry.picture();
        assert!(picture.opaque && !picture.rgba);
        assert_eq!(bytes[0], 24);
    }

    #[test]
    fn transparent_and_unaligned_pictures_use_a_premultiplied_buffer() {
        let alpha = raster::Handle::from_rgba(1, 1, vec![255, 0, 32, 128]);
        let mut entry = Entry::load(&alpha).unwrap();
        assert!(!entry.opaque && !entry.picture().rgba);
        assert_eq!(entry.pixmap().data(), &[16, 0, 128, 128]);

        static ALIGNED: [u32; 2] = [
            u32::from_ne_bytes([0, 2, 7, 31]),
            u32::from_ne_bytes([255, 0, 0, 0]),
        ];
        let bytes =
            Bytes::from_static(bytemuck::cast_slice(&ALIGNED)).slice(1..5);
        let mut odd =
            Entry::load(&raster::Handle::from_rgba(1, 1, bytes)).unwrap();
        assert!(!odd.picture().rgba);
        assert_eq!(odd.pixmap().data(), &[31, 7, 2, 255]);
    }

    #[test]
    fn missing_pixels_keep_returning_an_error() {
        let mut cache = Cache::default();
        let handle = raster::Handle::from_rgba(2, 1, vec![255; 4]);
        assert!(cache.allocate(&handle).is_err());
        assert!(cache.allocate(&handle).is_err());
    }
}

#[cfg(test)]
mod allocation_tests {
    use super::*;

    #[test]
    fn an_idle_window_keeps_no_pixels_for_other_windows() {
        let first = Pipeline::new();
        for alpha in [0, 128, 255] {
            let handle = raster::Handle::from_rgba(
                2,
                1,
                vec![15, 38, 7, alpha, 9, 71, 90, alpha],
            );
            let size = Size::new(2, 1);
            assert_eq!(first.dimensions(&handle), Some(size));
            let allocation = first.load(&handle).unwrap();
            assert_eq!(allocation.size(), size);
            assert_eq!(allocation.handle().id(), handle.id());
            drop(handle);

            let drawing = Pipeline::new();
            assert_eq!(drawing.is_opaque(allocation.handle()), alpha == 255);
            assert!(
                drawing
                    .cache
                    .borrow()
                    .entries
                    .contains_key(&allocation.handle().id())
            );
        }
        assert!(first.cache.borrow().entries.is_empty());
        assert!(first.cache.borrow().hits.is_empty());
    }

    #[test]
    fn rgba_allocation_still_validates_size_and_storage() {
        let pipeline = Pipeline::new();
        let empty = raster::Handle::from_rgba(0, 1, vec![]);
        let short = raster::Handle::from_rgba(2, 2, vec![0; 15]);
        assert!(matches!(pipeline.load(&empty), Err(raster::Error::Empty)));
        assert!(matches!(
            pipeline.load(&short),
            Err(raster::Error::Invalid(_))
        ));
        assert_eq!(pipeline.dimensions(&empty), None);
        assert_eq!(pipeline.dimensions(&short), None);
    }
}
