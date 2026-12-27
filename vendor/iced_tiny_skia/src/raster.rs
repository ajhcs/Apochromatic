use crate::core::image as raster;
use crate::core::{Rectangle, Size};
use crate::graphics;

use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::RefCell;
use std::collections::hash_map;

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
        let mut cache = self.cache.borrow_mut();
        let image = cache.allocate(handle)?;

        #[allow(unsafe_code)]
        Ok(unsafe {
            raster::allocate(handle, Size::new(image.width(), image.height()))
        })
    }

    pub fn dimensions(&self, handle: &raster::Handle) -> Option<Size<u32>> {
        let mut cache = self.cache.borrow_mut();
        let image = cache.allocate(handle).ok()?;

        Some(Size::new(image.width(), image.height()))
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
        cache.allocate(handle).is_ok() && cache.is_opaque(handle)
    }

    /// Apochromatic: draws an upright, opaque picture by way of `blit`. Bounds are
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
        let opaque = cache.allocate(handle).is_ok() && cache.is_opaque(handle);
        let Ok(image) = cache.allocate(handle) else {
            return;
        };
        let target_width = pixels.width() as usize;
        crate::blit::draw(
            crate::blit::Picture {
                pixels: bytemuck::cast_slice(image.data()),
                width: image.width() as usize,
                opaque,
            },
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
    entries: FxHashMap<raster::Id, Option<Entry>>,
    hits: FxHashSet<raster::Id>,
}

impl Cache {
    pub fn allocate(
        &mut self,
        handle: &raster::Handle,
    ) -> Result<tiny_skia::PixmapRef<'_>, raster::Error> {
        let id = handle.id();

        if let hash_map::Entry::Vacant(entry) = self.entries.entry(id) {
            let image = match graphics::image::load(handle) {
                Ok(image) => image,
                Err(error) => {
                    let _ = entry.insert(None);

                    return Err(error);
                }
            };

            if image.width() == 0 || image.height() == 0 {
                return Err(raster::Error::Empty);
            }

            // Apochromatic: a page or a photo is opaque, which leaves only the order
            // of the colors to change.
            let buffer = image
                .as_raw()
                .chunks_exact(4)
                .map(|pixel| match *pixel {
                    [r, g, b, 255] => bytemuck::cast([b, g, r, 255u8]),
                    [r, g, b, a] => bytemuck::cast(
                        tiny_skia::ColorU8::from_rgba(b, g, r, a).premultiply(),
                    ),
                    _ => 0,
                })
                .collect();

            let opaque =
                image.as_raw().chunks_exact(4).all(|pixel| pixel[3] == 255);

            let _ = entry.insert(Some(Entry {
                opaque,
                width: image.width(),
                height: image.height(),
                pixels: buffer,
            }));
        }

        let _ = self.hits.insert(id);

        Ok(self
            .entries
            .get(&id)
            .unwrap()
            .as_ref()
            .map(|entry| {
                tiny_skia::PixmapRef::from_bytes(
                    bytemuck::cast_slice(&entry.pixels),
                    entry.width,
                    entry.height,
                )
                .expect("Build pixmap from image bytes")
            })
            .expect("Image should be allocated"))
    }

    fn is_opaque(&self, handle: &raster::Handle) -> bool {
        matches!(self.entries.get(&handle.id()), Some(Some(entry)) if entry.opaque)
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
    /// Apochromatic: no pixel lets anything through.
    opaque: bool,
    pixels: Vec<u32>,
}
