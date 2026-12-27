use crate::core::renderer::Quad;
use crate::core::{
    Background, Color, Gradient, Point, Rectangle, Size, Transformation, Vector,
};
use crate::flat::{Area, Flat, Hidden};
use crate::graphics::{Image, Text};
use crate::grid;
use crate::reference;
use crate::text;
use crate::{Layer, Primitive};

#[derive(Debug)]
pub struct Engine {
    text_pipeline: text::Pipeline,
    /// Apochromatic: what of the part being drawn is covered later.
    hidden: Hidden,
    /// Apochromatic: whether nothing shows through what is drawn on.
    solid: bool,

    #[cfg(feature = "image")]
    pub(crate) raster_pipeline: crate::raster::Pipeline,
    #[cfg(feature = "svg")]
    pub(crate) vector_pipeline: crate::vector::Pipeline,
}

impl Engine {
    pub fn new() -> Self {
        Self {
            text_pipeline: text::Pipeline::new(),
            hidden: Hidden::default(),
            solid: true,
            #[cfg(feature = "image")]
            raster_pipeline: crate::raster::Pipeline::new(),
            #[cfg(feature = "svg")]
            vector_pipeline: crate::vector::Pipeline::new(),
        }
    }

    /// Apochromatic: finds out what is covered by something opaque that comes
    /// later, such as a window's ground under the pages of a document. It
    /// is not drawn then. Counts quads and pictures from 1 on, by layer.
    /// `later` are the parts drawn after this one, which wipe what is there.
    pub fn look_ahead(
        &mut self,
        layers: &[(Rectangle, &Layer)],
        later: impl Iterator<Item = Area>,
        scale_factor: f32,
        window: Area,
    ) {
        self.hidden.clear();
        for area in later {
            self.hidden.push(usize::MAX, Some(area));
        }
        let transformation = Transformation::scale(scale_factor);
        let mut place = 0;
        for &(clip_bounds, layer) in layers {
            for (quad, background) in &layer.quads {
                place += 1;
                let quad = &grid::quad(quad, transformation);
                if clip_bounds.intersects(&quad.bounds)
                    && let Some(flat) =
                        as_flat(quad, background, window, clip_bounds)
                {
                    self.hidden.push(place, flat.hides());
                }
            }
            for image in &layer.images {
                place += 1;
                self.hidden.push(
                    place,
                    self.hidden_by(image, transformation, window, clip_bounds),
                );
            }
        }
    }

    /// What an opaque, upright picture covers.
    fn hidden_by(
        &self,
        _image: &Image,
        _transformation: Transformation,
        _window: Area,
        _clip_bounds: Rectangle,
    ) -> Option<Area> {
        #[cfg(feature = "image")]
        if let Image::Raster {
            image,
            bounds,
            clip_bounds,
        } = _image
            && is_plain(image)
        {
            let bounds = grid::settle_rectangle(*bounds * _transformation);
            let clip = _clip_bounds
                .intersection(&grid::settle_clip(
                    *clip_bounds * _transformation,
                ))
                .filter(|clip| clip.intersects(&bounds))?;
            return self
                .raster_pipeline
                .is_opaque(&image.handle)
                .then(|| crate::blit::area(bounds, clip, _window))?;
        }
        None
    }

    /// Apochromatic: fills an area, whatever it holds.
    pub fn clear(
        &mut self,
        area: Area,
        color: Color,
        pixels: &mut tiny_skia::PixmapMut<'_>,
    ) {
        self.solid = color.a >= 1.0;
        let ground = Flat::ground(area, into_color(color));
        self.hidden.draw(ground, 0, pixels);
    }

    /// Apochromatic: `place` is where it comes in the order of drawing.
    pub fn draw_quad(
        &mut self,
        place: usize,
        quad: &Quad,
        background: &Background,
        transformation: Transformation,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        clip_bounds: Rectangle,
    ) {
        // Apochromatic: drawn in physical pixels, see `grid`.
        let quad = &grid::quad(quad, transformation);
        let physical_bounds = quad.bounds;

        // Apochromatic: a part that only the shadow reaches needs it as well.
        if !clip_bounds.intersects(&with_shadow(quad)) {
            return;
        }

        let clipped = !physical_bounds.is_within(&clip_bounds);
        // Make sure the border radius is not larger than the bounds
        let border_width = quad
            .border
            .width
            .min(quad.bounds.width / 2.0)
            .min(quad.bounds.height / 2.0);

        let mut fill_border_radius = <[f32; 4]>::from(quad.border.radius);

        for radius in &mut fill_border_radius {
            *radius = (*radius)
                .min(quad.bounds.width / 2.0)
                .min(quad.bounds.height / 2.0);
        }

        let shadow = quad.shadow;

        if shadow.color.a > 0.0 {
            let shadow_bounds = Rectangle {
                x: quad.bounds.x + shadow.offset.x - shadow.blur_radius,
                y: quad.bounds.y + shadow.offset.y - shadow.blur_radius,
                width: quad.bounds.width + shadow.blur_radius * 2.0,
                height: quad.bounds.height + shadow.blur_radius * 2.0,
            };

            // Apochromatic: only the part being drawn. The rest was drawn before,
            // and a shadow over it once more made it darker each time.
            let shadow_bounds = shadow_bounds
                .intersection(&clip_bounds)
                .and_then(Rectangle::snap)
                .unwrap_or_default();
            // Apochromatic: what the quad covers needs no shadow worked out, which
            // is nearly all of it for a page of a document.
            let covered = covered_by(quad, background, &fill_border_radius);
            let cast = Shade::new(quad, fill_border_radius);
            for part in around(shadow_bounds, covered) {
                cast.draw(part, pixels);
            }
        }

        // Apochromatic: nearly every quad is a plain rectangle.
        let window = Area::of(pixels);
        // Other shapes are made beside the corner of the picture, so that they
        // come out the same wherever they go.
        let whole = Vector::new(quad.bounds.x.floor(), quad.bounds.y.floor());
        let clip = clipped.then_some(clip_bounds);
        if let Some(flat) = as_flat(quad, background, window, clip_bounds) {
            self.hidden.draw(flat, place, pixels);
        } else {
            fill_path(
                pixels,
                &placed(
                    &rounded_rectangle(quad.bounds - whole, fill_border_radius),
                    whole,
                ),
                &tiny_skia::Paint {
                    shader: match background {
                        Background::Color(color) => {
                            tiny_skia::Shader::SolidColor(into_color(*color))
                        }
                        Background::Gradient(Gradient::Linear(linear)) => {
                            let (start, end) =
                                linear.angle.to_distance(&quad.bounds);

                            let stops: Vec<tiny_skia::GradientStop> = linear
                                .stops
                                .into_iter()
                                .flatten()
                                .map(|stop| {
                                    tiny_skia::GradientStop::new(
                                        stop.offset,
                                        tiny_skia::Color::from_rgba(
                                            stop.color.b,
                                            stop.color.g,
                                            stop.color.r,
                                            stop.color.a,
                                        )
                                        .expect("Create color"),
                                    )
                                })
                                .collect();

                            tiny_skia::LinearGradient::new(
                                tiny_skia::Point {
                                    x: start.x,
                                    y: start.y,
                                },
                                tiny_skia::Point { x: end.x, y: end.y },
                                if stops.is_empty() {
                                    vec![tiny_skia::GradientStop::new(
                                        0.0,
                                        tiny_skia::Color::BLACK,
                                    )]
                                } else {
                                    stops
                                },
                                tiny_skia::SpreadMode::Pad,
                                tiny_skia::Transform::identity(),
                            )
                            .expect("Create linear gradient")
                        }
                    },
                    anti_alias: true,
                    ..tiny_skia::Paint::default()
                },
                tiny_skia::FillRule::EvenOdd,
                clip,
            );
        }

        if border_width > 0.0 {
            // Border path is offset by half the border width
            let border_bounds = Rectangle {
                x: quad.bounds.x + border_width / 2.0,
                y: quad.bounds.y + border_width / 2.0,
                width: quad.bounds.width - border_width,
                height: quad.bounds.height - border_width,
            };

            // Make sure the border radius is correct
            let mut border_radius = <[f32; 4]>::from(quad.border.radius);
            let mut is_simple_border = true;

            for radius in &mut border_radius {
                *radius = if *radius == 0.0 {
                    // Path should handle this fine
                    0.0
                } else if *radius > border_width / 2.0 {
                    *radius - border_width / 2.0
                } else {
                    is_simple_border = false;
                    0.0
                }
                .min(border_bounds.width / 2.0)
                .min(border_bounds.height / 2.0);
            }

            // Stroking a path works well in this case
            if is_simple_border {
                let border_path =
                    rounded_rectangle(border_bounds - whole, border_radius)
                        .stroke(
                            &tiny_skia::Stroke {
                                width: border_width,
                                ..tiny_skia::Stroke::default()
                            },
                            1.0,
                        )
                        .map(|path| placed(&path, whole));

                if let Some(border_path) = border_path {
                    fill_path(
                        pixels,
                        &border_path,
                        &tiny_skia::Paint {
                            shader: tiny_skia::Shader::SolidColor(into_color(
                                quad.border.color,
                            )),
                            anti_alias: true,
                            ..tiny_skia::Paint::default()
                        },
                        tiny_skia::FillRule::Winding,
                        clip,
                    );
                }
            } else {
                // Draw corners that have too small border radii as having no border radius,
                // but mask them with the rounded rectangle with the correct border radius.
                // Apochromatic: less than a pixel has none.
                let (width, height) =
                    (quad.bounds.width as u32, quad.bounds.height as u32);
                let (Some(mut temp_pixmap), Some(mut quad_mask)) = (
                    tiny_skia::Pixmap::new(width, height),
                    tiny_skia::Mask::new(width, height),
                ) else {
                    return;
                };

                let zero_bounds = Rectangle {
                    x: 0.0,
                    y: 0.0,
                    width: quad.bounds.width,
                    height: quad.bounds.height,
                };
                let path = rounded_rectangle(zero_bounds, fill_border_radius);

                quad_mask.fill_path(
                    &path,
                    tiny_skia::FillRule::EvenOdd,
                    true,
                    tiny_skia::Transform::identity(),
                );
                let path_bounds = Rectangle {
                    x: border_width / 2.0,
                    y: border_width / 2.0,
                    width: quad.bounds.width - border_width,
                    height: quad.bounds.height - border_width,
                };

                let border_radius_path =
                    rounded_rectangle(path_bounds, border_radius);

                temp_pixmap.stroke_path(
                    &border_radius_path,
                    &tiny_skia::Paint {
                        shader: tiny_skia::Shader::SolidColor(into_color(
                            quad.border.color,
                        )),
                        anti_alias: true,
                        ..tiny_skia::Paint::default()
                    },
                    &tiny_skia::Stroke {
                        width: border_width,
                        ..tiny_skia::Stroke::default()
                    },
                    tiny_skia::Transform::identity(),
                    Some(&quad_mask),
                );

                // Apochromatic: whole pixels, which may be outside of the quad.
                crate::flat::stamp(
                    bytemuck::cast_slice(temp_pixmap.data()),
                    width as usize,
                    whole.x as i32,
                    whole.y as i32,
                    1.0,
                    Area::clip(clip_bounds, window),
                    pixels,
                );
            }
        }
    }

    /// Apochromatic: `layer` is where the text's layer shows, and `part` the
    /// pixels being drawn.
    pub fn draw_text(
        &mut self,
        text: &Text,
        transformation: Transformation,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        layer: Rectangle,
        part: Rectangle,
    ) {
        let Some(own) = text::own_clip(text, transformation, layer) else {
            return;
        };
        // Known before the lines of a text are worked out.
        if !own.expand(text::MOST_OVERHANG).intersects(&part) {
            return;
        }
        let Some(bounds) = self.text_bounds(text, transformation) else {
            return;
        };
        let shown = text::reach(own, bounds)
            .and_then(|reach| reach.intersection(&part));
        let Some(shown) = shown else {
            return;
        };
        let clip = Area::clip(shown, Area::of(pixels));

        self.text_pipeline.draw(
            text,
            bounds.position(),
            pixels,
            clip,
            transformation,
        );
    }

    /// Apochromatic: the box of a text in physical pixels, if there is
    /// anything of it to draw.
    pub fn text_bounds(
        &mut self,
        text: &Text,
        transformation: Transformation,
    ) -> Option<Rectangle> {
        self.text_pipeline.bounds(text, transformation)
    }

    pub fn draw_primitive(
        &mut self,
        primitive: &Primitive,
        transformation: Transformation,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        clip_mask: &mut ClipMask,
        clip_bounds: Rectangle,
    ) {
        match primitive {
            Primitive::Fill { path, paint, rule } => {
                let physical_bounds = {
                    let bounds = path.bounds();

                    Rectangle {
                        x: bounds.x(),
                        y: bounds.y(),
                        width: bounds.width(),
                        height: bounds.height(),
                    } * transformation
                };

                if !clip_bounds.intersects(&physical_bounds) {
                    return;
                }

                let clip_mask = (!physical_bounds.is_within(&clip_bounds))
                    .then(|| clip_mask.get(clip_bounds, physical_bounds));

                pixels.fill_path(
                    path,
                    &alike(paint, self.solid),
                    *rule,
                    into_transform(transformation),
                    clip_mask,
                );
            }
            Primitive::Stroke {
                path,
                paint,
                stroke,
            } => {
                let physical_bounds =
                    crate::scroll::drawn_by(primitive) * transformation;

                if !clip_bounds.intersects(&physical_bounds) {
                    return;
                }

                let clip_mask = (!physical_bounds.is_within(&clip_bounds))
                    .then(|| clip_mask.get(clip_bounds, physical_bounds));

                pixels.stroke_path(
                    path,
                    &alike(paint, self.solid),
                    stroke,
                    into_transform(transformation),
                    clip_mask,
                );
            }
        }
    }

    /// Apochromatic: `_place` is where it comes in the order of drawing.
    pub fn draw_image(
        &mut self,
        _place: usize,
        image: &Image,
        _transformation: Transformation,
        _pixels: &mut tiny_skia::PixmapMut<'_>,
        _clip_mask: &mut ClipMask,
        _clip_bounds: Rectangle,
    ) {
        match image {
            #[cfg(feature = "image")]
            Image::Raster {
                image,
                bounds,
                clip_bounds,
            } => {
                let physical_bounds =
                    grid::settle_rectangle(*bounds * _transformation);

                if !_clip_bounds.intersects(&physical_bounds) {
                    return;
                }

                // Apochromatic: nearly every picture. Whether it asks for whole
                // pixels or not, as blending between them takes this
                // renderer 3 ms for each tile of a page.
                if is_plain(image) {
                    let Some(clip) = _clip_bounds.intersection(
                        &grid::settle_clip(*clip_bounds * _transformation),
                    ) else {
                        return;
                    };
                    let window = Area::of(_pixels);
                    let area = crate::blit::area(physical_bounds, clip, window);
                    let Some(area) = area else {
                        return;
                    };
                    for part in self.hidden.seen(area, _place) {
                        self.raster_pipeline.draw_upright(
                            &image.handle,
                            image.filter_method,
                            physical_bounds,
                            part.bounds(),
                            _pixels,
                        );
                    }
                    return;
                }

                let clip_mask = (!physical_bounds.is_within(&_clip_bounds))
                    .then(|| _clip_mask.get(_clip_bounds, _clip_bounds));

                let center = physical_bounds.center();
                let radians = f32::from(image.rotation);

                let transform = into_transform(_transformation).post_rotate_at(
                    radians.to_degrees(),
                    center.x,
                    center.y,
                );

                self.raster_pipeline.draw(
                    &image.handle,
                    image.filter_method,
                    *bounds,
                    image.opacity,
                    _pixels,
                    transform,
                    clip_mask,
                );
            }
            #[cfg(feature = "svg")]
            Image::Vector { svg, bounds, .. } => {
                let physical_bounds = *bounds * _transformation;

                if !_clip_bounds.intersects(&physical_bounds) {
                    return;
                }

                let clip_mask = (!physical_bounds.is_within(&_clip_bounds))
                    .then(|| _clip_mask.get(_clip_bounds, _clip_bounds));

                let center = physical_bounds.center();
                let radians = f32::from(svg.rotation);

                let transform = into_transform(_transformation).post_rotate_at(
                    radians.to_degrees(),
                    center.x,
                    center.y,
                );

                self.vector_pipeline.draw(
                    &svg.handle,
                    svg.color,
                    *bounds,
                    svg.opacity,
                    _pixels,
                    transform,
                    clip_mask,
                );
            }
            #[cfg(not(feature = "image"))]
            Image::Raster { .. } => {
                log::warn!(
                    "Unsupported primitive in `iced_tiny_skia`: {image:?}",
                );
            }
            #[cfg(not(feature = "svg"))]
            Image::Vector { .. } => {
                log::warn!(
                    "Unsupported primitive in `iced_tiny_skia`: {image:?}",
                );
            }
        }
    }

    pub fn trim(&mut self) {
        self.text_pipeline.trim_cache();

        #[cfg(feature = "image")]
        self.raster_pipeline.trim_cache();

        #[cfg(feature = "svg")]
        self.vector_pipeline.trim_cache();
    }
}

/// Apochromatic: `whole` without the pixels of `covered`, in up to four parts.
pub fn around(
    whole: Rectangle<u32>,
    covered: Option<Rectangle>,
) -> impl Iterator<Item = Rectangle<u32>> {
    let (left, top) = (whole.x, whole.y);
    let (right, bottom) = (left + whole.width, top + whole.height);
    let hole = covered.unwrap_or_default();
    let x0 = (hole.x.ceil().max(0.0) as u32).clamp(left, right);
    let y0 = (hole.y.ceil().max(0.0) as u32).clamp(top, bottom);
    let x1 = ((hole.x + hole.width).ceil().max(0.0) as u32).clamp(x0, right);
    let y1 = ((hole.y + hole.height).ceil().max(0.0) as u32).clamp(y0, bottom);
    let part = |x0, y0, x1, y1| Rectangle {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    };
    [
        part(left, top, right, y0),
        part(left, y0, x0, y1),
        part(x1, y0, right, y1),
        part(left, y1, right, bottom),
    ]
    .into_iter()
    .filter(|part| part.width > 0 && part.height > 0)
}

/// Apochromatic: fills a path as far as `clip` lets through, if there is one.
///
/// tiny-skia takes a mask for that, with which it goes over all of a path,
/// for a frame around the window all of the window, and mixes soft edges a
/// shade apart from without. So this draws without one on a copy of the
/// pixels there, some rows at a time. And of a few around them, as a line
/// comes out a little different next to where it is cut off.
fn fill_path(
    pixels: &mut tiny_skia::PixmapMut<'_>,
    path: &tiny_skia::Path,
    paint: &tiny_skia::Paint<'_>,
    rule: tiny_skia::FillRule,
    clip: Option<Rectangle>,
) {
    const AROUND: u32 = 16;
    const ROWS: u32 = 256;

    let size = Size::new(pixels.width(), pixels.height());
    let Some(clip) = clip else {
        let identity = tiny_skia::Transform::identity();
        pixels.fill_path(path, paint, rule, identity, None);
        return;
    };
    let bounds = path.bounds();
    let bounds = Rectangle {
        x: bounds.x(),
        y: bounds.y(),
        width: bounds.width(),
        height: bounds.height(),
    };
    // The clip is on whole pixels.
    let shown = bounds.intersection(&clip);
    let Some(shown) = shown.and_then(|shown| grid::pixels(shown, size)) else {
        return;
    };
    let (around, rows) = if reference::on() {
        (size.width.max(size.height), size.height)
    } else {
        (AROUND, ROWS)
    };
    let stride = size.width as usize * 4;
    let x = shown.x.saturating_sub(around);
    let width = (shown.x + shown.width + around).min(size.width) - x;
    let length = width as usize * 4;
    let left = (shown.x - x) as usize * 4;
    let columns = left..left + shown.width as usize * 4;
    let end = shown.y + shown.height;
    let mut top = shown.y;
    while top < end {
        let bottom = (top + rows).min(end);
        let y = top.saturating_sub(around);
        let height = (bottom + around).min(size.height) - y;
        let Some(mut copy) = tiny_skia::Pixmap::new(width, height) else {
            return;
        };
        let lines = |row: u32| row as usize * stride + x as usize * 4;
        // Those around are for tiny-skia to draw on, whatever they hold.
        let copied = (top - y) as usize..(bottom - y) as usize;
        for row in copied.clone() {
            let from = lines(y + row as u32);
            copy.data_mut()[row * length..][columns.clone()]
                .copy_from_slice(&pixels.data_mut()[from..][columns.clone()]);
        }
        copy.fill_path(
            path,
            paint,
            rule,
            tiny_skia::Transform::from_translate(-(x as f32), -(y as f32)),
            None,
        );
        for row in copied {
            let to = lines(y + row as u32);
            pixels.data_mut()[to..][columns.clone()]
                .copy_from_slice(&copy.data()[row * length..][columns.clone()]);
        }
        top = bottom;
    }
}

/// Apochromatic: `paint` that mixes soft edges alike with and without a mask,
/// as what they look like must not depend on which part of a window is drawn.
/// tiny-skia mixes an opaque color in another way without one. On a `solid`
/// ground this one is the same as drawing over it.
fn alike<'a>(
    paint: &tiny_skia::Paint<'a>,
    solid: bool,
) -> tiny_skia::Paint<'a> {
    let mut paint = paint.clone();
    if solid
        && paint.blend_mode == tiny_skia::BlendMode::SourceOver
        && matches!(&paint.shader, tiny_skia::Shader::SolidColor(color) if color.is_opaque())
    {
        paint.blend_mode = tiny_skia::BlendMode::SourceAtop;
    }
    paint
}

/// Apochromatic: a picture that is neither turned nor faded.
#[cfg(feature = "image")]
fn is_plain(image: &crate::core::Image) -> bool {
    image.rotation.0 == 0.0
        && image.opacity >= 1.0
        && image.border_radius == Default::default()
}

/// Apochromatic: a quad as a plain rectangle, if its inside is one.
fn as_flat(
    quad: &Quad,
    background: &Background,
    window: Area,
    clip_bounds: Rectangle,
) -> Option<Flat> {
    let Background::Color(color) = background else {
        return None;
    };
    let bounds = quad.bounds;
    let sharp = <[f32; 4]>::from(quad.border.radius) == [0.0; 4];
    if !sharp || reference::on() {
        return None;
    }
    let edges = [
        bounds.x,
        bounds.y,
        bounds.width + bounds.x,
        bounds.height + bounds.y,
    ];
    Flat::new(
        edges,
        into_color(*color),
        Area::clip(clip_bounds, window),
        window,
    )
}

/// Apochromatic: the part of a quad that surely hides what is under it: its inside,
/// away from the soft edge and the round corners.
fn covered_by(
    quad: &Quad,
    background: &Background,
    radii: &[f32; 4],
) -> Option<Rectangle> {
    let opaque = match background {
        Background::Color(color) => color.a >= 1.0,
        Background::Gradient(_) => false,
    };
    let radius = radii.iter().copied().fold(0.0, f32::max);
    // Along one axis is enough to clear the corners.
    let (across, down) = if quad.bounds.width > quad.bounds.height {
        (radius + 1.0, 1.0)
    } else {
        (1.0, radius + 1.0)
    };
    let inside = Rectangle {
        x: quad.bounds.x + across,
        y: quad.bounds.y + down,
        width: quad.bounds.width - 2.0 * across,
        height: quad.bounds.height - 2.0 * down,
    };
    (opaque && inside.width > 0.0 && inside.height > 0.0).then_some(inside)
}

pub fn into_color(color: Color) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba(color.b, color.g, color.r, color.a)
        .expect("Convert color from iced to tiny_skia")
}

fn into_transform(transformation: Transformation) -> tiny_skia::Transform {
    let translation = transformation.translation();

    tiny_skia::Transform {
        sx: transformation.scale_factor(),
        kx: 0.0,
        ky: 0.0,
        sy: transformation.scale_factor(),
        tx: translation.x,
        ty: translation.y,
    }
}

fn rounded_rectangle(
    bounds: Rectangle,
    border_radius: [f32; 4],
) -> tiny_skia::Path {
    let [top_left, top_right, bottom_right, bottom_left] = border_radius;

    if top_left == 0.0
        && top_right == 0.0
        && bottom_right == 0.0
        && bottom_left == 0.0
    {
        return tiny_skia::PathBuilder::from_rect(
            tiny_skia::Rect::from_xywh(
                bounds.x,
                bounds.y,
                bounds.width,
                bounds.height,
            )
            .expect("Build quad rectangle"),
        );
    }

    if top_left == top_right
        && top_left == bottom_right
        && top_left == bottom_left
        && top_left == bounds.width / 2.0
        && top_left == bounds.height / 2.0
    {
        return tiny_skia::PathBuilder::from_circle(
            bounds.x + bounds.width / 2.0,
            bounds.y + bounds.height / 2.0,
            top_left,
        )
        .expect("Build circle path");
    }

    let mut builder = tiny_skia::PathBuilder::new();

    builder.move_to(bounds.x + top_left, bounds.y);
    builder.line_to(bounds.x + bounds.width - top_right, bounds.y);

    if top_right > 0.0 {
        arc_to(
            &mut builder,
            bounds.x + bounds.width - top_right,
            bounds.y,
            bounds.x + bounds.width,
            bounds.y + top_right,
            top_right,
        );
    }

    maybe_line_to(
        &mut builder,
        bounds.x + bounds.width,
        bounds.y + bounds.height - bottom_right,
    );

    if bottom_right > 0.0 {
        arc_to(
            &mut builder,
            bounds.x + bounds.width,
            bounds.y + bounds.height - bottom_right,
            bounds.x + bounds.width - bottom_right,
            bounds.y + bounds.height,
            bottom_right,
        );
    }

    maybe_line_to(
        &mut builder,
        bounds.x + bottom_left,
        bounds.y + bounds.height,
    );

    if bottom_left > 0.0 {
        arc_to(
            &mut builder,
            bounds.x + bottom_left,
            bounds.y + bounds.height,
            bounds.x,
            bounds.y + bounds.height - bottom_left,
            bottom_left,
        );
    }

    maybe_line_to(&mut builder, bounds.x, bounds.y + top_left);

    if top_left > 0.0 {
        arc_to(
            &mut builder,
            bounds.x,
            bounds.y + top_left,
            bounds.x + top_left,
            bounds.y,
            top_left,
        );
    }

    builder.finish().expect("Build rounded rectangle path")
}

/// Apochromatic: `path` moved by whole pixels. Its curves become short lines
/// between points that tiny-skia takes as they are; what it rounds itself
/// depends on how far from the corner it is.
fn placed(path: &tiny_skia::Path, by: Vector) -> tiny_skia::Path {
    use tiny_skia::{PathSegment, Point};

    let settle = |point: Point| Point {
        x: (point.x * 256.0).round() / 256.0 + by.x,
        y: (point.y * 256.0).round() / 256.0 + by.y,
    };
    // Enough that the lines stay within a hundredth of a pixel or so.
    let steps = |points: &[Point]| {
        let length: f32 = points
            .windows(2)
            .map(|pair| pair[0].distance(pair[1]))
            .sum();
        (length.sqrt() * 2.0).ceil().clamp(2.0, 64.0) as u32
    };
    let mut builder = tiny_skia::PathBuilder::new();
    let mut last = Point::zero();
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(to) => {
                let to_there = settle(to);
                builder.move_to(to_there.x, to_there.y);
                last = to;
            }
            PathSegment::LineTo(to) => {
                let to_there = settle(to);
                builder.line_to(to_there.x, to_there.y);
                last = to;
            }
            PathSegment::QuadTo(a, to) => {
                let steps = steps(&[last, a, to]);
                for step in 1..=steps {
                    let t = step as f32 / steps as f32;
                    let mix = |p: f32, a: f32, q: f32| {
                        let s = 1.0 - t;
                        s * s * p + 2.0 * s * t * a + t * t * q
                    };
                    let point = settle(Point {
                        x: mix(last.x, a.x, to.x),
                        y: mix(last.y, a.y, to.y),
                    });
                    builder.line_to(point.x, point.y);
                }
                last = to;
            }
            PathSegment::CubicTo(a, b, to) => {
                let steps = steps(&[last, a, b, to]);
                for step in 1..=steps {
                    let t = step as f32 / steps as f32;
                    let mix = |p: f32, a: f32, b: f32, q: f32| {
                        let s = 1.0 - t;
                        s * s * s * p
                            + 3.0 * s * s * t * a
                            + 3.0 * s * t * t * b
                            + t * t * t * q
                    };
                    let point = settle(Point {
                        x: mix(last.x, a.x, b.x, to.x),
                        y: mix(last.y, a.y, b.y, to.y),
                    });
                    builder.line_to(point.x, point.y);
                }
                last = to;
            }
            PathSegment::Close => builder.close(),
        }
    }
    builder.finish().unwrap_or_else(|| path.clone())
}

fn maybe_line_to(path: &mut tiny_skia::PathBuilder, x: f32, y: f32) {
    if path.last_point() != Some(tiny_skia::Point { x, y }) {
        path.line_to(x, y);
    }
}

fn arc_to(
    path: &mut tiny_skia::PathBuilder,
    x_from: f32,
    y_from: f32,
    x_to: f32,
    y_to: f32,
    radius: f32,
) {
    let svg_arc = kurbo::SvgArc {
        from: kurbo::Point::new(f64::from(x_from), f64::from(y_from)),
        to: kurbo::Point::new(f64::from(x_to), f64::from(y_to)),
        radii: kurbo::Vec2::new(f64::from(radius), f64::from(radius)),
        x_rotation: 0.0,
        large_arc: false,
        sweep: true,
    };

    match kurbo::Arc::from_svg_arc(&svg_arc) {
        Some(arc) => {
            arc.to_cubic_beziers(0.1, |p1, p2, p| {
                path.cubic_to(
                    p1.x as f32,
                    p1.y as f32,
                    p2.x as f32,
                    p2.y as f32,
                    p.x as f32,
                    p.y as f32,
                );
            });
        }
        None => {
            path.line_to(x_to, y_to);
        }
    }
}

/// Apochromatic: the shadow of a quad. Along a side all of its rows, or all
/// pixels of one, are the same, and worked out once.
struct Shade {
    color: Color,
    corner: Point,
    offset: Vector,
    /// Half of its size.
    half: Vector,
    radii: [f32; 4],
    blur: f32,
}

impl Shade {
    fn new(quad: &Quad, radii: [f32; 4]) -> Self {
        let bounds = quad.bounds;
        Self {
            color: quad.shadow.color,
            corner: bounds.position(),
            offset: quad.shadow.offset,
            half: Vector::new(bounds.width / 2.0, bounds.height / 2.0),
            radii,
            blur: quad.shadow.blur_radius,
        }
    }

    fn draw(
        &self,
        part: Rectangle<u32>,
        pixels: &mut tiny_skia::PixmapMut<'_>,
    ) {
        let window = Area::of(pixels);
        let mut row = vec![0; part.width as usize];
        let mut last = None;
        for y in part.y..part.y + part.height {
            let down = y as f32 - self.corner.y - self.offset.y - self.half.y;
            // How far it is above or below, for the left and right corners.
            let [_, _, right, left] = self.radii;
            let [top_left, top_right, _, _] = self.radii;
            let radii = if down > 0.0 {
                [left, right]
            } else {
                [top_left, top_right]
            };
            let sides =
                radii.map(|radius| (radius, beyond(down, self.half.y, radius)));
            if last != Some(sides) || reference::on() {
                last = Some(sides);
                self.shade(part.x, sides, &mut row);
            }
            crate::flat::stamp(
                &row,
                row.len(),
                part.x as i32,
                y as i32,
                1.0,
                window,
                pixels,
            );
        }
    }

    /// One row, given the radius and the distance down on either side.
    fn shade(&self, x: u32, sides: [(f32, f32); 2], row: &mut [u32]) {
        let mut last = None;
        for (x, out) in (x..).zip(row) {
            let across = x as f32 - self.corner.x - self.offset.x - self.half.x;
            let (radius, y) = sides[usize::from(across > 0.0)];
            let x = beyond(across, self.half.x, radius);
            let color = match last {
                Some((same, color))
                    if same == (x, y, radius) && !reference::on() =>
                {
                    color
                }
                _ => self.color_at((x * x + y * y).sqrt() - radius),
            };
            last = Some(((x, y, radius), color));
            *out = color;
        }
    }

    fn color_at(&self, distance: f32) -> u32 {
        let shade = smoothstep(-self.blur, self.blur, distance.max(0.0));
        let mut color = into_color(self.color);
        color.apply_opacity(1.0 - shade);
        bytemuck::cast(color.to_color_u8().premultiply())
    }
}

/// How far a place is past where the corners begin.
fn beyond(from_center: f32, half: f32, radius: f32) -> f32 {
    (from_center.abs() - half + radius).max(0.0)
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let x = ((x - a) / (b - a)).clamp(0.0, 1.0);

    x * x * (3.0 - 2.0 * x)
}

/// Apochromatic: where a quad and its shadow draw.
pub fn with_shadow(quad: &Quad) -> Rectangle {
    let shadow = quad.shadow;
    if shadow.color.a > 0.0 {
        quad.bounds
            .union(&(quad.bounds + shadow.offset).expand(shadow.blur_radius))
    } else {
        quad.bounds
    }
}

/// Apochromatic: a mask as large as the window, as tiny-skia wants it, of which
/// only what something about to be drawn may touch is ever written. Most
/// things need none.
pub struct ClipMask {
    mask: tiny_skia::Mask,
    /// Lets drawing through here and nowhere else.
    open: Area,
}

impl ClipMask {
    pub fn new(width: u32, height: u32) -> Option<Self> {
        Some(Self {
            mask: tiny_skia::Mask::new(width, height)?,
            open: Area::default(),
        })
    }

    /// A mask that keeps what is drawn within `bounds` inside of `clip`.
    pub fn get(
        &mut self,
        clip: Rectangle,
        bounds: Rectangle,
    ) -> &tiny_skia::Mask {
        let window = Area::with_size(self.mask.width(), self.mask.height());
        let touched = if reference::on() {
            window
        } else {
            Area::around(bounds, window)
        };
        let open = Area::clip(clip, window).and(touched);
        if self.open.and(touched) != open {
            self.fill(self.open, 0);
            self.fill(open, 255);
            self.open = open;
        }
        &self.mask
    }

    fn fill(&mut self, area: Area, value: u8) {
        let width = self.mask.width() as usize;
        let rows = self.mask.data_mut().chunks_exact_mut(width);
        for row in rows.take(area.bottom).skip(area.top) {
            row[area.left..area.right].fill(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Border, Point, Shadow};

    const SIZE: u32 = 160;

    /// `quad` over grey, clipped, by this engine or by a path as a whole.
    fn drawn(
        bounds: Rectangle,
        clip: Rectangle,
        scale: f32,
        plain: bool,
    ) -> Vec<u8> {
        let mut map = tiny_skia::Pixmap::new(SIZE, SIZE).unwrap();
        map.fill(tiny_skia::Color::from_rgba8(90, 90, 90, 255));
        let mut mask = ClipMask::new(SIZE, SIZE).unwrap();
        let color = Color::from_rgb8(200, 120, 40);
        if plain {
            let quad = Quad {
                bounds,
                ..Quad::default()
            };
            Engine::new().draw_quad(
                1,
                &quad,
                &Background::Color(color),
                Transformation::scale(scale),
                &mut map.as_mut(),
                clip,
            );
        } else {
            map.as_mut().fill_path(
                &rounded_rectangle(bounds, [0.0; 4]),
                &tiny_skia::Paint {
                    shader: tiny_skia::Shader::SolidColor(into_color(color)),
                    anti_alias: true,
                    ..tiny_skia::Paint::default()
                },
                tiny_skia::FillRule::EvenOdd,
                into_transform(Transformation::scale(scale)),
                Some(mask.get(clip, clip)),
            );
        }
        map.take()
    }

    #[test]
    fn a_mask_that_moves_lets_nothing_through_where_it_was() {
        let rect = |x, y, width, height| Rectangle {
            x,
            y,
            width,
            height,
        };
        let mut moved = ClipMask::new(SIZE, SIZE).unwrap();
        for bounds in [
            rect(10.3, 20.7, 90.4, 91.1),
            rect(0.0, 0.0, 160.0, 160.0),
            rect(150.5, 3.5, 40.0, 7.0),
            rect(-20.0, -5.5, 30.25, 60.5),
            rect(80.0, 80.0, 1.0, 1.0),
        ] {
            let mut fresh = tiny_skia::Mask::new(SIZE, SIZE).unwrap();
            fresh.fill_path(
                &rounded_rectangle(bounds, [0.0; 4]),
                tiny_skia::FillRule::EvenOdd,
                false,
                tiny_skia::Transform::default(),
            );
            assert!(
                moved.get(bounds, bounds).data() == fresh.data(),
                "{bounds:?}"
            );
        }
    }

    #[test]
    fn a_plain_rectangle_looks_as_its_path_does() {
        let rect = |x, y, width, height| Rectangle {
            x,
            y,
            width,
            height,
        };
        for scale in [1.0, 1.25, 1.75] {
            for bounds in [
                rect(0.0, 0.0, 160.0, 160.0),
                rect(-30.0, -7.3, 400.0, 90.0),
                rect(3.4, 5.6, 80.3, 77.7),
            ] {
                for clip in
                    [rect(0.0, 0.0, 160.0, 160.0), rect(10.3, 20.7, 90.4, 91.1)]
                {
                    let new = drawn(bounds, clip, scale, true);
                    let old = drawn(bounds, clip, scale, false);
                    // A path counts a shared pixel in quarters.
                    let edges = bounds * Transformation::scale(scale);
                    let off = new.iter().zip(&old).enumerate().find(
                        |(at, (a, b))| {
                            let x = (at / 4 % SIZE as usize) as f32;
                            let y = (at / 4 / SIZE as usize) as f32;
                            let on = |pixel: f32, edge: f32| {
                                (pixel..pixel + 1.0).contains(&edge)
                            };
                            let edge = on(x, edges.x)
                                || on(y, edges.y)
                                || on(x, edges.x + edges.width)
                                || on(y, edges.y + edges.height);
                            a.abs_diff(**b) > if edge { 32 } else { 0 }
                        },
                    );
                    assert_eq!(off, None, "{bounds:?} {clip:?} {scale}");
                }
            }
        }
    }

    #[test]
    fn the_parts_around_a_hole_make_up_the_rest_once() {
        let whole = Rectangle {
            x: 2,
            y: 3,
            width: 20,
            height: 30,
        };
        for hole in [
            None,
            Some((5.5, 6.0, 8.2, 9.0)),
            Some((-4.0, -4.0, 90.0, 12.0)),
            Some((40.0, 40.0, 9.0, 9.0)),
        ] {
            let hole = hole.map(|(x, y, width, height)| Rectangle {
                x,
                y,
                width,
                height,
            });
            let parts: Vec<_> = around(whole, hole).collect();
            for y in 0..50u32 {
                for x in 0..50u32 {
                    let inside = |r: &Rectangle<u32>| {
                        x >= r.x
                            && y >= r.y
                            && x < r.x + r.width
                            && y < r.y + r.height
                    };
                    let hidden = hole.is_some_and(|hole| {
                        let (x, y) = (x as f32, y as f32);
                        x >= hole.x
                            && y >= hole.y
                            && x < hole.x + hole.width
                            && y < hole.y + hole.height
                    });
                    let times =
                        parts.iter().filter(|part| inside(part)).count();
                    assert_eq!(times, usize::from(inside(&whole) && !hidden));
                }
            }
        }
    }

    #[test]
    fn a_text_stays_inside_its_clip_bounds() {
        let window = Rectangle::with_size(Size::new(SIZE as f32, SIZE as f32));
        // As a row of a sheet cut off by the bar below.
        let clip = Rectangle {
            x: 20.0,
            y: 20.0,
            width: 60.0,
            height: 12.0,
        };
        let drawn = |clip_bounds| {
            let mut map = tiny_skia::Pixmap::new(SIZE, SIZE).unwrap();
            map.fill(tiny_skia::Color::WHITE);
            Engine::new().draw_text(
                &Text::Cached {
                    content: "MMMMMMMM".to_owned(),
                    bounds: Rectangle {
                        x: 20.0,
                        y: 20.0,
                        width: 400.0,
                        height: 30.0,
                    },
                    color: Color::BLACK,
                    size: 24.0.into(),
                    line_height: 30.0.into(),
                    font: crate::core::Font::DEFAULT,
                    align_x: crate::core::text::Alignment::Left,
                    align_y: crate::core::alignment::Vertical::Top,
                    shaping: crate::core::text::Shaping::Advanced,
                    clip_bounds,
                },
                Transformation::IDENTITY,
                &mut map.as_mut(),
                window,
                window,
            );
            map
        };
        let whole = drawn(window);
        let cut = drawn(clip);
        let (mut inside, mut outside) = (0, 0);
        for (at, (a, b)) in whole.pixels().iter().zip(cut.pixels()).enumerate()
        {
            let point = Point::new(
                (at % SIZE as usize) as f32 + 0.5,
                (at / SIZE as usize) as f32 + 0.5,
            );
            if clip.contains(point) {
                assert_eq!(a, b, "{point:?}");
                inside += u32::from(a.red() < 255);
            } else {
                assert_eq!(b.red(), 255, "{point:?}");
                outside += u32::from(a.red() < 255);
            }
        }
        assert!(inside > 0 && outside > 0, "{inside} {outside}");
    }

    #[test]
    fn a_page_keeps_its_shadow_outside_only() {
        let page = Rectangle {
            x: 40.0,
            y: 40.0,
            width: 80.0,
            height: 80.0,
        };
        let quad = Quad {
            bounds: page,
            border: Border::default(),
            shadow: Shadow {
                color: Color::BLACK,
                offset: Vector::ZERO,
                blur_radius: 10.0,
            },
            snap: false,
        };
        let mut map = tiny_skia::Pixmap::new(SIZE, SIZE).unwrap();
        map.fill(tiny_skia::Color::WHITE);
        Engine::new().draw_quad(
            1,
            &quad,
            &Background::Color(Color::WHITE),
            Transformation::scale(1.0),
            &mut map.as_mut(),
            Rectangle::with_size(Size::new(SIZE as f32, SIZE as f32)),
        );
        let red = |x, y| map.pixel(x, y).unwrap().red();
        assert_eq!(red(80, 80), 255);
        assert_eq!(red(10, 80), 255);
        for (x, y) in [(38, 80), (121, 80), (80, 38), (80, 121)] {
            assert!(red(x, y) < 200, "{x} {y}: {}", red(x, y));
        }
    }
}
