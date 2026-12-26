use crate::core::alignment;
use crate::core::text::Alignment;
use crate::core::{Color, Point, Rectangle, Size, Transformation};
use crate::graphics::Text;
use crate::graphics::text::cache::{self, Cache};
use crate::graphics::text::font_system;
use crate::grid;

use rustc_hash::{FxHashMap, FxHashSet};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::hash_map;

#[derive(Debug)]
pub struct Pipeline {
    glyph_cache: GlyphCache,
    cache: RefCell<Cache>,
}

impl Pipeline {
    pub fn new() -> Self {
        Pipeline {
            glyph_cache: GlyphCache::new(),
            cache: RefCell::new(Cache::new()),
        }
    }

    // TODO: Shared engine
    #[allow(dead_code)]
    pub fn load_font(&mut self, bytes: Cow<'static, [u8]>) {
        font_system()
            .write()
            .expect("Write font system")
            .load_font(bytes);

        self.cache = RefCell::new(Cache::new());
    }

    /// Apochromatic: the box of a text in physical pixels, on the grid of
    /// `grid`. None if the text is gone.
    pub fn bounds(
        &mut self,
        text: &Text,
        transformation: Transformation,
    ) -> Option<Rectangle> {
        let (position, size) = match text {
            Text::Paragraph {
                paragraph,
                position,
                transformation: local,
                ..
            } => {
                let transformation = transformation * *local;
                (
                    *position * transformation,
                    paragraph.min_bounds * transformation,
                )
            }
            Text::Editor {
                editor,
                position,
                transformation: local,
                ..
            } => {
                let transformation = transformation * *local;
                (
                    *position * transformation,
                    editor.bounds * transformation,
                )
            }
            Text::Cached {
                bounds,
                align_x,
                align_y,
                ..
            } => {
                let mut font_system =
                    font_system().write().expect("Write font system");
                let (_, entry) = self
                    .cache
                    .get_mut()
                    .allocate(font_system.raw(), key(text)?);
                let size = entry.min_bounds * transformation;
                let anchor =
                    grid::settle_point(bounds.position() * transformation);
                // The distance is rounded by itself: it stays the same
                // wherever the text goes.
                let x = match align_x {
                    Alignment::Default
                    | Alignment::Left
                    | Alignment::Justified => 0.0,
                    Alignment::Center => grid::settle(size.width / 2.0),
                    Alignment::Right => grid::settle(size.width),
                };
                let y = match align_y {
                    alignment::Vertical::Top => 0.0,
                    alignment::Vertical::Center => {
                        grid::settle(size.height / 2.0)
                    }
                    alignment::Vertical::Bottom => grid::settle(size.height),
                };
                (Point::new(anchor.x - x, anchor.y - y), size)
            }
            Text::Raw {
                raw,
                transformation: local,
            } => {
                let (width, height) = raw.buffer.upgrade()?.size();
                let transformation = transformation * *local;
                (
                    raw.position * transformation,
                    Size::new(
                        width.unwrap_or(f32::INFINITY),
                        height.unwrap_or(f32::INFINITY),
                    ) * transformation.scale_factor(),
                )
            }
        };
        let position = grid::settle_point(position);
        Some(grid::settle_rectangle(Rectangle::new(position, size)))
    }

    /// Apochromatic: draws a text at `position`, which `bounds` gave.
    pub fn draw(
        &mut self,
        text: &Text,
        position: Point,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        clip_mask: Option<&tiny_skia::Mask>,
        transformation: Transformation,
    ) {
        let mut font_system = font_system().write().expect("Write font system");
        let font_system = font_system.raw();
        let glyph_cache = &mut self.glyph_cache;
        let mut draw = |font_system: &mut _, buffer: &_, color, scale| {
            draw(
                font_system,
                glyph_cache,
                buffer,
                position,
                color,
                pixels,
                clip_mask,
                scale,
            );
        };
        let scale = transformation.scale_factor();

        match text {
            Text::Paragraph {
                paragraph,
                color,
                transformation: local,
                ..
            } => {
                if let Some(paragraph) = paragraph.upgrade() {
                    draw(
                        font_system,
                        paragraph.buffer(),
                        *color,
                        scale * local.scale_factor(),
                    );
                }
            }
            Text::Editor {
                editor,
                color,
                transformation: local,
                ..
            } => {
                if let Some(editor) = editor.upgrade() {
                    draw(
                        font_system,
                        editor.buffer(),
                        *color,
                        scale * local.scale_factor(),
                    );
                }
            }
            Text::Cached { color, .. } => {
                if let Some(key) = key(text) {
                    let (_, entry) =
                        self.cache.get_mut().allocate(font_system, key);
                    draw(font_system, &entry.buffer, *color, scale);
                }
            }
            Text::Raw {
                raw,
                transformation: local,
            } => {
                if let Some(buffer) = raw.buffer.upgrade() {
                    draw(
                        font_system,
                        &buffer,
                        raw.color,
                        scale * local.scale_factor(),
                    );
                }
            }
        }
    }

    pub fn trim_cache(&mut self) {
        self.cache.get_mut().trim();
        self.glyph_cache.trim();
    }
}

/// How far glyphs may reach out of the box of their text, such as an accent
/// above a line set tight or a slanted last letter.
fn overhang(bounds: Rectangle) -> f32 {
    2.0 + bounds.height.min(64.0) / 2.0
}

pub const MOST_OVERHANG: f32 = 34.0;

/// Everything a text may draw on. Only one that does not fit into its clip,
/// `own`, is cut off there.
pub fn reach(own: Rectangle, bounds: Rectangle) -> Option<Rectangle> {
    let reach = bounds.expand(overhang(bounds));
    if !own.intersects(&bounds) {
        None
    } else if bounds.is_within(&own) {
        Some(reach)
    } else {
        reach.intersection(&own)
    }
}

pub enum Cut {
    Nothing,
    To(Rectangle),
}

/// How to cut a text off, so that `part` comes out as if all of the window had
/// been drawn and the rest of it is left alone. None if nothing of it shows.
pub fn cut(own: Rectangle, part: Rectangle, bounds: Rectangle) -> Option<Cut> {
    let reach = reach(own, bounds)?;
    let shown = reach.intersection(&part)?;
    Some(if bounds.is_within(&own) && reach.is_within(&part) {
        Cut::Nothing
    } else {
        Cut::To(shown)
    })
}

/// Where a text of a layer that shows in `layer` is let through, in physical
/// pixels. None if nowhere.
pub fn own_clip(
    text: &Text,
    transformation: Transformation,
    layer: Rectangle,
) -> Option<Rectangle> {
    let clip = match text {
        Text::Paragraph {
            clip_bounds,
            transformation: local,
            ..
        }
        | Text::Editor {
            clip_bounds,
            transformation: local,
            ..
        } => *clip_bounds * (transformation * *local),
        Text::Cached { clip_bounds, .. } => *clip_bounds * transformation,
        Text::Raw { .. } => return Some(layer),
    };
    layer.intersection(&grid::settle_clip(clip))
}

fn key(text: &Text) -> Option<cache::Key<'_>> {
    let Text::Cached {
        content,
        bounds,
        size,
        line_height,
        font,
        align_x,
        shaping,
        ..
    } = text
    else {
        return None;
    };
    Some(cache::Key {
        bounds: grid::settle_room(bounds.size()),
        content,
        font: *font,
        size: f32::from(*size),
        line_height: f32::from(*line_height),
        shaping: *shaping,
        align_x: *align_x,
    })
}

fn draw(
    font_system: &mut cosmic_text::FontSystem,
    glyph_cache: &mut GlyphCache,
    buffer: &cosmic_text::Buffer,
    position: Point,
    color: Color,
    pixels: &mut tiny_skia::PixmapMut<'_>,
    clip_mask: Option<&tiny_skia::Mask>,
    scale: f32,
) {
    // Apochromatic: whole pixels are added at the end, and so move a text
    // without changing it. The rest stays above zero, where cutting it down
    // to a pixel goes the same way.
    const ABOVE: f32 = 1024.0;
    let whole = Point::new(position.x.floor(), position.y.floor());
    let offset = (
        position.x - whole.x + ABOVE,
        position.y - whole.y + ABOVE,
    );
    let left = (whole.x - ABOVE) as i32;
    let top = (whole.y - ABOVE) as i32;

    let mut swash = cosmic_text::SwashCache::new();

    for run in buffer.layout_runs() {
        for glyph in run.glyphs {
            let physical_glyph = glyph.physical(offset, scale);

            if let Some((buffer, placement)) = glyph_cache.allocate(
                physical_glyph.cache_key,
                glyph.color_opt.map(from_color).unwrap_or(color),
                font_system,
                &mut swash,
            ) {
                let pixmap = tiny_skia::PixmapRef::from_bytes(
                    buffer,
                    placement.width,
                    placement.height,
                )
                .expect("Create glyph pixel map");

                let opacity = color.a
                    * glyph
                        .color_opt
                        .map(|c| c.a() as f32 / 255.0)
                        .unwrap_or(1.0);

                pixels.draw_pixmap(
                    left + physical_glyph.x + placement.left,
                    top + physical_glyph.y - placement.top
                        + (run.line_y * scale).round() as i32,
                    pixmap,
                    &tiny_skia::PixmapPaint {
                        opacity,
                        ..tiny_skia::PixmapPaint::default()
                    },
                    tiny_skia::Transform::identity(),
                    clip_mask,
                );
            }
        }
    }
}

fn from_color(color: cosmic_text::Color) -> Color {
    let [r, g, b, a] = color.as_rgba();

    Color::from_rgba8(r, g, b, a as f32 / 255.0)
}

#[derive(Debug, Clone, Default)]
struct GlyphCache {
    entries: FxHashMap<
        (cosmic_text::CacheKey, [u8; 3]),
        (Vec<u32>, cosmic_text::Placement),
    >,
    recently_used: FxHashSet<(cosmic_text::CacheKey, [u8; 3])>,
    trim_count: usize,
}

impl GlyphCache {
    const TRIM_INTERVAL: usize = 300;
    const CAPACITY_LIMIT: usize = 16 * 1024;

    fn new() -> Self {
        GlyphCache::default()
    }

    fn allocate(
        &mut self,
        cache_key: cosmic_text::CacheKey,
        color: Color,
        font_system: &mut cosmic_text::FontSystem,
        swash: &mut cosmic_text::SwashCache,
    ) -> Option<(&[u8], cosmic_text::Placement)> {
        let [r, g, b, _a] = color.into_rgba8();
        let key = (cache_key, [r, g, b]);

        if let hash_map::Entry::Vacant(entry) = self.entries.entry(key) {
            // TODO: Outline support
            // Apochromatic: a glyph without a picture, a space above all, is remembered as
            // one. To find that out again takes a hinted font its whole
            // program, for every space of every frame.
            let image = swash
                .get_image_uncached(font_system, cache_key)
                .unwrap_or_default();

            let glyph_size = image.placement.width as usize
                * image.placement.height as usize;

            let mut buffer = vec![0u32; glyph_size];

            match image.content {
                cosmic_text::SwashContent::Mask => {
                    let mut i = 0;

                    // TODO: Blend alpha

                    for _y in 0..image.placement.height {
                        for _x in 0..image.placement.width {
                            buffer[i] = bytemuck::cast(
                                tiny_skia::ColorU8::from_rgba(
                                    b,
                                    g,
                                    r,
                                    image.data[i],
                                )
                                .premultiply(),
                            );

                            i += 1;
                        }
                    }
                }
                cosmic_text::SwashContent::Color => {
                    let mut i = 0;

                    for _y in 0..image.placement.height {
                        for _x in 0..image.placement.width {
                            // TODO: Blend alpha
                            buffer[i >> 2] = bytemuck::cast(
                                tiny_skia::ColorU8::from_rgba(
                                    image.data[i + 2],
                                    image.data[i + 1],
                                    image.data[i],
                                    image.data[i + 3],
                                )
                                .premultiply(),
                            );

                            i += 4;
                        }
                    }
                }
                cosmic_text::SwashContent::SubpixelMask => {
                    // TODO
                }
            }

            let _ = entry.insert((buffer, image.placement));
        }

        let _ = self.recently_used.insert(key);

        self.entries
            .get(&key)
            .filter(|(buffer, _)| !buffer.is_empty())
            .map(|(buffer, placement)| {
                (bytemuck::cast_slice(buffer.as_slice()), *placement)
            })
    }

    pub fn trim(&mut self) {
        if self.trim_count > Self::TRIM_INTERVAL
            || self.recently_used.len() >= Self::CAPACITY_LIMIT
        {
            self.entries
                .retain(|key, _| self.recently_used.contains(key));

            self.recently_used.clear();

            self.entries.shrink_to(Self::CAPACITY_LIMIT);
            self.recently_used.shrink_to(Self::CAPACITY_LIMIT);

            self.trim_count = 0;
        } else {
            self.trim_count += 1;
        }
    }
}
