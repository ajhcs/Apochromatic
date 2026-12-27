//! Apochromatic: made-up frames, for tests that compare ways to draw them.
use crate::core::image::{self, FilterMethod};
use crate::core::renderer::{Quad, Renderer as _};
use crate::core::text::{Alignment, LineHeight, Shaping, Wrapping};
use crate::core::{
    Background, Border, Color, Font, Gradient, Pixels, Point, Rectangle,
    Shadow, Size, Text, Vector, alignment, gradient,
};
use crate::graphics::geometry::{
    Frame, LineJoin, Path, Renderer as _, Stroke, stroke,
};
use crate::{Layer, Renderer};

/// The same numbers for the same seed, everywhere (SplitMix64).
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, end: u32) -> u32 {
        (self.next() % u64::from(end)) as u32
    }

    fn one_in(&mut self, times: u32) -> bool {
        self.below(times) == 0
    }

    fn between(&mut self, from: f32, to: f32) -> f32 {
        from + (to - from) * (self.below(1 << 16) as f32 / 65536.0)
    }

    /// A length or a place: whole, on a pixel of this scale, or anywhere.
    fn place(&mut self, from: f32, to: f32, scale: f32) -> f32 {
        let place = self.between(from, to);
        match self.below(3) {
            0 => place.round(),
            1 => (place * scale).round() / scale,
            _ => place,
        }
    }

    fn color(&mut self) -> Color {
        let [r, g, b, a, ..] = self.next().to_le_bytes();
        let alpha = match self.below(4) {
            0 => f32::from(a) / 255.0,
            1 => 0.5,
            _ => 1.0,
        };
        Color::from_rgba8(r, g, b, alpha)
    }

    fn bounds(&mut self, size: Size, scale: f32) -> Rectangle {
        let (w, h) = (size.width, size.height);
        let (width, height) = match self.below(5) {
            // A line, a small thing, and what may fill the window.
            0 => (self.place(0.2, 3.0, scale), self.place(1.0, h * 1.5, scale)),
            1 => (self.place(1.0, w * 1.5, scale), self.place(0.2, 3.0, scale)),
            2 => (self.place(1.0, 30.0, scale), self.place(1.0, 30.0, scale)),
            _ => (
                self.place(20.0, w * 1.2, scale),
                self.place(20.0, h * 1.2, scale),
            ),
        };
        Rectangle {
            x: self.place(-0.3 * w, w, scale),
            y: self.place(-0.3 * h, h, scale),
            width: width.max(0.2),
            height: height.max(0.2),
        }
    }
}

/// Pictures to draw: opaque and not.
pub struct Pictures(Vec<(image::Handle, Size)>);

impl Pictures {
    pub fn new() -> Self {
        let mut random = Random(7);
        let pictures = [(64, 48, true), (40, 40, false), (200, 150, true)]
            .into_iter()
            .map(|(width, height, opaque)| {
                let pixels: Vec<u8> = (0..width * height)
                    .flat_map(|_| {
                        let [r, g, b, a, ..] = random.next().to_le_bytes();
                        [r, g, b, if opaque { 255 } else { a }]
                    })
                    .collect();
                (
                    image::Handle::from_rgba(width, height, pixels),
                    Size::new(width as f32, height as f32),
                )
            })
            .collect();
        Self(pictures)
    }
}

fn draw_something(
    renderer: &mut Renderer,
    random: &mut Random,
    pictures: &Pictures,
    size: Size,
    scale: f32,
) {
    let bounds = random.bounds(size, scale);
    match random.below(13) {
        0..=5 => {
            let mut quad = Quad {
                bounds,
                ..Quad::default()
            };
            if random.one_in(4) {
                quad.border.radius = random.place(0.0, 20.0, scale).into();
            }
            // This renderer cannot draw a border around less than a pixel.
            if random.one_in(5) && bounds.width >= 1.0 && bounds.height >= 1.0 {
                quad.border = Border {
                    color: random.color(),
                    width: random.place(0.5, 5.0, scale),
                    ..quad.border
                };
            }
            if random.one_in(5) {
                quad.shadow = Shadow {
                    color: random.color(),
                    offset: Vector::new(
                        random.place(-4.0, 4.0, scale),
                        random.place(-4.0, 4.0, scale),
                    ),
                    blur_radius: random.place(0.0, 12.0, scale),
                };
            }
            let background = if random.one_in(12) {
                Background::Gradient(Gradient::Linear(
                    gradient::Linear::new(1.0)
                        .add_stop(0.0, random.color())
                        .add_stop(1.0, random.color()),
                ))
            } else {
                Background::Color(random.color())
            };
            renderer.fill_quad(quad, background);
        }
        6 | 7 => {
            use crate::core::image::Renderer as _;
            let (handle, own) = &pictures.0[random.below(3) as usize];
            let clip = random.bounds(size, scale);
            let mut bounds = bounds;
            if random.one_in(2) {
                bounds.width = own.width / scale;
                bounds.height = own.height / scale;
            }
            let mut image = image::Image::new(handle.clone());
            image.filter_method = if random.one_in(3) {
                FilterMethod::Nearest
            } else {
                FilterMethod::Linear
            };
            if random.one_in(6) {
                image.opacity = 0.7;
            }
            renderer.draw_image(
                image,
                bounds,
                if random.one_in(2) { clip } else { bounds },
            );
        }
        8 | 9 => {
            let mut frame = Frame::with_bounds(renderer, bounds);
            let (w, h) = (bounds.width, bounds.height);
            let path = Path::new(|path| {
                path.move_to(Point::new(w * 0.1, h * 0.3));
                path.line_to(Point::new(w * 0.95, h * 0.35));
                path.line_to(Point::new(w * 0.12, h * 0.4));
                path.line_to(Point::new(w * 0.5, h * 1.1));
                path.close();
            });
            frame.translate(Vector::new(bounds.x, bounds.y));
            if random.one_in(2) {
                frame.fill(&path, random.color());
            }
            if random.one_in(2) {
                frame.fill_rectangle(
                    Point::new(w * 0.2, h * 0.2),
                    Size::new(w * 0.5, h * 0.5),
                    random.color(),
                );
            }
            frame.stroke(
                &path,
                Stroke {
                    style: stroke::Style::Solid(random.color()),
                    width: random.between(0.3, 6.0),
                    line_join: LineJoin::Miter,
                    ..Stroke::default()
                },
            );
            renderer.draw_geometry(frame.into_geometry());
        }
        _ => {
            use crate::core::text::Renderer as _;
            let clip = random.bounds(size, scale);
            let place = bounds.position();
            let text = Text {
                content: "Aß 12.5 Wäg".to_owned(),
                bounds: Size::new(400.0, 40.0),
                size: Pixels(random.between(8.0, 30.0)),
                line_height: LineHeight::default(),
                font: Font::DEFAULT,
                align_x: Alignment::Left,
                align_y: alignment::Vertical::Top,
                shaping: Shaping::Advanced,
                wrapping: Wrapping::None,
            };
            let color = random.color();
            let whole = Rectangle::new(place, Size::new(400.0, 60.0));
            renderer.fill_text(
                text,
                place,
                color,
                if random.one_in(2) { clip } else { whole },
            );
        }
    }
}

/// Some layers of about anything.
pub fn draw_random(
    renderer: &mut Renderer,
    random: &mut Random,
    pictures: &Pictures,
    size: Size,
    scale: f32,
) {
    renderer.reset(Rectangle::with_size(size));
    for _ in 0..1 + random.below(5) {
        let things = random.below(9);
        if random.one_in(3) {
            for _ in 0..things {
                draw_something(renderer, random, pictures, size, scale);
            }
        } else {
            let clip = random.bounds(size, scale);
            renderer.with_layer(clip, |renderer| {
                for _ in 0..things {
                    draw_something(renderer, random, pictures, size, scale);
                }
            });
        }
    }
    let _: &[Layer] = renderer.layers();
}

/// A part of the window, sometimes all of it.
pub fn random_part(random: &mut Random, size: Size<u32>) -> Rectangle<u32> {
    if random.one_in(3) {
        return Rectangle::with_size(size);
    }
    let x = random.below(size.width - 1);
    let y = random.below(size.height - 1);
    Rectangle {
        x,
        y,
        width: 1 + random.below(size.width - x),
        height: 1 + random.below(size.height - y),
    }
}

mod tests {
    use super::*;
    use crate::core::image::Renderer as _;
    use crate::core::text::Renderer as _;
    use crate::engine::ClipMask;
    use crate::graphics::Viewport;
    use crate::reference;

    const GROUND: Color = Color::from_rgb8(240, 240, 236);
    const FRAMES: u64 = if cfg!(debug_assertions) { 1500 } else { 20_000 };

    fn drawn(
        renderer: &mut Renderer,
        viewport: &Viewport,
        parts: &[Rectangle<u32>],
    ) -> Vec<u32> {
        let size = viewport.physical_size();
        // Not empty, to see that the rest stays as it was.
        let mut pixels = vec![0xff12_3456; (size.width * size.height) as usize];
        renderer.draw(
            &mut tiny_skia::PixmapMut::from_bytes(
                bytemuck::cast_slice_mut(&mut pixels),
                size.width,
                size.height,
            )
            .unwrap(),
            &mut ClipMask::new(size.width, size.height).unwrap(),
            viewport,
            parts,
            GROUND,
        );
        pixels
    }

    /// Hands random frames, each drawn by nothing yet, to `check`, and asks for
    /// two pictures that have to be the same.
    fn compare(
        seeds: std::ops::Range<u64>,
        mut check: impl FnMut(
            &mut Renderer,
            &mut Random,
            &Viewport,
        ) -> (Vec<u32>, Vec<u32>),
    ) {
        let pictures = Pictures::new();
        let mut renderer = Renderer::new(Font::DEFAULT, Pixels(14.0));
        for seed in seeds {
            let mut random = Random(seed);
            let size =
                Size::new(60 + random.below(400), 40 + random.below(300));
            let scale = [1.0, 1.25, 1.5, 1.75, 2.0][random.below(5) as usize];
            let viewport = Viewport::with_physical_size(size, scale);
            draw_random(
                &mut renderer,
                &mut random,
                &pictures,
                viewport.logical_size(),
                scale,
            );
            // tiny-skia works out a gradient from places that are rounded.
            let gradient = renderer.layers().iter().any(|layer| {
                let mut quads = layer.quads.iter();
                quads.any(|(_, on)| matches!(on, Background::Gradient(_)))
            });
            let most = u8::from(gradient);
            let (a, b) = check(&mut renderer, &mut random, &viewport);
            let wrong = a.iter().zip(&b).position(|(a, b)| {
                let (a, b) = (a.to_ne_bytes(), b.to_ne_bytes());
                a.iter().zip(b).any(|(a, b)| a.abs_diff(b) > most)
            });
            assert_eq!(
                wrong
                    .map(|at| (at as u32 % size.width, at as u32 / size.width)),
                None,
                "seed {seed}: {size:?} at {scale}"
            );
        }
    }

    /// Every pixel of many frames has the color tiny-skia gives it.
    #[test]
    fn shortcuts_change_no_pixel() {
        compare(0..FRAMES, |renderer, random, viewport| {
            let parts: Vec<_> = (0..1 + random.below(3))
                .map(|_| random_part(random, viewport.physical_size()))
                .collect();
            let expected =
                reference::draw(|| drawn(renderer, viewport, &parts));
            (drawn(renderer, viewport, &parts), expected)
        });
    }

    /// What a window shows does not tell in which parts it was drawn.
    #[test]
    fn a_part_looks_as_it_does_in_the_whole() {
        compare(FRAMES..2 * FRAMES, |renderer, random, viewport| {
            let size = viewport.physical_size();
            let parts: Vec<_> = (0..1 + random.below(3))
                .map(|_| random_part(random, size))
                .collect();
            let some = drawn(renderer, viewport, &parts);
            let mut whole =
                drawn(renderer, viewport, &[Rectangle::with_size(size)]);
            for (at, pixel) in whole.iter_mut().enumerate() {
                let (x, y) = (at as u32 % size.width, at as u32 / size.width);
                let inside = parts.iter().any(|part| {
                    (part.x..part.x + part.width).contains(&x)
                        && (part.y..part.y + part.height).contains(&y)
                });
                if !inside {
                    *pixel = 0xff12_3456;
                }
            }
            (some, whole)
        });
    }

    /// Even between two of the places letters are drawn for, and with the error
    /// places have far down a long document.
    #[test]
    fn a_text_moved_by_whole_pixels_looks_the_same() {
        let size = Size::new(120, 90);
        let viewport = Viewport::with_physical_size(size, 1.5);
        let all = Rectangle::with_size(viewport.logical_size());
        let mut renderer = Renderer::new(Font::DEFAULT, Pixels(14.0));
        let mut first: Option<Vec<u32>> = None;
        for moved in 0..40 {
            let error = if moved % 2 == 0 { 0.001 } else { -0.001 };
            let at = |edge: f32| (edge + error + moved as f32) / 1.5;
            renderer.reset(all);
            renderer.with_layer(all, |renderer| {
                let text = Text {
                    content: "12.5".to_owned(),
                    bounds: Size::new(60.0, 30.0),
                    size: Pixels(14.0),
                    line_height: LineHeight::default(),
                    font: Font::DEFAULT,
                    align_x: Alignment::Left,
                    align_y: alignment::Vertical::Top,
                    shaping: Shaping::Advanced,
                    wrapping: Wrapping::None,
                };
                renderer.fill_text(
                    text,
                    Point::new(at(5.125), at(3.625)),
                    Color::BLACK,
                    all,
                );
            });
            let pixels =
                drawn(&mut renderer, &viewport, &[Rectangle::with_size(size)]);
            let own: Vec<u32> = (0..40)
                .flat_map(|y| {
                    let start = (y + moved) * size.width as usize + moved;
                    pixels[start..][..75].to_vec()
                })
                .collect();
            assert!(own.iter().any(|&pixel| pixel != own[0]));
            let first = first.get_or_insert_with(|| own.clone());
            assert!(own == *first, "moved by {moved}");
        }
    }

    /// Only a picture that nothing shows through hides what is under it.
    #[test]
    fn a_faded_picture_shows_what_is_under_it() {
        let size = Size::new(100, 80);
        let viewport = Viewport::with_physical_size(size, 1.0);
        let all = Rectangle::with_size(viewport.logical_size());
        let black =
            image::Handle::from_rgba(100, 80, [0, 0, 0, 255].repeat(100 * 80));
        let mut renderer = Renderer::new(Font::DEFAULT, Pixels(14.0));
        for (opacity, expected) in [(1.0, 0), (0.5, 100), (0.25, 150)] {
            renderer.reset(all);
            renderer.with_layer(all, |renderer| {
                renderer.fill_quad(
                    Quad {
                        bounds: all,
                        ..Quad::default()
                    },
                    Background::Color(Color::from_rgb8(200, 200, 200)),
                );
                let mut image = image::Image::new(black.clone());
                image.opacity = opacity;
                renderer.draw_image(image, all, all);
            });
            let pixels =
                drawn(&mut renderer, &viewport, &[Rectangle::with_size(size)]);
            let [blue, ..] = pixels[40 * 100 + 50].to_ne_bytes();
            assert!(blue.abs_diff(expected) <= 1, "{opacity}: {blue}");
        }
    }
}
